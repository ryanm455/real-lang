mod buffers;
mod closures;
mod enums;
mod ffi;
mod io;
mod numeric;
use cranelift::prelude::IntCC;
use cranelift_codegen::ir::{StackSlotData, StackSlotKind};
use cranelift_module::Module;
use cranelift_module::{DataDescription, Linkage};
use cranelift_object::ObjectModule;
use symbols::interner::Symbol;
use syntax::ast;

use crate::*;
use errors::{CodegenError, FileId, Located, SimpleSpan};

struct LoopTargets {
    exit: Block,
    next: Block,
}

pub(crate) struct FunctionTranslator<'a> {
    module: &'a mut ObjectModule,
    builder: FunctionBuilder<'a>,
    value_env: ValueEnv,
    loop_env: Vec<LoopTargets>,
    fn_env: &'a FuncEnv,
    global_vars: &'a GlobalVars,
    store: &'a TypeStorage,
    layouts: &'a mut Layouts,
    return_slot: Option<Value>,
    foreign_result: Option<crate::ffi::RegisterAggregate>,
    writebacks: Vec<(Variable, Value)>,
    ptr_type: Type,
    variable_id: usize,
    file_id: FileId,
}

impl<'a> FunctionTranslator<'a> {
    pub fn new(
        module: &'a mut ObjectModule,
        builder: FunctionBuilder<'a>,
        fn_env: &'a FuncEnv,
        global_vars: &'a GlobalVars,
        store: &'a TypeStorage,
        layouts: &'a mut Layouts,
        file_id: FileId,
    ) -> Self {
        let ptr_type = module.target_config().pointer_type();
        Self {
            module,
            builder,
            value_env: ValueEnv::new(),
            loop_env: Vec::new(),
            fn_env,
            global_vars,
            store,
            ptr_type,
            layouts,
            return_slot: None,
            foreign_result: None,
            writebacks: vec![],
            variable_id: 0,
            file_id,
        }
    }

    pub fn translate_func(mut self, func: &ast::Function) -> Result<(), Located<CodegenError>> {
        self.value_env.enter_scope();
        let func_entry = self.builder.create_block();

        self.builder
            .append_block_params_for_function_params(func_entry);
        self.builder.seal_block(func_entry);
        self.builder.switch_to_block(func_entry);
        let foreign = self.fn_env.foreign.get(&func.prototype.name);
        self.foreign_result = foreign.and_then(|abi| abi.result.clone());
        let indirect = self.layouts.get(&func.prototype.ty, self.store)?.indirect()
            && self.foreign_result.is_none();
        let inputs = self.builder.block_params(func_entry).to_vec();
        if indirect {
            self.return_slot = Some(inputs[0]);
        }
        let mut index = usize::from(indirect);
        for (i, arg) in func.prototype.args.iter().enumerate() {
            let layout = self.layouts.value(&arg.1, self.store)?;
            let var = self.new_variable(arg.0, layout.scalar.unwrap_or(self.ptr_type));
            if let Some(aggregate) = foreign.and_then(|abi| abi.params[i].as_ref()) {
                let end = index + aggregate.lanes.len();
                let value = self.unpack_foreign(&inputs[index..end], &layout, aggregate);
                self.builder.def_var(var, value);
                index = end;
                continue;
            }
            let input = inputs[index];
            index += 1;
            let value = if func.prototype.modes[i] == ast::ParamMode::Mutate && !layout.indirect() {
                self.writebacks.push((var, input));
                self.read_at(input, &layout)
            } else {
                input
            };
            self.builder.def_var(var, value);
        }

        for decl in &func.body {
            self.translate_decl(decl)?;
        }

        if !self.terminated() {
            if indirect || !self.builder.func.signature.returns.is_empty() {
                return Err(Located::new(
                    CodegenError::UnsupportedOperation {
                        message: format!("Missing return in {}", func.prototype.name),
                    },
                    func.prototype.ty.span,
                ));
            }
            self.finish_return(&[]);
        }
        self.builder.finalize();

        Ok(())
    }

