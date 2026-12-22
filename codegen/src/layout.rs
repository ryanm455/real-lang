//! Native value layout. The type store is frozen for the duration of codegen.
use super::*;
use std::{collections::HashSet, rc::Rc};

#[derive(Default)]
pub(crate) struct Layouts {
    cache: HashMap<ty::TypeId, Rc<Layout>>,
    active: HashSet<ty::TypeId>,
}

pub(crate) struct Layout {
    pub size: u32,
    pub align: u8,
    // None denotes an inline aggregate, or Nil when size is zero.
    pub scalar: Option<Type>,
    pub cases: Vec<Symbol>,
    pub has_buffers: bool,
    pub array_storage: Option<u32>,
    pub callable: bool,
    pub fields: Vec<(Symbol, u32, Rc<Layout>)>,
}

impl Layout {
    pub fn indirect(&self) -> bool {
        self.scalar.is_none() && self.size != 0
    }

    pub(super) fn scalar(ty: Type) -> Self {
        Self {
            size: ty.bytes(),
            align: ty.bytes() as u8,
            scalar: Some(ty),
            cases: vec![],
            has_buffers: false,
            array_storage: None,
            callable: false,
            fields: vec![],
        }
    }

    /// One byte of discriminant followed by a shared, aligned payload slot.
    fn tagged(cases: Vec<Symbol>, members: Vec<(Symbol, Rc<Layout>)>) -> Option<Self> {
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
            scalar: None,
            cases,
            has_buffers: members.iter().any(|(_, f)| f.has_buffers),
            array_storage: None,
            callable: false,
            fields: members
                .into_iter()
                .map(|(name, f)| (name, offset, f))
                .collect(),
        })
    }

    fn record(members: Vec<(Symbol, Rc<Layout>)>) -> Option<Self> {
        let mut size = 0u32;
        let mut align = 1u8;
        let mut fields = Vec::new();
        let mut has_buffers = false;
        for (name, field) in members {
            let offset = size.checked_next_multiple_of(field.align.into())?;
            size = offset.checked_add(field.size)?;
            align = align.max(field.align);
            has_buffers |= field.has_buffers;
            fields.push((name, offset, field));
        }
        // Use a byte for an empty value so that it remains distinct from Nil.
        size = size.max(1).checked_next_multiple_of(align.into())?;
        if size > i32::MAX as u32 {
            return None;
        }
        let scalar = match fields.as_slice() {
            [(_, _, field)] => field.scalar,
            _ => None,
        };
        Some(Self {
            size,
            align,
            scalar,
            cases: vec![],
            has_buffers,
            array_storage: None,
            callable: false,
            fields,
        })
    }
}

impl Layouts {
    pub fn value(
        &mut self,
        ty: &ty::Type,
        store: &TypeStorage,
    ) -> Result<Rc<Layout>, Located<CodegenError>> {
        let layout = self.get(ty, store)?;
        if layout.size == 0 {
            return Err(unsupported(ty, "Nil has no value representation"));
        }
        Ok(layout)
    }

    pub fn get(
        &mut self,
        ty: &ty::Type,
        store: &TypeStorage,
    ) -> Result<Rc<Layout>, Located<CodegenError>> {
        let id = ty.get_id();
        if let Some(layout) = self.cache.get(&id) {
            return Ok(layout.clone());
        }
        if !self.active.insert(id) {
            return Err(unsupported(
                ty,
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

    fn compute(
        &mut self,
        ty: &ty::Type,
        store: &TypeStorage,
    ) -> Result<Layout, Located<CodegenError>> {
        let mut members = Vec::new();
        let mut array = false;
        match ty.get_kind(store) {
            TypeKind::Nil | TypeKind::Builtin(BuiltinType::Void) => {
                return Ok(Layout {
                    size: 0,
                    align: 1,
                    scalar: None,
                    cases: vec![],
                    has_buffers: false,
                    array_storage: None,
                    callable: false,
                    fields: vec![],
                });
            }
            TypeKind::Builtin(BuiltinType::Int(64)) => return Ok(Layout::scalar(types::I64)),
            TypeKind::Builtin(BuiltinType::RawPointer) => {
                return Ok(Layout::scalar(Type::int(usize::BITS as u16).unwrap()));
            }
            TypeKind::Callable(..) => {
                let pointer = Rc::new(Layout::scalar(Type::int(usize::BITS as u16).unwrap()));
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
            TypeKind::CompositeDefinition(def) | TypeKind::CompositeInstance(def) => {
                array = store.array_element(def.borrow().name).is_some();
                for (name, field, _) in &def.borrow().fields {
                    members.push((*name, self.value(field, store)?));
                }
                if !def.borrow().cases.is_empty() {
                    return Layout::tagged(def.borrow().cases.clone(), members)
                        .ok_or_else(|| unsupported(ty, "Enum payload too large"));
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
            other => return Err(unsupported(ty, format!("Unsupported type: {other}"))),
        }
        let mut layout = Layout::record(members)
            .ok_or_else(|| unsupported(ty, "Value is too large for native field offsets"))?;
        if array {
            let (_, offset, _) = layout
                .fields
                .iter()
                .find(|(name, _, _)| name.as_str() == "storage")
                .ok_or_else(|| unsupported(ty, "Missing array storage"))?;
            layout.has_buffers = true;
            layout.array_storage = Some(*offset);
        }
        Ok(layout)
    }
}

fn unsupported(ty: &ty::Type, message: impl Into<String>) -> Located<CodegenError> {
    Located::new(
        CodegenError::UnsupportedOperation {
            message: message.into(),
        },
        ty.span,
    )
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
        assert_eq!((inner.size, inner.align), (24, 8));
        assert_eq!(inner.fields[1].1, 8);
        assert_eq!(inner.fields[2].1, 16);
        let outer = record(vec![flag.clone(), inner, flag]);
        assert_eq!((outer.size, outer.align), (40, 8));
        assert_eq!(outer.fields[2].1, 32);
    }
}
