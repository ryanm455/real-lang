use core::fmt;

use crate::{Block, Expr, block::Decl, utils::indent};

#[derive(Clone)]
pub struct ForLoop {
    init: Box<Decl>,
    cond: Expr,
    inc: Box<Decl>,
    body: Block,
}

impl ForLoop {
    pub fn new(init: Decl, cond: Expr, inc: Decl, body: Block) -> Self {
        Self { init: Box::new(init), cond, inc: Box::new(inc), body }
    }

    pub fn get_init(&self) -> &Decl {
        self.init.as_ref()
    }

    pub fn get_cond(&self) -> &Expr {
        &self.cond
    }

    pub fn get_inc(&self) -> &Decl {
        self.inc.as_ref()
    }

    pub fn get_body(&self) -> &Block {
        &self.body
    }
}

impl fmt::Display for ForLoop {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "for ({}; {}; {}) {{\n{}\n}}", self.init, self.cond, self.inc, indent(self.body.to_string()))
    }
}