use std::collections::{HashMap, HashSet};

use errors::{Diagnostic, FileId, SimpleSpan};
use symbols::interner::Symbol;
use symbols::table::SymbolTable;
use syntax::ast::{
    Expr, ExprKind, Function, Literal, MatchExpr, Param, ParamMode, Prototype, Stmt, StmtKind,
    TypedIdentifier,
};
use syntax::ty::{BuiltinType, Type, TypeKind};
use syntax::type_provider::TypeStorage;
use syntax::visit::{
    AstVisit, TryAstMut, try_walk_expr_mut, try_walk_stmt_mut, walk_expr, walk_stmt,
};

type LiftedInfo = (Symbol, Vec<TypedIdentifier>);

pub struct LambdaLifter<'a> {
    store: &'a mut TypeStorage,
    lifted_info: HashMap<Symbol, LiftedInfo>,
    emitted: Vec<Function>,
    counter: usize,
    symbol_table: SymbolTable<Type>,
    file_id: FileId,
}

impl<'a> LambdaLifter<'a> {
    pub fn new(file_id: FileId, store: &'a mut TypeStorage) -> Self {
        LambdaLifter {
            store,
            lifted_info: HashMap::new(),
            emitted: Vec::new(),
            counter: 0,
            symbol_table: SymbolTable::new(),
            file_id,
        }
    }

    pub fn lift_ast(&mut self, ast: &mut Vec<Stmt>) -> Result<(), Diagnostic> {
        self.symbol_table.enter_scope();
        self.lift_stmts(ast)?;

        let mut replacer = Replacer {
            lifted: &self.lifted_info,
        };
        for stmt in ast.iter_mut() {
            replacer.visit_stmt(stmt)?;
        }
        for func in &mut self.emitted {
            for stmt in &mut func.body {
                replacer.visit_stmt(stmt)?;
            }
        }

        self.emitted.sort_by_key(|f| f.prototype.name.as_str());
        let dummy = SimpleSpan::dummy(self.file_id);
        ast.extend(
            self.emitted
                .drain(..)
                .map(|f| Stmt::new(StmtKind::Fn(Box::new(f)), dummy)),
        );
        self.symbol_table.exit_scope();
        Ok(())
    }

    fn lift_stmts(&mut self, stmts: &mut Vec<Stmt>) -> Result<(), Diagnostic> {
        let mut kept = Vec::with_capacity(stmts.len());
        for mut stmt in stmts.drain(..) {
            if let StmtKind::Fn(f) = stmt.kind {
                self.lift_function(*f)?;
            } else {
                self.visit_stmt(&mut stmt)?;
                kept.push(stmt);
            }
        }
        *stmts = kept;
        Ok(())
    }

