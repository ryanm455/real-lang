//! Native value layout. The type store is frozen for the duration of codegen.
use super::*;
use std::{collections::HashSet, rc::Rc};

pub(crate) struct Layouts {
    ptr_type: Type,
    cache: HashMap<ty::TypeId, Rc<Layout>>,
    active: HashSet<ty::TypeId>,
}

#[derive(Clone, Debug)]
pub(crate) struct NicheTag {
    pub payload_case: Symbol,
    pub empty_case: Symbol,
    pub offset: u32,
}

#[derive(Default)]
pub(crate) struct Layout {
    pub size: u32,
    pub align: u8,
    // None denotes an inline aggregate, or Nil when size is zero.
    pub scalar: Option<Type>,
    pub cases: Vec<Symbol>,
    pub niche: Option<NicheTag>,
    pub has_buffers: bool,
    pub array_storage: Option<u32>,
    pub callable: bool,
    pub fields: Vec<(Symbol, u32, Rc<Layout>)>,
}

impl Layout {
    pub fn indirect(&self) -> bool {
        self.scalar.is_none() && self.size != 0
    }

    pub fn niche_offset(&self) -> Option<u32> {
        if self.array_storage.is_some() {
            return self.array_storage;
        }
        if self.callable {
            return Some(0);
        }
        if !self.cases.is_empty() {
            return None;
        }
        self.fields
            .iter()
            .find_map(|(_, off, f)| f.niche_offset().map(|n| off + n))
    }

    pub fn field(&self, name: &Symbol, span: SimpleSpan) -> Result<(u32, &Rc<Layout>), Diagnostic> {
        self.fields
            .iter()
            .find(|(field, _, _)| field == name)
            .map(|(_, offset, layout)| (*offset, layout))
            .ok_or_else(|| crate::unsupported(span, format!("Unknown field: {name}")))
    }

    pub(super) fn scalar(ty: Type) -> Self {
        Self {
            size: ty.bytes(),
            align: ty.bytes() as u8,
            scalar: Some(ty),
            ..Self::default()
        }
    }

    /// One byte of discriminant followed by a shared, aligned payload slot,
    /// or a null-pointer niche when a two-case enum has a single non-null payload.
    fn tagged(cases: Vec<Symbol>, members: Vec<(Symbol, Rc<Layout>)>) -> Option<Self> {
        if cases.len() == 2
            && members.len() == 1
            && let Some(niche_off) = members[0].1.niche_offset()
        {
            let (payload_case, payload_layout) = members.into_iter().next().unwrap();
            let empty_case = *cases.iter().find(|c| **c != payload_case).unwrap();
            return Some(Self {
                size: payload_layout.size,
                align: payload_layout.align,
                scalar: None,
                cases,
                niche: Some(NicheTag {
                    payload_case,
                    empty_case,
                    offset: niche_off,
                }),
                has_buffers: payload_layout.has_buffers,
                fields: vec![(payload_case, 0, payload_layout)],
                ..Self::default()
            });
        }
        let align = members.iter().map(|(_, f)| f.align).max().unwrap_or(1);
        let offset = u32::from(align);
        let payload = members.iter().map(|(_, f)| f.size).max().unwrap_or(0);
        let size = offset
            .checked_add(payload)?
            .checked_next_multiple_of(offset)?;
        if size > i32::MAX as u32 {
            return None;
        }
        Some(Self {
            size,
            align,
            cases,
            has_buffers: members.iter().any(|(_, f)| f.has_buffers),
            fields: members
                .into_iter()
                .map(|(name, f)| (name, offset, f))
                .collect(),
            ..Self::default()
        })
    }

