//! Declaration registration and signature population before expression checking.

use super::{Analyzer, enums};
use errors::{Located, SemanticError};
use std::{cell::RefCell, collections::HashSet, rc::Rc};
use symbols::interner::Symbol;
use syntax::{
    ast::{Prototype, Stmt, StmtKind},
    ty::{
        CompositeType as SyntaxCompositeType, ConvertFunctionType, FunctionType, ProtocolType,
        Type, TypeKind,
    },
};

impl Analyzer {
    pub(super) fn register_scope_names(
        &mut self,
        statements: &[Stmt],
    ) -> Result<(), Vec<Located<SemanticError>>> {
        let mut declarations = HashSet::new();
        for stmt in statements {
            let name = match &stmt.kind {
                StmtKind::Struct(def) => Some(def.name),
                StmtKind::Protocol(def) => Some(def.name),
                StmtKind::Type(_, (name, _), _) => Some(*name),
                StmtKind::Fn(f) => Some(f.borrow().prototype.name),
                _ => None,
            };
            if let Some(name) = name
                && !declarations.insert(name)
            {
                return Err(vec![Located::new(
                    SemanticError::InvalidTypeDeclaration {
                        message: format!("Duplicate declaration of {name}"),
                    },
                    stmt.span,
                )]);
            }
            self.register_names(stmt);
        }
        Ok(())
    }

    pub(super) fn register_names(&mut self, stmt: &Stmt) {
        if let StmtKind::Struct(def) = &stmt.kind {
            let mut cases = HashSet::new();
            for case in &def.cases {
                if !cases.insert(case) || cases.len() > 256 {
                    self.errors.push(Located::new(
                        SemanticError::InvalidTypeDeclaration {
                            message: if cases.len() > 256 {
                                "Enums support at most 256 cases".into()
                            } else {
                                format!("Duplicate case {case}")
                            },
                        },
                        stmt.span,
                    ));
                    break;
                }
            }
        }

        match &stmt.kind {
            StmtKind::Type(_, (name, target), params) => {
                let binding = self.declare_alias(*name, params, *target, None, stmt.span);
                self.symbol_table.add_symbol(*name, binding);
            }
            StmtKind::Prototype(p) => {
                let p = p.borrow();
                let p_ty_rc = Rc::new(p.function_type(None));
                self.symbol_table.add_symbol(
                    p.name,
                    Type::new(self.type_store.add(TypeKind::Function(p_ty_rc)), p.ty.span),
                );
            }
            StmtKind::Fn(f) => {
                let f = f.borrow();
                let fn_ty_rc: Rc<FunctionType> = Rc::new(f.prototype.function_type(None));
                self.symbol_table.add_symbol(
                    f.prototype.name,
                    Type::new(
                        self.type_store.add(TypeKind::Function(fn_ty_rc)),
                        f.prototype.ty.span,
                    ),
                );
            }
            StmtKind::Struct(uncomp_composite_ty) => {
                let composite_type_def: Rc<RefCell<SyntaxCompositeType>> =
                    Rc::new(RefCell::new(uncomp_composite_ty.clone().into()));

                self.symbol_table.add_symbol(
                    uncomp_composite_ty.name,
                    Type::new(
                        self.type_store
                            .add(TypeKind::CompositeDefinition(composite_type_def.clone())),
                        stmt.span,
                    ),
                );
            }
            StmtKind::Protocol(uncomp_protocol) => {
                let mut seen = HashSet::new();
                for name in &uncomp_protocol.associated_types {
                    if !seen.insert(name) {
                        self.errors.push(Located::new(
                            SemanticError::InvalidTypeDeclaration {
                                message: format!("Duplicate associated type {name}"),
                            },
                            stmt.span,
                        ));
                    }
                }
                let protocol_def: Rc<RefCell<ProtocolType>> =
                    Rc::new(RefCell::new(uncomp_protocol.clone().into()));

                self.symbol_table.add_symbol(
                    uncomp_protocol.name,
                    Type::new(
                        self.type_store
                            .add(TypeKind::Protocol(protocol_def.clone())),
                        stmt.span,
                    ),
                );
            }
            _ => (),
        }
    }

    pub(super) fn resolve_signature(
        &mut self,
        prototype: &Prototype,
        resolving: &mut HashSet<Symbol>,
    ) {
        if prototype.is_extern
            && prototype
                .modes
                .iter()
                .any(|mode| *mode != syntax::ast::ParamMode::Borrow)
        {
            self.errors.push(Located::new(
                SemanticError::InvalidPrototype {
                    message: "External functions only support borrowed parameters".into(),
                },
                prototype.ty.span,
            ));
        }
        for (_, ty) in &prototype.args {
            self.resolve_type(ty, &None, resolving);
        }
        self.resolve_type(&prototype.ty, &None, resolving);
    }

