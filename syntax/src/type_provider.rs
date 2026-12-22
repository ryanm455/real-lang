use crate::ty::{BuiltinType, LiteralType, StandardLibraryType, Type, TypeId, TypeKind};
use errors::FileId;
use std::collections::{HashMap, HashSet};
use symbols::interner::Symbol;

/// Immutable identity of a resolved data type within one compilation.
/// Occurrence IDs belong to inference and must never enter specialization keys.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ResolvedType {
    Builtin(BuiltinType),
    StandardLibrary(StandardLibraryType),
    Definition(Symbol),
    Instance(Symbol),
    Tuple(Vec<ResolvedType>),
    Array(Box<ResolvedType>),
    Callable(Vec<ResolvedType>, Box<ResolvedType>),
    Nil,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct InternalTypeId(TypeId);

/// Aggregates inherit the most restrictive semantics of their fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ValueSemantics {
    Trivial,
    Shared,
    MoveOnly,
}

#[derive(Clone)]
pub struct TypeStorage {
    types: Vec<TypeKind>,
    stdlib_files: HashSet<FileId>,
    /// Ownership assumptions used only while checking generic declarations.
    pub abstract_parameters: HashMap<Symbol, ValueSemantics>,
    /// Concrete name to template and resolved arguments, shared with ownership lowering.
    pub specializations: HashMap<Symbol, (Symbol, Vec<Type>)>,
    type_map: HashMap<TypeKind, InternalTypeId>,
    external_id_map: HashMap<TypeId, InternalTypeId>,
}

impl TypeStorage {
    pub fn new() -> Self {
        Self {
            types: Vec::new(),
            stdlib_files: HashSet::new(),
            abstract_parameters: HashMap::new(),
            specializations: HashMap::new(),
            type_map: HashMap::new(),
            external_id_map: HashMap::new(),
        }
    }

    pub(crate) fn mark_stdlib_file(&mut self, file: FileId) {
        self.stdlib_files.insert(file);
    }

    pub fn is_stdlib_file(&self, file: FileId) -> bool {
        self.stdlib_files.contains(&file)
    }

    fn create_external_id(&mut self, internal_id: InternalTypeId) -> TypeId {
        let new_extern_id = self.external_id_map.len();

        self.external_id_map.insert(new_extern_id, internal_id);

        new_extern_id
    }

    fn insert_type(&mut self, kind: TypeKind) -> InternalTypeId {
        let id = InternalTypeId(self.types.len());
        self.types.push(kind);
        id
    }

    pub fn add(&mut self, kind: TypeKind) -> TypeId {
        match kind {
            TypeKind::CompositeDefinition(_)
            | TypeKind::CompositeInstance(_)
            | TypeKind::Function(_) => {
                let id = self.insert_type(kind);
                self.create_external_id(id)
            }
            _ => {
                if let Some(id) = self.type_map.get(&kind) {
                    return self.create_external_id(*id);
                }

                let id = self.insert_type(kind.clone());
                self.type_map.insert(kind, id);
                self.create_external_id(id)
            }
        }
    }

    fn get_id(&self, external_id: TypeId) -> &InternalTypeId {
        self.external_id_map
            .get(&external_id)
            .expect("invalid external type ID: possibly unregistered or mutated incorrectly")
        // assumes all type id's were not created from outside this module
    }

    pub fn get(&self, extern_id: TypeId) -> &TypeKind {
        &self.types[self.get_id(extern_id).0]
    }

    /// Read through redirects at every level. Unresolved types cannot be cached.
    pub fn resolved(&self, kind: &TypeKind) -> Option<ResolvedType> {
        Some(match kind {
            TypeKind::Builtin(b) => ResolvedType::Builtin(b.clone()),
            TypeKind::StandardLibrary(s) => ResolvedType::StandardLibrary(s.clone()),
            TypeKind::CompositeDefinition(d) => ResolvedType::Definition(d.borrow().name),
            TypeKind::CompositeInstance(d) => ResolvedType::Instance(d.borrow().name),
            TypeKind::Nil => ResolvedType::Nil,
            TypeKind::Tuple(items) => ResolvedType::Tuple(
                items
                    .iter()
                    .map(|id| self.resolved(self.get(*id)))
                    .collect::<Option<_>>()?,
            ),
            TypeKind::Array(id) => ResolvedType::Array(Box::new(self.resolved(self.get(*id))?)),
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
            || matches!((self.resolved(left), self.resolved(right)),
            (Some(a), Some(b)) if a == b)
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
                TypeKind::CompositeInstance(def) | TypeKind::CompositeDefinition(def) => {
                    let def = def.borrow();
                    // The library can share the buffer only if detachment can
                    // safely duplicate its elements. Other Drop types are unique.
                    if let Some(element) = store.array_element(def.name) {
                        return Shared.max(visit(store, element.get_id(), seen));
                    }
                    if let Some(semantics) = store.abstract_parameters.get(&def.name) {
                        return *semantics;
                    }
                    if def.has_destructor() {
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
            TypeKind::CompositeDefinition(d) | TypeKind::CompositeInstance(d) => {
                d.borrow().name.to_string()
            }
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
                LiteralType::Str => "string literal",
                LiteralType::Nil => "Nil",
            }
            .into(),
            TypeKind::Array(id) => format!("Array<{}>", self.describe(self.get(*id))),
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

    pub fn set(&mut self, old_extern_id: TypeId, new_external_id: TypeId) {
        let new_id = self.get_id(new_external_id);

        self.external_id_map.insert(old_extern_id, *new_id);
    }
}

impl Default for TypeStorage {
    fn default() -> Self {
        Self::new()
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
        let left = TypeKind::Array(a);
        let right = TypeKind::Array(b);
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
