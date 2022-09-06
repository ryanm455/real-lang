use core::panic;
use std::{borrow::Borrow, cmp::max, fs};

use syntax::{BinaryOp, Expr, Span, Spanned, TopLevelExpr, Type, Value};

use inkwell::{
    basic_block::BasicBlock,
    builder::Builder,
    context::Context,
    module::Module,
    passes::PassManager,
    types::{BasicMetadataTypeEnum, BasicType, BasicTypeEnum},
    values::{AnyValue, BasicMetadataValueEnum, BasicValueEnum, FunctionValue, PointerValue},
    AddressSpace, FloatPredicate, IntPredicate,
};

use crate::{module_store::ModuleStore, scope::Scope};

#[derive(Clone)]
pub enum ExportedValue {
    Fn(String),
    Var(String),
}

pub struct Compiler<'a, 'c> {
    pub context: &'c Context,
    pub module: &'a Module<'c>,
    pub builder: &'a Builder<'c>,
    pub fpm: &'a PassManager<FunctionValue<'c>>,
    pub module_store: ModuleStore,

    scope: Scope<'c>,
}

#[derive(Debug, Clone)]
pub struct ExprContext<'c> {
    size: Option<Spanned<Expr>>,
    r#type: Option<BasicTypeEnum<'c>>,
    if_cont: Option<BasicBlock<'c>>,
    break_bb: Option<BasicBlock<'c>>,
    cont_bb: Option<BasicBlock<'c>>,
}

pub struct Error {
    pub span: Span,
    pub msg: String,
}

