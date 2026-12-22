use std::collections::HashMap;

use crate::interner::Symbol;

#[derive(Clone, Debug, Default)]
pub struct SymbolTable<T> {
    scopes: Vec<Vec<Symbol>>,
    table: HashMap<Symbol, Vec<T>>,
}

impl<T> SymbolTable<T> {
    pub fn new() -> Self {
        Self {
            scopes: Vec::new(),
            table: HashMap::new(),
        }
    }

    pub fn enter_scope(&mut self) {
        self.scopes.push(Vec::new());
    }

    pub fn exit_scope(&mut self) {
        for sym in self.scopes.pop().unwrap() {
            self.table.get_mut(&sym).unwrap().pop().unwrap();
        }
    }

    pub fn add_symbol(&mut self, sym: Symbol, val: T) {
        self.table.entry(sym).or_default().push(val);
        self.scopes
            .last_mut()
            .unwrap_or_else(|| panic!("No active scope! Attempting to add symbol: {sym}"))
            .push(sym);
    }

    pub fn lookup_in_current_scope(&self, sym: &Symbol) -> Option<&T> {
        self.scopes
            .last()
            .filter(|scope| scope.contains(sym))
            .and_then(|_| self.lookup(sym))
    }

    pub fn lookup(&self, sym: &Symbol) -> Option<&T> {
        self.table.get(sym)?.last()
    }
}
