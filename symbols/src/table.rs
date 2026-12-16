use std::collections::HashMap;

use crate::interner::Symbol;

#[derive(Clone, Debug, Default)]
pub struct SymbolTable<T> {
    scopes: Vec<Vec<Symbol>>,
    table: HashMap<Symbol, Vec<T>>,
}

impl<T: std::fmt::Display> SymbolTable<T> {
    pub fn new() -> Self {
        Self {
            scopes: vec![],
            table: HashMap::new(),
        }
    }

    pub fn get_all_active_in_current_scope_with_indices(&self) -> Vec<(Symbol, usize, &T)> {
        let mut seen = std::collections::HashSet::new();
        self.scopes
            .last()
            .into_iter()
            .flat_map(|scope| scope.iter().rev())
            .filter_map(|&sym| {
                if !seen.insert(sym) {
                    return None;
                }
                self.table
                    .get(&sym)
                    .and_then(|v| v.last().map(|val| (sym, v.len() - 1, val)))
            })
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    }

    pub fn get_all_in_current_scope(&self) -> Vec<(Symbol, &T)> {
        self.scopes
            .last()
            .unwrap()
            .iter()
            .map(|s| (*s, self.table.get(s).unwrap().last().unwrap()))
            .collect::<Vec<(_, &_)>>()
    }

    pub fn get_all_active_in_current_scope(&self) -> Vec<(Symbol, &T)> {
        let mut seen = std::collections::HashSet::new();
        self.scopes
            .last()
            .into_iter()
            .flat_map(|scope| scope.iter().rev())
            .filter_map(|&sym| {
                seen.insert(sym)
                    .then(|| (sym, self.table.get(&sym).unwrap().last().unwrap()))
            })
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    }

    pub fn enter_scope(&mut self) {
        self.scopes.push(vec![]);
    }

    pub fn exit_scope(&mut self) {
        for sym in self.scopes.pop().unwrap() {
            self.table.get_mut(&sym).unwrap().pop().unwrap();
        }
    }

    pub fn add_symbol(&mut self, sym: Symbol, val: T) -> usize {
        let vec = self.table.entry(sym).or_default();
        vec.push(val);
        if let Some(current_scope) = self.scopes.last_mut() {
            current_scope.push(sym);
        } else {
            panic!("No active scope! Attempting to add symbol: {}", sym);
        }
        vec.len() - 1
    }

    pub fn lookup_with_index(&self, sym: &Symbol) -> Option<(usize, &T)> {
        self.table
            .get(sym)
            .and_then(|v| v.last().map(|val| (v.len() - 1, val)))
    }

    pub fn lookup_by_index(&self, sym: &Symbol, index: usize) -> Option<&T> {
        self.table.get(sym).and_then(|versions| {
            println!("Symbol table has {} bindings for {:?}", versions.len(), sym);
            if let Some(val) = versions.get(index) {
                println!("Found binding at index {}", index);
                Some(val)
            } else {
                println!("No binding at index {}", index);
                None
            }
        })
    }

    pub fn lookup_in_current_scope(&self, sym: &Symbol) -> Option<&T> {
        self.scopes.last().and_then(|scope| {
            if scope.contains(sym) {
                self.table.get(sym).and_then(|v| v.last())
            } else {
                None
            }
        })
    }

    pub fn lookup(&self, sym: &Symbol) -> Option<&T> {
        let result = match self.table.get(sym) {
            Some(v) => v.last(),
            None => None,
        };
        result
    }
}
