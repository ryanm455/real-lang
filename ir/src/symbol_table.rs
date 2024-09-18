use std::collections::HashMap;

use crate::{IrType, IrVariable};

#[derive(Debug)]
pub enum SymbolKind {
    Variable(IrVariable),
    Function(String),
    Struct(String),
    Type(IrType),
}

#[derive(Debug, Default)]
pub struct SymbolTable {
    scopes: Vec<HashMap<String, SymbolKind>>,
}

impl SymbolTable {
    pub fn new() -> Self {
        Self {
            scopes: vec![HashMap::new()],
        }
    }

    pub fn enter_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    pub fn exit_scope(&mut self) {
        self.scopes.pop();
    }

    pub fn add_symbol(&mut self, name: impl Into<String>, symbol: SymbolKind) {
        self.scopes.last_mut().unwrap().insert(name.into(), symbol);
    }

    pub fn lookup(&self, name: impl Into<String>) -> Option<&SymbolKind> {
        let name = name.into();
        self.scopes.iter().rev().find_map(|scope| scope.get(&name))
    }
}
