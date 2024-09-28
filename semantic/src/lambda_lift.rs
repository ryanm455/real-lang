use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use symbols::interner::Symbol;
use syntax::ast::{Expr, ExprKind, Function, Prototype, Stmt};

/*TODO! Still need to implement capturing used variables!*/

pub struct LambdaLifter {
    lifted_functions: HashMap<Symbol, Rc<RefCell<Function>>>,
    counter: usize,
}
impl LambdaLifter {
    pub fn new() -> Self {
        LambdaLifter {
            lifted_functions: HashMap::new(),
            counter: 0,
        }
    }

    pub fn lift_ast(&mut self, ast: &mut Vec<Stmt>) {
        let mut lifted_ast = Vec::new();
        for stmt in ast.drain(..) {
            lifted_ast.extend(self.lift_stmt(stmt));
        }

        let mut replaced_ast = Vec::new();

        for stmt in lifted_ast.drain(..) {
            replaced_ast.extend(self.replace_stmt(stmt));
        }

        for (_, func) in self.lifted_functions.iter() {
            self.replace_function(func);
        }

        *ast = replaced_ast;

        ast.extend(self.lifted_functions.drain().map(|f| Stmt::Fn(f.1)));
    }

    fn lift_stmt(&mut self, stmt: Stmt) -> Vec<Stmt> {
        match stmt {
            Stmt::If {
                cond,
                mut body,
                r#else,
            } => {
                let lifted_cond = self.lift_expr(cond);
                let lifted_body = self.lift_stmts(&mut body);
                let lifted_else = r#else.map(|e| Box::new(self.lift_stmt(*e).pop().unwrap()));
                vec![Stmt::If {
                    cond: lifted_cond,
                    body: lifted_body,
                    r#else: lifted_else,
                }]
            }
            Stmt::Else(mut stmts) => {
                vec![Stmt::Else(self.lift_stmts(&mut stmts))]
            }
            Stmt::Return(expr) => {
                vec![Stmt::Return(expr.map(|e| self.lift_expr(e)))]
            }
            Stmt::While(cond, mut body) => {
                let lifted_cond = self.lift_expr(cond);
                let lifted_body = self.lift_stmts(&mut body);
                vec![Stmt::While(lifted_cond, lifted_body)]
            }
            Stmt::For {
                init,
                cond,
                inc,
                mut body,
            } => {
                let lifted_init = Box::new(self.lift_stmt(*init).pop().unwrap());
                let lifted_cond = self.lift_expr(cond);
                let lifted_inc = self.lift_expr(inc);
                let lifted_body = self.lift_stmts(&mut body);
                vec![Stmt::For {
                    init: lifted_init,
                    cond: lifted_cond,
                    inc: lifted_inc,
                    body: lifted_body,
                }]
            }
            Stmt::Break | Stmt::Continue => vec![stmt],
            Stmt::VarDecl(name, mutable, ty, expr) => {
                vec![Stmt::VarDecl(
                    name,
                    mutable,
                    ty,
                    expr.map(|e| self.lift_expr(e)),
                )]
            }
            Stmt::Expr(expr) => vec![Stmt::Expr(self.lift_expr(expr))],
            Stmt::Fn(f) => self.lift_function(f),
            Stmt::Prototype(p) => self.lift_prototype(p),
            _ => unreachable!(),
        }
    }
    fn lift_stmts(&mut self, stmts: &mut Vec<Stmt>) -> Vec<Stmt> {
        let mut new_stmts = Vec::new();
        for stmt in stmts.drain(..) {
            new_stmts.extend(self.lift_stmt(stmt));
        }
        new_stmts
    }
    fn lift_expr(&mut self, expr: Expr) -> Expr {
        let new_kind = match expr.kind {
            ExprKind::Literal(_) | ExprKind::Variable(_) => expr.kind,
            ExprKind::Array(exprs) => {
                ExprKind::Array(exprs.into_iter().map(|e| self.lift_expr(e)).collect())
            }
            ExprKind::UnaryOp(mut op) => {
                op.rhs = Box::new(self.lift_expr(*op.rhs));
                ExprKind::UnaryOp(op)
            }
            ExprKind::BinOp(mut op) => {
                op.lhs = Box::new(self.lift_expr(*op.lhs));
                op.rhs = Box::new(self.lift_expr(*op.rhs));
                ExprKind::BinOp(op)
            }
            ExprKind::Call(func, args) => ExprKind::Call(
                Box::new(self.lift_expr(*func)),
                args.into_iter().map(|e| self.lift_expr(e)).collect(),
            ),
            ExprKind::Index(arr, idx) => ExprKind::Index(
                Box::new(self.lift_expr(*arr)),
                Box::new(self.lift_expr(*idx)),
            ),
            ExprKind::Access(expr, field) => {
                ExprKind::Access(Box::new(self.lift_expr(*expr)), field)
            }
            ExprKind::Ternary { cond, then, r#else } => ExprKind::Ternary {
                cond: Box::new(self.lift_expr(*cond)),
                then: Box::new(self.lift_expr(*then)),
                r#else: Box::new(self.lift_expr(*r#else)),
            },
            ExprKind::Record(fields) => ExprKind::Record(
                fields
                    .into_iter()
                    .map(|(n, e)| (n, self.lift_expr(e)))
                    .collect(),
            ),
            _ => unreachable!(),
        };
        Expr {
            kind: new_kind,
            ty: expr.ty,
        }
    }

    fn lift_prototype(&mut self, p: Rc<RefCell<Prototype>>) -> Vec<Stmt> {
        // TODO! if not on top level, if function is defined later will be problems! - name will not be the same more checks are required
        vec![Stmt::Prototype(p)]
    }

