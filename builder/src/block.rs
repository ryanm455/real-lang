use core::fmt;

use crate::{
    declare_var::DeclareVariable, for_loop::ForLoop, function::Function, if_else::IfElse,
    while_loop::WhileLoop, Expr,
};

#[derive(Clone)]
pub enum Decl {
    Function(Function),
    Expr(Expr),
    DeclareVariable(DeclareVariable),
    IfElse(IfElse),
    ForLoop(ForLoop),
    WhileLoop(WhileLoop),
    Return(Option<Expr>),
    Assign(Expr, Expr),
    Break,
    Continue,
    Raw(String),
}

#[derive(Clone)]
pub struct Block {
    decl: Vec<Decl>,
    includes: Vec<String>,
}

impl Block {
    pub fn new() -> Self {
        Self { decl: Vec::new(), includes: Vec::new() }
    }

    pub fn add_include(&mut self, include: String) {
        self.includes.push(include);
    }

    pub fn push_function(&mut self, func: Function) {
        self.decl.push(Decl::Function(func));
    }

    pub fn push_expr(&mut self, expr: Expr) {
        self.decl.push(Decl::Expr(expr));
    }

    pub fn push_variable(&mut self, var: DeclareVariable) {
        self.decl.push(Decl::DeclareVariable(var));
    }

    pub fn push_if_else(&mut self, if_else: IfElse) {
        self.decl.push(Decl::IfElse(if_else));
    }

    pub fn push_for_loop(&mut self, for_loop: ForLoop) {
        self.decl.push(Decl::ForLoop(for_loop));
    }

    pub fn push_while_loop(&mut self, while_loop: WhileLoop) {
        self.decl.push(Decl::WhileLoop(while_loop));
    }

    pub fn push_return(&mut self, expr: Option<Expr>) {
        self.decl.push(Decl::Return(expr));
    }

    pub fn push_assign(&mut self, lhs: Expr, rhs: Expr) {
        self.decl.push(Decl::Assign(lhs, rhs));
    }

    pub fn break_stmt(&mut self) {
        self.decl.push(Decl::Break);
    }

    pub fn continue_stmt(&mut self) {
        self.decl.push(Decl::Continue);
    }

    pub fn push_raw(&mut self, raw: String) {
        self.decl.push(Decl::Raw(raw));
    }
}

impl fmt::Display for Decl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Decl::Function(func) => write!(f, "{}\n", func),
            Decl::Expr(expr) => write!(f, "{};", expr),
            Decl::DeclareVariable(var) => write!(f, "{}", var),
            Decl::IfElse(if_else) => write!(f, "{}", if_else),
            Decl::ForLoop(for_loop) => write!(f, "{}", for_loop),
            Decl::WhileLoop(while_loop) => write!(f, "{}", while_loop),
            Decl::Return(expr) => match expr {
                Some(expr) => write!(f, "return {};", expr),
                None => write!(f, "return;"),
            },
            Decl::Assign(lhs, rhs) => write!(f, "{} = {};", lhs, rhs),
            Decl::Break => write!(f, "break;"),
            Decl::Continue => write!(f, "continue;"),
            Decl::Raw(s) => write!(f, "{}", s),
        }
    }
}

impl fmt::Display for Block {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for include in &self.includes {
            writeln!(f, "#include {}\n", include)?;
        }

        for decl in &self.decl {
            write!(f, "{}\n", decl)?;
        }

        Ok(())
    }
}
