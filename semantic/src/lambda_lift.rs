use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use errors::{FileId, Located, SemanticError, SimpleSpan};
use symbols::interner::Symbol;
use symbols::table::SymbolTable;
use syntax::ast::{
    Expr, ExprKind, Function, Literal, MatchExpr, ParamMode, Prototype, Stmt, StmtKind,
    TypedIdentifier,
};
use syntax::ty::{BuiltinType, Type, TypeKind};
use syntax::type_provider::TypeStorage;
use syntax::visit::{AstVisit, TryAstMut, try_walk_expr_mut, try_walk_stmt_mut, walk_expr, walk_stmt};

type LiftedMap = HashMap<Symbol, (Rc<RefCell<Function>>, Vec<TypedIdentifier>)>;

pub struct LambdaLifter<'a> {
    store: &'a mut TypeStorage,
    lifted_functions: LiftedMap,
    counter: usize,
    symbol_table: SymbolTable<Type>,
    file_id: FileId,
}

impl<'a> LambdaLifter<'a> {
    pub fn new(file_id: FileId, store: &'a mut TypeStorage) -> Self {
        LambdaLifter {
            store,
            lifted_functions: HashMap::new(),
            counter: 0,
            symbol_table: SymbolTable::new(),
            file_id,
        }
    }

    pub fn lift_ast(&mut self, ast: &mut Vec<Stmt>) -> Result<(), Located<SemanticError>> {
        self.symbol_table.enter_scope();
        self.lift_stmts(ast)?;

        let mut replacer = Replacer {
            lifted: &self.lifted_functions,
            file_id: self.file_id,
        };
        for stmt in ast.iter_mut() {
            replacer.visit_stmt(stmt)?;
        }
        for (func, _) in self.lifted_functions.values() {
            for stmt in &mut func.borrow_mut().body {
                replacer.visit_stmt(stmt)?;
            }
        }

        let mut functions: Vec<_> = self.lifted_functions.drain().collect();
        functions.sort_by_key(|(name, _)| name.as_str());
        let dummy = SimpleSpan::dummy(self.file_id);
        ast.extend(
            functions
                .into_iter()
                .map(|(_, (f, _))| Stmt::new(StmtKind::Fn(f), dummy)),
        );
        self.symbol_table.exit_scope();
        Ok(())
    }

    fn lift_stmts(&mut self, stmts: &mut Vec<Stmt>) -> Result<(), Located<SemanticError>> {
        let mut kept = Vec::with_capacity(stmts.len());
        for mut stmt in stmts.drain(..) {
            if let StmtKind::Fn(f) = stmt.kind {
                self.lift_function(f)?;
            } else {
                self.visit_stmt(&mut stmt)?;
                kept.push(stmt);
            }
        }
        *stmts = kept;
        Ok(())
    }

    fn lift_scoped(&mut self, stmts: &mut Vec<Stmt>) -> Result<(), Located<SemanticError>> {
        self.symbol_table.enter_scope();
        let res = self.lift_stmts(stmts);
        self.symbol_table.exit_scope();
        res
    }

    fn lift_match(&mut self, m: &mut MatchExpr) -> Result<(), Located<SemanticError>> {
        self.visit_expr(&mut m.subject)?;
        // The ownership pass synthesizes cleanup matches for both forms.
        let Some(instance) = m.subject.ty.get_kind(self.store).composite().cloned() else {
            return Err(crate::invalid(
                m.subject.span,
                "Expected enum subject during lambda lifting",
            ));
        };
        for arm in &mut m.arms {
            let binding = arm.binding.map(|name| {
                let ty = instance
                    .borrow()
                    .fields
                    .iter()
                    .find(|(case, _, _)| *case == arm.case)
                    .expect("semantic analysis validates match case bindings")
                    .1;
                (name, ty)
            });
            self.symbol_table.enter_scope();
            if let Some((name, ty)) = binding {
                self.symbol_table.add_symbol(name, ty);
            }
            let res = self.visit_expr(&mut arm.value).and_then(|()| {
                for e in &mut arm.cleanup {
                    self.visit_expr(e)?;
                }
                Ok(())
            });
            self.symbol_table.exit_scope();
            res?;
        }
        Ok(())
    }

