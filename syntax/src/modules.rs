//! Give top-level module declarations private compiler identities before
//! semantic analysis. Local names, field names and method names stay lexical.

use std::collections::{HashMap, HashSet};

use symbols::interner::Symbol;

use crate::{
    ast::{Expr, ExprKind, Function, GenericBounds, GenericParameter, Prototype, Stmt, StmtKind},
    ty::{Type, TypeId, TypeKind},
    type_provider::TypeStorage,
    visit::{AstMut, walk_expr_mut, walk_stmt_mut},
};

/// A top-level source declaration and whether another module may import it.
pub fn declaration(stmt: &Stmt) -> Option<(Symbol, bool)> {
    match &stmt.kind {
        StmtKind::Struct(def) => Some((def.name, def.is_pub)),
        StmtKind::Protocol(def) => Some((def.name, def.is_pub)),
        StmtKind::Fn(f) => Some((f.prototype.name, f.prototype.is_pub)),
        StmtKind::Prototype(p) => Some((p.name, p.is_pub)),
        StmtKind::Type(public, (name, _), _) => Some((*name, *public)),
        StmtKind::VarDecl(name, ..) => Some((*name, false)),
        _ => None,
    }
}

pub type Names = HashMap<Symbol, Symbol>;

pub fn resolve_names(
    statements: &mut [Stmt],
    declarations: &Names,
    visible: &Names,
    types: &mut TypeStorage,
) {
    let mut folder = ModuleNames {
        visible,
        types,
        shadowed: vec![HashSet::new()],
    };
    for statement in statements {
        folder.statement(statement, Some(declarations));
    }
}

struct ModuleNames<'a> {
    visible: &'a Names,
    types: &'a mut TypeStorage,
    shadowed: Vec<HashSet<Symbol>>,
}

