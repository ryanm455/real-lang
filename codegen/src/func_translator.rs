use cranelift::prelude::IntCC;
use cranelift::prelude::*;
use cranelift_module::DataDescription;
use cranelift_module::Linkage;
use cranelift_module::Module;
use cranelift_object::ObjectModule;
use symbols::interner::Symbol;
use syntax::ast;
use syntax::ty;

use crate::*;

pub(crate) struct FunctionTranslator<'a> {
    module: &'a mut ObjectModule,
    builder: FunctionBuilder<'a>,
    value_env: ValueEnv,
    loop_env: Vec<Block>,
    fn_env: &'a FuncEnv,
    global_env: &'a mut GlobalEnv,
    global_vars: &'a GlobalVars,
    ptr_type: Type,
    variable_id: usize,
}

impl<'a> FunctionTranslator<'a> {
    pub fn new(
        module: &'a mut ObjectModule,
        builder: FunctionBuilder<'a>,
        fn_env: &'a FuncEnv,
        global_env: &'a mut GlobalEnv,
        global_vars: &'a GlobalVars,
    ) -> Self {
        let ptr_type = module.target_config().pointer_type();
        Self {
            module,
            builder,
            value_env: ValueEnv::new(),
            loop_env: Vec::new(),
            fn_env,
            global_env,
            global_vars,
            ptr_type,
            variable_id: 0,
        }
    }

    pub fn translate_func(mut self, func: &ast::Function) -> Result<(), CompileError> {
        let func_entry = self.builder.create_block();

        self.builder
            .append_block_params_for_function_params(func_entry);
        self.builder.seal_block(func_entry);
        self.builder.switch_to_block(func_entry);
        for (i, arg) in func.prototype.args.iter().enumerate() {
            let var = self.new_variable(arg.0.clone());
            self.builder
                .def_var(var, self.builder.block_params(func_entry)[i]);
        }

        for decl in &func.body {
            self.translate_decl(decl)?;
        }

        self.builder.finalize();

        Ok(())
    }

