use std::collections::{HashMap, HashSet};

use errors::{FileId, SimpleSpan};
use symbols::interner::Symbol;
use syntax::ast::{BinOp, BinOpExpr, ExprKind, Stmt, StmtKind};

use symbols::table::SymbolTable;
use syntax::ty::{Type, TypeKind};

type BindingKey = (Symbol, usize);

pub type DropMap = HashMap<SimpleSpan, Vec<BindingKey>>;

use syntax::type_provider::TypeStorage;

pub struct LivenessAnalyzer<'a> {
    drop_map: DropMap,
    symbol_table: SymbolTable<Type>,
    type_store: &'a TypeStorage,
    file_id: FileId,
    killed_stack: Vec<HashSet<BindingKey>>,
}

impl<'a> LivenessAnalyzer<'a> {
    pub fn new(type_store: &'a TypeStorage, file_id: FileId) -> Self {
        Self {
            drop_map: HashMap::new(),
            symbol_table: SymbolTable::new(),
            type_store,
            file_id,
            killed_stack: Vec::new(),
        }
    }

    fn current_killed_set_mut(&mut self) -> &mut HashSet<BindingKey> {
        self.killed_stack
            .last_mut()
            .expect("killed_stack must have an entry for each scope")
    }

    fn mark_symbol_dropped(&mut self, binding_key: BindingKey, span: SimpleSpan) {
        println!(
            "Marking symbol {:?} binding index {} for drop at span {:?}",
            binding_key.0, binding_key.1, span
        );

        let entry = self.drop_map.entry(span).or_default();
        if !entry.iter().any(|bk| *bk == binding_key) {
            entry.push(binding_key);
        }
        self.current_killed_set_mut().insert(binding_key);
    }

    pub fn analyze(&mut self, ast: &[Stmt]) -> DropMap {
        self.analyze_scope(ast);
        self.drop_map.clone()
    }

    fn analyze_scope(&mut self, ast: &[Stmt]) {
        self.symbol_table.enter_scope();
        self.killed_stack.push(HashSet::new());

        for stmt in ast {
            self.analyze_stmt(stmt);
        }

        let scope_vars = self
            .symbol_table
            .get_all_active_in_current_scope_with_indices();
        let killed = self.killed_stack.last().unwrap();

        let composite_vars: Vec<_> = scope_vars
            .into_iter()
            .filter(|(sym, idx, ty)| {
                !killed.contains(&(*sym, *idx)) && self.type_contains_composite(ty)
            })
            .map(|(s, i, _)| (s, i))
            .collect();

        if !composite_vars.is_empty() {
            let span = ast
                .last()
                .map(|s| s.span)
                .unwrap_or(SimpleSpan::dummy(self.file_id));

            let entry = self.drop_map.entry(span).or_default();
            for binding_key in composite_vars {
                if !entry.iter().any(|bk| *bk == binding_key) {
                    entry.push(binding_key);
                }
            }
        }

        self.killed_stack.pop();
        self.symbol_table.exit_scope();
    }