impl ModuleNames<'_> {
    fn rename(&self, symbol: Symbol) -> Symbol {
        if self
            .shadowed
            .iter()
            .rev()
            .any(|scope| scope.contains(&symbol))
        {
            symbol
        } else {
            self.visible.get(&symbol).copied().unwrap_or(symbol)
        }
    }

    fn bind(&mut self, symbol: Symbol) {
        self.shadowed.last_mut().unwrap().insert(symbol);
    }

    fn scoped(&mut self, f: impl FnOnce(&mut Self)) {
        self.shadowed.push(HashSet::new());
        f(self);
        self.shadowed.pop();
    }

    fn block(&mut self, stmts: &mut [Stmt]) {
        self.scoped(|this| {
            // Local declarations that participate in the block's declaration pass.
            for statement in &*stmts {
                if !matches!(statement.kind, StmtKind::VarDecl(..))
                    && let Some((symbol, _)) = declaration(statement)
                {
                    this.bind(symbol);
                }
            }
            for stmt in stmts {
                this.statement(stmt, None);
            }
        });
    }

    fn generic_params(&mut self, params: Option<&[GenericParameter]>) {
        if let Some(params) = params {
            for (symbol, _) in params {
                self.bind(*symbol);
            }
            for (_, bounds) in params {
                self.bounds(bounds);
            }
        }
    }

    fn bounds(&mut self, bounds: &GenericBounds) {
        for ty in &bounds.protocols {
            self.ty(*ty);
        }
        for (_, bounds) in &bounds.associated {
            self.bounds(bounds);
        }
    }

    fn ty(&mut self, ty: Type) {
        self.type_id(ty.get_id());
    }

    fn type_id(&mut self, id: TypeId) {
        match self.types.get(id).clone() {
            TypeKind::Named(symbol) => {
                let renamed = self.rename(symbol);
                if renamed != symbol {
                    let new = self.types.add(TypeKind::Named(renamed));
                    self.types.set(id, new);
                }
            }
            kind => kind.for_each_child(|child| self.type_id(child)),
        }
    }

    fn signature(&mut self, prototype: &Prototype) {
        self.generic_params(prototype.generic_params.as_deref());
        for p in &prototype.params {
            self.ty(p.ty);
        }
        self.ty(prototype.ty);
    }

    fn function(&mut self, function: &mut Function) {
        self.scoped(|this| {
            this.signature(&function.prototype);
            for p in &function.prototype.params {
                this.bind(p.name);
            }
            this.block(&mut function.body);
        });
    }

    fn statement(&mut self, stmt: &mut Stmt, declarations: Option<&Names>) {
        let declared = |name: Symbol| {
            declarations
                .and_then(|names| names.get(&name))
                .copied()
                .unwrap_or(name)
        };
        match &mut stmt.kind {
            StmtKind::Block(body) => self.block(body),
            StmtKind::If { cond, body, r#else } => {
                self.visit_expr(cond);
                self.block(body);
                if !r#else.is_empty() {
                    self.block(r#else);
                }
            }
            StmtKind::While(cond, body) => {
                self.visit_expr(cond);
                self.block(body);
            }
            StmtKind::For {
                init,
                cond,
                inc,
                body,
            } => self.scoped(|this| {
                this.statement(init, None);
                this.visit_expr(cond);
                this.visit_expr(inc);
                this.block(body);
            }),
            StmtKind::VarDecl(name, _, ty, value) => {
                self.ty(*ty);
                if let Some(value) = value {
                    self.visit_expr(value);
                }
                *name = declared(*name);
                self.bind(*name);
            }
            StmtKind::Fn(f) => {
                f.prototype.name = declared(f.prototype.name);
                self.function(f);
            }
            StmtKind::Prototype(p) => {
                p.name = declared(p.name);
                self.scoped(|this| this.signature(p));
            }
            StmtKind::Struct(def) => {
                def.name = declared(def.name);
                for conformance in &mut def.conformances {
                    *conformance = self.rename(*conformance);
                }
                for implementation in &mut def.conditional {
                    implementation.protocol = self.rename(implementation.protocol);
                }
                self.scoped(|this| {
                    this.generic_params(def.generic_params.as_deref());
                    for member in &def.body {
                        if let StmtKind::Type(_, (name, _), _) = member.kind {
                            this.bind(name);
                        }
                    }
                    for member in &mut def.body {
                        // A struct's fields don't introduce lexical variables in
                        // methods. Associated type declarations do introduce names.
                        if let StmtKind::VarDecl(_, _, ty, value) = &mut member.kind {
                            this.ty(*ty);
                            if let Some(value) = value {
                                this.visit_expr(value);
                            }
                        } else {
                            this.statement(member, None);
                        }
                    }
                    for implementation in &mut def.conditional {
                        this.bounds(&implementation.bounds);
                        for method in &mut implementation.methods {
                            this.statement(method, None);
                        }
                    }
                });
            }
            StmtKind::Protocol(def) => {
                def.name = declared(def.name);
                self.scoped(|this| {
                    for &associated in &def.associated_types {
                        this.bind(associated);
                    }
                    for method in &def.methods {
                        this.scoped(|this| this.signature(method));
                    }
                });
            }
            StmtKind::Type(_, (name, ty), params) => {
                *name = declared(*name);
                self.scoped(|this| {
                    for param in params {
                        this.bind(*param);
                    }
                    this.ty(*ty);
                });
            }
            StmtKind::GlobalDecl(..) => unreachable!("module resolution precedes lowering"),
            _ => walk_stmt_mut(self, stmt),
        }
    }
}

impl AstMut for ModuleNames<'_> {
    fn visit_stmt(&mut self, stmt: &mut Stmt) {
        self.statement(stmt, None);
    }

    fn visit_expr(&mut self, expr: &mut Expr) {
        self.ty(expr.ty);
        match &mut expr.kind {
            ExprKind::Variable(name) | ExprKind::FunctionValue(name) => *name = self.rename(*name),
            ExprKind::Closure(function) => self.function(function),
            ExprKind::ClosureValue { .. } | ExprKind::DropClosure(_) => {
                unreachable!("module resolution precedes closure lowering")
            }
            ExprKind::Call(call) => {
                for ty in call.generic_args.iter().flatten() {
                    self.ty(*ty);
                }
                walk_expr_mut(self, expr);
            }
            ExprKind::StructInstantiation(init) => {
                init.name = self.rename(init.name);
                for ty in init.generic_args.iter().flatten() {
                    self.ty(*ty);
                }
                walk_expr_mut(self, expr);
            }
            ExprKind::Match(m) => {
                self.visit_expr(&mut m.subject);
                for arm in &mut m.arms {
                    self.scoped(|this| {
                        if let Some(binding) = arm.binding {
                            this.bind(binding);
                        }
                        this.visit_expr(&mut arm.value);
                    });
                }
            }
            ExprKind::Coercion { ty, .. } => {
                self.ty(*ty);
                walk_expr_mut(self, expr);
            }
            _ => walk_expr_mut(self, expr),
        }
    }
}