    fn translate_decl(&mut self, decl: &ast::Stmt) -> Result<(), CompileError> {
        match &decl {
            ast::Stmt::If { cond, body, r#else } => {
                self.translate_if_else(cond, body, &r#else.as_ref().map(|b| *b.clone()))
            }
            ast::Stmt::Return(expr) => self.translate_return(expr),
            ast::Stmt::While(cond, body) => self.translate_while(cond, body),
            ast::Stmt::For {
                init,
                cond,
                inc,
                body,
            } => self.translate_for(init, cond, inc, body),
            ast::Stmt::Break => self.translate_break(),
            ast::Stmt::Continue => todo!(),
            ast::Stmt::VarDecl(var_name, _, _, value) => {
                self.translate_let(var_name, value.as_ref().unwrap())
            }
            ast::Stmt::Expr(expr) => {
                self.translate_expr(expr)?;
                Ok(())
            }
            i => unreachable!("Should not reach codegen in this state! Found: {:?}", i),
        }
    }

    fn translate_expr(&mut self, expr: &ast::Expr) -> Result<Value, CompileError> {
        if !expr.ty.is_complete() {
            return Err(CompileError::SemanticProcessingFailure(format!(
                "Expr, {:?}, should not reach codegen in this state!",
                expr
            )));
        }

        match &expr.kind {
            ast::ExprKind::BinOp(binop) => self.translate_binop(binop),
            ast::ExprKind::UnaryOp(unaryop) => self.translate_unop(unaryop),
            ast::ExprKind::Literal(lit) => self.translate_literal(lit),
            ast::ExprKind::Call(callee, args) => self.translate_call(callee, args),
            ast::ExprKind::Record(fields) => self.translate_record(fields),
            //ast::ExprKind::Array(init) => self.translate_array(&ast::ExprKind::Lit(ast::Literal::Int(init.len() as i64)), init),
            ast::ExprKind::Variable(var) => {
                if self.global_vars.contains_key(var) {
                    let value = self.get_global_value_ptr(var, &expr.ty)?;
                    Ok(self.builder.ins().load(
                        translate_ty(&expr.ty, self.module)?.unwrap(),
                        MemFlags::new(),
                        value,
                        0,
                    ))
                } else {
                    let var = self.value_env.lookup(var).unwrap();
                    Ok(self.builder.use_var(*var))
                }
            }
            ast::ExprKind::Access(lvalue, field) => self.translate_field_access(lvalue, field),
            ast::ExprKind::Index(lvalue, index) => self.translate_index(lvalue, index),
            ast::ExprKind::Array(..) => todo!("Will use std implemented vector in future."),
            ast::ExprKind::Ternary { .. } => todo!(),
            i => Err(CompileError::SemanticProcessingFailure(format!(
                "Expr, {:?}, should not reach codegen in this state!",
                i
            ))),
        }
    }

    fn translate_binop(&mut self, binop: &ast::BinOpExpr) -> Result<Value, CompileError> {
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
                    _ => unreachable!(),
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
                    _ => unreachable!(),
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

    fn translate_unop(&mut self, unaryop: &ast::UnaryOpExpr) -> Result<Value, CompileError> {
        let rhs = self.translate_expr(&unaryop.rhs)?;
        match unaryop.op {
            ast::UnaryOp::Neg => Ok(self.builder.ins().ineg(rhs)),
            ast::UnaryOp::Not => {
                let zero = self.builder.ins().iconst(self.ptr_type, 0);
                Ok(self.builder.ins().icmp(IntCC::Equal, rhs, zero))
            }
            ast::UnaryOp::Pos => Ok(rhs),
        }
    }

    fn translate_literal(&mut self, lit: &ast::Literal) -> Result<Value, CompileError> {
        Ok(match lit {
            ast::Literal::Int(i) => self.builder.ins().iconst(self.ptr_type, *i),
            ast::Literal::Float(i) => self.builder.ins().f64const(*i),
            ast::Literal::Nil => self.null(),
            ast::Literal::Str(s) => {
                let str_ptr = self.global_env.entry(Symbol::intern(s)).or_insert_with(|| {
                    let label = format!(".LS{}", s);
                    let data_id = self
                        .module
                        .declare_data(&label, Linkage::Local, false, false)
                        .unwrap();
                    let mut data_ctx = DataDescription::new();
                    data_ctx.define(s.as_str().to_owned().into_boxed_str().into());
                    self.module.define_data(data_id, &data_ctx).unwrap();
                    self.module.declare_data_in_func(data_id, self.builder.func)
                });
                self.builder.ins().global_value(self.ptr_type, *str_ptr)
            }
            ast::Literal::Bool(b) => self.builder.ins().iconst(types::I8, if *b { 1 } else { 0 }),
            ast::Literal::Char(c) => self.builder.ins().iconst(types::I8, *c as i64),
        })
    }

    fn translate_call(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
    ) -> Result<Value, CompileError> {
        let mut arg_values = Vec::new();
        for arg in args {
            arg_values.push(self.translate_expr(arg)?);
        }

        let func_name = match &callee.kind {
            ast::ExprKind::Variable(v) => v,
            i => panic!("Found: {:?}", i),
        };

        let func_id = self
            .fn_env
            .get(func_name)
            .expect(
                &format!("Could not find function with name in codegen, function name {}. Fault: semantic processing stage.", func_name.as_str())
            );
        let func_ref = self
            .module
            .declare_func_in_func(*func_id, &mut self.builder.func);
        let inst = self.builder.ins().call(func_ref, &arg_values);
        if self.builder.inst_results(inst).is_empty() {
            Ok(self.null())
        } else {
            Ok(self.builder.inst_results(inst)[0])
        }
    }

    fn translate_record(&mut self, fields: &[(Symbol, ast::Expr)]) -> Result<Value, CompileError> {
        let size = (fields.len() * self.ptr_type.bytes() as usize) as i64;

        let align_bytes = self.ptr_type.bytes();
        let align_shift = align_bytes.trailing_zeros() as u8;

        let record = self.builder.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            size as u32,
            align_shift,
        ));

        for (i, (_, expr)) in fields.iter().enumerate() {
            let value = self.translate_expr(expr)?;
            let offset = (i * self.ptr_type.bytes() as usize) as i32;

            let field_addr = self.builder.ins().stack_addr(self.ptr_type, record, offset);
            self.builder
                .ins()
                .store(MemFlags::new(), value, field_addr, 0);
        }

        Ok(self.builder.ins().stack_addr(self.ptr_type, record, 0))
    }