    fn analyze_expr(&mut self, expr: &syntax::ast::Expr) {
        match &expr.kind {
            // remove assignment handling from here — assignments are handled in analyze_stmt
            ExprKind::BinOp(op) => {
                self.analyze_expr(&op.lhs);
                self.analyze_expr(&op.rhs);
            }
            ExprKind::UnaryOp(op) => {
                self.analyze_expr(&op.rhs);
            }
            ExprKind::Call(call_expr) => {
                self.analyze_expr(&call_expr.callee);
                for arg in call_expr.args.iter() {
                    self.analyze_expr(arg);
                }
            }
            ExprKind::Index(lhs, idx) => {
                self.analyze_expr(lhs);
                self.analyze_expr(idx);
            }
            ExprKind::Ternary { cond, then, r#else } => {
                self.analyze_expr(cond);
                self.analyze_expr(then);
                self.analyze_expr(r#else);
            }
            ExprKind::Tuple(items) => {
                for it in items {
                    self.analyze_expr(it);
                }
            }
            ExprKind::Array(items) => {
                for it in items {
                    self.analyze_expr(it);
                }
            }
            _ => (),
        }
    }

    fn safe_add_symbol_to_table(&mut self, name: Symbol, ty: Type, span: SimpleSpan) {
        if let Some((binding_idx, existing_ty)) = self.symbol_table.lookup_with_index(&name) {
            if self.type_contains_composite(existing_ty) {
                self.mark_symbol_dropped((name, binding_idx), span);
            }
        }
        // Add symbol returns new binding index
        let new_binding_idx = self.symbol_table.add_symbol(name, ty);
        // (Optional) you can store or log new_binding_idx if needed
        println!(
            "Added symbol {:?} with binding index {} with span {:?} to table",
            name, new_binding_idx, span
        );
    }

    fn type_contains_composite(&self, ty: &Type) -> bool {
        match ty.get_kind(self.type_store) {
            TypeKind::CompositeInstance(_) => true,
            TypeKind::Tuple(items) => items.iter().any(|item_id| {
                self.type_contains_composite(&Type::new_dummy(*item_id, self.file_id))
            }),
            TypeKind::Array(elem_id) => {
                self.type_contains_composite(&Type::new_dummy(*elem_id, self.file_id))
            }
            _ => false,
        }
    }

    fn analyze_stmt(&mut self, stmt: &Stmt) {
        match &stmt.kind {
            StmtKind::VarDecl(name, _, ty, expr) => {
                if let Some(expr) = expr {
                    self.analyze_expr(expr);
                }
                // add symbol and handle shadowing via safe_add_symbol_to_table
                self.safe_add_symbol_to_table(*name, ty.clone(), stmt.span);
            }

            StmtKind::Expr(expr) => {
                // analyze expression first
                self.analyze_expr(expr);

                // handle assignment specially: record drop of old binding (mark killed)
                if let ExprKind::BinOp(BinOpExpr {
                    lhs,
                    op: BinOp::Assign,
                    rhs: _,
                }) = &expr.kind
                {
                    if let ExprKind::Variable(name) = &lhs.kind {
                        if let Some((binding_idx, ty)) = self.symbol_table.lookup_with_index(name) {
                            if self.type_contains_composite(ty) {
                                self.mark_symbol_dropped((*name, binding_idx), stmt.span);
                            }
                        }
                    }
                }
            }

            StmtKind::If { cond, body, r#else } => {
                self.analyze_expr(cond);
                self.analyze_scope(body);
                if let Some(r#else) = r#else {
                    self.analyze_stmt(r#else);
                }
            }

            StmtKind::While(cond, body) => {
                self.analyze_expr(cond);
                self.analyze_scope(body);
            }

            StmtKind::For {
                init,
                cond,
                inc,
                body,
            } => {
                self.analyze_stmt(init);
                self.analyze_expr(cond);
                self.analyze_expr(inc);
                self.analyze_scope(body);
            }

            StmtKind::Return(expr) => {
                if let Some(expr) = expr {
                    self.analyze_expr(expr);
                }

                let scope_vars = self
                    .symbol_table
                    .get_all_active_in_current_scope_with_indices();
                let composite_vars = scope_vars
                    .into_iter()
                    .filter(|(_, _, ty)| self.type_contains_composite(ty))
                    .map(|(sym, idx, _)| (sym, idx))
                    .collect::<Vec<_>>();

                for binding_key in composite_vars {
                    self.mark_symbol_dropped(binding_key, stmt.span);
                }
            }

            StmtKind::Break | StmtKind::Continue => {
                let scope_vars = self
                    .symbol_table
                    .get_all_active_in_current_scope_with_indices();
                let composite_vars = scope_vars
                    .into_iter()
                    .filter(|(_, _, ty)| self.type_contains_composite(ty))
                    .map(|(sym, idx, _)| (sym, idx))
                    .collect::<Vec<_>>();
                for binding_key in composite_vars {
                    self.mark_symbol_dropped(binding_key, stmt.span);
                }
            }

            StmtKind::Struct(uncomp_struct) => {
                let stmts = uncomp_struct
                    .body // body is Vec<Stmt>
                    .iter()
                    .filter(|b| matches!(b.kind, StmtKind::Fn(_)))
                    .cloned()
                    .collect::<Vec<_>>();
                self.analyze_scope(&stmts);
            }

            StmtKind::Fn(func) => {
                self.analyze_scope(&func.borrow().body);
            }

            StmtKind::Else(i) => {
                self.analyze_scope(i);
            }

            StmtKind::Protocol(_) | StmtKind::Prototype(_) | StmtKind::ExternBlock(_) | StmtKind::Type(..) => {}
            i => unreachable!("{}", i),
        }
    }
}
