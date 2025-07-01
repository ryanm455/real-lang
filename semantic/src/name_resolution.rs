use std::cell::RefCell;
use std::rc::Rc;

use chumsky::error::Simple;
use symbols::interner::Symbol;
use symbols::table::SymbolTable;
use syntax::ast::Prototype;
use syntax::ty;
use syntax::{
    ast::{CompositeType, Expr, ExprKind, Function, Stmt},
    Span,
};

pub fn resolve_names(ast: &mut Vec<Stmt>) -> Result<(), Vec<Simple<String>>> {
    let mut resolver = NameResolver::new();
    resolver.resolve(ast).map_err(|e| vec![e])
}

pub struct NameResolver {
    symbol_table: SymbolTable<()>,
}

impl NameResolver {
    pub fn new() -> Self {
        NameResolver {
            symbol_table: SymbolTable::new(),
        }
    }

    pub fn resolve(&mut self, ast: &Vec<Stmt>) -> Result<(), Simple<String>> {
        self.symbol_table.enter_scope();
        for decl in ast.iter() {
            self.resolve_decl(decl)?;
        }
        self.symbol_table.exit_scope();
        Ok(())
    }

    fn resolve_decl(&mut self, stmt: &Stmt) -> Result<(), Simple<String>> {
        match stmt {
            Stmt::VarDecl(name, _, _, expr) => {
                if let Some(expr) = expr {
                    self.resolve_expr(expr)?;
                };
                self.symbol_table.add_symbol(name.to_owned(), ());
            }
            Stmt::ExternBlock(block) => {
                for b in block {
                    self.resolve_decl(b)?;
                }
            }
            Stmt::Fn(func) => self.resolve_function(func)?,
            Stmt::Prototype(prototype) => self.resolve_prototype(&prototype.borrow())?,
            Stmt::Struct(comp) => self.resolve_composite(comp)?,
            Stmt::Expr(expr) => self.resolve_expr(expr)?,
            Stmt::Type((name, _)) => {
                self.symbol_table.add_symbol(name.to_owned(), ());
            }
            Stmt::If { cond, body, r#else } => {
                self.resolve_expr(cond)?;
                self.symbol_table.enter_scope();
                self.resolve(body)?;
                self.symbol_table.exit_scope();
                if let Some(els) = r#else {
                    self.symbol_table.enter_scope();
                    self.resolve(&vec![*els.clone()])?;
                    self.symbol_table.exit_scope();
                }
            },
            Stmt::Else(body) => {
                self.resolve(body)?;
            },
            Stmt::Return(expr) => {
                if let Some(expr) = expr {
                    self.resolve_expr(expr)?;
                }
            }
            Stmt::While(expr, vec) => {
                self.resolve_expr(expr)?;
                self.resolve(vec)?;
            }
            Stmt::For {
                init,
                cond,
                inc,
                body,
            } => {
                self.resolve_decl(init)?;
                self.resolve_expr(cond)?;
                self.resolve_expr(inc)?;
                self.resolve(body)?;
            }
            Stmt::Break => {}
            Stmt::Continue => {}
            _ => unreachable!()
        }
        Ok(())
    }

    fn resolve_expr(&mut self, expr: &Expr) -> Result<(), Simple<String>> {
        match &expr.kind {
            ExprKind::Variable(name) => {
                if !self.symbol_table.lookup(name).is_some() {
                    return Err(Simple::custom(Span::default(), "Undefined variable"));
                }
            }
            ExprKind::Call(func, args) => {
                self.resolve_expr(func)?;
                for arg in args.iter() {
                    self.resolve_expr(arg)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn resolve_prototype_args(&mut self, args: &[(Symbol, ty::Type)]) -> Result<(), Simple<String>> {
        for (arg_name, _) in args {
            self.symbol_table.add_symbol(*arg_name, ());
        }

        Ok(())
    }

    fn resolve_prototype(&mut self, prototype: &Prototype) -> Result<(), Simple<String>> {
        self.symbol_table
            .add_symbol(prototype.name.to_owned(), ());
        self.symbol_table.enter_scope();

        self.resolve_prototype_args(&prototype.args)?;

        self.symbol_table.exit_scope();
        Ok(())
    }

    fn resolve_function(&mut self, func: &Rc<RefCell<Function>>) -> Result<(), Simple<String>> {
        let func = func.borrow();
        self.symbol_table
            .add_symbol(func.prototype.name.to_owned(), ());
        self.symbol_table.enter_scope();

        self.resolve_prototype_args(&func.prototype.args)?;

        for decl in &func.body {
            self.resolve_decl(decl)?;
        }
        self.symbol_table.exit_scope();
        Ok(())
    }

    fn resolve_composite(
        &mut self,
        composite: &Rc<RefCell<CompositeType>>,
    ) -> Result<(), Simple<String>> {
        let composite = composite.borrow();
        self.symbol_table
            .add_symbol(composite.name.to_owned(), ());

        for body in composite.body.iter() {
            match body {
                Stmt::Type(alias) => self.symbol_table.add_symbol(alias.0, ()),
                Stmt::VarDecl(f, ..) => {
                    self.symbol_table.add_symbol(*f, ());
                }
                Stmt::Fn(m) => {
                    self.resolve_function(m)?;
                }
                _ => unreachable!(),
            }
        }

        Ok(())
    }
}
