use std::collections::HashMap;

use crate::interner::Symbol;

#[derive(Debug, Default)]
pub struct SymbolTable<T> {
    scopes: Vec<Vec<Symbol>>,
    table: HashMap<Symbol, Vec<T>>,
}

impl<T> SymbolTable<T> {
    pub fn new() -> Self {
        Self {
            scopes: vec![],
            table: HashMap::new(),
        }
    }

    pub fn enter_scope(&mut self) {
        self.scopes.push(vec![]);
    }

    pub fn exit_scope(&mut self) {
        for sym in self.scopes.pop().unwrap() {
            self.table.get_mut(&sym).unwrap().pop().unwrap();
        }
    }

    pub fn add_symbol(&mut self, sym: Symbol, val: T) {
        self.table.entry(sym).or_default().push(val);
    }

    pub fn lookup(&self, sym: &Symbol) -> Option<&T> {
        match self.table.get(sym) {
            Some(v) => v.last(),
            None => None,
        }
    }
}
