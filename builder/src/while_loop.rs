use crate::{utils::indent, Block, Expr};

#[derive(Clone)]
pub struct WhileLoop {
    cond: Expr,
    body: Block,
}

impl WhileLoop {
    pub fn new(cond: Expr, body: Block) -> Self {
        Self { cond, body }
    }

    pub fn get_cond(&self) -> &Expr {
        &self.cond
    }

    pub fn get_body(&self) -> &Block {
        &self.body
    }
}

impl std::fmt::Display for WhileLoop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "while ({}) {{\n{}\n}}",
            self.cond,
            indent(self.body.to_string())
        )
    }
}
