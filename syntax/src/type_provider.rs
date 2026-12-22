use std::collections::{HashMap, HashSet};

use errors::{FileId, SimpleSpan};
use symbols::interner::Symbol;

use crate::ty::{
    BuiltinType, CompositeId, CompositeType, LiteralType, ProtocolId, ProtocolType, Type, TypeId,
    TypeKind,
};

/// Immutable identity of a resolved data type within one compilation.
/// Occurrence IDs belong to inference and must never enter specialization keys.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ResolvedType {
    Builtin(BuiltinType),
    Composite(Symbol),
    Tuple(Vec<ResolvedType>),
    Callable(Vec<ResolvedType>, Box<ResolvedType>),
    Nil,
}

/// Aggregates inherit the most restrictive semantics of their fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ValueSemantics {
    Trivial,
    Shared,
    MoveOnly,
}

#[derive(Clone, Default)]
pub struct TypeStorage {
    types: Vec<TypeKind>,
    slots: Vec<usize>,
    composites: Vec<CompositeType>,
    protocols: Vec<ProtocolType>,
    stdlib_files: HashSet<FileId>,
    /// Ownership assumptions used only while checking generic declarations.
    pub abstract_parameters: HashMap<CompositeId, ValueSemantics>,
    /// Concrete name to template and resolved arguments, shared with ownership lowering.
    pub specializations: HashMap<Symbol, (Symbol, Vec<Type>)>,
    type_map: HashMap<TypeKind, usize>,
}

impl TypeStorage {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_composite(&mut self, def: CompositeType) -> CompositeId {
        let id = CompositeId(self.composites.len() as u32);
        self.composites.push(def);
        id
    }

    pub fn composite(&self, id: CompositeId) -> &CompositeType {
        &self.composites[id.0 as usize]
    }

    pub fn composite_mut(&mut self, id: CompositeId) -> &mut CompositeType {
        &mut self.composites[id.0 as usize]
    }

    pub fn add_protocol(&mut self, def: ProtocolType) -> ProtocolId {
        let id = ProtocolId(self.protocols.len() as u32);
        self.protocols.push(def);
        id
    }

    pub fn protocol(&self, id: ProtocolId) -> &ProtocolType {
        &self.protocols[id.0 as usize]
    }

    pub fn nil(&mut self, span: SimpleSpan) -> Type {
        Type::new(self.add(TypeKind::Nil), span)
    }

    pub fn bool(&mut self, span: SimpleSpan) -> Type {
        Type::new(self.add(TypeKind::Builtin(BuiltinType::Bool)), span)
    }

    pub(crate) fn mark_stdlib_file(&mut self, file: FileId) {
        self.stdlib_files.insert(file);
    }

    pub fn is_stdlib_file(&self, file: FileId) -> bool {
        self.stdlib_files.contains(&file)
    }

    fn alloc_external(&mut self, internal: usize) -> TypeId {
        let id = self.slots.len();
        self.slots.push(internal);
        id
    }

    pub fn add(&mut self, kind: TypeKind) -> TypeId {
        let interned = !matches!(kind, TypeKind::Function(_));
        if interned && let Some(&internal) = self.type_map.get(&kind) {
            return self.alloc_external(internal);
        }
        let internal = self.types.len();
        self.types.push(kind.clone());
        if interned {
            self.type_map.insert(kind, internal);
        }
        self.alloc_external(internal)
    }

    pub fn get(&self, id: TypeId) -> &TypeKind {
        &self.types[self.slots[id]]
    }

    pub fn set(&mut self, old: TypeId, new: TypeId) {
        self.slots[old] = self.slots[new];
    }

    /// Read through redirects at every level. Unresolved types cannot be cached.
    pub fn resolved(&self, kind: &TypeKind) -> Option<ResolvedType> {
        Some(match kind {
            TypeKind::Builtin(b) => ResolvedType::Builtin(b.clone()),
            TypeKind::Composite(id) => ResolvedType::Composite(self.composite(*id).name),
            TypeKind::Nil => ResolvedType::Nil,
            TypeKind::Tuple(items) => ResolvedType::Tuple(
                items
                    .iter()
                    .map(|id| self.resolved(self.get(*id)))
                    .collect::<Option<_>>()?,
            ),
            TypeKind::Callable(params, ret) => ResolvedType::Callable(
                params
                    .iter()
                    .map(|id| self.resolved(self.get(*id)))
                    .collect::<Option<_>>()?,
                Box::new(self.resolved(self.get(*ret))?),
            ),
            _ => return None,
        })
    }

