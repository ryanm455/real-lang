use crate::ty::{Type, TypeId, TypeKind};
use std::collections::HashMap;

/*
How it works:
Stores all types in a single place.
Each "Type" struct when created has to give its inital type.
The "Type" struct is given to the symbol table etc, it can be cloned.
At a later point the type may get resolved from Unknown, it is put into the types array. the external id then to points to the new type.
The external id remains the same only the internal id points to the new type.

*/

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct InternalTypeId(TypeId);

pub struct TypeStorage {
    types: Vec<TypeKind>,
    type_map: HashMap<TypeKind, InternalTypeId>,
    external_id_map: HashMap<TypeId, InternalTypeId>,
}

impl TypeStorage {
    pub fn new() -> Self {
        Self {
            types: Vec::new(),
            type_map: HashMap::new(),
            external_id_map: HashMap::new(),
        }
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

    pub fn get_mut(&mut self, extern_id: TypeId) -> &mut TypeKind {
        let actual_id = *self.get_id(extern_id);
        &mut self.types[actual_id.0]
    }

    pub fn set(&mut self, old_extern_id: TypeId, new_external_id: TypeId) {
        let new_id = self.get_id(new_external_id);

        self.external_id_map.insert(old_extern_id, *new_id);
    }
}