    fn translate_if_else(
        &mut self,
        cond: &ast::Expr,
        then: &Vec<ast::Stmt>,
        else_: &Option<ast::Stmt>,
    ) -> Result<(), CompileError> {
        let then_bb = self.builder.create_block();
        let else_bb = self.builder.create_block();
        let merge_bb = self.builder.create_block();
        // self.builder.append_block_param(merge_bb, self.ptr_type); idk why this was ever here

        let cond = self.translate_expr(cond)?;
        self.builder.ins().brif(cond, then_bb, &[], else_bb, &[]);

        self.builder.seal_block(else_bb);
        self.builder.seal_block(then_bb);

        self.builder.switch_to_block(then_bb);

        for decl in then {
            self.translate_decl(decl)?;
        }

        self.builder.ins().jump(merge_bb, &[]);

        self.builder.switch_to_block(else_bb);

        if let Some(ast::Stmt::If { cond, body, r#else }) = else_ {
            self.translate_if_else(cond, body, &r#else.as_ref().map(|b| *b.clone()))?;
        } else if let Some(ast::Stmt::Else(body)) = else_ {
            for decl in body {
                self.translate_decl(decl)?;
            }
        }
        self.builder.ins().jump(merge_bb, &[]);

        self.builder.seal_block(merge_bb);
        self.builder.switch_to_block(merge_bb);

        Ok(())
    }

    fn translate_while(
        &mut self,
        cond: &ast::Expr,
        body: &Vec<ast::Stmt>,
    ) -> Result<(), CompileError> {
        let header_bb = self.builder.create_block();
        let body_bb = self.builder.create_block();
        let end_bb = self.builder.create_block();

        self.builder.ins().jump(header_bb, &[]);
        self.builder.switch_to_block(header_bb);

        let cond = self.translate_expr(cond)?;
        self.builder.ins().brif(cond, end_bb, &[], body_bb, &[]);

        self.loop_env.push(end_bb);
        self.builder.seal_block(body_bb);
        self.builder.switch_to_block(body_bb);

        for decl in body {
            self.translate_decl(decl)?;
        }

        self.builder.ins().jump(header_bb, &[]);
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
        body: &Vec<ast::Stmt>,
    ) -> Result<(), CompileError> {
        self.value_env.enter_scope();
        let header_bb = self.builder.create_block();
        let body_bb = self.builder.create_block();
        let end_bb = self.builder.create_block();

        self.translate_decl(init)?;

        self.builder.ins().jump(header_bb, &[]);

        self.builder.switch_to_block(header_bb);

        let cond_ = self.translate_expr(cond)?;

        self.builder.ins().brif(cond_, body_bb, &[], end_bb, &[]);

        self.loop_env.push(end_bb);
        self.builder.seal_block(body_bb);
        self.builder.switch_to_block(body_bb);

        for decl in body {
            self.translate_decl(decl)?;
        }

        self.translate_expr(inc)?;

        self.builder.ins().jump(header_bb, &[]);
        self.loop_env.pop();

        self.builder.seal_block(header_bb);
        self.builder.seal_block(end_bb);
        self.builder.switch_to_block(end_bb);
        self.value_env.exit_scope();

        Ok(())
    }

    fn translate_let(&mut self, var_name: &Symbol, value: &ast::Expr) -> Result<(), CompileError> {
        self.value_env.enter_scope();
        let var = self.new_variable(*var_name);
        let val = self.translate_expr(&value)?;
        self.builder.def_var(var, val);

        self.value_env.exit_scope();

        Ok(())
    }

    fn translate_break(&mut self) -> Result<(), CompileError> {
        let end_bb = self.loop_env.last().unwrap();
        self.builder.ins().jump(*end_bb, &[]);

        let new_bb = self.builder.create_block();
        self.builder.seal_block(new_bb);
        self.builder.switch_to_block(new_bb);

        Ok(())
    }

    fn translate_logical_expr(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        is_and: bool,
    ) -> Result<Value, CompileError> {
        let b1 = self.builder.create_block();
        let merge_bb = self.builder.create_block();

        let merge_param = self.builder.append_block_param(merge_bb, self.ptr_type);

        let lhs_value = self.translate_expr(lhs)?;

        let cond = if is_and {
            self.builder.ins().icmp_imm(IntCC::Equal, lhs_value, 0)
        } else {
            self.builder.ins().icmp_imm(IntCC::NotEqual, lhs_value, 0)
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
    ) -> Result<Value, CompileError> {
        let p = self.translate_expr(lvalue)?;
        let offset = self.offset_of_record(lvalue, field);
        Ok(self
            .builder
            .ins()
            .load(self.ptr_type, MemFlags::new(), p, offset))
    }

    fn translate_index(
        &mut self,
        lvalue: &ast::Expr,
        index: &ast::Expr,
    ) -> Result<Value, CompileError> {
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
    ) -> Result<Value, CompileError> {
        let rhs = self.translate_expr(rhs)?;

        match &op {
            ast::BinOp::Assign => {}
            _ => todo!("Do the different assignment types"),
        };

        match &lhs.kind {
            ast::ExprKind::Variable(name) => {
                if self.global_vars.contains_key(name) {
                    let value = self.get_global_value_ptr(name, &lhs.ty)?;
                    self.builder.ins().store(MemFlags::new(), rhs, value, 0);
                } else {
                    let var = self.value_env.lookup(name).unwrap();
                    self.builder.def_var(*var, rhs);
                }
            }
            ast::ExprKind::Access(lvalue, field) => {
                let p = self.translate_expr(lvalue)?;
                let offset = self.offset_of_record(lvalue, field);
                self.builder.ins().store(MemFlags::new(), rhs, p, offset);
            }
            ast::ExprKind::Index(lvalue, index) => {
                let p = self.pointer_of_indexed_array(lvalue, index)?;
                self.builder.ins().store(MemFlags::new(), rhs, p, 0);
            }

            _ => unreachable!(),
        }
        Ok(rhs)
    }

    fn translate_return(&mut self, expr: &Option<ast::Expr>) -> Result<(), CompileError> {
        let value = if let Some(expr) = expr {
            vec![self.translate_expr(expr)?]
        } else {
            vec![]
        };

        self.builder.ins().return_(value.as_slice());

        Ok(())
    }

    fn get_global_value_ptr(
        &mut self,
        symbol: &Symbol,
        ty: &ty::Type,
    ) -> Result<Value, CompileError> {
        let var_memory = self.global_vars.get(symbol).unwrap();

        let global_ptr = self
            .module
            .declare_data_in_func(*var_memory, self.builder.func);
        Ok(self
            .builder
            .ins()
            .global_value(translate_ty(ty, self.module)?.unwrap(), global_ptr))
    }

    fn pointer_of_indexed_array(
        &mut self,
        arr: &ast::Expr,
        index: &ast::Expr,
    ) -> Result<Value, CompileError> {
        let lvalue = self.translate_expr(arr)?;
        let index = self.translate_expr(index)?;
        let offset = self
            .builder
            .ins()
            .imul_imm(index, self.ptr_type.bytes() as i64);
        Ok(self.builder.ins().iadd(lvalue, offset))
    }

    fn offset_of_record(&self, lvalue: &ast::Expr, field: &Symbol) -> i32 {
        let record_field = &lvalue.ty.composite_field_unchecked();
        let offset = record_field
            .iter()
            .position(|(name, _, _)| *name == *field)
            .unwrap();
        (offset * self.ptr_type.bytes() as usize) as i32
    }

    fn new_variable(&mut self, name: Symbol) -> Variable {
        let var = Variable::new(self.variable_id);
        self.variable_id += 1;
        self.value_env.add_symbol(name, var);
        let ty = self.ptr_type;
        self.builder.declare_var(var, ty);
        var
    }

    fn null(&mut self) -> Value {
        self.builder.ins().iconst(self.ptr_type, 0)
    }
}
