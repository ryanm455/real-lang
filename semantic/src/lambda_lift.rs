use errors::{FileId, Located, SemanticError, SimpleSpan};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use symbols::interner::Symbol;
use symbols::table::SymbolTable;
use syntax::ast::{
    CallExpr, Expr, ExprKind, Function, MatchExpr, Prototype, Stmt, StmtKind,
    StructInstantiationExpr, TypedIdentifier,
};
use syntax::ty::{BuiltinType, Type, TypeKind};
use syntax::type_provider::TypeStorage;

pub struct LambdaLifter<'a> {
    store: &'a mut TypeStorage,
    lifted_functions: HashMap<Symbol, (Rc<RefCell<Function>>, Vec<TypedIdentifier>)>,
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
        let mut lifted_ast = Vec::new();
        for stmt in ast.drain(..) {
            lifted_ast.extend(self.lift_stmt(stmt)?);
        }

        let mut replaced_ast = Vec::new();

        for stmt in lifted_ast.drain(..) {
            replaced_ast.extend(self.replace_stmt(stmt)?);
        }

        for func in self.lifted_functions.values() {
            self.replace_function(func)?;
        }

        *ast = replaced_ast;

        let mut functions: Vec<_> = self.lifted_functions.drain().collect();
        functions.sort_by_key(|(name, _)| name.as_str());
        ast.extend(functions.into_iter().map(|(_, (f, _))| Stmt {
            kind: StmtKind::Fn(f),
            span: SimpleSpan::new(0, 0, self.file_id),
        }));
        self.symbol_table.exit_scope();
        Ok(())
    }

    fn lift_stmt(&mut self, stmt: Stmt) -> Result<Vec<Stmt>, Located<SemanticError>> {
        match stmt.kind {
            StmtKind::If {
                cond,
                mut body,
                r#else,
            } => {
                let lifted_cond = self.lift_expr(cond)?;
                self.symbol_table.enter_scope();
                let lifted_body = self.lift_stmts(&mut body)?;
                self.symbol_table.exit_scope();
                let lifted_else = r#else.map_or(Ok(None), |e| {
                    self.symbol_table.enter_scope();
                    let lifted = self.lift_stmt(*e)?.pop().unwrap();
                    self.symbol_table.exit_scope();
                    Ok(Some(Box::new(lifted)))
                })?;
                Ok(vec![Stmt {
                    kind: StmtKind::If {
                        cond: lifted_cond,
                        body: lifted_body,
                        r#else: lifted_else,
                    },
                    span: stmt.span,
                }])
            }
            StmtKind::Else(mut stmts) => {
                self.symbol_table.enter_scope();
                let lifted_stmts = self.lift_stmts(&mut stmts)?;
                self.symbol_table.exit_scope();
                Ok(vec![Stmt {
                    kind: StmtKind::Else(lifted_stmts),
                    span: stmt.span,
                }])
            }
            StmtKind::Return(expr) => Ok(vec![Stmt {
                kind: StmtKind::Return(expr.map(|e| self.lift_expr(e)).transpose()?),
                span: stmt.span,
            }]),
            StmtKind::While(cond, mut body) => {
                let lifted_cond = self.lift_expr(cond)?;
                self.symbol_table.enter_scope();
                let lifted_body = self.lift_stmts(&mut body)?;
                self.symbol_table.exit_scope();
                Ok(vec![Stmt {
                    kind: StmtKind::While(lifted_cond, lifted_body),
                    span: stmt.span,
                }])
            }
            StmtKind::For {
                init,
                cond,
                inc,
                mut body,
            } => {
                self.symbol_table.enter_scope();
                let lifted_init = Box::new(self.lift_stmt(*init)?.pop().unwrap());
                let lifted_cond = self.lift_expr(cond)?;
                let lifted_inc = self.lift_expr(inc)?;
                let lifted_body = self.lift_stmts(&mut body)?;
                self.symbol_table.exit_scope();
                Ok(vec![Stmt {
                    kind: StmtKind::For {
                        init: lifted_init,
                        cond: lifted_cond,
                        inc: lifted_inc,
                        body: lifted_body,
                    },
                    span: stmt.span,
                }])
            }
            StmtKind::Break | StmtKind::Continue => Ok(vec![stmt]),
            StmtKind::VarDecl(name, mutable, ty, expr) => {
                self.symbol_table.add_symbol(name, ty);
                Ok(vec![Stmt {
                    kind: StmtKind::VarDecl(
                        name,
                        mutable,
                        ty,
                        expr.map(|e| self.lift_expr(e)).transpose()?,
                    ),
                    span: stmt.span,
                }])
            }
            StmtKind::Expr(expr) => Ok(vec![Stmt {
                kind: StmtKind::Expr(self.lift_expr(expr)?),
                span: stmt.span,
            }]),
            StmtKind::Fn(f) => Ok(self.lift_function(f)?),
            StmtKind::Prototype(p) => Ok(self.lift_prototype(p, stmt.span)?),
            StmtKind::Struct(_)
            | StmtKind::Type(..)
            | StmtKind::ExternBlock(_)
            | StmtKind::GlobalDecl(_) => Ok(vec![stmt]),
            i => Err(Located::new(
                SemanticError::InvalidStatement {
                    message: format!("Invalid statement during lambda lifting: {}", i),
                },
                stmt.span,
            )),
        }
    }
    fn lift_stmts(&mut self, stmts: &mut Vec<Stmt>) -> Result<Vec<Stmt>, Located<SemanticError>> {
        let mut new_stmts = Vec::new();
        for stmt in stmts.drain(..) {
            new_stmts.extend(self.lift_stmt(stmt)?);
        }
        Ok(new_stmts)
    }
    fn lift_expr(&mut self, expr: Expr) -> Result<Expr, Located<SemanticError>> {
        let new_kind = match expr.kind {
            ExprKind::Literal(_) | ExprKind::Variable(_) | ExprKind::FunctionValue(_) => expr.kind,
            ExprKind::Closure(function) => self.lift_closure(function, expr.span)?,
            ExprKind::DropClosure(value) => {
                ExprKind::DropClosure(Box::new(self.lift_expr(*value)?))
            }
            ExprKind::Sequence(effects, value) => ExprKind::Sequence(
                effects
                    .into_iter()
                    .map(|e| self.lift_expr(e))
                    .collect::<Result<_, _>>()?,
                Box::new(self.lift_expr(*value)?),
            ),
            ExprKind::Temporary(value, name, cleanup) => ExprKind::Temporary(
                Box::new(self.lift_expr(*value)?),
                name,
                cleanup
                    .into_iter()
                    .map(|e| self.lift_expr(e))
                    .collect::<Result<_, _>>()?,
            ),
            ExprKind::Match(m) => ExprKind::Match(self.lift_match(m)?),
            ExprKind::Copy(value) => ExprKind::Copy(Box::new(self.lift_expr(*value)?)),
            ExprKind::Array(exprs) => ExprKind::Array(
                exprs
                    .into_iter()
                    .map(|e| self.lift_expr(e))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            ExprKind::UnaryOp(mut op) => {
                op.rhs = Box::new(self.lift_expr(*op.rhs)?);
                ExprKind::UnaryOp(op)
            }
            ExprKind::BinOp(mut op) => {
                op.lhs = Box::new(self.lift_expr(*op.lhs)?);
                op.rhs = Box::new(self.lift_expr(*op.rhs)?);
                ExprKind::BinOp(op)
            }
            ExprKind::Call(call_expr) => ExprKind::Call(CallExpr {
                callee: Box::new(self.lift_expr(*call_expr.callee)?),
                args: call_expr
                    .args
                    .into_iter()
                    .map(|e| self.lift_expr(e))
                    .collect::<Result<Vec<_>, _>>()?,
                generic_args: call_expr.generic_args,
            }),
            ExprKind::Index(arr, idx) => ExprKind::Index(
                Box::new(self.lift_expr(*arr)?),
                Box::new(self.lift_expr(*idx)?),
            ),
            ExprKind::Access(expr, field) => {
                ExprKind::Access(Box::new(self.lift_expr(*expr)?), field)
            }
            ExprKind::Ternary { cond, then, r#else } => ExprKind::Ternary {
                cond: Box::new(self.lift_expr(*cond)?),
                then: Box::new(self.lift_expr(*then)?),
                r#else: Box::new(self.lift_expr(*r#else)?),
            },
            ExprKind::Record(fields) => ExprKind::Record(
                fields
                    .into_iter()
                    .map(|(n, e)| Ok((n, self.lift_expr(e)?)))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            ExprKind::StructInstantiation(struct_inst_expr) => {
                ExprKind::StructInstantiation(StructInstantiationExpr {
                    name: struct_inst_expr.name,
                    fields: struct_inst_expr
                        .fields
                        .into_iter()
                        .map(|(n, e)| Ok((n, self.lift_expr(e)?)))
                        .collect::<Result<Vec<_>, _>>()?,
                    generic_args: struct_inst_expr.generic_args,
                })
            }
            ExprKind::Tuple(fields) => ExprKind::Tuple(
                fields
                    .into_iter()
                    .map(|e| self.lift_expr(e))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            i => {
                return Err(Located::new(
                    SemanticError::InvalidExpressionStatement {
                        message: format!("Invalid expression during lambda lifting: {}", i),
                    },
                    expr.span,
                ));
            }
        };
        Ok(Expr {
            kind: new_kind,
            ty: expr.ty,
            span: expr.span,
        })
    }

    fn lift_match(
        &mut self,
        mut expression: MatchExpr,
    ) -> Result<MatchExpr, Located<SemanticError>> {
        expression.subject = Box::new(self.lift_expr(*expression.subject)?);
        // The ownership pass synthesizes cleanup matches for both forms.
        let (TypeKind::CompositeInstance(instance) | TypeKind::CompositeDefinition(instance)) =
            expression.subject.ty.get_kind(self.store).clone()
        else {
            return Err(Located::new(
                SemanticError::InvalidOperation {
                    message: "Expected enum subject during lambda lifting".into(),
                },
                expression.subject.span,
            ));
        };
        let arms = std::mem::take(&mut expression.arms);
        for mut arm in arms {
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
            let value = self.lift_expr(arm.value);
            let cleanup = arm
                .cleanup
                .into_iter()
                .map(|e| self.lift_expr(e))
                .collect::<Result<_, _>>();
            self.symbol_table.exit_scope();
            arm.value = value?;
            arm.cleanup = cleanup?;
            expression.arms.push(arm);
        }
        Ok(expression)
    }

    fn lift_prototype(
        &mut self,
        p: Rc<RefCell<Prototype>>,
        span: SimpleSpan,
    ) -> Result<Vec<Stmt>, Located<SemanticError>> {
        // TODO! if not on top level, if function is defined later will be problems! - name will not be the same more checks are required
        Ok(vec![Stmt {
            kind: StmtKind::Prototype(p),
            span,
        }])
    }

    fn lift_function(
        &mut self,
        f: Rc<RefCell<Function>>,
    ) -> Result<Vec<Stmt>, Located<SemanticError>> {
        let mut func = f.borrow_mut();
        let old_name = func.prototype.name;
        let new_name = if func.prototype.is_extern {
            old_name
        } else {
            self.generate_unique_name(&old_name)
        };

        self.symbol_table.enter_scope();
        for (name, ty) in &func.prototype.args {
            self.symbol_table.add_symbol(*name, *ty);
        }
        let lifted_body = self.lift_stmts(&mut func.body)?;
        self.symbol_table.exit_scope();

        func.body = lifted_body;
        func.prototype.name = new_name;
        let free_variables = self.find_free_variables(&func);

        self.add_captured_variables_to_prototype(&mut func.prototype, &free_variables);

        self.lifted_functions.insert(
            old_name,
            (Rc::new(RefCell::new(func.clone())), free_variables),
        );
        Ok(Vec::new())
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
        for &(name, ty) in &function.prototype.args {
            self.symbol_table.add_symbol(name, ty);
        }
        let lifted = self.lift_stmts(&mut function.body);
        self.symbol_table.exit_scope();
        function.body = lifted?;

        // Inspect lifted children first: named helpers' transitive captures
        // are now registered, and anonymous children carry explicit operands.
        let captures = self.find_free_variables(&function);
        for &(capture, ty) in &captures {
            if !self.store.is_copyable(ty) {
                return Err(Located::new(
                    SemanticError::InvalidOperation {
                        message: format!(
                            "Closure capture {capture} must be Copyable; borrowed resources cannot escape"
                        ),
                    },
                    span,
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
        let unpack = captures.iter().enumerate().map(|(index, &(name, ty))| {
            let access = Expr::new(
                ExprKind::Access(Box::new(env.clone()), Symbol::intern(&index.to_string())),
                ty,
                span,
            );
            // Ownership has already been lowered. These locals are borrowed
            // projections, not newly owned copies requiring a second drop.
            Stmt::new(StmtKind::VarDecl(name, false, ty, Some(access)), span)
        });
        function.body.splice(0..0, unpack);
        function.prototype.args.insert(0, (parameter, environment));
        function
            .prototype
            .modes
            .insert(0, syntax::ast::ParamMode::Borrow);
        self.lifted_functions
            .insert(name, (Rc::new(RefCell::new(function)), vec![]));

        let destructor = Symbol::intern("closure_destroy").fresh();
        let body = crate::ownership::closure_cleanup(env, self.store)?;
        let nil = Type::new(self.store.add(TypeKind::Nil), span);
        let cleanup = Function {
            prototype: Prototype {
                name: destructor,
                args: vec![(parameter, environment)],
                modes: vec![syntax::ast::ParamMode::Borrow],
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
            .map(|(name, ty)| Expr::new(ExprKind::Variable(name), ty, span))
            .chain([Expr::new(
                ExprKind::Literal(syntax::ast::Literal::Bool(false)),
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
        let mut free_vars = HashSet::new();
        let mut defined_vars = HashSet::new();

        for (name, _) in &function.prototype.args {
            defined_vars.insert(*name);
        }

        self.find_free_variables_in_stmts(&function.body, &mut free_vars, &mut defined_vars);

        let mut captures: Vec<_> = free_vars.into_iter().collect();
        captures.sort_by_key(|(name, ty)| (name.as_str(), ty.get_id()));
        captures
    }

    fn find_free_variables_in_stmts(
        &self,
        stmts: &[Stmt],
        free_vars: &mut HashSet<TypedIdentifier>,
        defined_vars: &mut HashSet<Symbol>,
    ) {
        for stmt in stmts {
            self.find_free_variables_in_stmt(stmt, free_vars, defined_vars);
        }
    }

    fn find_free_variables_in_stmt(
        &self,
        stmt: &Stmt,
        free_vars: &mut HashSet<TypedIdentifier>,
        defined_vars: &mut HashSet<Symbol>,
    ) {
        match &stmt.kind {
            StmtKind::VarDecl(name, _, _, expr) => {
                if let Some(expr) = expr {
                    self.find_free_variables_in_expr(expr, free_vars, defined_vars);
                }
                defined_vars.insert(*name);
            }
            StmtKind::Expr(expr) => self.find_free_variables_in_expr(expr, free_vars, defined_vars),
            StmtKind::If { cond, body, r#else } => {
                self.find_free_variables_in_expr(cond, free_vars, defined_vars);
                self.find_free_variables_in_stmts(body, free_vars, &mut defined_vars.clone());
                if let Some(r#else) = r#else {
                    self.find_free_variables_in_stmt(r#else, free_vars, &mut defined_vars.clone());
                }
            }
            StmtKind::Else(body) => {
                self.find_free_variables_in_stmts(body, free_vars, &mut defined_vars.clone());
            }
            StmtKind::While(cond, body) => {
                self.find_free_variables_in_expr(cond, free_vars, defined_vars);
                self.find_free_variables_in_stmts(body, free_vars, &mut defined_vars.clone());
            }
            StmtKind::For {
                init,
                cond,
                inc,
                body,
            } => {
                let mut inner = defined_vars.clone();
                self.find_free_variables_in_stmt(init, free_vars, &mut inner);
                self.find_free_variables_in_expr(cond, free_vars, &mut inner);
                self.find_free_variables_in_expr(inc, free_vars, &mut inner);
                self.find_free_variables_in_stmts(body, free_vars, &mut inner);
            }
            StmtKind::Return(Some(expr)) => {
                self.find_free_variables_in_expr(expr, free_vars, defined_vars);
            }
            StmtKind::Return(None)
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Fn(_)
            | StmtKind::Prototype(_)
            | StmtKind::Struct(_)
            | StmtKind::Protocol(_)
            | StmtKind::Type(..)
            | StmtKind::ExternBlock(_)
            | StmtKind::GlobalDecl(_) => {}
        }
    }

    fn find_free_variables_in_expr(
        &self,
        expr: &Expr,
        free_vars: &mut HashSet<TypedIdentifier>,
        defined_vars: &mut HashSet<Symbol>,
    ) {
        match &expr.kind {
            ExprKind::Sequence(effects, value) => {
                for effect in effects {
                    self.find_free_variables_in_expr(effect, free_vars, defined_vars);
                }
                self.find_free_variables_in_expr(value, free_vars, defined_vars);
            }
            ExprKind::Temporary(value, name, cleanup) => {
                self.find_free_variables_in_expr(value, free_vars, defined_vars);
                let mut inner = defined_vars.clone();
                inner.insert(*name);
                for expr in cleanup {
                    self.find_free_variables_in_expr(expr, free_vars, &mut inner);
                }
            }
            ExprKind::Copy(value) | ExprKind::Coercion { expr: value, .. } => {
                self.find_free_variables_in_expr(value, free_vars, defined_vars);
            }
            ExprKind::Variable(name) => {
                if !defined_vars.contains(name)
                    && let Some(ty) = self.symbol_table.lookup(name)
                {
                    free_vars.insert((*name, *ty));
                }
            }
            ExprKind::BinOp(op) => {
                self.find_free_variables_in_expr(&op.lhs, free_vars, defined_vars);
                self.find_free_variables_in_expr(&op.rhs, free_vars, defined_vars);
            }
            ExprKind::UnaryOp(op) => {
                self.find_free_variables_in_expr(&op.rhs, free_vars, defined_vars);
            }
            ExprKind::Call(call_expr) => {
                if let ExprKind::Variable(name) = call_expr.callee.kind
                    && let Some((_, captures)) = self.lifted_functions.get(&name)
                {
                    for &(capture, ty) in captures {
                        if !defined_vars.contains(&capture)
                            && self.symbol_table.lookup(&capture).is_some()
                        {
                            free_vars.insert((capture, ty));
                        }
                    }
                }
                self.find_free_variables_in_expr(&call_expr.callee, free_vars, defined_vars);
                for arg in call_expr.args.iter() {
                    self.find_free_variables_in_expr(arg, free_vars, defined_vars);
                }
            }
            ExprKind::Closure(f) => {
                let mut inner = defined_vars.clone();
                let f = f.borrow();
                inner.extend(f.prototype.args.iter().map(|(name, _)| *name));
                self.find_free_variables_in_stmts(&f.body, free_vars, &mut inner);
            }
            ExprKind::Access(base, _) | ExprKind::DropClosure(base) => {
                self.find_free_variables_in_expr(base, free_vars, defined_vars);
            }
            ExprKind::Tuple(items)
            | ExprKind::Array(items)
            | ExprKind::ClosureValue {
                captures: items, ..
            } => {
                for item in items {
                    self.find_free_variables_in_expr(item, free_vars, defined_vars);
                }
            }
            ExprKind::Record(fields) => {
                for (_, value) in fields {
                    self.find_free_variables_in_expr(value, free_vars, defined_vars);
                }
            }
            ExprKind::Index(array, index) => {
                self.find_free_variables_in_expr(array, free_vars, defined_vars);
                self.find_free_variables_in_expr(index, free_vars, defined_vars);
            }
            ExprKind::Match(m) => {
                self.find_free_variables_in_expr(&m.subject, free_vars, defined_vars);
                for arm in &m.arms {
                    let mut inner = defined_vars.clone();
                    inner.extend(arm.binding);
                    self.find_free_variables_in_expr(&arm.value, free_vars, &mut inner);
                    for e in &arm.cleanup {
                        self.find_free_variables_in_expr(e, free_vars, &mut inner);
                    }
                }
            }
            ExprKind::Ternary { cond, then, r#else } => {
                self.find_free_variables_in_expr(cond, free_vars, defined_vars);
                self.find_free_variables_in_expr(then, free_vars, defined_vars);
                self.find_free_variables_in_expr(r#else, free_vars, defined_vars);
            }
            ExprKind::StructInstantiation(struct_inst_expr) => {
                for (_, value) in struct_inst_expr.fields.iter() {
                    self.find_free_variables_in_expr(value, free_vars, defined_vars);
                }
            }
            ExprKind::Literal(_) | ExprKind::FunctionValue(_) => {}
        }
    }

    fn add_captured_variables_to_prototype(
        &self,
        prototype: &mut Prototype,
        free_variables: &[(Symbol, Type)],
    ) {
        for (name, ty) in free_variables {
            prototype.args.insert(0, (*name, *ty));
            prototype.modes.insert(0, syntax::ast::ParamMode::Borrow);
        }
    }

    fn replace_function(
        &self,
        function: &(Rc<RefCell<Function>>, Vec<TypedIdentifier>),
    ) -> Result<(), Located<SemanticError>> {
        let mut body = std::mem::take(&mut function.0.borrow_mut().body);
        let replaced = self.replace_stmts(&mut body)?;
        function.0.borrow_mut().body = replaced;
        Ok(())
    }

    fn replace_stmt(&self, stmt: Stmt) -> Result<Vec<Stmt>, Located<SemanticError>> {
        match stmt.kind {
            StmtKind::If {
                cond,
                mut body,
                r#else,
            } => {
                let replaced_cond = self.replace_expr(cond)?;
                let replaced_body = self.replace_stmts(&mut body)?;
                let replaced_else = r#else.map_or(Ok(None), |e| {
                    Ok(Some(Box::new(self.replace_stmt(*e)?.pop().unwrap())))
                })?;
                Ok(vec![Stmt {
                    kind: StmtKind::If {
                        cond: replaced_cond,
                        body: replaced_body,
                        r#else: replaced_else,
                    },
                    span: stmt.span,
                }])
            }
            StmtKind::Else(mut stmts) => Ok(vec![Stmt {
                kind: StmtKind::Else(self.replace_stmts(&mut stmts)?),
                span: stmt.span,
            }]),
            StmtKind::Return(expr) => Ok(vec![Stmt {
                kind: StmtKind::Return(expr.map(|e| self.replace_expr(e)).transpose()?),
                span: stmt.span,
            }]),
            StmtKind::While(cond, mut body) => {
                let replaced_cond = self.replace_expr(cond)?;
                let replaced_body = self.replace_stmts(&mut body)?;
                Ok(vec![Stmt {
                    kind: StmtKind::While(replaced_cond, replaced_body),
                    span: stmt.span,
                }])
            }
            StmtKind::For {
                init,
                cond,
                inc,
                mut body,
            } => {
                let replaced_init = Box::new(self.replace_stmt(*init)?.pop().unwrap());
                let replaced_cond = self.replace_expr(cond)?;
                let replaced_inc = self.replace_expr(inc)?;
                let replaced_body = self.replace_stmts(&mut body)?;
                Ok(vec![Stmt {
                    kind: StmtKind::For {
                        init: replaced_init,
                        cond: replaced_cond,
                        inc: replaced_inc,
                        body: replaced_body,
                    },
                    span: stmt.span,
                }])
            }
            StmtKind::Break | StmtKind::Continue => Ok(vec![stmt]),
            StmtKind::VarDecl(name, mutable, ty, expr) => Ok(vec![Stmt {
                kind: StmtKind::VarDecl(
                    name,
                    mutable,
                    ty,
                    expr.map(|e| self.replace_expr(e)).transpose()?,
                ),
                span: stmt.span,
            }]),
            StmtKind::Expr(expr) => Ok(vec![Stmt {
                kind: StmtKind::Expr(self.replace_expr(expr)?),
                span: stmt.span,
            }]),
            StmtKind::Fn(_)
            | StmtKind::Prototype(_)
            | StmtKind::Struct(_)
            | StmtKind::Type(..)
            | StmtKind::ExternBlock(_)
            | StmtKind::GlobalDecl(_) => Ok(vec![stmt]),
            _ => Err(Located::new(
                SemanticError::InvalidStatement {
                    message: "Invalid statement during lambda lifting replacement".to_string(),
                },
                stmt.span,
            )),
        }
    }
    fn replace_stmts(&self, stmts: &mut Vec<Stmt>) -> Result<Vec<Stmt>, Located<SemanticError>> {
        let mut new_stmts = Vec::new();
        for stmt in stmts.drain(..) {
            new_stmts.extend(self.replace_stmt(stmt)?);
        }
        Ok(new_stmts)
    }

    fn replace_call(
        &self,
        func: Box<Expr>,
        args: Vec<Expr>,
        generic_args: Option<Vec<Type>>,
    ) -> Result<ExprKind, Located<SemanticError>> {
        let ExprKind::Variable(old_name) = &func.kind else {
            return Ok(ExprKind::Call(CallExpr {
                callee: Box::new(self.replace_expr(*func)?),
                args: args
                    .into_iter()
                    .map(|arg| self.replace_expr(arg))
                    .collect::<Result<_, _>>()?,
                generic_args,
            }));
        };

        let args = args
            .into_iter()
            .map(|arg| self.replace_expr(arg))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some((function, free_variables)) = self.lifted_functions.get(old_name) {
            let new_name = { function.borrow().prototype.name };

            let new_callee = Expr {
                kind: ExprKind::Variable(new_name),
                ty: func.ty,
                span: func.span,
            };

            let mut new_args = Vec::new();
            for (name, ty) in free_variables {
                new_args.push(Expr {
                    kind: ExprKind::Variable(*name),
                    ty: *ty,
                    span: func.span,
                });
            }

            new_args.extend(args);

            Ok(ExprKind::Call(CallExpr {
                callee: Box::new(new_callee),
                args: new_args,
                generic_args,
            }))
        } else {
            // must be an external function or something
            Ok(ExprKind::Call(CallExpr {
                callee: func,
                args,
                generic_args,
            }))
        }
    }

    fn replace_expr(&self, expr: Expr) -> Result<Expr, Located<SemanticError>> {
        let new_kind = match expr.kind {
            ExprKind::Literal(_) | ExprKind::Variable(_) => expr.kind,
            ExprKind::FunctionValue(name) => {
                if let Some((function, captures)) = self.lifted_functions.get(&name) {
                    if !captures.is_empty() {
                        return Err(Located::new(
                            SemanticError::InvalidOperation {
                                message:
                                    "Capturing functions cannot be used as function values yet"
                                        .into(),
                            },
                            expr.span,
                        ));
                    }
                    ExprKind::FunctionValue(function.borrow().prototype.name)
                } else {
                    ExprKind::FunctionValue(name)
                }
            }
            ExprKind::ClosureValue {
                function,
                captures,
                environment,
                destructor,
            } => {
                let captures = captures
                    .into_iter()
                    .map(|e| self.replace_expr(e))
                    .collect::<Result<_, _>>()?;
                ExprKind::ClosureValue {
                    function,
                    captures,
                    environment,
                    destructor,
                }
            }
            ExprKind::DropClosure(value) => {
                ExprKind::DropClosure(Box::new(self.replace_expr(*value)?))
            }
            ExprKind::Temporary(value, name, cleanup) => ExprKind::Temporary(
                Box::new(self.replace_expr(*value)?),
                name,
                cleanup
                    .into_iter()
                    .map(|e| self.replace_expr(e))
                    .collect::<Result<_, _>>()?,
            ),
            ExprKind::Sequence(effects, value) => ExprKind::Sequence(
                effects
                    .into_iter()
                    .map(|e| self.replace_expr(e))
                    .collect::<Result<_, _>>()?,
                Box::new(self.replace_expr(*value)?),
            ),
            ExprKind::Match(m) => ExprKind::Match(m.map_exprs(|e| self.replace_expr(e))?),
            ExprKind::Copy(value) => ExprKind::Copy(Box::new(self.replace_expr(*value)?)),
            ExprKind::Array(exprs) => ExprKind::Array(
                exprs
                    .into_iter()
                    .map(|e| self.replace_expr(e))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            ExprKind::UnaryOp(mut op) => {
                op.rhs = Box::new(self.replace_expr(*op.rhs)?);
                ExprKind::UnaryOp(op)
            }
            ExprKind::BinOp(mut op) => {
                op.lhs = Box::new(self.replace_expr(*op.lhs)?);
                op.rhs = Box::new(self.replace_expr(*op.rhs)?);
                ExprKind::BinOp(op)
            }
            ExprKind::Call(call_expr) => {
                self.replace_call(call_expr.callee, call_expr.args, call_expr.generic_args)?
            }
            ExprKind::Index(arr, idx) => ExprKind::Index(
                Box::new(self.replace_expr(*arr)?),
                Box::new(self.replace_expr(*idx)?),
            ),
            ExprKind::Access(expr, field) => {
                ExprKind::Access(Box::new(self.replace_expr(*expr)?), field)
            }
            ExprKind::Ternary { cond, then, r#else } => ExprKind::Ternary {
                cond: Box::new(self.replace_expr(*cond)?),
                then: Box::new(self.replace_expr(*then)?),
                r#else: Box::new(self.replace_expr(*r#else)?),
            },
            ExprKind::Record(fields) => ExprKind::Record(
                fields
                    .into_iter()
                    .map(|(n, e)| Ok((n, self.replace_expr(e)?)))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            ExprKind::StructInstantiation(struct_inst_expr) => {
                ExprKind::StructInstantiation(StructInstantiationExpr {
                    name: struct_inst_expr.name,
                    fields: struct_inst_expr
                        .fields
                        .into_iter()
                        .map(|(n, e)| Ok((n, self.replace_expr(e)?)))
                        .collect::<Result<Vec<_>, _>>()?,
                    generic_args: struct_inst_expr.generic_args,
                })
            }
            ExprKind::Tuple(fields) => ExprKind::Tuple(
                fields
                    .into_iter()
                    .map(|e| self.replace_expr(e))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            _ => {
                return Err(Located::new(
                    SemanticError::InvalidExpressionStatement {
                        message: "Invalid expression during lambda lifting replacement".to_string(),
                    },
                    SimpleSpan::new(0, 0, self.file_id),
                ));
            }
        };
        Ok(Expr {
            kind: new_kind,
            ty: expr.ty,
            span: expr.span,
        })
    }

    fn generate_unique_name(&mut self, base_name: &Symbol) -> Symbol {
        self.counter += 1;
        let new_name = format!("{}_{}", base_name.as_str(), self.counter);
        Symbol::intern(&new_name)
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