impl<'a, 'c> Compiler<'a, 'c> {
    fn is_expr_present(
        &self,
        expr: &Option<BasicValueEnum<'c>>,
        span: &Span,
    ) -> Result<BasicValueEnum<'c>, Error> {
        expr.and_then(|e| Some(Ok(e))).unwrap_or(Err(Error {
            msg: "Expression does not return a value.".to_string(),
            span: span.clone(),
        }))
    }

    fn create_entry_alloca(&self, name: &str, ty: &dyn BasicType<'c>) -> PointerValue<'c> {
        let builder = self.context.create_builder();

        let entry = self.scope.fn_value().get_first_basic_block().unwrap();

        match entry.get_first_instruction() {
            Some(first_instr) => builder.position_before(&first_instr),
            _ => builder.position_at_end(entry),
        }

        builder.build_alloca(ty.as_basic_type_enum(), name)
    }

    pub fn compile(
        &mut self,
        expr: &TopLevelExpr,
        span: &Span,
        from_func_expr: bool,
        is_root_module: bool,
    ) -> Result<Option<FunctionValue<'c>>, Error> {
        match expr {
            TopLevelExpr::Let(name, val, r#type, is_pub) => {
                let val = match val {
                    Value::Str(i) => BasicValueEnum::PointerValue(
                        self.builder
                            .build_global_string_ptr(&i, &name)
                            .as_pointer_value(),
                    ),
                    i => self.compile_value(&i),
                };

                let ty = r#type
                    .as_ref()
                    .and_then(|ty| Some(self.compile_type(ty)))
                    .unwrap_or(val.get_type());

                if r#type.is_some() && val.get_type() != ty {
                    return Err(Error {
                        msg: "Failed to declare variable due to type mismatch!".to_string(),
                        span: span.clone(),
                    });
                }

                let global = self
                    .module
                    .add_global(ty, Some(AddressSpace::Global), &name);

                global.set_initializer(&val);

                self.scope
                    .add_global_variable(name.to_owned(), global.as_pointer_value());

                if *is_pub {
                    self.module_store
                        .add_export(
                            name.to_string(),
                            ExportedValue::Var(global.get_name().to_str().unwrap().to_string()),
                        )
                        .or_else(|msg| Err(Error { msg, span: span.clone() }))?;
                }

                Ok(None)
            }
            TopLevelExpr::Prototype {
                fn_name,
                args,
                ty,
                is_extern,
                is_pub,
            } => {
                let (variadic, vari_span) = args
                    .last()
                    .and_then(|arg| {
                        Some((
                            match arg.1 .0 {
                                Type::Variadic(_) => true,
                                _ => false,
                            },
                            Some(&arg.1 .1),
                        ))
                    })
                    .unwrap_or((false, None));
                let args_types = args
                    .iter()
                    .map(|(_, e)| self.compile_type(&e.0).into())
                    .collect::<Vec<BasicMetadataTypeEnum>>();

                if variadic && (from_func_expr || !is_extern) {
                    return Err(Error {
                        msg: "Var args are not permitted in this context.".to_string(),
                        span: (*vari_span.unwrap()).clone(),
                    });
                }

                let fn_ty = if let Some(ty) = ty {
                    self.compile_type(&ty.0)
                        .fn_type(args_types.as_slice(), variadic)
                } else {
                    self.context
                        .void_type()
                        .fn_type(args_types.as_slice(), variadic)
                };

                let r#fn = self.scope.add_function(
                    &self.module,
                    &fn_name,
                    fn_ty,
                    *is_extern,
                    is_root_module,
                    &span,
                )?;

                if *is_pub {
                    self.module_store
                        .add_export(
                            fn_name.to_string(),
                            ExportedValue::Fn(self.scope.get_mangled_fn_name(&fn_name)),
                        )
                        .or_else(|msg| {
                            Err(Error {
                                msg,
                                span: span.clone(),
                            })
                        })?;
                }

                Ok(Some(r#fn))
            }
            TopLevelExpr::Fn { proto, body } => {
                let func = self
                    .compile(&proto.0, &proto.1, true, is_root_module)?
                    .unwrap();

                let entry = self.context.append_basic_block(func, "entry");

                self.builder.position_at_end(entry);

                let args = match &proto.0 {
                    TopLevelExpr::Prototype { args, .. } => args,
                    _ => panic!(),
                };

                for (i, arg) in func.get_param_iter().enumerate() {
                    let alloca = self.create_entry_alloca("arg", &arg.get_type());

                    self.builder.build_store(alloca, arg);

                    self.scope.add_variable(args[i].0 .0.to_owned(), alloca);
                }

                self.compile_expr(&body, None)?;

                for block in func.get_basic_blocks() {
                    if block.get_terminator().is_none() {
                        if func.get_type().get_return_type().is_none() {
                            self.builder.build_return(None);
                        } else {
                            return Err(Error { msg: "Could not declare function as a return statement was missing when required.".to_string(), span: span.clone() });
                        }
                    }
                }

                if func.verify(true) {
                    self.fpm.run_on(&func);

                    Ok(None)
                } else {
                    fs::write("err.ll", func.print_to_string().to_string()).unwrap();

                    Err(Error {
                        msg: "Failed to generate function... See err.ll for IR code.".to_string(),
                        span: span.clone(),
                    })
                }
            }
            TopLevelExpr::Import(_, _) => todo!(),
        }
    }

    fn compile_value(&self, val: &Value) -> BasicValueEnum<'c> {
        match val {
            Value::Str(i) => BasicValueEnum::PointerValue(
                self.builder
                    .build_global_string_ptr(i, "str")
                    .as_pointer_value(),
            ),
            Value::Int(i) => BasicValueEnum::IntValue(self.context.i64_type().const_int(*i, false)),
            Value::Float(i) => BasicValueEnum::FloatValue(self.context.f64_type().const_float(*i)),
            Value::Bool(i) => {
                BasicValueEnum::IntValue(self.context.bool_type().const_int(*i as u64, false))
            }
            Value::Char(i) => {
                BasicValueEnum::IntValue(self.context.i8_type().const_int(*i as u64, false))
            }
        }
    }

    fn compile_type(&self, r#type: &Type) -> BasicTypeEnum<'c> {
        match r#type {
            Type::Str => {
                BasicTypeEnum::PointerType(self.context.i8_type().ptr_type(AddressSpace::Generic))
            }
            Type::Int => BasicTypeEnum::IntType(self.context.i64_type()),
            Type::Float => BasicTypeEnum::FloatType(self.context.f64_type()),
            Type::Bool => BasicTypeEnum::IntType(self.context.bool_type()),
            Type::Char => BasicTypeEnum::IntType(self.context.i8_type()),
            Type::Array(t, _) => {
                BasicTypeEnum::PointerType(self.compile_type(&t.0).ptr_type(AddressSpace::Generic))
            }
            Type::Ptr(t) => {
                BasicTypeEnum::PointerType(self.compile_type(&t.0).ptr_type(AddressSpace::Generic))
            }
            Type::Variadic(t) => self.compile_type(&t.0),
        }
    }

    fn compile_expr(
        &mut self,
        (expr, span): &Spanned<Expr>,
        ctx: Option<ExprContext<'c>>,
    ) -> Result<Option<BasicValueEnum<'c>>, Error> {
        match expr {
            Expr::Value(i) => Ok(Some(self.compile_value(i))),
            Expr::Var(i) => Ok(Some(
                self.builder
                    .build_load(self.scope.get_variable(i, &span)?, i.as_str()),
            )),
            Expr::Array(arr) => {
                let mut r#type: Option<BasicTypeEnum> = ctx.as_ref().and_then(|c| c.r#type);
                let expr_arr = arr
                    .iter()
                    .map(|exp| {
                        let expr = self.compile_expr(&exp, None)?;
                        let expr = self.is_expr_present(&expr, &exp.1)?;

                        if r#type.is_some() && expr.get_type() != r#type.unwrap() {
                            panic!("Type miss match on array!");
                        } else {
                            r#type = Some(expr.get_type());
                        }

                        Ok(expr)
                    })
                    .collect::<Result<Vec<BasicValueEnum>, Error>>()?;

                let arr_size = if let Some(s) = ctx.as_ref().and_then(|c| c.size.as_ref()) {
                    let e = self.compile_expr(&s, None)?;
                    self.is_expr_present(&e, &s.1)?.into_int_value()
                } else {
                    self.context
                        .i64_type()
                        .const_int(max(1, expr_arr.len() as u64), false)
                };

                let arr = if let Some(ty) = r#type {
                    Ok(self.builder.build_array_alloca(ty, arr_size, "arr"))
                } else {
                    Err(Error {
                        msg: "Array type could not be determined.".to_string(),
                        span: span.clone(),
                    })
                }?;

                unsafe {
                    for (idx, val) in expr_arr.iter().enumerate() {
                        let elm_ptr = self.builder.build_in_bounds_gep(
                            arr,
                            &[self.context.i32_type().const_int(idx as u64, false)],
                            "gep",
                        );
                        self.builder.build_store(elm_ptr, *val);
                    }
                }

                Ok(Some(BasicValueEnum::PointerValue(arr)))
            }
            Expr::Let(name, rhs, r#type) => {
                fn traverse_type_arr(
                    r#type: &Type,
                ) -> Option<(&Box<Spanned<Type>>, &Option<Spanned<Expr>>)> {
                    match r#type {
                        Type::Array(ty, size) => Some((ty, size)),
                        Type::Ptr(t) => traverse_type_arr(&t.0),
                        _ => None,
                    }
                }

                let ctx = r#type.as_ref().and_then(|r#type| {
                    traverse_type_arr(&r#type.0).and_then(|(ty, size)| {
                        Some(ExprContext {
                            size: size.clone(),
                            r#type: Some(self.compile_type(&ty.0)),
                            if_cont: None,
                            break_bb: None,
                            cont_bb: None,
                        })
                    })
                });

                let init_val = self.compile_expr(&*rhs, ctx)?;
                let init_val = self.is_expr_present(&init_val, &rhs.1)?;

                if r#type.is_some()
                    && self.compile_type(&(*r#type).as_ref().unwrap().0) != init_val.get_type()
                {
                    return Err(Error {
                        msg: "Failed to declare variable due to type mismatch!".to_string(),
                        span: span.clone(),
                    });
                }

                let alloca = self.create_entry_alloca(&name.0, &init_val.get_type());

                self.builder.build_store(alloca, init_val);

                self.scope.add_variable(name.0.to_string(), alloca);

                Ok(None)
            }
            Expr::Neg(exp_val) => {
                let exp = self.compile_expr(&*exp_val, None)?;
                let exp = self.is_expr_present(&exp, &exp_val.1)?;

                match exp {
                    BasicValueEnum::FloatValue(i) => Ok(Some(BasicValueEnum::FloatValue(
                        self.builder.build_float_neg(i, "neg"),
                    ))),
                    BasicValueEnum::IntValue(i) => Ok(Some(BasicValueEnum::IntValue(
                        self.builder.build_int_neg(i, "neg"),
                    ))),
                    _ => Err(Error {
                        msg: "Cannot negate a non-numeric value!".to_string(),
                        span: span.clone(),
                    }),
                }
            }
            Expr::BinaryOp(lhs_val, op, rhs_val) => {
                let lhs = self.compile_expr(&*lhs_val, None)?;
                let lhs = self.is_expr_present(&lhs, &lhs_val.1)?;
                let rhs = self.compile_expr(&*rhs_val, None)?;
                let rhs = self.is_expr_present(&rhs, &rhs_val.1)?;

                if lhs.get_type() != rhs.get_type() {
                    return Err(Error {
                        msg: "LHS and RHS types must be the same!".to_string(),
                        span: span.clone(),
                    });
                }

                Ok(Some(match lhs {
                    BasicValueEnum::FloatValue(lhs) => {
                        match op {
                            BinaryOp::Add => BasicValueEnum::FloatValue(
                                self.builder
                                    .build_float_add(lhs, rhs.into_float_value(), "tmpadd"),
                            ),
                            BinaryOp::Sub => BasicValueEnum::FloatValue(
                                self.builder
                                    .build_float_sub(lhs, rhs.into_float_value(), "tmpsub"),
                            ),
                            BinaryOp::Mul => BasicValueEnum::FloatValue(
                                self.builder
                                    .build_float_mul(lhs, rhs.into_float_value(), "tmpmul"),
                            ),
                            BinaryOp::Div => BasicValueEnum::FloatValue(
                                self.builder
                                    .build_float_div(lhs, rhs.into_float_value(), "tmpdiv"),
                            ),
                            BinaryOp::EQ => BasicValueEnum::IntValue({
                                self.builder.build_float_compare(
                                    FloatPredicate::OEQ,
                                    rhs.into_float_value(),
                                    lhs,
                                    "tmpcmp",
                                )
                            }),
                            BinaryOp::NE => BasicValueEnum::IntValue({
                                self.builder.build_float_compare(
                                    FloatPredicate::ONE,
                                    rhs.into_float_value(),
                                    lhs,
                                    "tmpcmp",
                                )
                            }),
                            BinaryOp::GT => BasicValueEnum::IntValue({
                                self.builder.build_float_compare(
                                    FloatPredicate::OGT,
                                    lhs,
                                    rhs.into_float_value(),
                                    "tmpcmp",
                                )
                            }),
                            BinaryOp::LT => BasicValueEnum::IntValue({
                                self.builder.build_float_compare(
                                    FloatPredicate::OLT,
                                    lhs,
                                    rhs.into_float_value(),
                                    "tmpcmp",
                                )
                            }),
                            BinaryOp::GE => BasicValueEnum::IntValue({
                                self.builder.build_float_compare(
                                    FloatPredicate::OGE,
                                    lhs,
                                    rhs.into_float_value(),
                                    "tmpcmp",
                                )
                            }),
                            BinaryOp::LE => BasicValueEnum::IntValue({
                                self.builder.build_float_compare(
                                    FloatPredicate::OLE,
                                    lhs,
                                    rhs.into_float_value(),
                                    "tmpcmp",
                                )
                            }),
                            BinaryOp::And => todo!(),
                            BinaryOp::Or => todo!(),
                        }
                    }
                    BasicValueEnum::IntValue(lhs) => match op {
                        BinaryOp::Add => BasicValueEnum::IntValue(self.builder.build_int_add(
                            lhs,
                            rhs.into_int_value(),
                            "tmpadd",
                        )),
                        BinaryOp::Sub => BasicValueEnum::IntValue(self.builder.build_int_sub(
                            lhs,
                            rhs.into_int_value(),
                            "tmpsub",
                        )),
                        BinaryOp::Mul => BasicValueEnum::IntValue(self.builder.build_int_mul(
                            lhs,
                            rhs.into_int_value(),
                            "tmpmul",
                        )),
                        BinaryOp::Div => BasicValueEnum::IntValue(
                            self.builder
                                .build_int_signed_div(lhs, rhs.into_int_value(), "tmpdiv"),
                        ),
                        BinaryOp::EQ => BasicValueEnum::IntValue({
                            self.builder.build_int_compare(
                                IntPredicate::EQ,
                                rhs.into_int_value(),
                                lhs,
                                "tmpcmp",
                            )
                        }),
                        BinaryOp::NE => BasicValueEnum::IntValue({
                            self.builder.build_int_compare(
                                IntPredicate::NE,
                                lhs,
                                rhs.into_int_value(),
                                "tmpcmp",
                            )
                        }),
                        BinaryOp::GT => BasicValueEnum::IntValue({
                            self.builder.build_int_compare(
                                IntPredicate::SGT,
                                lhs,
                                rhs.into_int_value(),
                                "tmpcmp",
                            )
                        }),
                        BinaryOp::LT => BasicValueEnum::IntValue({
                            self.builder.build_int_compare(
                                IntPredicate::SLT,
                                lhs,
                                rhs.into_int_value(),
                                "tmpcmp",
                            )
                        }),
                        BinaryOp::GE => BasicValueEnum::IntValue({
                            self.builder.build_int_compare(
                                IntPredicate::SGE,
                                lhs,
                                rhs.into_int_value(),
                                "tmpcmp",
                            )
                        }),
                        BinaryOp::LE => BasicValueEnum::IntValue({
                            self.builder.build_int_compare(
                                IntPredicate::SLE,
                                lhs,
                                rhs.into_int_value(),
                                "tmpcmp",
                            )
                        }),
                        BinaryOp::And => BasicValueEnum::IntValue({
                            self.builder.build_and(lhs, rhs.into_int_value(), "and")
                        }),
                        BinaryOp::Or => BasicValueEnum::IntValue({
                            self.builder.build_or(lhs, rhs.into_int_value(), "or")
                        }),
                    },
                    _ => panic!("Comparison types must be numeric!"),
                }))
            }
            Expr::FnCall(callee, args) => {
                if let Some(fun) = self.scope.get_function(&self.module, &callee) {
                    let is_var_arg = fun.get_type().is_var_arg();
                    let params = fun.get_params();

                    if !is_var_arg && params.len() != args.len() {
                        return Err(Error {
                            msg: format!(
                                "Parameter number mismatch expected {}, saw {}",
                                params.len(),
                                args.len()
                            ),
                            span: span.clone(),
                        });
                    }

                    let get_param = |idx: usize| (!is_var_arg).then(|| params[idx]);

                    let argsv = args
                        .iter()
                        .enumerate()
                        .map(|(idx, fn_arg)| {
                            let comp = self.compile_expr(
                                fn_arg,
                                Some(ExprContext {
                                    size: None,
                                    r#type: get_param(idx).and_then(|p| {
                                        p.is_pointer_value().then(|| {
                                            params[idx]
                                                .get_type()
                                                .into_pointer_type()
                                                .get_element_type()
                                                .try_into()
                                                .unwrap()
                                        })
                                    }),
                                    if_cont: None,
                                    break_bb: None,
                                    cont_bb: None,
                                }),
                            )?;

                            let comp = self.is_expr_present(&comp, &fn_arg.1)?;

                            if !is_var_arg && comp.get_type() != params[idx].get_type() {
                                return Err(Error {
                                    msg: "Parameter type mismatch.".to_string(),
                                    span: fn_arg.1.clone(),
                                });
                            }

                            Ok(comp.try_into().unwrap())
                        })
                        .collect::<Result<Vec<BasicMetadataValueEnum>, Error>>()?;

                    Ok(self
                        .builder
                        .build_call(fun, argsv.as_slice(), "tmp")
                        .try_as_basic_value()
                        .left())
                } else {
                    Err(Error {
                        msg: "Cannot call an unknown function.".to_string(),
                        span: span.clone(),
                    })
                }
            }
            Expr::Block(body) => {
                for e in body {
                    self.compile_expr(
                        e,
                        Some(ExprContext {
                            break_bb: ctx.as_ref().and_then(|ctx| ctx.break_bb),
                            cont_bb: ctx.as_ref().and_then(|ctx| ctx.cont_bb),
                            size: None,
                            r#type: None,
                            if_cont: None,
                        }),
                    )?;
                }

                Ok(None)
            }
            Expr::If {
                cond: con,
                body,
                r#else,
            } => {
                let parent = self.scope.fn_value();
                let cond = self.compile_expr(con, None)?;
                let cond = self.is_expr_present(&cond, &con.1)?;

                let then_bb = self.context.append_basic_block(parent, "then");
                let else_bb = self.context.append_basic_block(parent, "else");
                let cont_bb = ctx
                    .as_ref()
                    .and_then(|c| c.if_cont)
                    .unwrap_or_else(|| self.context.append_basic_block(parent, "ifcont"));

                self.builder
                    .build_conditional_branch(cond.into_int_value(), then_bb, else_bb);
                self.builder.position_at_end(then_bb);

                self.compile_expr(
                    body,
                    Some(ExprContext {
                        if_cont: None,
                        size: None,
                        r#type: None,
                        break_bb: ctx.as_ref().and_then(|ctx| ctx.break_bb),
                        cont_bb: ctx.as_ref().and_then(|ctx| ctx.cont_bb),
                    }),
                )?;

                if then_bb.get_terminator().is_none() {
                    self.builder.build_unconditional_branch(cont_bb);
                }
                self.builder.position_at_end(else_bb);

                if let Some(e) = r#else {
                    self.compile_expr(
                        e,
                        Some(ExprContext {
                            if_cont: Some(cont_bb),
                            size: None,
                            r#type: None,
                            break_bb: ctx.as_ref().and_then(|ctx| ctx.break_bb),
                            cont_bb: ctx.as_ref().and_then(|ctx| ctx.cont_bb),
                        }),
                    )?;
                }

                if else_bb.get_terminator().is_none() {
                    self.builder.build_unconditional_branch(cont_bb);
                }

                self.builder.position_at_end(cont_bb);

                Ok(None)
            }
            Expr::Else(body) => {
                self.compile_expr(body, ctx)?;
                Ok(None)
            }
            Expr::Return(exp) => {
                if let Some(e) = exp.borrow() {
                    let comp = self.compile_expr(
                        &e,
                        Some(ExprContext {
                            size: None,
                            if_cont: None,
                            break_bb: None,
                            cont_bb: None,
                            r#type: self.scope.fn_value().get_type().get_return_type().and_then(
                                // TODO check
                                |ret| {
                                    if ret.is_pointer_type() {
                                        Some(
                                            ret.into_pointer_type()
                                                .get_element_type()
                                                .try_into()
                                                .unwrap(),
                                        )
                                    } else {
                                        None
                                    }
                                },
                            ),
                        }),
                    )?;
                    let comp = self.is_expr_present(&comp, &e.1)?;

                    if let Some(ret_ty) = self.scope.fn_value().get_type().get_return_type() {
                        if ret_ty != comp.get_type() {
                            return Err(Error {
                                msg: "Return type mismatch.".to_string(),
                                span: span.clone(),
                            });
                        }
                    } else {
                        return Err(Error {
                            msg: "Attempted return when function return type not specified!"
                                .to_string(),
                            span: span.clone(),
                        });
                    }

                    self.builder.build_return(Some(&comp));
                } else {
                    self.builder.build_return(None);
                }
                Ok(None)
            }
            Expr::Ptr(exp) => {
                let ptr = self.compile_expr(exp, ctx)?;
                let ptr = self.is_expr_present(&ptr, &exp.1)?;

                Ok(Some(
                    self.builder.build_load(ptr.into_pointer_value(), "ptr"),
                ))
            }
            Expr::Ref(exp) => {
                let var: PointerValue = if let Expr::Var(i) = &exp.0 {
                    self.scope.get_variable(i, &span)
                } else {
                    let val = self.compile_expr(exp, ctx)?;
                    let val = self.is_expr_present(&val, &exp.1)?;

                    let ptr = self.create_entry_alloca("toref", &val.get_type());

                    self.builder.build_store(ptr, val);

                    Ok(ptr)
                }?;

                Ok(Some(BasicValueEnum::PointerValue(var)))
            }
            Expr::Idx(arr_val, idx_val) => {
                let arr = self.compile_expr(arr_val, None)?;
                let arr = self
                    .is_expr_present(&arr, &arr_val.1)?
                    .into_pointer_value();

                let idx = self.compile_expr(idx_val, None)?;
                let idx = self
                    .is_expr_present(&idx, &idx_val.1)?
                    .into_int_value();

                unsafe {
                    let ptr = self.builder.build_in_bounds_gep(arr, &[idx], "gep");

                    Ok(Some(self.builder.build_load(ptr, "idx")))
                }
            }
            Expr::While(con, body) => {
                let parent = self.scope.fn_value();

                let cond_bb = self.context.append_basic_block(parent, "cond");
                let loop_bb = self.context.append_basic_block(parent, "loopbody");
                let after_bb = self.context.append_basic_block(parent, "loopafter");

                self.builder.build_unconditional_branch(cond_bb);
                self.builder.position_at_end(cond_bb);

                let cond = self.compile_expr(con, None)?;
                let cond = self.is_expr_present(&cond, &con.1)?;

                self.builder
                    .build_conditional_branch(cond.into_int_value(), loop_bb, after_bb);

                self.builder.position_at_end(loop_bb);

                self.compile_expr(
                    body,
                    Some(ExprContext {
                        size: None,
                        r#type: None,
                        if_cont: None,
                        break_bb: Some(after_bb),
                        cont_bb: Some(cond_bb),
                    }),
                )?;

                self.builder.build_unconditional_branch(cond_bb);

                self.builder.position_at_end(after_bb);

                Ok(None)
            }
            Expr::For {
                init,
                cond: con,
                inc,
                body,
            } => {
                let parent = self.scope.fn_value();

                let cond_bb = self.context.append_basic_block(parent, "cond");
                let loop_bb = self.context.append_basic_block(parent, "loopbody");
                let after_bb = self.context.append_basic_block(parent, "loopafter");

                self.compile_expr(init, None)?;

                self.builder.build_unconditional_branch(cond_bb);
                self.builder.position_at_end(cond_bb);

                let cond = self.compile_expr(con, None)?;
                let cond = self.is_expr_present(&cond, &con.1)?;

                self.builder
                    .build_conditional_branch(cond.into_int_value(), loop_bb, after_bb);

                self.builder.position_at_end(loop_bb);

                self.compile_expr(
                    body,
                    Some(ExprContext {
                        size: None,
                        r#type: None,
                        if_cont: None,
                        break_bb: Some(after_bb),
                        cont_bb: Some(cond_bb),
                    }),
                )?;

                self.compile_expr(inc, None)?;

                self.builder.build_unconditional_branch(cond_bb);

                self.builder.position_at_end(after_bb);

                Ok(None)
            }
            Expr::Break => {
                if let Some(bb) = ctx.and_then(|ctx| ctx.break_bb) {
                    self.builder.build_unconditional_branch(bb);
                    Ok(None)
                } else {
                    Err(Error {
                        msg: "Break not permitted in this context".to_string(),
                        span: span.clone(),
                    })
                }
            }
            Expr::Continue => {
                if let Some(bb) = ctx.and_then(|ctx| ctx.cont_bb) {
                    self.builder.build_unconditional_branch(bb);
                    Ok(None)
                } else {
                    Err(Error {
                        msg: "Continue not permitted in this context".to_string(),
                        span: span.clone(),
                    })
                }
            }
            Expr::Assign(var, val) => {
                let exp = self.compile_expr(val, None)?;
                let exp = self.is_expr_present(&exp, &val.1)?;

                let var = match &var.0 {
                    Expr::Var(v) => self.scope.get_variable(v, &var.1),
                    Expr::Dot(r#as, rhs) => Ok(self
                        .module_store
                        .traverse_variable(&self.module, &r#as.0, &rhs.0)
                        .or_else(|msg| {
                            Err(Error {
                                msg,
                                span: span.clone(),
                            })
                        })?
                        .as_pointer_value()),
                    Expr::Ptr(i) => {
                        let ptr = self.compile_expr(i, None)?;
                        let ptr = self.is_expr_present(&ptr, &var.1)?;

                        Ok(ptr.into_pointer_value())
                    }
                    Expr::Idx(arr_val, idx_val) => {
                        let arr = self.compile_expr(arr_val, None)?;
                        let arr = self
                            .is_expr_present(&arr, &arr_val.1)?
                            .into_pointer_value();
                        let idx = self.compile_expr(idx_val, None)?;
                        let idx = self
                            .is_expr_present(&idx, &idx_val.1)?
                            .into_int_value();

                        unsafe { Ok(self.builder.build_in_bounds_gep(arr, &[idx], "gep")) }
                    }
                    _ => Err(Error {
                        msg: "Invalid LHS".to_string(),
                        span: var.1.clone(),
                    }),
                }?;

                self.builder.build_store(var, exp);
                Ok(None)
            }
            Expr::Dot(r#as, rhs) => match &rhs.0 {
                Expr::FnCall(_, _) => {
                    let r#fn = self
                        .module_store
                        .traverse_fn(&r#as.0, &rhs.0)
                        .or_else(|msg| {
                            Err(Error {
                                msg,
                                span: span.clone(),
                            })
                        })?;

                    self.compile_expr(&(r#fn, rhs.1.clone()), None)
                }
                Expr::Var(_) => {
                    let var = self
                        .module_store
                        .traverse_variable(&self.module, &r#as.0, &rhs.0)
                        .or_else(|msg| {
                            Err(Error {
                                msg,
                                span: span.clone(),
                            })
                        })?;

                    Ok(Some(
                        self.builder.build_load(var.as_pointer_value(), "load"),
                    ))
                }
                _ => panic!(),
            },
            Expr::Not(rhs) => {
                let exp = self.compile_expr(rhs, None)?;
                let exp = self.is_expr_present(&exp, &rhs.1)?;

                if let BasicValueEnum::IntValue(i) = exp {
                    Ok(Some(BasicValueEnum::IntValue(
                        self.builder.build_not(i, "not"),
                    )))
                } else {
                    Err(Error {
                        msg: "Not operation can only be applied to a boolean value".to_owned(),
                        span: span.clone(),
                    })
                }
            }
            Expr::Ternary { cond, then, r#else } => {
                let parent = self.scope.fn_value();
                let curr_bb = self.builder.get_insert_block().unwrap();

                let cond_val = self.compile_expr(&cond, None)?;
                let cond_val = self.is_expr_present(&cond_val, &cond.1)?;

                let cont_bb = self.context.append_basic_block(parent, "ifcont");

                let (then_bb, then_incoming) = self.compile_phi_value(&parent, &cont_bb, then)?;

                let (else_bb, else_incoming) = self.compile_phi_value(&parent, &cont_bb, r#else)?;

                self.builder.position_at_end(curr_bb);

                self.builder
                    .build_conditional_branch(cond_val.into_int_value(), then_bb, else_bb);

                self.builder.position_at_end(cont_bb);

                let phi = self.builder.build_phi(then_incoming[0].0.get_type(), "phi");

                for (v, b) in then_incoming.iter().chain(else_incoming.iter()) {
                    phi.add_incoming(&[(v, *b)])
                }

                Ok(Some(phi.as_basic_value()))
            }
        }
    }

    fn compile_phi_value(
        &mut self,
        parent: &FunctionValue<'c>,
        cont_bb: &BasicBlock<'c>,
        val: &Spanned<Expr>,
    ) -> Result<(BasicBlock<'c>, Vec<(BasicValueEnum<'c>, BasicBlock<'c>)>), Error> {
        match &val.0 {
            Expr::Ternary { cond, then, r#else } => {
                let bb = self.context.append_basic_block(*parent, "ternary");

                let (then_bb, mut then_incoming) =
                    self.compile_phi_value(parent, cont_bb, &*then)?;
                let (else_bb, else_incoming) = self.compile_phi_value(parent, cont_bb, &*r#else)?;

                self.builder.position_at_end(bb);

                let cond_val = self.compile_expr(&cond, None)?;
                let cond_val = self.is_expr_present(&cond_val, &cond.1)?;

                self.builder
                    .build_conditional_branch(cond_val.into_int_value(), then_bb, else_bb);

                then_incoming.extend(else_incoming.iter());

                Ok((bb, then_incoming))
            }
            _ => {
                let bb = self.context.append_basic_block(*parent, "ternary");

                self.builder.position_at_end(bb);
                let val_ = self.compile_expr(&val, None)?;
                let val_ = self.is_expr_present(&val_, &val.1)?;
                self.builder.build_unconditional_branch(*cont_bb);

                Ok((bb, vec![(val_, bb)]))
            }
        }
    }

    pub fn new(
        context: &'c Context,
        module: &'a Module<'c>,
        builder: &'a Builder<'c>,
        fpm: &'a PassManager<FunctionValue<'c>>,
    ) -> Self {
        Compiler {
            context,
            module,
            builder,
            fpm,
            module_store: ModuleStore::new(),
            scope: Scope::new(),
        }
    }
}
