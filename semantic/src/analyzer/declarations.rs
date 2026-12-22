//! Declaration registration and signature population before expression checking.

use super::{Analyzer, Binding};
use errors::{Diagnostic, SimpleSpan};
use std::{collections::HashSet, rc::Rc};
use symbols::interner::Symbol;
use syntax::{
    ast::{ParamMode, Prototype, Stmt, StmtKind},
    ty::{CompositeId, CompositeType as SyntaxCompositeType, ProtocolType, Type, TypeKind},
};

impl Analyzer {
    pub(super) fn register_scope_names(
        &mut self,
        statements: &[Stmt],
    ) -> Result<(), Vec<Diagnostic>> {
        let mut declarations = HashSet::new();
        for stmt in statements {
            let name = match &stmt.kind {
                StmtKind::Struct(def) => Some(def.name),
                StmtKind::Protocol(def) => Some(def.name),
                StmtKind::Type(_, (name, _), _) => Some(*name),
                StmtKind::Fn(f) => Some(f.prototype.name),
                _ => None,
            };
            if let Some(name) = name
                && !declarations.insert(name)
            {
                return Err(vec![Diagnostic::error(
                    stmt.span,
                    format!("Invalid type declaration: Duplicate declaration of {name}"),
                )]);
            }
            self.register_names(stmt);
        }
        Ok(())
    }

    fn register_function(&mut self, prototype: &Prototype) {
        let fn_ty = Rc::new(prototype.function_type(None));
        self.symbol_table.add_symbol(
            prototype.name,
            Binding::Value(Type::new(
                self.type_store.add(TypeKind::Function(fn_ty)),
                prototype.ty.span,
            )),
        );
    }

    pub(super) fn lookup_struct_def(&self, name: Symbol) -> Option<CompositeId> {
        self.lookup_type(&name)?
            .get_kind(&self.type_store)
            .composite()
    }

    pub(super) fn resolve_protocol(
        &self,
        name: Symbol,
        span: SimpleSpan,
    ) -> Result<Type, Diagnostic> {
        let Some(ty) = self.lookup_type(&name) else {
            return Err(Diagnostic::error(
                span,
                format!("Given protocol was not found: {name}"),
            ));
        };
        if matches!(ty.get_kind(&self.type_store), TypeKind::Protocol(_)) {
            Ok(ty)
        } else {
            Err(Diagnostic::error(
                span,
                format!("Given identifier is not a protocol: {name}"),
            ))
        }
    }

    pub(super) fn register_names(&mut self, stmt: &Stmt) {
        if let StmtKind::Struct(def) = &stmt.kind {
            let mut cases = HashSet::new();
            for case in &def.cases {
                if !cases.insert(case) || cases.len() > 256 {
                    self.push_decl_err(
                        if cases.len() > 256 {
                            "Enums support at most 256 cases".into()
                        } else {
                            format!("Duplicate case {case}")
                        },
                        stmt.span,
                    );
                    break;
                }
            }
        }

        match &stmt.kind {
            StmtKind::Type(_, (name, target), params) => {
                let binding = self.declare_alias(*name, params, *target, None, stmt.span);
                self.symbol_table.add_symbol(*name, Binding::Type(binding));
            }
            StmtKind::Prototype(p) => self.register_function(p),
            StmtKind::Fn(f) => self.register_function(&f.prototype),
            StmtKind::Struct(uncomp_composite_ty) => {
                let cid = self
                    .type_store
                    .add_composite(SyntaxCompositeType::from(uncomp_composite_ty.clone()));
                self.symbol_table.add_symbol(
                    uncomp_composite_ty.name,
                    Binding::Type(Type::new(
                        self.type_store.add(TypeKind::Composite(cid)),
                        stmt.span,
                    )),
                );
            }
            StmtKind::Protocol(uncomp_protocol) => {
                let mut seen = HashSet::new();
                for name in &uncomp_protocol.associated_types {
                    if !seen.insert(name) {
                        self.push_decl_err(format!("Duplicate associated type {name}"), stmt.span);
                    }
                }
                let pid = self
                    .type_store
                    .add_protocol(ProtocolType::from(uncomp_protocol.clone()));
                self.symbol_table.add_symbol(
                    uncomp_protocol.name,
                    Binding::Type(Type::new(
                        self.type_store.add(TypeKind::Protocol(pid)),
                        stmt.span,
                    )),
                );
            }
            _ => (),
        }
    }