    fn lift_scoped<R>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<R, Diagnostic>,
    ) -> Result<R, Diagnostic> {
        self.symbol_table.enter_scope();
        let res = f(self);
        self.symbol_table.exit_scope();
        res
    }

    fn lift_match(&mut self, m: &mut MatchExpr) -> Result<(), Diagnostic> {
        self.visit_expr(&mut m.subject)?;
        // The ownership pass synthesizes cleanup matches for both forms.
        let Some(cid) = m.subject.ty.get_kind(self.store).composite() else {
            return Err(crate::invalid(
                m.subject.span,
                "Expected enum subject during lambda lifting",
            ));
        };
        for arm in &mut m.arms {
            let binding = arm.binding.map(|name| {
                let ty = self
                    .store
                    .composite(cid)
                    .fields
                    .iter()
                    .find(|(case, _, _)| *case == arm.case)
                    .expect("semantic analysis validates match case bindings")
                    .1;
                (name, ty)
            });
            self.lift_scoped(|this| {
                if let Some((name, ty)) = binding {
                    this.symbol_table.add_symbol(name, ty);
                }
                this.visit_expr(&mut arm.value)?;
                for e in &mut arm.cleanup {
                    this.visit_expr(e)?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    fn lift_body(&mut self, func: &mut Function) -> Result<(), Diagnostic> {
        self.lift_scoped(|this| {
            for p in &func.prototype.params {
                this.symbol_table.add_symbol(p.name, p.ty);
            }
            this.lift_stmts(&mut func.body)
        })
    }

    fn lift_function(&mut self, mut func: Function) -> Result<(), Diagnostic> {
        let old_name = func.prototype.name;
        let new_name = if func.prototype.is_extern {
            old_name
        } else {
            self.counter += 1;
            Symbol::intern(&format!("{}_{}", old_name.as_str(), self.counter))
        };

        self.lift_body(&mut func)?;

        func.prototype.name = new_name;
        let free_variables = self.find_free_variables(&func);
        for &(name, ty) in &free_variables {
            func.prototype.params.insert(
                0,
                Param {
                    name,
                    ty,
                    mode: ParamMode::Borrow,
                },
            );
        }

        self.lifted_info
            .insert(old_name, (new_name, free_variables));
        self.emitted.push(func);
        Ok(())
    }

    fn lift_closure(
        &mut self,
        mut function: Function,
        span: SimpleSpan,
    ) -> Result<ExprKind, Diagnostic> {
        // A closure template may be instantiated at several concrete types.
        // Each emitted body needs its own native symbol and capture layout.
        let name = function.prototype.name.fresh();
        function.prototype.name = name;
        self.lift_body(&mut function)?;

        // Inspect lifted children first: named helpers' transitive captures
        // are now registered, and anonymous children carry explicit operands.
        let captures = self.find_free_variables(&function);
        for &(capture, ty) in &captures {
            if !self.store.is_copyable(ty) {
                return Err(crate::invalid(
                    span,
                    format!(
                        "Closure capture {capture} must be Copyable; borrowed resources cannot escape"
                    ),
                ));
            }
        }

        if captures.is_empty() {
            self.emitted.push(function);
            return Ok(ExprKind::FunctionValue(name));
        }

        // The extra byte keeps even a one-field environment indirect in the
        // native ABI. The runtime passes a pointer to this owned tuple.
        let filler = Type::new(self.store.add(TypeKind::Builtin(BuiltinType::Bool)), span);
        let fields = captures
            .iter()
            .map(|(_, ty)| ty.get_id())
            .chain([filler.get_id()])
            .collect();
        let environment = Type::new(self.store.add(TypeKind::Tuple(fields)), span);
        let parameter = Symbol::intern("closure_environment").fresh();
        let env = Expr::new(ExprKind::Variable(parameter), environment, span);
        let unpack = captures.iter().enumerate().map(|(index, &(cap, ty))| {
            let access = Expr::new(
                ExprKind::Access(Box::new(env.clone()), Symbol::intern(&index.to_string())),
                ty,
                span,
            );
            // Ownership has already been lowered. These locals are borrowed
            // projections, not newly owned copies requiring a second drop.
            Stmt::new(StmtKind::VarDecl(cap, false, ty, Some(access)), span)
        });
        function.body.splice(0..0, unpack);
        function.prototype.params.insert(
            0,
            Param {
                name: parameter,
                ty: environment,
                mode: ParamMode::Borrow,
            },
        );
        self.emitted.push(function);

        let destructor = Symbol::intern("closure_destroy").fresh();
        let body = crate::ownership::closure_cleanup(env, self.store)?;
        let nil = self.store.nil(span);
        self.emitted.push(Function {
            prototype: Prototype {
                name: destructor,
                params: vec![Param {
                    name: parameter,
                    ty: environment,
                    mode: ParamMode::Borrow,
                }],
                generic_params: None,
                ty: nil,
                is_pub: false,
                is_extern: false,
                is_static: true,
            },
            body,
        });
        let captures = captures
            .into_iter()
            .map(|(cap, ty)| Expr::new(ExprKind::Variable(cap), ty, span))
            .chain([Expr::new(
                ExprKind::Literal(Literal::Bool(false)),
                filler,
                span,
            )])
            .collect();
        Ok(ExprKind::ClosureValue {
            function: name,
            captures,
            environment,
            destructor,
        })
    }

    fn find_free_variables(&self, function: &Function) -> Vec<TypedIdentifier> {
        let mut finder = FreeVars {
            lifter: self,
            free: HashSet::new(),
            defined: function.prototype.params.iter().map(|p| p.name).collect(),
        };
        for stmt in &function.body {
            finder.visit_stmt(stmt);
        }
        let mut captures: Vec<_> = finder.free.into_iter().collect();
        captures.sort_by_key(|(name, ty)| (name.as_str(), ty.get_id()));
        captures
    }
}

impl TryAstMut for LambdaLifter<'_> {
    type Error = Diagnostic;

    fn visit_stmt(&mut self, stmt: &mut Stmt) -> Result<(), Self::Error> {
        match &mut stmt.kind {
            StmtKind::Block(body) => self.lift_scoped(|this| this.lift_stmts(body)),
            StmtKind::If { cond, body, r#else } => {
                self.visit_expr(cond)?;
                self.lift_scoped(|this| this.lift_stmts(body))?;
                if !r#else.is_empty() {
                    self.lift_scoped(|this| this.lift_stmts(r#else))?;
                }
                Ok(())
            }
            StmtKind::While(cond, body) => {
                self.visit_expr(cond)?;
                self.lift_scoped(|this| this.lift_stmts(body))
            }
            StmtKind::For {
                init,
                cond,
                inc,
                body,
            } => self.lift_scoped(|this| {
                this.visit_stmt(init)?;
                this.visit_expr(cond)?;
                this.visit_expr(inc)?;
                this.lift_stmts(body)
            }),
            StmtKind::VarDecl(name, _, ty, expr) => {
                self.symbol_table.add_symbol(*name, *ty);
                if let Some(e) = expr {
                    self.visit_expr(e)?;
                }
                Ok(())
            }
            _ => try_walk_stmt_mut(self, stmt),
        }
    }

    fn visit_expr(&mut self, expr: &mut Expr) -> Result<(), Self::Error> {
        match &mut expr.kind {
            ExprKind::Closure(_) => {
                let ExprKind::Closure(func) =
                    std::mem::replace(&mut expr.kind, ExprKind::Literal(Literal::Nil))
                else {
                    unreachable!()
                };
                expr.kind = self.lift_closure(*func, expr.span)?;
                Ok(())
            }
            ExprKind::Match(m) => self.lift_match(m),
            _ => try_walk_expr_mut(self, expr),
        }
    }
}

struct FreeVars<'a> {
    lifter: &'a LambdaLifter<'a>,
    free: HashSet<TypedIdentifier>,
    defined: HashSet<Symbol>,
}

impl FreeVars<'_> {
    fn scoped(&mut self, f: impl FnOnce(&mut Self)) {
        let saved = self.defined.clone();
        f(self);
        self.defined = saved;
    }
}

impl AstVisit for FreeVars<'_> {
    fn visit_stmt(&mut self, stmt: &Stmt) {
        match &stmt.kind {
            StmtKind::Block(body) => self.scoped(|v| body.iter().for_each(|s| v.visit_stmt(s))),
            StmtKind::VarDecl(name, _, _, expr) => {
                if let Some(expr) = expr {
                    self.visit_expr(expr);
                }
                self.defined.insert(*name);
            }
            StmtKind::If { cond, body, r#else } => {
                self.visit_expr(cond);
                self.scoped(|v| body.iter().for_each(|s| v.visit_stmt(s)));
                self.scoped(|v| r#else.iter().for_each(|s| v.visit_stmt(s)));
            }
            StmtKind::While(cond, body) => {
                self.visit_expr(cond);
                self.scoped(|v| body.iter().for_each(|s| v.visit_stmt(s)));
            }
            StmtKind::For {
                init,
                cond,
                inc,
                body,
            } => self.scoped(|v| {
                v.visit_stmt(init);
                v.visit_expr(cond);
                v.visit_expr(inc);
                body.iter().for_each(|s| v.visit_stmt(s));
            }),
            StmtKind::Fn(_) => {}
            _ => walk_stmt(self, stmt),
        }
    }

    fn visit_expr(&mut self, expr: &Expr) {
        match &expr.kind {
            ExprKind::Variable(name) => {
                if !self.defined.contains(name)
                    && let Some(&ty) = self.lifter.symbol_table.lookup(name)
                {
                    self.free.insert((*name, ty));
                }
            }
            ExprKind::Temporary(value, name, cleanup) => {
                self.visit_expr(value);
                self.scoped(|v| {
                    v.defined.insert(*name);
                    cleanup.iter().for_each(|e| v.visit_expr(e));
                });
            }
            ExprKind::Call(call) => {
                if let ExprKind::Variable(name) = call.callee.kind
                    && let Some((_, captures)) = self.lifter.lifted_info.get(&name)
                {
                    for &(capture, ty) in captures {
                        if !self.defined.contains(&capture)
                            && self.lifter.symbol_table.lookup(&capture).is_some()
                        {
                            self.free.insert((capture, ty));
                        }
                    }
                }
                walk_expr(self, expr);
            }
            ExprKind::Match(m) => {
                self.visit_expr(&m.subject);
                for arm in &m.arms {
                    self.scoped(|v| {
                        v.defined.extend(arm.binding);
                        v.visit_expr(&arm.value);
                        arm.cleanup.iter().for_each(|e| v.visit_expr(e));
                    });
                }
            }
            _ => walk_expr(self, expr),
        }
    }
}

struct Replacer<'a> {
    lifted: &'a HashMap<Symbol, LiftedInfo>,
}

impl TryAstMut for Replacer<'_> {
    type Error = Diagnostic;

    fn visit_stmt(&mut self, stmt: &mut Stmt) -> Result<(), Self::Error> {
        match &stmt.kind {
            StmtKind::Fn(_) => Ok(()),
            _ => try_walk_stmt_mut(self, stmt),
        }
    }

    fn visit_expr(&mut self, expr: &mut Expr) -> Result<(), Self::Error> {
        match &mut expr.kind {
            ExprKind::FunctionValue(name) => {
                if let Some((new_name, captures)) = self.lifted.get(name) {
                    if !captures.is_empty() {
                        return Err(crate::invalid(
                            expr.span,
                            "Capturing functions cannot be used as function values yet",
                        ));
                    }
                    *name = *new_name;
                }
            }
            ExprKind::Call(call) => {
                if let ExprKind::Variable(old_name) = &mut call.callee.kind {
                    for arg in &mut call.args {
                        self.visit_expr(arg)?;
                    }
                    if let Some((new_name, free_variables)) = self.lifted.get(old_name) {
                        *old_name = *new_name;
                        let span = call.callee.span;
                        let captured = free_variables
                            .iter()
                            .map(|&(name, ty)| Expr::new(ExprKind::Variable(name), ty, span));
                        call.args.splice(0..0, captured);
                    }
                } else {
                    try_walk_expr_mut(self, expr)?;
                }
            }
            _ => try_walk_expr_mut(self, expr)?,
        }
        Ok(())
    }
}

pub fn lambda_lift(
    ast: &mut Vec<Stmt>,
    file_id: FileId,
    store: &mut TypeStorage,
) -> Result<(), Diagnostic> {
    LambdaLifter::new(file_id, store).lift_ast(ast)
}
