use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Symbol(u32);

impl Symbol {
    pub fn intern(string: &str) -> Self {
        interner().lock().unwrap().intern(string)
    }

    pub fn as_str(self) -> &'static str {
        interner().lock().unwrap().as_str(self)
    }

    pub fn fresh(self) -> Self {
        interner().lock().unwrap().fresh(self)
    }

    pub fn as_usize(self) -> usize {
        self.0 as usize
    }
}

impl std::fmt::Display for Symbol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::fmt::Debug for Symbol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Symbol").field(&self.as_str()).finish()
    }
}

#[derive(Default)]
struct Interner {
    string_refs: Vec<&'static str>,
    string_to_symbol: HashMap<&'static str, Symbol>,
    fresh_id: u32,
}

impl Interner {
    fn intern(&mut self, string: &str) -> Symbol {
        if let Some(&symbol) = self.string_to_symbol.get(string) {
            return symbol;
        }
        let string_ref: &'static str = Box::leak(string.to_owned().into_boxed_str());
        let symbol = Symbol(self.string_refs.len() as u32);
        self.string_refs.push(string_ref);
        self.string_to_symbol.insert(string_ref, symbol);
        symbol
    }

    fn as_str(&self, symbol: Symbol) -> &'static str {
        self.string_refs[symbol.as_usize()]
    }

    fn fresh(&mut self, symbol: Symbol) -> Symbol {
        let s = format!("{}#{}", self.as_str(symbol), self.fresh_id);
        self.fresh_id += 1;
        self.intern(&s)
    }

    #[cfg(test)]
    fn contains(&self, string: &str) -> bool {
        self.string_to_symbol.contains_key(string)
    }
}

fn interner() -> &'static Mutex<Interner> {
    static INTERNER: OnceLock<Mutex<Interner>> = OnceLock::new();
    INTERNER.get_or_init(Default::default)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_intern() {
        let s0_1 = Symbol::intern("s0");
        let s0_2 = Symbol::intern("s0");
        assert_eq!(s0_1, s0_2);

        let s1 = Symbol::intern("s1");
        assert_ne!(s0_1, s1);
    }

    #[test]
    fn test_back_to_string() {
        let symbol = Symbol::intern("Rhino");
        assert_eq!("Rhino", symbol.as_str());
    }

    #[test]
    fn test_fresh_symbol() {
        let s0 = Symbol::intern("s0");
        let fresh = s0.fresh();
        assert_ne!(s0, fresh);
        assert!(fresh.as_str().starts_with("s0#"));
    }

    #[test]
    fn test_symbol_uniqueness() {
        let s1 = Symbol::intern("A");
        let s2 = Symbol::intern("B");
        assert_ne!(s1, s2);
    }

    #[test]
    fn test_contains() {
        Symbol::intern("while");
        assert!(interner().lock().unwrap().contains("while"));
        assert!(!interner().lock().unwrap().contains("Pig"));
    }
}