    fn lift_function(&mut self, f: Rc<RefCell<Function>>) -> Vec<Stmt> {
        let mut func = f.borrow_mut();
        let old_name = func.prototype.name.clone();
        let new_name = self.generate_unique_name(&func.prototype.name);

        let lifted_body = self.lift_stmts(&mut func.body);

        func.body = lifted_body;
        func.prototype.name = new_name;

        self.lifted_functions
            .insert(old_name, Rc::new(RefCell::new(func.clone())));
        Vec::new()
    }

    fn replace_function(&self, function: &Rc<RefCell<Function>>) {
        let mut function = function.borrow_mut();
        function.body = self.replace_stmts(&mut function.body);
    }

    fn replace_stmt(&self, stmt: Stmt) -> Vec<Stmt> {
        match stmt {
            Stmt::If {
                cond,
                mut body,
                r#else,
            } => {
                let replaced_cond = self.replace_expr(cond);
                let replaced_body = self.replace_stmts(&mut body);
                let replaced_else = r#else.map(|e| Box::new(self.replace_stmt(*e).pop().unwrap()));
                vec![Stmt::If {
                    cond: replaced_cond,
                    body: replaced_body,
                    r#else: replaced_else,
                }]
            }
            Stmt::Else(mut stmts) => {
                vec![Stmt::Else(self.replace_stmts(&mut stmts))]
            }
            Stmt::Return(expr) => {
                vec![Stmt::Return(expr.map(|e| self.replace_expr(e)))]
            }
            Stmt::While(cond, mut body) => {
                let replaced_cond = self.replace_expr(cond);
                let replaced_body = self.replace_stmts(&mut body);
                vec![Stmt::While(replaced_cond, replaced_body)]
            }
            Stmt::For {
                init,
                cond,
                inc,
                mut body,
            } => {
                let replaced_init = Box::new(self.replace_stmt(*init).pop().unwrap());
                let replaced_cond = self.replace_expr(cond);
                let replaced_inc = self.replace_expr(inc);
                let replaced_body = self.replace_stmts(&mut body);
                vec![Stmt::For {
                    init: replaced_init,
                    cond: replaced_cond,
                    inc: replaced_inc,
                    body: replaced_body,
                }]
            }
            Stmt::Break | Stmt::Continue => vec![stmt],
            Stmt::VarDecl(name, mutable, ty, expr) => {
                vec![Stmt::VarDecl(
                    name,
                    mutable,
                    ty,
                    expr.map(|e| self.replace_expr(e)),
                )]
            }
            Stmt::Expr(expr) => vec![Stmt::Expr(self.replace_expr(expr))],
            Stmt::Prototype(_) => vec![stmt],
            _ => unreachable!(),
        }
    }
    fn replace_stmts(&self, stmts: &mut Vec<Stmt>) -> Vec<Stmt> {
        let mut new_stmts = Vec::new();
        for stmt in stmts.drain(..) {
            new_stmts.extend(self.replace_stmt(stmt));
        }
        new_stmts
    }

    fn replace_call(&self, func: Box<Expr>, args: Vec<Expr>) -> ExprKind {
        let old_name = match &func.kind {
            ExprKind::Variable(n) => n,
            _ => unreachable!(),
        };

        if let Some(function) = self.lifted_functions.get(old_name) {
            let new_name = { function.borrow().prototype.name };

            let new_callee = Expr {
                kind: ExprKind::Variable(new_name),
                ty: func.ty,
            };

            let args = args.into_iter().map(|a| self.replace_expr(a)).collect();

            ExprKind::Call(Box::new(new_callee), args)
        } else {
            // must be an external function or something
            ExprKind::Call(func, args)
        }
    }

    fn replace_expr(&self, expr: Expr) -> Expr {
        let new_kind = match expr.kind {
            ExprKind::Literal(_) | ExprKind::Variable(_) => expr.kind,
            ExprKind::Array(exprs) => {
                ExprKind::Array(exprs.into_iter().map(|e| self.replace_expr(e)).collect())
            }
            ExprKind::UnaryOp(mut op) => {
                op.rhs = Box::new(self.replace_expr(*op.rhs));
                ExprKind::UnaryOp(op)
            }
            ExprKind::BinOp(mut op) => {
                op.lhs = Box::new(self.replace_expr(*op.lhs));
                op.rhs = Box::new(self.replace_expr(*op.rhs));
                ExprKind::BinOp(op)
            }
            ExprKind::Call(func, args) => self.replace_call(func, args),
            ExprKind::Index(arr, idx) => ExprKind::Index(
                Box::new(self.replace_expr(*arr)),
                Box::new(self.replace_expr(*idx)),
            ),
            ExprKind::Access(expr, field) => {
                ExprKind::Access(Box::new(self.replace_expr(*expr)), field)
            }
            ExprKind::Ternary { cond, then, r#else } => ExprKind::Ternary {
                cond: Box::new(self.replace_expr(*cond)),
                then: Box::new(self.replace_expr(*then)),
                r#else: Box::new(self.replace_expr(*r#else)),
            },
            ExprKind::Record(fields) => ExprKind::Record(
                fields
                    .into_iter()
                    .map(|(n, e)| (n, self.replace_expr(e)))
                    .collect(),
            ),
            _ => unreachable!(),
        };
        Expr {
            kind: new_kind,
            ty: expr.ty,
        }
    }

    fn generate_unique_name(&mut self, base_name: &Symbol) -> Symbol {
        self.counter += 1;
        let new_name = format!("{}_{}", base_name.as_str(), self.counter);
        Symbol::intern(&new_name)
    }
}
pub fn lambda_lift(ast: &mut Vec<Stmt>) {
    let mut lifter = LambdaLifter::new();
    lifter.lift_ast(ast);
}