    pub(super) fn register_struct_types(&mut self, stmt: &Stmt) {
        let StmtKind::Struct(uncomp_ty) = &stmt.kind else {
            return;
        };
        let ty = self.symbol_table.lookup(&uncomp_ty.name).unwrap();
        let TypeKind::CompositeDefinition(cp) = ty.get_kind(&self.type_store) else {
            return;
        };
        // Register witnesses before resolving signatures, including forward references.
        let cp = cp.clone();
        let alias_scope = uncomp_ty
            .body
            .iter()
            .any(|member| matches!(member.kind, StmtKind::Type(..)))
            .then(|| Rc::new(self.symbol_table.clone()));
        for member in &uncomp_ty.body {
            if let StmtKind::Type(_, (name, target), params) = &member.kind {
                let binding =
                    self.declare_alias(*name, params, *target, Some(cp.clone()), member.span);
                self.aliases.get_mut(&binding.get_id()).unwrap().scope = alias_scope.clone();
                if cp.borrow_mut().types.insert(*name, binding).is_some() {
                    self.errors.push(Located::new(
                        SemanticError::InvalidTypeDeclaration {
                            message: format!("Duplicate associated type {name}"),
                        },
                        member.span,
                    ));
                }
            }
        }
        for conformance in &uncomp_ty.conformances {
            if conformance.as_str() == "Copyable" {
                self.errors.push(Located::new(SemanticError::InvalidTypeDeclaration {
                    message: "Copyable is inferred from stored fields and cannot be declared explicitly".into(),
                }, stmt.span));
                continue;
            }
            if let Some(proto_ty) = self.symbol_table.lookup(conformance) {
                if let TypeKind::Protocol(protocol) = proto_ty.get_kind(&self.type_store).clone() {
                    cp.borrow_mut().conformances.push(protocol);
                } else {
                    self.errors.push(Located::new(
                        SemanticError::NotAProtocol {
                            name: conformance.to_string(),
                        },
                        stmt.span,
                    ));
                }
            } else {
                self.errors.push(Located::new(
                    SemanticError::ProtocolNotFound {
                        name: conformance.to_string(),
                    },
                    stmt.span,
                ));
            }
        }
    }

    // A signature may refer to a struct whose fields have not been resolved
    // yet. Structural constraints must see the entire declaration group.
    pub(super) fn populate_declarations(
        &mut self,
        statements: &[Stmt],
        resolving: &mut HashSet<Symbol>,
    ) -> Result<(), Vec<Located<SemanticError>>> {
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
            StmtKind::Fn(f) => self.resolve_signature(&f.borrow().prototype, resolving),
            StmtKind::Prototype(p) => self.resolve_signature(&p.borrow(), resolving),
            StmtKind::Struct(uncomp_ty) => {
                let Some(TypeKind::CompositeDefinition(cp)) = self
                    .symbol_table
                    .lookup(&uncomp_ty.name)
                    .map(|ty| ty.get_kind(&self.type_store).clone())
                else {
                    self.errors.push(Located::new(
                        SemanticError::Redeclaration {
                            name: uncomp_ty.name.to_string(),
                        },
                        stmt.span,
                    ));
                    return;
                };

                for stmt in &uncomp_ty.body {
                    match &stmt.kind {
                        StmtKind::VarDecl(field_name, is_mut, field_ty, _) => {
                            self.resolve_type(field_ty, &Some(cp.clone()), resolving);
                            if !uncomp_ty.cases.is_empty()
                                && matches!(field_ty.get_kind(&self.type_store), TypeKind::Nil)
                            {
                                self.errors.push(enums::invalid(
                                    field_ty.span,
                                    "Nil cannot be a payload. Declare a case without parentheses",
                                ));
                            }
                            cp.borrow_mut()
                                .fields
                                .push((*field_name, *field_ty, *is_mut));
                        }
                        StmtKind::Fn(f) => {
                            let method = f.borrow();
                            for (_, param) in &method.prototype.args {
                                self.resolve_type(param, &Some(cp.clone()), resolving);
                            }
                            if let Some((name, ty)) = method.prototype.args.first()
                                && name.as_str() == "self"
                                && !matches!(ty.get_kind(&self.type_store), TypeKind::CompositeDefinition(owner) if Rc::ptr_eq(owner,&cp))
                            {
                                self.errors.push(Located::new(
                                    SemanticError::InvalidTypeDeclaration {
                                        message: "Receiver type must match the enclosing struct"
                                            .into(),
                                    },
                                    ty.span,
                                ));
                            }
                            self.resolve_type(&method.prototype.ty, &Some(cp.clone()), resolving);

                            let fn_ty = Rc::new(f.borrow().function_type(Some(cp.clone())));

                            cp.borrow_mut()
                                .methods
                                .push((f.borrow().prototype.name, fn_ty));
                        }
                        StmtKind::Prototype(f) => {
                            self.resolve_type(&f.borrow().ty, &Some(cp.clone()), resolving);

                            let fn_ty = Rc::new(f.borrow().function_type(Some(cp.clone())));

                            cp.borrow_mut().methods.push((f.borrow().name, fn_ty));
                        }
                        StmtKind::Type(_, (name, _), params) => {
                            if params.is_empty() {
                                self.resolve_member_type(&cp, *name, resolving);
                            }
                        }
                        i => unreachable!("{}", i),
                    }
                }
            }
            _ => (),
        }
    }
}