    fn translate_decl(&mut self, decl: &ast::Stmt) -> Result<(), Located<CodegenError>> {
        match &decl.kind {
            ast::StmtKind::If { cond, body, r#else } => {
                self.translate_if_else(cond, body, &r#else.as_ref().map(|b| *b.clone()))
            }
            ast::StmtKind::Return(expr) => self.translate_return(expr),
            ast::StmtKind::While(cond, body) => self.translate_while(cond, body),
            ast::StmtKind::For {
                init,
                cond,
                inc,
                body,
            } => self.translate_for(init, cond, inc, body),
            ast::StmtKind::Break => self.translate_loop_jump(true, decl.span),
            ast::StmtKind::Continue => self.translate_loop_jump(false, decl.span),
            ast::StmtKind::VarDecl(var_name, _, _, value) => self.translate_let(
                var_name,
                value.as_ref().ok_or_else(|| {
                    Located::new(
                        CodegenError::UnsupportedOperation {
                            message: "Variable declaration without value not supported".to_string(),
                        },
                        decl.span,
                    )
                })?,
            ),
            ast::StmtKind::Expr(expr) => {
                self.translate_expr(expr)?;
                Ok(())
            }
            i => Err(Located::new(
                CodegenError::UnsupportedOperation {
                    message: format!("Unsupported statement: {:?}", i),
                },
                decl.span,
            )),
        }
    }

    fn translate_expr(&mut self, expr: &ast::Expr) -> Result<Value, Located<CodegenError>> {
        // if !expr.ty.is_complete() {
        //     return Err(Located::new(
        //         CodegenError::SemanticProcessingFailure {
        //             message: format!("Expr, {:?}, should not reach codegen in this state!", expr),
        //         },
        //         expr.span,
        //     ));
        // }

        match &expr.kind {
            ast::ExprKind::Sequence(effects, value) => {
                for effect in effects {
                    self.translate_expr(effect)?;
                }
                self.translate_expr(value)
            }
            ast::ExprKind::Copy(value) => {
                let source = self.translate_expr(value)?;
                let layout = self.layouts.value(&value.ty, self.store)?;
                Ok(self.copy_value(source, &layout))
            }
            ast::ExprKind::BinOp(binop) => self.translate_binop(binop),
            ast::ExprKind::UnaryOp(unaryop) => self.translate_unop(unaryop),
            ast::ExprKind::Literal(lit) => self.translate_literal(lit, expr),
            ast::ExprKind::Call(call) => {
                if let TypeKind::Function(f) = call.callee.ty.get_kind(self.store)
                    && let Some((op, element)) = f.buffer_op
                {
                    return self.buffer_call(op, &element, &call.args, expr.span);
                }
                self.translate_call(&call.callee, &call.args, &expr.ty)
            }
            ast::ExprKind::Match(m) => self.translate_match(expr, m),
            ast::ExprKind::Record(fields) => {
                let layout = self.layouts.value(&expr.ty, self.store)?;
                if !layout.cases.is_empty() {
                    return self.translate_case(&layout, &fields[0]);
                }
                self.translate_record(&expr.ty, fields.iter().map(|(_, field)| field))
            }
            ast::ExprKind::Tuple(items) => self.translate_record(&expr.ty, items.iter()),
            ast::ExprKind::FunctionValue(name) => self.make_function_value(*name, expr),
            ast::ExprKind::ClosureValue {
                function,
                captures,
                environment,
                destructor,
            } => self.make_closure_value(*function, captures, *environment, *destructor, expr),
            ast::ExprKind::DropClosure(value) => self.release_closure(value),
            ast::ExprKind::Variable(var) => {
                if self.value_env.lookup(var).is_none() && self.global_vars.contains_key(var) {
                    let value = self.get_global_value_ptr(var)?;
                    let layout = self.layouts.value(&expr.ty, self.store)?;
                    Ok(self.read_at(value, &layout))
                } else {
                    let var = self.value_env.lookup(var).ok_or_else(|| {
                        Located::new(
                            CodegenError::UndefinedVariable {
                                name: var.to_string(),
                            },
                            expr.span,
                        )
                    })?;
                    Ok(self.builder.use_var(*var))
                }
            }
            ast::ExprKind::Access(lvalue, field) => self.translate_field_access(lvalue, field),
            ast::ExprKind::Index(lvalue, index) => self.translate_index(lvalue, index),
            ast::ExprKind::Array(items) => self.array_literal(expr, items),
            ast::ExprKind::Ternary { cond, then, r#else } => {
                self.translate_conditional(expr, cond, then, r#else)
            }
            i => Err(Located::new(
                CodegenError::UnsupportedOperation {
                    message: format!("Unsupported expression: {:?}", i),
                },
                expr.span,
            )),
        }
    }

    fn translate_binop(&mut self, binop: &ast::BinOpExpr) -> Result<Value, Located<CodegenError>> {
        match binop.op {
            ast::BinOp::Add
            | ast::BinOp::Sub
            | ast::BinOp::Mul
            | ast::BinOp::Div
            | ast::BinOp::Mod => {
                let (lhs_value, rhs_value) = (
                    self.translate_expr(&binop.lhs)?,
                    self.translate_expr(&binop.rhs)?,
                );
                match binop.op {
                    ast::BinOp::Add => Ok(self.builder.ins().iadd(lhs_value, rhs_value)),
                    ast::BinOp::Sub => Ok(self.builder.ins().isub(lhs_value, rhs_value)),
                    ast::BinOp::Mul => Ok(self.builder.ins().imul(lhs_value, rhs_value)),
                    ast::BinOp::Div => Ok(self.builder.ins().sdiv(lhs_value, rhs_value)),
                    ast::BinOp::Mod => Ok(self.builder.ins().srem(lhs_value, rhs_value)),
                    _ => Err(Located::new(
                        CodegenError::UnsupportedOperation {
                            message: "Unsupported binary operation".to_string(),
                        },
                        SimpleSpan::new(0, 0, self.file_id),
                    )),
                }
            }

            ast::BinOp::Eq
            | ast::BinOp::Ne
            | ast::BinOp::Lt
            | ast::BinOp::Le
            | ast::BinOp::Gt
            | ast::BinOp::Ge => {
                let (lhs_value, rhs_value) = (
                    self.translate_expr(&binop.lhs)?,
                    self.translate_expr(&binop.rhs)?,
                );
                let cmp_flag = match binop.op {
                    ast::BinOp::Eq => IntCC::Equal,
                    ast::BinOp::Ne => IntCC::NotEqual,
                    ast::BinOp::Lt => IntCC::SignedLessThan,
                    ast::BinOp::Le => IntCC::SignedLessThanOrEqual,
                    ast::BinOp::Gt => IntCC::SignedGreaterThan,
                    ast::BinOp::Ge => IntCC::SignedGreaterThanOrEqual,
                    _ => {
                        return Err(Located::new(
                            CodegenError::UnsupportedOperation {
                                message: "Unsupported comparison operation".to_string(),
                            },
                            SimpleSpan::new(0, 0, self.file_id),
                        ));
                    }
                };

                Ok(self.builder.ins().icmp(cmp_flag, lhs_value, rhs_value))
            }

            ast::BinOp::And => self.translate_logical_expr(&binop.lhs, &binop.rhs, true),
            ast::BinOp::Or => self.translate_logical_expr(&binop.lhs, &binop.rhs, false),

            ast::BinOp::Assign
            | ast::BinOp::AddAssign
            | ast::BinOp::SubAssign
            | ast::BinOp::MulAssign
            | ast::BinOp::DivAssign => self.translate_assign(&binop.lhs, &binop.op, &binop.rhs),
        }
    }

    fn translate_unop(
        &mut self,
        unaryop: &ast::UnaryOpExpr,
    ) -> Result<Value, Located<CodegenError>> {
        let rhs = self.translate_expr(&unaryop.rhs)?;
        match unaryop.op {
            ast::UnaryOp::Neg if self.builder.func.dfg.value_type(rhs).is_float() => {
                Ok(self.builder.ins().fneg(rhs))
            }
            ast::UnaryOp::Neg => Ok(self.builder.ins().ineg(rhs)),
            ast::UnaryOp::Not => Ok(self.builder.ins().icmp_imm(IntCC::Equal, rhs, 0)),
            ast::UnaryOp::Pos => Ok(rhs),
        }
    }

    fn translate_literal(
        &mut self,
        lit: &ast::Literal,
        expr: &ast::Expr,
    ) -> Result<Value, Located<CodegenError>> {
        Ok(match lit {
            ast::Literal::Int(i) => self.builder.ins().iconst(types::I64, *i),
            ast::Literal::Float(i) => self.builder.ins().f64const(i.into_inner()),
            ast::Literal::Nil => self.null(),
            ast::Literal::Str(s) => return self.string_bytes(expr, s.as_bytes()),
            ast::Literal::Bool(b) => self.builder.ins().iconst(types::I8, if *b { 1 } else { 0 }),
            // ast::Literal::Char(c) => self.builder.ins().iconst(types::I8, *c as i64),
        })
    }

    fn translate_call(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        result_ty: &ty::Type,
    ) -> Result<Value, Located<CodegenError>> {
        let is_indirect = matches!(callee.ty.get_kind(self.store), TypeKind::Callable(..));
        let func_name = if is_indirect {
            None
        } else if let ast::ExprKind::Variable(name) = &callee.kind {
            Some(name)
        } else {
            return Err(Located::new(
                CodegenError::UnsupportedOperation {
                    message: format!("Unsupported callee: {:?}", callee.kind),
                },
                callee.span,
            ));
        };
        let foreign = func_name.and_then(|name| self.fn_env.foreign.get(name).cloned());
        let foreign_result = foreign.as_ref().and_then(|abi| abi.result.as_ref());
        let result = self.layouts.get(result_ty, self.store)?;
        let destination =
            (result.indirect() && foreign_result.is_none()).then(|| self.allocate(&result));
        let indirect_target = if is_indirect {
            let value = if let ast::ExprKind::Temporary(inner, name, _) = &callee.kind {
                let value = self.translate_expr(inner)?;
                let local = self.new_variable(*name, self.builder.func.dfg.value_type(value));
                self.builder.def_var(local, value);
                value
            } else {
                self.translate_expr(callee)?
            };
            Some(value)
        } else {
            None
        };
        let mut arg_values = Vec::new();
        arg_values.extend(destination);
        let signature = callee
            .ty
            .get_kind(self.store)
            .signature(callee.span)
            .expect("callable checked by analysis");
        let mut writebacks = vec![];
        // Lambda lifting prepends borrowed captures to the original arguments.
        let captures = args.len().saturating_sub(signature.params.len());
        for (index, arg) in args.iter().enumerate() {
            let value = if let ast::ExprKind::Temporary(inner, name, _) = &arg.kind {
                let value = self.translate_expr(inner)?;
                let local = self.new_variable(*name, self.builder.func.dfg.value_type(value));
                self.builder.def_var(local, value);
                value
            } else {
                self.translate_expr(arg)?
            };
            let layout = self.layouts.value(&arg.ty, self.store)?;
            if let Some(aggregate) = foreign.as_ref().and_then(|abi| abi.params[index].as_ref()) {
                arg_values.extend(self.pack_foreign(value, &layout, aggregate));
                continue;
            }
            let mode = index
                .checked_sub(captures)
                .and_then(|i| signature.modes.get(i));
            let value = match mode {
                Some(ast::ParamMode::Mutate) if !layout.indirect() => {
                    let addr = self.allocate(&layout);
                    self.write_at(addr, value, &layout);
                    writebacks.push((arg, addr, layout));
                    addr
                }
                Some(ast::ParamMode::Mutate) => value,
                _ => self.snapshot(value, &layout),
            };
            arg_values.push(value);
        }

        let returned = if let Some(target) = indirect_target {
            self.invoke_function_value(target, &arg_values, destination.is_some(), result.scalar)
        } else {
            let func_name = func_name.expect("direct callee checked above");
            if func_name.as_str().starts_with("Builtin_io_") {
                return self.io_builtin(func_name.as_str(), &arg_values, callee.span);
            }
            if let Some(value) = self.translate_numeric_builtin(func_name.as_str(), &arg_values) {
                return Ok(value);
            }
            if let ("Builtin_write_byte", [byte]) = (func_name.as_str(), arg_values.as_slice()) {
                // C putchar accepts an unsigned byte promoted to int, including NUL.
                let mut sig = self.module.make_signature();
                sig.params.push(AbiParam::new(types::I32));
                sig.returns.push(AbiParam::new(types::I32));
                let id = self
                    .module
                    .declare_function("putchar", Linkage::Import, &sig)
                    .map_err(|e| {
                        Located::new(
                            CodegenError::UnsupportedOperation {
                                message: e.to_string(),
                            },
                            callee.span,
                        )
                    })?;
                let output = self.module.declare_func_in_func(id, self.builder.func);
                let arg = self.builder.ins().uextend(types::I32, *byte);
                self.builder.ins().call(output, &[arg]);
                return Ok(self.null());
            }
            if let ("Builtin_test_fail", []) = (func_name.as_str(), arg_values.as_slice()) {
                let mut sig = self.module.make_signature();
                sig.params.push(AbiParam::new(types::I32));
                let id = self
                    .module
                    .declare_function("exit", Linkage::Import, &sig)
                    .map_err(|error| {
                        Located::new(
                            CodegenError::UnsupportedOperation {
                                message: error.to_string(),
                            },
                            callee.span,
                        )
                    })?;
                let exit = self.module.declare_func_in_func(id, self.builder.func);
                let code = self.builder.ins().iconst(types::I32, 1);
                self.builder.ins().call(exit, &[code]);
                return Ok(self.null());
            }
            let func_id = self.fn_env.ids.get(func_name).ok_or_else(|| {
                Located::new(
                    CodegenError::UndefinedFunction {
                        name: func_name.to_string(),
                    },
                    SimpleSpan::new(0, 0, self.file_id),
                )
            })?;
            let func_ref = self
                .module
                .declare_func_in_func(*func_id, self.builder.func);
            let inst = self.builder.ins().call(func_ref, &arg_values);
            if let Some(aggregate) = foreign_result {
                let lanes = self.builder.inst_results(inst).to_vec();
                Some(self.unpack_foreign(&lanes, &result, aggregate))
            } else {
                self.builder.inst_results(inst).first().copied()
            }
        };
        for (arg, addr, layout) in writebacks {
            let value = self.read_at(addr, &layout);
            self.assign_value(arg, value)?;
        }
        for arg in args.iter().rev() {
            if let ast::ExprKind::Temporary(_, _, cleanup) = &arg.kind {
                for destructor in cleanup {
                    self.translate_expr(destructor)?;
                }
            }
        }
        if let ast::ExprKind::Temporary(_, _, cleanup) = &callee.kind {
            for destructor in cleanup {
                self.translate_expr(destructor)?;
            }
        }
        Ok(destination.or(returned).unwrap_or_else(|| self.null()))
    }

    fn allocate(&mut self, layout: &Layout) -> Value {
        let slot = self.builder.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            layout.size,
            layout.align.trailing_zeros() as u8,
        ));
        self.builder.ins().stack_addr(self.ptr_type, slot, 0)
    }