    fn record(members: Vec<(Symbol, Rc<Layout>)>) -> Option<Self> {
        let mut order: Vec<usize> = (0..members.len()).collect();
        // Pack larger alignments first while keeping `fields` in declaration order.
        order.sort_by_key(|&i| std::cmp::Reverse(members[i].1.align));
        let mut offsets = vec![0u32; members.len()];
        let mut size = 0u32;
        let mut align = 1u8;
        let mut has_buffers = false;
        for i in order {
            let field = &members[i].1;
            let offset = size.checked_next_multiple_of(field.align.into())?;
            offsets[i] = offset;
            size = offset.checked_add(field.size)?;
            align = align.max(field.align);
            has_buffers |= field.has_buffers;
        }
        // Use a byte for an empty value so that it remains distinct from Nil.
        size = size.max(1).checked_next_multiple_of(align.into())?;
        if size > i32::MAX as u32 {
            return None;
        }
        let fields: Vec<_> = members
            .into_iter()
            .zip(offsets)
            .map(|((name, field), offset)| (name, offset, field))
            .collect();
        let scalar = match fields.as_slice() {
            [(_, _, field)] => field.scalar,
            _ => None,
        };
        Some(Self {
            size,
            align,
            scalar,
            has_buffers,
            fields,
            ..Self::default()
        })
    }
}

impl Layouts {
    pub fn new(ptr_type: Type) -> Self {
        Self {
            ptr_type,
            cache: HashMap::new(),
            active: HashSet::new(),
        }
    }

    pub fn value(&mut self, ty: &ty::Type, store: &TypeStorage) -> Result<Rc<Layout>, Diagnostic> {
        let layout = self.get(ty, store)?;
        if layout.size == 0 {
            return Err(crate::unsupported(
                ty.span,
                "Nil has no value representation",
            ));
        }
        Ok(layout)
    }

    pub fn get(&mut self, ty: &ty::Type, store: &TypeStorage) -> Result<Rc<Layout>, Diagnostic> {
        let id = ty.get_id();
        if let Some(layout) = self.cache.get(&id) {
            return Ok(layout.clone());
        }
        if !self.active.insert(id) {
            return Err(crate::unsupported(
                ty.span,
                format!(
                    "Recursive value has infinite size: {}",
                    store.describe(ty.get_kind(store))
                ),
            ));
        }
        let result = self.compute(ty, store);
        self.active.remove(&id);
        let layout = Rc::new(result?);
        self.cache.insert(id, layout.clone());
        Ok(layout)
    }

