//! Give top-level module declarations private compiler identities before
//! semantic analysis. Local names, field names and method names stay lexical.

use std::collections::{HashMap, HashSet};

use symbols::interner::Symbol;

use crate::{
    ast::{Expr, ExprKind, GenericBounds, GenericParameter, Prototype, Stmt, StmtKind},
    ty::{Type, TypeId, TypeKind},
    type_provider::TypeStorage,
};

/// A top-level source declaration and whether another module may import it.
pub fn declaration(stmt: &Stmt) -> Option<(Symbol, bool)> {
    match &stmt.kind {
        StmtKind::Struct(def) => Some((def.name, def.is_pub)),
        StmtKind::Protocol(def) => Some((def.name, def.is_pub)),
        StmtKind::Fn(f) => {
            let p = &f.borrow().prototype;
            Some((p.name, p.is_pub))
        }
        StmtKind::Prototype(p) => {
            let p = p.borrow();
            Some((p.name, p.is_pub))
        }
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

    fn push(&mut self) {
        self.shadowed.push(HashSet::new());
    }

    fn pop(&mut self) {
        self.shadowed.pop();
    }

    fn block(&mut self, stmts: &mut [Stmt]) {
        self.push();
        // Local declarations that participate in the block's declaration pass.
        for statement in &*stmts {
            if !matches!(statement.kind, StmtKind::VarDecl(..))
                && let Some((symbol, _)) = declaration(statement)
            {
                self.bind(symbol);
            }
        }
        for stmt in stmts {
            self.statement(stmt, None);
        }
        self.pop();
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
            TypeKind::Array(element) | TypeKind::Access(element, _) => self.type_id(element),
            TypeKind::Tuple(elements) => {
                for element in elements {
                    self.type_id(element);
                }
            }
            TypeKind::Callable(params, result) => {
                for parameter in params {
                    self.type_id(parameter);
                }
                self.type_id(result);
            }
            TypeKind::GenericInstance(base, args) => {
                self.type_id(base);
                for arg in args {
                    self.type_id(arg);
                }
            }
            _ => {}
        }
    }

    fn signature(&mut self, prototype: &Prototype) {
        self.generic_params(prototype.generic_params.as_deref());
        for (_, ty) in &prototype.args {
            self.ty(*ty);
        }
        self.ty(prototype.ty);
    }

    fn statement(&mut self, stmt: &mut Stmt, declarations: Option<&Names>) {
        let declared = |name: Symbol| {
            declarations
                .and_then(|names| names.get(&name))
                .copied()
                .unwrap_or(name)
        };
        match &mut stmt.kind {
            StmtKind::If { cond, body, r#else } => {
                self.expression(cond);
                self.block(body);
                if let Some(otherwise) = r#else {
                    self.statement(otherwise, None);
                }
            }
            StmtKind::Else(body) => self.block(body),
            StmtKind::Return(value) => {
                if let Some(value) = value {
                    self.expression(value);
                }
            }
            StmtKind::While(cond, body) => {
                self.expression(cond);
                self.block(body);
            }
            StmtKind::For {
                init,
                cond,
                inc,
                body,
            } => {
                self.push();
                self.statement(init, None);
                self.expression(cond);
                self.expression(inc);
                self.block(body);
                self.pop();
            }
            StmtKind::Break | StmtKind::Continue => {}
            StmtKind::VarDecl(name, _, ty, value) => {
                self.ty(*ty);
                if let Some(value) = value {
                    self.expression(value);
                }
                *name = declared(*name);
                self.bind(*name);
            }
            StmtKind::Expr(expr) => self.expression(expr),
            StmtKind::Fn(f) => {
                let mut f = f.borrow_mut();
                f.prototype.name = declared(f.prototype.name);
                self.push();
                self.signature(&f.prototype);
                for (arg, _) in &f.prototype.args {
                    self.bind(*arg);
                }
                self.block(&mut f.body);
                self.pop();
            }
            StmtKind::Prototype(p) => {
                let mut p = p.borrow_mut();
                p.name = declared(p.name);
                self.push();
                self.signature(&p);
                self.pop();
            }
            StmtKind::Struct(def) => {
                def.name = declared(def.name);
                for conformance in &mut def.conformances {
                    *conformance = self.rename(*conformance);
                }
                for implementation in &mut def.conditional {
                    implementation.protocol = self.rename(implementation.protocol);
                }
                self.push();
                self.generic_params(def.generic_params.as_deref());
                for member in &def.body {
                    if let StmtKind::Type(_, (name, _), _) = member.kind {
                        self.bind(name);
                    }
                }
                for member in &mut def.body {
                    // A struct's fields don't introduce lexical variables in
                    // methods. Associated type declarations do introduce names.
                    if let StmtKind::VarDecl(_, _, ty, value) = &mut member.kind {
                        self.ty(*ty);
                        if let Some(value) = value {
                            self.expression(value);
                        }
                    } else {
                        self.statement(member, None);
                    }
                }
                for implementation in &mut def.conditional {
                    self.bounds(&implementation.bounds);
                    for method in &mut implementation.methods {
                        self.statement(method, None);
                    }
                }
                self.pop();
            }
            StmtKind::Protocol(def) => {
                def.name = declared(def.name);
                self.push();
                for &associated in &def.associated_types {
                    self.bind(associated);
                }
                for method in &def.methods {
                    self.push();
                    self.signature(&method.borrow());
                    self.pop();
                }
                self.pop();
            }
            StmtKind::Type(_, (name, ty), params) => {
                *name = declared(*name);
                self.push();
                for param in params {
                    self.bind(*param);
                }
                self.ty(*ty);
                self.pop();
            }
            StmtKind::ExternBlock(stmts) => {
                for statement in stmts {
                    self.statement(statement, None);
                }
            }
            StmtKind::GlobalDecl(..) => unreachable!("module resolution precedes lowering"),
        }
    }

    fn expression(&mut self, expr: &mut Expr) {
        self.ty(expr.ty);
        match &mut expr.kind {
            ExprKind::Variable(name) | ExprKind::FunctionValue(name) => *name = self.rename(*name),
            ExprKind::Closure(function) => {
                let mut function = function.borrow_mut();
                self.push();
                self.signature(&function.prototype);
                for (arg, _) in &function.prototype.args {
                    self.bind(*arg);
                }
                self.block(&mut function.body);
                self.pop();
            }
            ExprKind::ClosureValue { .. } | ExprKind::DropClosure(_) => {
                unreachable!("module resolution precedes closure lowering")
            }
            ExprKind::Literal(_) => {}
            ExprKind::Copy(inner) | ExprKind::Access(inner, _) => self.expression(inner),
            ExprKind::Temporary(inner, _, cleanup) => {
                self.expression(inner);
                for expr in cleanup {
                    self.expression(expr);
                }
            }
            ExprKind::Sequence(effects, value) => {
                for effect in effects {
                    self.expression(effect);
                }
                self.expression(value);
            }
            ExprKind::Array(exprs) | ExprKind::Tuple(exprs) => {
                for expr in exprs {
                    self.expression(expr);
                }
            }
            ExprKind::UnaryOp(op) => self.expression(&mut op.rhs),
            ExprKind::BinOp(op) => {
                self.expression(&mut op.lhs);
                self.expression(&mut op.rhs);
            }
            ExprKind::Call(call) => {
                self.expression(&mut call.callee);
                for ty in call.generic_args.iter().flatten() {
                    self.ty(*ty);
                }
                for arg in &mut call.args {
                    self.expression(arg);
                }
            }
            ExprKind::Index(obj, index) => {
                self.expression(obj);
                self.expression(index);
            }
            ExprKind::StructInstantiation(init) => {
                init.name = self.rename(init.name);
                for ty in init.generic_args.iter().flatten() {
                    self.ty(*ty);
                }
                for (_, field) in &mut init.fields {
                    self.expression(field);
                }
            }
            ExprKind::Match(m) => {
                self.expression(&mut m.subject);
                for arm in &mut m.arms {
                    self.push();
                    if let Some(binding) = arm.binding {
                        self.bind(binding);
                    }
                    self.expression(&mut arm.value);
                    self.pop();
                }
            }
            ExprKind::Ternary { cond, then, r#else } => {
                self.expression(cond);
                self.expression(then);
                self.expression(r#else);
            }
            ExprKind::Record(fields) => {
                for (_, value) in fields {
                    self.expression(value);
                }
            }
            ExprKind::Coercion { expr, ty } => {
                self.expression(expr);
                self.ty(*ty);
            }
        }
    }
}