    pub(super) fn resolve_signature(
        &mut self,
        prototype: &Prototype,
        owner: Option<CompositeId>,
        resolving: &mut HashSet<Symbol>,
    ) {
        if prototype.is_extern && prototype.params.iter().any(|p| p.mode != ParamMode::Borrow) {
            self.errors.push(Diagnostic::error(
                prototype.ty.span,
                "Invalid prototype: External functions only support borrowed parameters",
            ));
        }
        for param in &prototype.params {
            self.resolve_type(&param.ty, owner, resolving);
        }
        if let Some(cp) = owner
            && let Some(first) = prototype.params.first()
            && first.name.as_str() == "self"
            && !matches!(first.ty.get_kind(&self.type_store), TypeKind::Composite(o) if *o == cp)
        {
            self.push_decl_err(
                "Receiver type must match the enclosing struct",
                first.ty.span,
            );
        }
        self.resolve_type(&prototype.ty, owner, resolving);
    }

    pub(super) fn register_struct_types(&mut self, stmt: &Stmt) {
        let StmtKind::Struct(uncomp_ty) = &stmt.kind else {
            return;
        };
        let Some(cp) = self.lookup_struct_def(uncomp_ty.name) else {
            return;
        };
        // Register witnesses before resolving signatures, including forward references.
        let alias_scope = uncomp_ty
            .body
            .iter()
            .any(|member| matches!(member.kind, StmtKind::Type(..)))
            .then(|| Rc::new(self.symbol_table.clone()));
        for member in &uncomp_ty.body {
            if let StmtKind::Type(_, (name, target), params) = &member.kind {
                let binding = self.declare_alias(*name, params, *target, Some(cp), member.span);
                self.aliases.get_mut(&binding.get_id()).unwrap().scope = alias_scope.clone();
                if self
                    .type_store
                    .composite_mut(cp)
                    .types
                    .insert(*name, binding)
                    .is_some()
                {
                    self.push_decl_err(format!("Duplicate associated type {name}"), member.span);
                }
            }
        }
        for conformance in &uncomp_ty.conformances {
            if conformance.as_str() == "Copyable" {
                self.push_decl_err(
                    "Copyable is inferred from stored fields and cannot be declared explicitly",
                    stmt.span,
                );
                continue;
            }
            match self.resolve_protocol(*conformance, stmt.span) {
                Ok(proto_ty) => {
                    if let TypeKind::Protocol(protocol) = *proto_ty.get_kind(&self.type_store) {
                        self.type_store
                            .composite_mut(cp)
                            .conformances
                            .push(protocol);
                    }
                }
                Err(error) => self.errors.push(error),
            }
        }
    }

    // A signature may refer to a struct whose fields have not been resolved
    // yet. Structural constraints must see the entire declaration group.
    pub(super) fn populate_declarations(
        &mut self,
        statements: &[Stmt],
        resolving: &mut HashSet<Symbol>,
    ) -> Result<(), Vec<Diagnostic>> {
        self.deferred_copy_checks = Some(Vec::new());
        for stmt in statements {
            self.populate_members(stmt, resolving);
        }
        for (parameter, arg, span) in self.deferred_copy_checks.take().unwrap() {
            self.check_copy_bound(parameter, arg, span)
                .map_err(|e| vec![e])?;
        }
        Ok(())
    }

    pub(super) fn populate_members(&mut self, stmt: &Stmt, resolving: &mut HashSet<Symbol>) {
        match &stmt.kind {
            StmtKind::Fn(f) => self.resolve_signature(&f.prototype, None, resolving),
            StmtKind::Prototype(p) => self.resolve_signature(p, None, resolving),
            StmtKind::Struct(uncomp_ty) => {
                let Some(cp) = self.lookup_struct_def(uncomp_ty.name) else {
                    self.errors.push(Diagnostic::error(
                        stmt.span,
                        format!("Redeclaration of variable: {}", uncomp_ty.name),
                    ));
                    return;
                };
                let owner = Some(cp);

                for stmt in &uncomp_ty.body {
                    match &stmt.kind {
                        StmtKind::VarDecl(field_name, is_mut, field_ty, _) => {
                            self.resolve_type(field_ty, owner, resolving);
                            if !uncomp_ty.cases.is_empty()
                                && matches!(field_ty.get_kind(&self.type_store), TypeKind::Nil)
                            {
                                self.errors.push(crate::invalid(
                                    field_ty.span,
                                    "Nil cannot be a payload. Declare a case without parentheses",
                                ));
                            }
                            self.type_store.composite_mut(cp).fields.push((
                                *field_name,
                                *field_ty,
                                *is_mut,
                            ));
                        }
                        StmtKind::Fn(method) => {
                            self.resolve_signature(&method.prototype, owner, resolving);
                            let fn_ty = Rc::new(method.prototype.function_type(owner));
                            self.type_store
                                .composite_mut(cp)
                                .methods
                                .push((method.prototype.name, fn_ty));
                        }
                        StmtKind::Type(_, (name, _), params) => {
                            if params.is_empty() {
                                self.resolve_member_type(cp, *name, resolving);
                            }
                        }
                        i => unreachable!("{i}"),
                    }
                }
            }
            _ => (),
        }
    }
}