    pub fn equivalent(&self, left: &TypeKind, right: &TypeKind) -> bool {
        left == right
            || matches!((self.resolved(left), self.resolved(right)), (Some(a), Some(b)) if a == b)
    }

    pub fn array_element(&self, name: Symbol) -> Option<Type> {
        let (origin, args) = self.specializations.get(&name)?;
        (origin.as_str() == "Array").then(|| args[0])
    }

    pub fn value_semantics(&self, ty: Type) -> ValueSemantics {
        fn visit(store: &TypeStorage, id: TypeId, seen: &mut HashSet<TypeId>) -> ValueSemantics {
            use ValueSemantics::*;
            // Each reachable type contributes once. Layout rejects inline cycles.
            if !seen.insert(id) {
                return Trivial;
            }
            match store.get(id) {
                TypeKind::Callable(..) => Shared,
                TypeKind::Composite(cid) => {
                    let def = store.composite(*cid);
                    // The library can share the buffer only if detachment can
                    // safely duplicate its elements. Other Drop types are unique.
                    if let Some(element) = store.array_element(def.name) {
                        return Shared.max(visit(store, element.get_id(), seen));
                    }
                    if let Some(semantics) = store.abstract_parameters.get(cid) {
                        return *semantics;
                    }
                    if def.has_destructor(store) {
                        return MoveOnly;
                    }
                    def.fields
                        .iter()
                        .map(|(_, field, _)| visit(store, field.get_id(), seen))
                        .max()
                        .unwrap_or(Trivial)
                }
                TypeKind::Tuple(items) => items
                    .iter()
                    .map(|id| visit(store, *id, seen))
                    .max()
                    .unwrap_or(Trivial),
                _ => Trivial,
            }
        }
        visit(self, ty.get_id(), &mut HashSet::new())
    }

    pub fn is_copyable(&self, ty: Type) -> bool {
        self.value_semantics(ty) != ValueSemantics::MoveOnly
    }

    pub fn requires_drop(&self, ty: Type) -> bool {
        self.value_semantics(ty) != ValueSemantics::Trivial
    }

    pub fn describe(&self, kind: &TypeKind) -> String {
        match kind {
            TypeKind::Composite(id) | TypeKind::TypeValue(id) => {
                self.composite(*id).name.to_string()
            }
            TypeKind::Protocol(id) => self.protocol(*id).name.to_string(),
            TypeKind::GenericInstance(base, args) => format!(
                "{}<{}>",
                self.describe(self.get(*base)),
                args.iter()
                    .map(|id| self.describe(self.get(*id)))
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            TypeKind::Access(obj, field) => format!("{}.{field}", self.describe(self.get(*obj))),
            TypeKind::Tuple(items) => {
                let fields = items
                    .iter()
                    .map(|id| self.describe(self.get(*id)))
                    .collect::<Vec<_>>();
                let trailing = if items.len() == 1 { "," } else { "" };
                format!("({}{trailing})", fields.join(", "))
            }
            TypeKind::UnresolvedLiteral(literal) => match literal {
                LiteralType::Int => "integer literal",
                LiteralType::Bool => "boolean literal",
                LiteralType::Float => "floating-point literal",
            }
            .into(),
            TypeKind::Callable(params, ret) => format!(
                "fn({}) -> {}",
                params
                    .iter()
                    .map(|id| self.describe(self.get(*id)))
                    .collect::<Vec<_>>()
                    .join(", "),
                self.describe(self.get(*ret)),
            ),
            _ => kind.to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_keys_are_snapshots_of_resolved_occurrences() {
        let mut store = TypeStorage::new();
        let first = store.add(TypeKind::Unknown);
        let other = store.add(TypeKind::Unknown);
        let a = store.add(TypeKind::Tuple(vec![first]));
        let b = store.add(TypeKind::Tuple(vec![other]));
        let left = TypeKind::Callable(vec![a], a);
        let right = TypeKind::Callable(vec![b], b);
        assert_eq!(store.resolved(&left), None);

        let int = store.add(TypeKind::Builtin(BuiltinType::Int(64)));
        store.set(first, int);
        let key = store.resolved(&left).unwrap();
        assert_eq!(store.resolved(&right), None);
        store.set(other, int);
        assert!(store.equivalent(&left, &right));

        let boolean = store.add(TypeKind::Builtin(BuiltinType::Bool));
        store.set(first, boolean);
        assert!(!store.equivalent(&left, &right));
        assert_eq!(store.resolved(&right), Some(key));
    }
}