    fn read_at(&mut self, addr: Value, layout: &Layout) -> Value {
        match layout.scalar {
            Some(ty) => self.builder.ins().load(ty, MemFlags::new(), addr, 0),
            None => addr,
        }
    }

    fn write_at(&mut self, addr: Value, value: Value, layout: &Layout) {
        if layout.indirect() {
            self.builder.emit_small_memory_copy(
                self.module.target_config(),
                addr,
                value,
                layout.size.into(),
                layout.align,
                layout.align,
                false,
                MemFlags::new(),
            );
        } else {
            self.builder.ins().store(MemFlags::new(), value, addr, 0);
        }
    }

    fn snapshot(&mut self, value: Value, layout: &Layout) -> Value {
        if !layout.indirect() {
            return value;
        }
        let storage = self.allocate(layout);
        self.write_at(storage, value, layout);
        storage
    }

    fn translate_record<'b>(
        &mut self,
        ty: &ty::Type,
        mut values: impl ExactSizeIterator<Item = &'b ast::Expr>,
    ) -> Result<Value, Located<CodegenError>> {
        let layout = self.layouts.value(ty, self.store)?;
        if layout.fields.len() != values.len() {
            return Err(Located::new(
                CodegenError::UnsupportedOperation {
                    message: "Record initializer does not match layout".into(),
                },
                ty.span,
            ));
        }
        if layout.scalar.is_some() {
            return self.translate_expr(values.next().unwrap());
        }
        let storage = self.allocate(&layout);
        for ((_, offset, field), expr) in layout.fields.iter().zip(values) {
            let value = self.translate_expr(expr)?;
            let addr = self.builder.ins().iadd_imm(storage, i64::from(*offset));
            self.write_at(addr, value, field);
        }
        Ok(storage)
    }

    fn terminated(&self) -> bool {
        let func = &self.builder.func;
        self.builder
            .current_block()
            .and_then(|block| func.layout.last_inst(block))
            .is_some_and(|inst| func.dfg.insts[inst].opcode().is_terminator())
    }

    fn translate_if_else(
        &mut self,
        cond: &ast::Expr,
        then: &[ast::Stmt],
        else_: &Option<ast::Stmt>,
    ) -> Result<(), Located<CodegenError>> {
        let then_bb = self.builder.create_block();
        let else_bb = self.builder.create_block();
        let cond = self.translate_expr(cond)?;
        self.builder.ins().brif(cond, then_bb, &[], else_bb, &[]);
        self.builder.seal_block(else_bb);
        self.builder.seal_block(then_bb);

        self.builder.switch_to_block(then_bb);
        self.value_env.enter_scope();
        for decl in then {
            self.translate_decl(decl)?;
        }
        self.value_env.exit_scope();
        // If the then arm returns, the else arm can fall through directly.
        let merge = if self.terminated() {
            None
        } else {
            let block = self.builder.create_block();
            self.builder.ins().jump(block, &[]);
            Some(block)
        };

        self.builder.switch_to_block(else_bb);
        self.value_env.enter_scope();
        if let Some(other) = else_ {
            if let ast::StmtKind::Else(body) = &other.kind {
                for decl in body {
                    self.translate_decl(decl)?;
                }
            } else {
                self.translate_decl(other)?;
            }
        }
        self.value_env.exit_scope();
        if let Some(block) = merge {
            if !self.terminated() {
                self.builder.ins().jump(block, &[]);
            }
            self.builder.seal_block(block);
            self.builder.switch_to_block(block);
        }
        Ok(())
    }

    fn translate_while(
        &mut self,
        cond: &ast::Expr,
        body: &[ast::Stmt],
    ) -> Result<(), Located<CodegenError>> {
        let header_bb = self.builder.create_block();
        let body_bb = self.builder.create_block();
        let end_bb = self.builder.create_block();

        self.builder.ins().jump(header_bb, &[]);
        self.builder.switch_to_block(header_bb);

        let cond = self.translate_expr(cond)?;
        self.builder.ins().brif(cond, body_bb, &[], end_bb, &[]);

        self.loop_env.push(LoopTargets {
            exit: end_bb,
            next: header_bb,
        });
        self.builder.seal_block(body_bb);
        self.builder.switch_to_block(body_bb);
        self.value_env.enter_scope();
        for decl in body {
            self.translate_decl(decl)?;
        }
        self.value_env.exit_scope();

        if !self.terminated() {
            self.builder.ins().jump(header_bb, &[]);
        }
        self.loop_env.pop();

        self.builder.seal_block(header_bb);
        self.builder.seal_block(end_bb);
        self.builder.switch_to_block(end_bb);

        Ok(())
    }

    fn translate_for(
        &mut self,
        init: &ast::Stmt,
        cond: &ast::Expr,
        inc: &ast::Expr,
        body: &[ast::Stmt],
    ) -> Result<(), Located<CodegenError>> {
        self.value_env.enter_scope();
        let header_bb = self.builder.create_block();
        let body_bb = self.builder.create_block();
        let increment_bb = self.builder.create_block();
        let end_bb = self.builder.create_block();

        self.translate_decl(init)?;

        self.builder.ins().jump(header_bb, &[]);

        self.builder.switch_to_block(header_bb);

        let cond_ = self.translate_expr(cond)?;

        self.builder.ins().brif(cond_, body_bb, &[], end_bb, &[]);

        self.loop_env.push(LoopTargets {
            exit: end_bb,
            next: increment_bb,
        });
        self.builder.seal_block(body_bb);
        self.builder.switch_to_block(body_bb);
        self.value_env.enter_scope();
        for decl in body {
            self.translate_decl(decl)?;
        }
        self.value_env.exit_scope();

        if !self.terminated() {
            self.builder.ins().jump(increment_bb, &[]);
        }
        self.loop_env.pop();
        self.builder.seal_block(increment_bb);
        self.builder.switch_to_block(increment_bb);
        if !self.builder.is_unreachable() {
            self.translate_expr(inc)?;
            self.builder.ins().jump(header_bb, &[]);
        }

        self.builder.seal_block(header_bb);
        self.builder.seal_block(end_bb);
        self.builder.switch_to_block(end_bb);
        self.value_env.exit_scope();

        Ok(())
    }

    fn translate_let(
        &mut self,
        var_name: &Symbol,
        value: &ast::Expr,
    ) -> Result<(), Located<CodegenError>> {
        let mut val = self.translate_expr(value)?;
        // An ownership copy already produced independent inline storage.
        if !matches!(value.kind, ast::ExprKind::Copy(_)) {
            let layout = self.layouts.value(&value.ty, self.store)?;
            val = self.snapshot(val, &layout);
        }
        let var = self.new_variable(*var_name, self.builder.func.dfg.value_type(val));
        self.builder.def_var(var, val);

        Ok(())
    }

    fn translate_loop_jump(
        &mut self,
        exit: bool,
        span: SimpleSpan,
    ) -> Result<(), Located<CodegenError>> {
        let targets = self.loop_env.last().ok_or_else(|| {
            Located::new(
                CodegenError::UnsupportedOperation {
                    message: "Loop jump outside a loop".to_string(),
                },
                span,
            )
        })?;
        self.builder
            .ins()
            .jump(if exit { targets.exit } else { targets.next }, &[]);
        Ok(())
    }

    fn translate_conditional(
        &mut self,
        expr: &ast::Expr,
        cond: &ast::Expr,
        then: &ast::Expr,
        other: &ast::Expr,
    ) -> Result<Value, Located<CodegenError>> {
        let layout = self.layouts.get(&expr.ty, self.store)?;
        let slot = (layout.size > 0).then(|| self.allocate(&layout));
        let then_bb = self.builder.create_block();
        let else_bb = self.builder.create_block();
        let end_bb = self.builder.create_block();
        let condition = self.translate_expr(cond)?;
        self.builder
            .ins()
            .brif(condition, then_bb, &[], else_bb, &[]);
        for (block, arm) in [(then_bb, then), (else_bb, other)] {
            self.builder.seal_block(block);
            self.builder.switch_to_block(block);
            let value = self.translate_expr(arm)?;
            if let Some(slot) = slot {
                self.write_at(slot, value, &layout);
            }
            self.builder.ins().jump(end_bb, &[]);
        }
        self.builder.seal_block(end_bb);
        self.builder.switch_to_block(end_bb);
        Ok(if let Some(slot) = slot {
            self.read_at(slot, &layout)
        } else {
            self.null()
        })
    }

    fn translate_logical_expr(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        is_and: bool,
    ) -> Result<Value, Located<CodegenError>> {
        let b1 = self.builder.create_block();
        let merge_bb = self.builder.create_block();

        let lhs_value = self.translate_expr(lhs)?;
        let value_type = self.builder.func.dfg.value_type(lhs_value);
        let merge_param = self.builder.append_block_param(merge_bb, value_type);
        // Real's Bool is a single-field scalar wrapper around Builtin.Bool.
        let truth = lhs_value;

        let cond = if is_and {
            truth
        } else {
            self.builder.ins().icmp_imm(IntCC::Equal, truth, 0)
        };

        self.builder
            .ins()
            .brif(cond, b1, &[], merge_bb, &[lhs_value]);

        self.builder.seal_block(b1);
        self.builder.switch_to_block(b1);

        let rhs_value = self.translate_expr(rhs)?;

        self.builder.ins().jump(merge_bb, &[rhs_value]);

        self.builder.seal_block(merge_bb);
        self.builder.switch_to_block(merge_bb);

        Ok(merge_param)
    }

    fn translate_field_access(
        &mut self,
        lvalue: &ast::Expr,
        field: &Symbol,
    ) -> Result<Value, Located<CodegenError>> {
        let layout = self.layouts.value(&lvalue.ty, self.store)?;
        let (_, offset, child) = layout
            .fields
            .iter()
            .find(|(name, _, _)| name == field)
            .ok_or_else(|| {
                Located::new(
                    CodegenError::UnsupportedOperation {
                        message: format!("Unknown field: {field}"),
                    },
                    lvalue.span,
                )
            })?;
        let value = self.translate_expr(lvalue)?;
        if layout.scalar.is_some() {
            return Ok(value);
        }
        let addr = self.builder.ins().iadd_imm(value, i64::from(*offset));
        Ok(self.read_at(addr, child))
    }

    fn translate_index(
        &mut self,
        lvalue: &ast::Expr,
        index: &ast::Expr,
    ) -> Result<Value, Located<CodegenError>> {
        let p = self.pointer_of_indexed_array(lvalue, index)?;
        Ok(self
            .builder
            .ins()
            .load(self.ptr_type, MemFlags::new(), p, 0))
    }

    fn translate_assign(
        &mut self,
        lhs: &ast::Expr,
        op: &ast::BinOp,
        rhs: &ast::Expr,
    ) -> Result<Value, Located<CodegenError>> {
        let rhs = self.translate_expr(rhs)?;

        match &op {
            ast::BinOp::Assign => {}
            _ => {
                return Err(Located::new(
                    CodegenError::UnsupportedOperation {
                        message: format!("Unsupported assignment operation: {:?}", op),
                    },
                    SimpleSpan::new(0, 0, self.file_id),
                ));
            }
        };

        self.assign_value(lhs, rhs)?;
        Ok(rhs)
    }

    fn assign_value(&mut self, lhs: &ast::Expr, rhs: Value) -> Result<(), Located<CodegenError>> {
        let layout = self.layouts.value(&lhs.ty, self.store)?;
        match &lhs.kind {
            ast::ExprKind::Variable(name) => {
                if self.value_env.lookup(name).is_none() && self.global_vars.contains_key(name) {
                    let value = self.get_global_value_ptr(name)?;
                    self.write_at(value, rhs, &layout);
                } else {
                    let var = self.value_env.lookup(name).ok_or_else(|| {
                        Located::new(
                            CodegenError::UndefinedVariable {
                                name: name.to_string(),
                            },
                            SimpleSpan::new(0, 0, self.file_id),
                        )
                    })?;
                    if layout.indirect() {
                        let addr = self.builder.use_var(*var);
                        self.write_at(addr, rhs, &layout);
                    } else {
                        self.builder.def_var(*var, rhs);
                    }
                }
            }
            ast::ExprKind::Access(base, field) => {
                let parent = self.layouts.value(&base.ty, self.store)?;
                if parent.scalar.is_some() {
                    return self.assign_value(base, rhs);
                }
                let (_, offset, _) = parent
                    .fields
                    .iter()
                    .find(|(name, _, _)| name == field)
                    .ok_or_else(|| {
                        Located::new(
                            CodegenError::UnsupportedOperation {
                                message: format!("Unknown field: {field}"),
                            },
                            lhs.span,
                        )
                    })?;
                let base = self.translate_expr(base)?;
                let addr = self.builder.ins().iadd_imm(base, i64::from(*offset));
                self.write_at(addr, rhs, &layout);
            }
            ast::ExprKind::Index(lvalue, index) => {
                let p = self.pointer_of_indexed_array(lvalue, index)?;
                self.builder.ins().store(MemFlags::new(), rhs, p, 0);
            }

            i => {
                return Err(Located::new(
                    CodegenError::UnsupportedOperation {
                        message: format!("Unsupported assignment target: {:?}", i),
                    },
                    SimpleSpan::new(0, 0, self.file_id),
                ));
            }
        }
        Ok(())
    }

    fn finish_return(&mut self, values: &[Value]) {
        for &(var, addr) in &self.writebacks {
            let value = self.builder.use_var(var);
            self.builder.ins().store(MemFlags::new(), value, addr, 0);
        }
        self.builder.ins().return_(values);
    }

    fn translate_return(&mut self, expr: &Option<ast::Expr>) -> Result<(), Located<CodegenError>> {
        let value = if let Some(expr) = expr {
            let value = self.translate_expr(expr)?;
            if let Some(aggregate) = self.foreign_result.clone() {
                let layout = self.layouts.value(&expr.ty, self.store)?;
                self.pack_foreign(value, &layout, &aggregate)
            } else if let Some(destination) = self.return_slot {
                let layout = self.layouts.value(&expr.ty, self.store)?;
                self.write_at(destination, value, &layout);
                vec![]
            } else {
                vec![value]
            }
        } else {
            vec![]
        };

        self.finish_return(&value);

        Ok(())
    }

    fn get_global_value_ptr(&mut self, symbol: &Symbol) -> Result<Value, Located<CodegenError>> {
        let var_memory = self.global_vars.get(symbol).ok_or_else(|| {
            Located::new(
                CodegenError::UndefinedVariable {
                    name: symbol.to_string(),
                },
                SimpleSpan::new(0, 0, self.file_id),
            )
        })?;

        let global_ptr = self
            .module
            .declare_data_in_func(*var_memory, self.builder.func);
        Ok(self.builder.ins().global_value(self.ptr_type, global_ptr))
    }

    fn pointer_of_indexed_array(
        &mut self,
        arr: &ast::Expr,
        index: &ast::Expr,
    ) -> Result<Value, Located<CodegenError>> {
        let lvalue = self.translate_expr(arr)?;
        let index = self.translate_expr(index)?;
        let offset = self
            .builder
            .ins()
            .imul_imm(index, self.ptr_type.bytes() as i64);
        Ok(self.builder.ins().iadd(lvalue, offset))
    }

    fn new_variable(&mut self, name: Symbol, ty: Type) -> Variable {
        let var = Variable::new(self.variable_id);
        self.variable_id += 1;
        self.value_env.add_symbol(name, var);
        self.builder.declare_var(var, ty);
        var
    }

    fn null(&mut self) -> Value {
        self.builder.ins().iconst(self.ptr_type, 0)
    }
}
