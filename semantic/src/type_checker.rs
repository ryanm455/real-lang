use std::cell::RefCell;
use std::rc::Rc;

use chumsky::error::Simple;
use symbols::interner::Symbol;
use symbols::table::SymbolTable;
use syntax::ast::{BinOp, BinOpExpr, CompositeType, Expr, ExprKind, Function, Prototype, Stmt};
use syntax::ty::{self, ConvertFunctionType, FunctionType, Type};
use syntax::Span;

pub fn check_types(ast: &mut Vec<Stmt>) -> Result<(), Vec<Simple<String>>> {
    let mut checker = TypeChecker::new();
    checker.check(ast).map_err(|e| vec![e])
}

pub struct TypeChecker {
    type_table: SymbolTable<Type>,
}

impl TypeChecker {
    pub fn new() -> Self {
        TypeChecker {
            type_table: SymbolTable::new(),
        }
    }

    pub fn check(&mut self, ast: &mut Vec<Stmt>) -> Result<(), Simple<String>> {
        self.type_table.enter_scope();
        for stmt in ast.iter_mut() {
            self.check_stmt(stmt)?;
        }
        self.type_table.exit_scope();
        Ok(())
    }

    fn check_stmt(&mut self, stmt: &mut Stmt) -> Result<(), Simple<String>> {
        match stmt {
            Stmt::VarDecl(name, _, ty, expr) => {
                let has_expr = expr.is_some();

                let expr = if let Some(expr) = expr {
                    self.check_expr(expr)?;
                    Ok(expr)
                } else {
                    Err(Simple::custom(
                        Span::default(),
                        "Value must be given for a declare statement in this context.",
                    ))
                }?;

                self.check_expr(expr)?;

                let actual_ty = self.type_check_var_decl(&ty, &expr.ty, has_expr)?;
                self.type_table.add_symbol(*name, actual_ty.clone());
            }
            Stmt::ExternBlock(block) => {
                for b in block {
                    self.check_stmt(b)?;
                }
            }
            Stmt::Fn(func) => self.check_function(func)?,
            Stmt::Prototype(prototype) => self.check_prototype(&prototype.borrow())?,
            Stmt::Struct(struct_stmt) => self.check_composite(struct_stmt)?,
            Stmt::Expr(expr) => self.check_expr(expr)?,
            Stmt::Type((name, ty)) => {
                let ty = self.resolve_type(ty)?;
                self.type_table.add_symbol(*name, ty);
            }
            Stmt::If { cond, body, r#else } => {
                self.check_expr(cond)?;
                if cond.ty != Type::Bool {
                    return Err(Simple::custom(
                        Span::default(),
                        "If condition must be a boolean expression.",
                    ));
                }
                self.check(body)?;
                if let Some(els) = r#else {
                    self.check(&mut vec![(*els.clone())])?;
                }
            },
            Stmt::Else(body) => {
                self.check(body)?;
            },
            Stmt::Return(expr) => {
                if let Some(expr) = expr {
                    self.check_expr(expr)?
                }
            }
            Stmt::While(expr, vec) => {
                self.check_expr(expr)?;
                self.check(vec)?;
            }
            Stmt::For {
                init,
                cond,
                inc,
                body,
            } => {
                self.check_stmt(init)?;
                self.check_expr(cond)?;
                self.check_expr(inc)?;
                self.check(body)?;
            }
            Stmt::Break | Stmt::Continue => {}
            _ => unreachable!(),
        }
        Ok(())
    }

    fn check_expr(&mut self, expr: &mut Expr) -> Result<(), Simple<String>> {
        match &mut expr.kind {
            ExprKind::Literal(lit) => {
                expr.ty = lit.literal_type();
                Ok(())
            }
            ExprKind::Variable(name) => {
                expr.ty = self
                    .type_table
                    .lookup(&name)
                    .cloned()
                    .ok_or_else(|| Simple::custom(Span::default(), "Undefined variable"))?;
                Ok(())
            }
            ExprKind::BinOp(BinOpExpr { lhs, op, rhs }) => {
                self.check_expr(lhs)?;
                self.check_expr(rhs)?;
                expr.ty = self.type_check_binop(&lhs.ty, op, &rhs.ty)?.clone();
                Ok(())
            }
            ExprKind::Call(func, args) => {
                expr.ty = self.type_check_call(func, args)?;
                Ok(())
            }
            ExprKind::Access(lhs, field_method) => {
                self.check_expr(lhs)?;

                match &lhs.ty {
                    Type::CompositeInstance(composite) => {
                        if let Some(f) = composite.fields.iter().find(|f| f.0 == *field_method) {
                            expr.ty = f.1.clone();
                            Ok(())
                        } else if let Some(m) =
                            composite.methods.iter().find(|f| f.0 == *field_method)
                        {
                            expr.ty = Type::Function(m.1.clone().into());
                            Ok(())
                        } else {
                            Err(Simple::custom(
                                Span::default(),
                                "Field/method does not exist on composite!",
                            ))
                        }
                    }
                    _ => Err(Simple::custom(
                        Span::default(),
                        "Cannot access a non field or method on a composite type!",
                    )),
                }
            }
            ExprKind::Array(..) => todo!(),
            ExprKind::UnaryOp(..) => todo!(),
            ExprKind::Index(lhs, idx) => {
                self.check_expr(lhs)?;
                self.check_expr(idx)?;

                expr.ty = match &lhs.ty {
                    Type::Array(i) => Rc::try_unwrap(i.clone()).unwrap(),
                    Type::String => Type::Char,
                    _ => todo!(),
                };

                Ok(())
            }
            ExprKind::StructInstantiation(structure, fields) => {
                let composite = match self.type_table.lookup(&structure).ok_or_else(|| {
                    Simple::<String>::custom(
                        Span::default(),
                        "Struct with that name does not exist in scope.",
                    )
                })? {
                    Type::CompositeDefinition(composite) => Ok(composite.clone()),
                    _ => Err(Simple::custom(
                        Span::default(),
                        "Expected struct definition found something else!",
                    )),
                }?;

                for (composite_field, composite_type, has_default) in composite.fields.iter() {
                    let field_expr = match fields.iter_mut().find(|f| *composite_field == f.0) {
                        Some(f) => &mut f.1,
                        None if *has_default => continue,
                        None => {
                            return Err(Simple::custom(
                                Span::default(),
                                "Structure instantiation is missing this field",
                            ))
                        }
                    };

                    self.check_expr(field_expr)?;

                    if field_expr.ty != *composite_type {
                        return Err(Simple::custom(
                            Span::default(),
                            "The field's type is different from the expected type!",
                        ));
                    }
                }

                expr.ty = Type::CompositeInstance(composite.clone());

                Ok(())
            }
            ExprKind::Ternary { .. } | ExprKind::Record(..) => todo!(),
        }
    }

    fn check_prototype_args(&mut self, args: &[(Symbol, Type)]) -> Result<(), Simple<String>> {
        for (name, ty) in args {
            let resolved_type = self.resolve_type(ty)?;
            self.type_table.add_symbol(name.clone(), resolved_type);
        }

        Ok(())

    }

    fn check_prototype(&mut self, prototype: &Prototype) -> Result<(), Simple<String>> {
        self.type_table.add_symbol(
            prototype.name,
            Type::Function(prototype.function_type().into()),
        );

        self.type_table.enter_scope();
        self.check_prototype_args(&prototype.args)?;

        self.type_table.exit_scope();

        Ok(())
    }

    fn check_function(&mut self, func: &Rc<RefCell<Function>>) -> Result<(), Simple<String>> {
        let mut func = func.try_borrow_mut().unwrap();
        self.type_table.add_symbol(
            func.prototype.name,
            Type::Function(func.function_type().into()),
        );

        self.type_table.enter_scope();
        self.check_prototype_args(&func.prototype.args)?;

        for stmt in &mut func.body {
            self.check_stmt(stmt)?;
        }
        self.type_table.exit_scope();

        Ok(())
    }

    fn check_composite(
        &mut self,
        composite: &mut Rc<RefCell<CompositeType>>,
    ) -> Result<(), Simple<String>> {
        let mut composite = composite.try_borrow_mut().unwrap();

        let mut fields = Vec::new();
        let mut methods = Vec::new();

        for body in composite.body.iter_mut() {
            match body {
                Stmt::Type(a) => {
                    self.type_table.add_symbol(a.0, a.1.clone());
                }
                Stmt::VarDecl(name, _, lhs_ty, expr) => {
                    let lhs_ty = self.resolve_type(&lhs_ty)?;

                    let rhs_ty = if let Some(expr) = expr {
                        self.check_expr(expr)?;
                        self.resolve_type(&expr.ty)
                    } else {
                        Ok(Type::Unknown)
                    }?;

                    let ty = self.type_check_var_decl(&lhs_ty, &rhs_ty, expr.is_some())?;

                    let resolved_type = self.resolve_type(&ty)?;
                    if let Type::Unknown = resolved_type {
                        return Err(Simple::custom(
                            Span::default(),
                            "Composite type cannot missing!",
                        ));
                    }
                    fields.push((name.clone(), resolved_type, expr.is_some()));
                }
                Stmt::Fn(m) => {
                    methods.push(m.clone());
                }
                _ => unreachable!(),
            }
        }

        let mut method_ty: Vec<(Symbol, Rc<FunctionType>)> = Vec::new();
        for method in methods.iter() {
            let method = method.borrow();
            method_ty.push((method.prototype.name, method.function_type().into()));
        }

        let record_type: Rc<ty::CompositeType> = ty::CompositeType {
            name: composite.name,
            fields,
            methods: method_ty,
            parent: None, // in future
        }
        .into();

        self.type_table.add_symbol(
            composite.name.clone(),
            Type::CompositeDefinition(record_type.clone()),
        );

        self.type_table.add_symbol(
            Symbol::intern("Self"),
            Type::CompositeDefinition(record_type),
        );

        for method in methods.iter() {
            self.check_function(method)?;
        }
        Ok(())
    }

    fn resolve_type(&self, ty: &Type) -> Result<Type, Simple<String>> {
        match ty {
            Type::Named(name) => {
                let resolved = self
                    .type_table
                    .lookup(name)
                    .cloned()
                    .ok_or_else(|| Simple::custom(Span::default(), "Undefined type alias"))?;

                match resolved {
                    // it will always be an instance
                    Type::CompositeDefinition(composite) => Ok(Type::CompositeInstance(composite)),
                    res => Ok(res),
                }
            }
            Type::Array(elem_type) => {
                let resolved_elem_type = self.resolve_type(elem_type)?;
                Ok(Type::Array(resolved_elem_type.into()))
            }
            Type::CompositeDefinition(_) => todo!(),
            Type::Invalid => todo!(),
            _ => Ok(ty.clone()),
        }
    }

    fn type_check_var_decl(
        &self,
        lhs: &Type,
        rhs: &Type,
        has_expr: bool,
    ) -> Result<Type, Simple<String>> {
        let lhs = self.resolve_type(lhs)?;
        let rhs = self.resolve_type(rhs)?;

        if has_expr {
            if lhs == Type::Unknown {
                return Ok(rhs);
            }

            if lhs != rhs {
                println!("{:?} {:?}", lhs, rhs);
                return Err(Simple::custom(
                    Span::default(),
                    "Type mismatch between declared and rhs.",
                ));
            }

            Ok(lhs)
        } else {
            if lhs == Type::Unknown && rhs == Type::Unknown {
                Err(Simple::custom(
                    Span::default(),
                    "You must give a value or give a type.",
                ))
            } else {
                Ok(lhs.or(&rhs).clone())
            }
        }
    }

    fn type_check_binop<'a>(
        &self,
        left: &'a Type,
        op: &BinOp,
        right: &Type,
    ) -> Result<&'a Type, Simple<String>> {
        if left == right {
            Ok(left)
        } else {
            Err(Simple::custom(
                Span::default(),
                format!(
                    "Type mismatch in binary operation: {:?} {} {:?}",
                    left, op, right
                ),
            ))
        }
    }

    fn type_check_call(
        &mut self,
        func: &mut Expr,
        args: &mut [Expr],
    ) -> Result<Type, Simple<String>> {
        self.check_expr(func)?;
        for arg in args.iter_mut() {
            self.check_expr(arg)?;
        }

        if let Type::Function(ty) = &func.ty {
            Ok((*ty).return_type.clone())
        } else {
            Err(Simple::custom(
                Span::default(),
                "Cannot call something that is not a function/method",
            ))
        }
    }
}