    fn lift_function(&mut self, f: Rc<RefCell<Function>>) -> Result<(), Located<SemanticError>> {
        let mut func = f.borrow_mut();
        let old_name = func.prototype.name;
        let new_name = if func.prototype.is_extern {
            old_name
        } else {
            self.counter += 1;
            Symbol::intern(&format!("{}_{}", old_name.as_str(), self.counter))
        };

        self.symbol_table.enter_scope();
        for &(name, ty) in &func.prototype.args {
            self.symbol_table.add_symbol(name, ty);
        }
        let res = self.lift_stmts(&mut func.body);
        self.symbol_table.exit_scope();
        res?;

        func.prototype.name = new_name;
        let free_variables = self.find_free_variables(&func);
        for &(name, ty) in &free_variables {
            func.prototype.args.insert(0, (name, ty));
            func.prototype.modes.insert(0, ParamMode::Borrow);
        }

        self.lifted_functions.insert(
            old_name,
            (Rc::new(RefCell::new(func.clone())), free_variables),
        );
        Ok(())
    }

    fn lift_closure(
        &mut self,
        function: Rc<RefCell<Function>>,
        span: SimpleSpan,
    ) -> Result<ExprKind, Located<SemanticError>> {
        let mut function = function.borrow().clone();
        // A closure template may be instantiated at several concrete types.
        // Each emitted body needs its own native symbol and capture layout.
        let name = function.prototype.name.fresh();
        function.prototype.name = name;
        self.symbol_table.enter_scope();
        for &(arg, ty) in &function.prototype.args {
            self.symbol_table.add_symbol(arg, ty);
        }
        let res = self.lift_stmts(&mut function.body);
        self.symbol_table.exit_scope();
        res?;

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
            self.lifted_functions
                .insert(name, (Rc::new(RefCell::new(function)), vec![]));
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
        function.prototype.args.insert(0, (parameter, environment));
        function.prototype.modes.insert(0, ParamMode::Borrow);
        self.lifted_functions
            .insert(name, (Rc::new(RefCell::new(function)), vec![]));

        let destructor = Symbol::intern("closure_destroy").fresh();
        let body = crate::ownership::closure_cleanup(env, self.store)?;
        let nil = Type::new(self.store.add(TypeKind::Nil), span);
        let cleanup = Function {
            prototype: Prototype {
                name: destructor,
                args: vec![(parameter, environment)],
                modes: vec![ParamMode::Borrow],
                generic_params: None,
                ty: nil,
                is_pub: false,
                is_extern: false,
                is_static: true,
            },
            body,
        };
        self.lifted_functions
            .insert(destructor, (Rc::new(RefCell::new(cleanup)), vec![]));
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
            defined: function.prototype.args.iter().map(|(n, _)| *n).collect(),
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
    type Error = Located<SemanticError>;

    fn visit_stmt(&mut self, stmt: &mut Stmt) -> Result<(), Self::Error> {
        match &mut stmt.kind {
            StmtKind::If { cond, body, r#else } => {
                self.visit_expr(cond)?;
                self.lift_scoped(body)?;
                if !r#else.is_empty() {
                    self.lift_scoped(r#else)?;
                }
            }
            StmtKind::While(cond, body) => {
                self.visit_expr(cond)?;
                self.lift_scoped(body)?;
            }
            StmtKind::For {
                init,
                cond,
                inc,
                body,
            } => {
                self.symbol_table.enter_scope();
                let res = (|| {
                    self.visit_stmt(init)?;
                    self.visit_expr(cond)?;
                    self.visit_expr(inc)?;
                    self.lift_stmts(body)
                })();
                self.symbol_table.exit_scope();
                res?;
            }
            StmtKind::VarDecl(name, _, ty, expr) => {
                self.symbol_table.add_symbol(*name, *ty);
                if let Some(e) = expr {
                    self.visit_expr(e)?;
                }
            }
            StmtKind::Return(_)
            | StmtKind::Expr(_)
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Prototype(_)
            | StmtKind::GlobalDecl(_) => try_walk_stmt_mut(self, stmt)?,
            other => {
                return Err(Located::new(
                    SemanticError::InvalidStatement {
                        message: format!("Invalid statement during lambda lifting: {other}"),
                    },
                    stmt.span,
                ));
            }
        }
        Ok(())
    }

    fn visit_expr(&mut self, expr: &mut Expr) -> Result<(), Self::Error> {
        match &mut expr.kind {
            ExprKind::Closure(f) => {
                let func = f.clone();
                expr.kind = self.lift_closure(func, expr.span)?;
            }
            ExprKind::Match(m) => self.lift_match(m)?,
            ExprKind::Coercion { .. }
            | ExprKind::Index(..)
            | ExprKind::StructInstantiation(_)
            | ExprKind::ClosureValue { .. } => {
                return Err(Located::new(
                    SemanticError::InvalidExpressionStatement {
                        message: format!("Invalid expression during lambda lifting: {}", expr.kind),
                    },
                    expr.span,
                ));
            }
            _ => try_walk_expr_mut(self, expr)?,
        }
        Ok(())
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
                    && let Some((_, captures)) = self.lifter.lifted_functions.get(&name)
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
    lifted: &'a LiftedMap,
    file_id: FileId,
}

impl TryAstMut for Replacer<'_> {
    type Error = Located<SemanticError>;

    fn visit_stmt(&mut self, stmt: &mut Stmt) -> Result<(), Self::Error> {
        match &stmt.kind {
            StmtKind::Fn(_) | StmtKind::Prototype(_) | StmtKind::GlobalDecl(_) => Ok(()),
            StmtKind::If { .. }
            | StmtKind::Return(_)
            | StmtKind::While(..)
            | StmtKind::For { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::VarDecl(..)
            | StmtKind::Expr(_) => try_walk_stmt_mut(self, stmt),
            _ => Err(Located::new(
                SemanticError::InvalidStatement {
                    message: "Invalid statement during lambda lifting replacement".to_string(),
                },
                stmt.span,
            )),
        }
    }

    fn visit_expr(&mut self, expr: &mut Expr) -> Result<(), Self::Error> {
        match &mut expr.kind {
            ExprKind::FunctionValue(name) => {
                if let Some((function, captures)) = self.lifted.get(name) {
                    if !captures.is_empty() {
                        return Err(crate::invalid(
                            expr.span,
                            "Capturing functions cannot be used as function values yet",
                        ));
                    }
                    *name = function.borrow().prototype.name;
                }
            }
            ExprKind::Call(call) => {
                if let ExprKind::Variable(old_name) = &mut call.callee.kind {
                    for arg in &mut call.args {
                        self.visit_expr(arg)?;
                    }
                    if let Some((function, free_variables)) = self.lifted.get(old_name) {
                        *old_name = function.borrow().prototype.name;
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
            ExprKind::Closure(_)
            | ExprKind::Coercion { .. }
            | ExprKind::Index(..)
            | ExprKind::StructInstantiation(_) => {
                return Err(Located::new(
                    SemanticError::InvalidExpressionStatement {
                        message: "Invalid expression during lambda lifting replacement".to_string(),
                    },
                    SimpleSpan::dummy(self.file_id),
                ));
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
) -> Result<(), Located<SemanticError>> {
    let mut lifter = LambdaLifter::new(file_id, store);
    lifter.lift_ast(ast)
}
