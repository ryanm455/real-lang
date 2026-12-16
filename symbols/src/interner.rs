use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Debug;
use typed_arena::Arena;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Symbol(u32);

impl Symbol {
    pub fn intern(string: &str) -> Self {
        INTERNER.with(|interner| interner.borrow_mut().intern(string))
    }

    pub fn as_str(self) -> &'static str {
        INTERNER.with(|interner| interner.borrow().as_str(self))
    }

    pub fn fresh(self) -> Self {
        INTERNER.with(|interner| interner.borrow_mut().fresh(self))
    }

    pub fn as_usize(self) -> usize {
        self.0 as u32 as usize
    }

    fn from_usize(n: usize) -> Self {
        Self(n as u32)
    }
}

impl std::fmt::Display for Symbol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

impl std::fmt::Debug for Symbol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Symbol").field(&self.as_str()).finish()
    }
}


struct Interner {
    strings: Arena<String>,
    string_refs: Vec<&'static str>,
    string_to_symbol: HashMap<&'static str, Symbol>,
    fresh_id: u32,
}

impl Interner {
    fn new() -> Self {
        Self {
            strings: Arena::new(),
            string_refs: Vec::new(),
            string_to_symbol: HashMap::new(),
            fresh_id: 0,
        }
    }

    fn intern(&mut self, string: &str) -> Symbol {
        if let Some(&symbol) = self.string_to_symbol.get(string) {
            return symbol;
        }

        let string_ref = self.strings.alloc(string.to_string());
        let string_ref: &'static str = unsafe { &*(string_ref.as_str() as *const str) };

        let symbol = Symbol::from_usize(self.string_refs.len());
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

    fn contains(&self, string: &str) -> bool {
        self.string_to_symbol.contains_key(string)
    }
}

thread_local! {
    static INTERNER: RefCell<Interner> = RefCell::new(Interner::new());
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
        assert_eq!("s0_0", fresh.as_str());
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

        let kw = "while";
        assert!(INTERNER.with(|i| i.borrow().contains(kw)));

        let non_kw = "Pig";
        assert!(!INTERNER.with(|i| i.borrow().contains(non_kw)));
    }
}
