use std::fmt;

use crate::Block;
use crate::Expr;

#[derive(Clone)]
pub struct IfElse {
    condition: Expr,
    then_block: Block,
    else_block: Option<Block>,
}

impl IfElse {
    pub fn new(condition: Expr, then_block: Block) -> Self {
        Self {
            condition,
            then_block,
            else_block: None,
        }
    }

    pub fn set_else_block(&mut self, else_block: Block) {
        self.else_block = Some(else_block);
    }

    pub fn get_condition(&self) -> &Expr {
        &self.condition
    }

    pub fn get_then_block(&self) -> &Block {
        &self.then_block
    }

    pub fn get_else_block(&self) -> Option<&Block> {
        self.else_block.as_ref()
    }
}

impl fmt::Display for IfElse {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "if {} {{\n{}\n}}", self.condition, self.then_block)?;

        if let Some(else_block) = &self.else_block {
            write!(f, " else {{\n{}\n}}", else_block)?;
        }

        Ok(())
    }
}