    fn compute(&mut self, ty: &ty::Type, store: &TypeStorage) -> Result<Layout, Diagnostic> {
        let mut members = Vec::new();
        let mut array = false;
        match ty.get_kind(store) {
            TypeKind::Nil | TypeKind::Builtin(BuiltinType::Void) => {
                return Ok(Layout {
                    align: 1,
                    ..Layout::default()
                });
            }
            TypeKind::Builtin(BuiltinType::Int(64)) => return Ok(Layout::scalar(types::I64)),
            TypeKind::Builtin(BuiltinType::RawPointer) => return Ok(Layout::scalar(self.ptr_type)),
            TypeKind::Callable(..) => {
                let pointer = Rc::new(Layout::scalar(self.ptr_type));
                let mut layout = Layout::record(
                    ["code", "environment", "destroy"]
                        .into_iter()
                        .map(|name| (Symbol::intern(name), pointer.clone()))
                        .collect(),
                )
                .expect("three pointers fit in a callable handle");
                layout.callable = true;
                layout.has_buffers = true;
                return Ok(layout);
            }
            TypeKind::Builtin(BuiltinType::Int(8)) | TypeKind::Builtin(BuiltinType::Bool) => {
                return Ok(Layout::scalar(types::I8));
            }
            TypeKind::Builtin(BuiltinType::Float(64)) => return Ok(Layout::scalar(types::F64)),
            TypeKind::Composite(id) => {
                let def = store.composite(*id);
                array = store.array_element(def.name).is_some();
                for (name, field, _) in &def.fields {
                    members.push((*name, self.value(field, store)?));
                }
                if !def.cases.is_empty() {
                    return Layout::tagged(def.cases.clone(), members)
                        .ok_or_else(|| crate::unsupported(ty.span, "Enum payload too large"));
                }
            }
            TypeKind::Tuple(items) => {
                for (index, id) in items.iter().enumerate() {
                    members.push((
                        Symbol::intern(&index.to_string()),
                        self.value(&ty::Type::new(*id, ty.span), store)?,
                    ));
                }
            }
            other => {
                return Err(crate::unsupported(
                    ty.span,
                    format!("Unsupported type: {other}"),
                ));
            }
        }
        let mut layout = Layout::record(members).ok_or_else(|| {
            crate::unsupported(ty.span, "Value is too large for native field offsets")
        })?;
        if array {
            let (offset, _) = layout
                .field(&Symbol::intern("storage"), ty.span)
                .map_err(|_| crate::unsupported(ty.span, "Missing array storage"))?;
            layout.has_buffers = true;
            layout.array_storage = Some(offset);
        }
        Ok(layout)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_and_nested_values_have_natural_alignment() {
        let record = |fields: Vec<Rc<Layout>>| {
            Layout::record(
                fields
                    .into_iter()
                    .enumerate()
                    .map(|(i, field)| (Symbol::intern(&i.to_string()), field))
                    .collect(),
            )
            .unwrap()
        };
        let flag = Rc::new(Layout::scalar(types::I8));
        let int = Rc::new(Layout::scalar(types::I64));
        let inner = Rc::new(record(vec![flag.clone(), int, flag.clone()]));
        assert_eq!((inner.size, inner.align), (16, 8));
        assert_eq!(inner.fields[0].1, 8);
        assert_eq!(inner.fields[1].1, 0);
        assert_eq!(inner.fields[2].1, 9);
        let outer = record(vec![flag.clone(), inner, flag]);
        assert_eq!((outer.size, outer.align), (24, 8));
        assert_eq!(outer.fields[0].1, 16);
        assert_eq!(outer.fields[1].1, 0);
        assert_eq!(outer.fields[2].1, 17);
    }

    #[test]
    fn field_reordering_preserves_declaration_order() {
        let a = Symbol::intern("a");
        let b = Symbol::intern("b");
        let c = Symbol::intern("c");
        let d = Symbol::intern("d");
        let flag = Rc::new(Layout::scalar(types::I8));
        let int = Rc::new(Layout::scalar(types::I64));
        let layout = Layout::record(vec![
            (a, flag.clone()),
            (b, int.clone()),
            (c, flag),
            (d, int),
        ])
        .unwrap();
        assert_eq!((layout.size, layout.align), (24, 8));
        let names_and_offsets: Vec<_> = layout.fields.iter().map(|(n, o, _)| (*n, *o)).collect();
        assert_eq!(names_and_offsets, vec![(a, 16), (b, 0), (c, 17), (d, 8)]);
    }

    #[test]
    fn optional_buffer_uses_niche_and_nested_stays_tagged() {
        let int = Rc::new(Layout::scalar(types::I64));
        let mut buffer = Layout::record(vec![
            (Symbol::intern("count"), int.clone()),
            (Symbol::intern("reserved"), int.clone()),
            (Symbol::intern("storage"), int),
        ])
        .unwrap();
        buffer.has_buffers = true;
        buffer.array_storage = Some(16);
        let buffer = Rc::new(buffer);

        let some = Symbol::intern("Some");
        let none = Symbol::intern("None");
        let opt = Rc::new(Layout::tagged(vec![none, some], vec![(some, buffer)]).unwrap());
        assert_eq!((opt.size, opt.align), (24, 8));
        assert!(opt.has_buffers);
        let niche = opt.niche.as_ref().expect("expected niche optimization");
        assert_eq!(niche.payload_case, some);
        assert_eq!(niche.empty_case, none);
        assert_eq!(niche.offset, 16);
        assert_eq!(opt.fields[0].1, 0);

        let nested = Layout::tagged(vec![none, some], vec![(some, opt)]).unwrap();
        assert!(nested.niche.is_none());
        assert_eq!((nested.size, nested.align), (32, 8));
        assert_eq!(nested.fields[0].1, 8);
    }
}
