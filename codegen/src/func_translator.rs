mod buffers;
mod closures;
mod enums;
mod ffi;
mod io;
mod numeric;
use cranelift::prelude::IntCC;
use cranelift_codegen::ir::{StackSlotData, StackSlotKind, TrapCode};
use cranelift_module::{DataDescription, Linkage, Module};
use cranelift_object::ObjectModule;
use symbols::interner::Symbol;
use syntax::ast;

use crate::*;
use errors::{Diagnostic, SimpleSpan};

enum Binding {
    Local(Variable),
    Global(Value),
}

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
}

impl<'a> FunctionTranslator<'a> {
    pub fn new(
        module: &'a mut ObjectModule,
        builder: FunctionBuilder<'a>,
        fn_env: &'a FuncEnv,
        global_vars: &'a GlobalVars,
        store: &'a TypeStorage,
        layouts: &'a mut Layouts,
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
        }
    }

    pub fn translate_func(mut self, func: &ast::Function) -> Result<(), Diagnostic> {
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
        for (i, param) in func.prototype.params.iter().enumerate() {
            let layout = self.layouts.value(&param.ty, self.store)?;
            let var = self.new_variable(param.name, layout.scalar.unwrap_or(self.ptr_type));
            if let Some(aggregate) = foreign.and_then(|abi| abi.params[i].as_ref()) {
                let end = index + aggregate.lanes.len();
                let value = self.unpack_foreign(&inputs[index..end], &layout, aggregate);
                self.builder.def_var(var, value);
                index = end;
                continue;
            }
            let input = inputs[index];
            index += 1;
            let value = if param.mode == ast::ParamMode::Mutate && !layout.indirect() {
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
                return Err(unsupported(
                    func.prototype.ty.span,
                    format!("Missing return in {}", func.prototype.name),
                ));
            }
            self.finish_return(&[]);
        }
        self.builder.finalize();

        Ok(())
    }

    fn translate_decl(&mut self, decl: &ast::Stmt) -> Result<(), Diagnostic> {
        match &decl.kind {
            ast::StmtKind::Block(body) => self.translate_block_decls(body),
            ast::StmtKind::If { cond, body, r#else } => self.translate_if_else(cond, body, r#else),
            ast::StmtKind::Return(expr) => self.translate_return(expr),
            ast::StmtKind::While(cond, body) => self.translate_loop(None, cond, None, body),
            ast::StmtKind::For {
                init,
                cond,
                inc,
                body,
            } => self.translate_loop(Some(init), cond, Some(inc), body),
            ast::StmtKind::Break => self.translate_loop_jump(true, decl.span),
            ast::StmtKind::Continue => self.translate_loop_jump(false, decl.span),
            ast::StmtKind::VarDecl(var_name, _, _, value) => self.translate_let(
                var_name,
                value.as_ref().ok_or_else(|| {
                    unsupported(
                        decl.span,
                        "Variable declaration without value not supported",
                    )
                })?,
            ),
            ast::StmtKind::Expr(expr) => {
                self.translate_expr(expr)?;
                Ok(())
            }
            i => Err(unsupported(
                decl.span,
                format!("Unsupported statement: {i:?}"),
            )),
        }
    }

    fn translate_expr(&mut self, expr: &ast::Expr) -> Result<Value, Diagnostic> {
        self.translate_expr_into(expr, None)
    }

    pub(super) fn translate_expr_into(
        &mut self,
        expr: &ast::Expr,
        dest: Option<Value>,
    ) -> Result<Value, Diagnostic> {
        match &expr.kind {
            ast::ExprKind::Sequence(effects, value) => {
                for effect in effects {
                    self.translate_expr(effect)?;
                }
                self.translate_expr_into(value, dest)
            }
            ast::ExprKind::Bind(bindings, body) => {
                self.value_env.enter_scope();
                for (name, init) in bindings {
                    let val = self.translate_expr(init)?;
                    let layout = self.layouts.value(&init.ty, self.store)?;
                    let val = if layout.indirect() && !self.can_pass_without_snapshot(init) {
                        self.snapshot(val, &layout)
                    } else {
                        val
                    };
                    self.define_local(*name, val);
                }
                let result = self.translate_expr_into(body, dest)?;
                self.value_env.exit_scope();
                Ok(result)
            }
            ast::ExprKind::Copy(value) => {
                let source = self.translate_expr(value)?;
                let layout = self.layouts.value(&value.ty, self.store)?;
                Ok(self.copy_value(source, &layout))
            }
            ast::ExprKind::BinOp(binop) => self.translate_binop(binop, expr.span),
            ast::ExprKind::UnaryOp(unaryop) => self.translate_unop(unaryop),
            ast::ExprKind::Literal(ast::Literal::Str(s)) => {
                self.string_bytes(expr, s.as_bytes(), dest)
            }
            ast::ExprKind::Literal(lit) => self.translate_literal(lit),
            ast::ExprKind::Call(call) => {
                if let TypeKind::Function(f) = call.callee.ty.get_kind(self.store)
                    && let Some((op, element)) = f.buffer_op
                {
                    return self.buffer_call(op, &element, &call.args, expr.span);
                }
                self.translate_call(&call.callee, &call.args, &expr.ty, dest)
            }
            ast::ExprKind::Match(m) => self.translate_match(expr, m, dest),
            ast::ExprKind::Record(fields) => {
                let layout = self.layouts.value(&expr.ty, self.store)?;
                if !layout.cases.is_empty() {
                    return self.translate_case(&layout, &fields[0], dest);
                }
                self.translate_record(&expr.ty, fields.iter().map(|(_, field)| field), dest)
            }
            ast::ExprKind::Tuple(items) => self.translate_record(&expr.ty, items.iter(), dest),
            ast::ExprKind::FunctionValue(name) => self.make_function_value(*name, expr, dest),
            ast::ExprKind::ClosureValue {
                function,
                captures,
                environment,
                destructor,
            } => {
                self.make_closure_value(*function, captures, *environment, *destructor, expr, dest)
            }
            ast::ExprKind::DropClosure(value) => self.release_closure(value),
            ast::ExprKind::Variable(var) => match self.resolve_var(var, expr.span)? {
                Binding::Local(local) => Ok(self.builder.use_var(local)),
                Binding::Global(ptr) => {
                    let layout = self.layouts.value(&expr.ty, self.store)?;
                    Ok(self.read_at(ptr, &layout))
                }
            },
            ast::ExprKind::Access(lvalue, field) => self.translate_field_access(lvalue, field),
            ast::ExprKind::Array(items) => self.array_literal(expr, items, dest),
            ast::ExprKind::Ternary { cond, then, r#else } => {
                self.translate_conditional(expr, cond, then, r#else, dest)
            }
            i => Err(unsupported(
                expr.span,
                format!("Unsupported expression: {i:?}"),
            )),
        }
    }

    fn translate_binop(
        &mut self,
        binop: &ast::BinOpExpr,
        span: SimpleSpan,
    ) -> Result<Value, Diagnostic> {
        match &binop.op {
            ast::BinOp::And => self.translate_logical_expr(&binop.lhs, &binop.rhs, true),
            ast::BinOp::Or => self.translate_logical_expr(&binop.lhs, &binop.rhs, false),
            ast::BinOp::Assign => {
                let rhs = self.translate_expr(&binop.rhs)?;
                self.assign_value(&binop.lhs, rhs)?;
                Ok(rhs)
            }
            op => Err(unsupported(
                span,
                format!("Unsupported binary operation: {op:?}"),
            )),
        }
    }

    fn translate_unop(&mut self, unaryop: &ast::UnaryOpExpr) -> Result<Value, Diagnostic> {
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

    fn translate_literal(&mut self, lit: &ast::Literal) -> Result<Value, Diagnostic> {
        Ok(match lit {
            ast::Literal::Int(i) => self.builder.ins().iconst(types::I64, *i),
            ast::Literal::Float(i) => self.builder.ins().f64const(i.into_inner()),
            ast::Literal::Nil => self.null(),
            ast::Literal::Str(_) => unreachable!("handled in translate_expr_into"),
            ast::Literal::Bool(b) => self.builder.ins().iconst(types::I8, i64::from(*b)),
        })
    }

    fn eval_arg(&mut self, expr: &ast::Expr) -> Result<Value, Diagnostic> {
        if let ast::ExprKind::Temporary(inner, name, _) = &expr.kind {
            let value = self.translate_expr(inner)?;
            self.define_local(*name, value);
            Ok(value)
        } else {
            self.translate_expr(expr)
        }
    }

    fn translate_builtin(
        &mut self,
        name: &str,
        args: &[Value],
        span: SimpleSpan,
    ) -> Result<Option<Value>, Diagnostic> {
        if name.starts_with("Builtin_io_") {
            return self.io_builtin(name, args, span).map(Some);
        }
        if let Some(value) = self.translate_numeric_builtin(name, args) {
            return Ok(Some(value));
        }
        match (name, args) {
            ("Builtin_write_byte", [byte]) => {
                // C putchar accepts an unsigned byte promoted to int, including NUL.
                let arg = self.builder.ins().uextend(types::I32, *byte);
                self.call_imported("putchar", &[arg], Some(types::I32), span)?;
                Ok(Some(self.null()))
            }
            ("Builtin_test_fail", []) => {
                let code = self.builder.ins().iconst(types::I32, 1);
                self.call_imported("exit", &[code], None, span)?;
                Ok(Some(self.null()))
            }
            _ => Ok(None),
        }
    }

    fn produces_fresh_slot(&self, expr: &ast::Expr) -> bool {
        match &expr.kind {
            ast::ExprKind::Sequence(_, inner)
            | ast::ExprKind::Temporary(inner, _, _)
            | ast::ExprKind::Bind(_, inner) => self.produces_fresh_slot(inner),
            ast::ExprKind::Copy(_)
            | ast::ExprKind::Record(_)
            | ast::ExprKind::Tuple(_)
            | ast::ExprKind::Array(_)
            | ast::ExprKind::Literal(ast::Literal::Str(_))
            | ast::ExprKind::Match(_)
            | ast::ExprKind::Ternary { .. }
            | ast::ExprKind::FunctionValue(_)
            | ast::ExprKind::ClosureValue { .. } => true,
            ast::ExprKind::Call(call) => !matches!(
                call.callee.ty.get_kind(self.store),
                TypeKind::Function(f)
                    if matches!(f.buffer_op, Some((syntax::ty::BufferOp::Load, _)))
            ),
            _ => false,
        }
    }

    fn can_pass_without_snapshot(&self, expr: &ast::Expr) -> bool {
        match &expr.kind {
            ast::ExprKind::Variable(name) => self.value_env.lookup(name).is_some(),
            ast::ExprKind::Access(base, _)
            | ast::ExprKind::Sequence(_, base)
            | ast::ExprKind::Temporary(base, _, _) => self.can_pass_without_snapshot(base),
            ast::ExprKind::Bind(_, body) => self.produces_fresh_slot(body),
            _ => self.produces_fresh_slot(expr),
        }
    }

    fn root_local(expr: &ast::Expr) -> Option<Symbol> {
        match &expr.kind {
            ast::ExprKind::Variable(name) => Some(*name),
            ast::ExprKind::Access(base, _)
            | ast::ExprKind::Sequence(_, base)
            | ast::ExprKind::Temporary(base, _, _) => Self::root_local(base),
            _ => None,
        }
    }

    fn has_conflicting_mutate_arg(
        args: &[ast::Expr],
        captures: usize,
        params: &[ast::Param],
        current: usize,
        arg: &ast::Expr,
    ) -> bool {
        let Some(root) = Self::root_local(arg) else {
            return true;
        };
        args.iter().enumerate().any(|(other_index, other)| {
            if other_index == current {
                return false;
            }
            let other_mode = other_index
                .checked_sub(captures)
                .and_then(|i| params.get(i))
                .map(|p| p.mode);
            other_mode == Some(ast::ParamMode::Mutate)
                && Self::root_local(other).is_none_or(|other_root| other_root == root)
        })
    }

    fn translate_call(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        result_ty: &ty::Type,
        dest: Option<Value>,
    ) -> Result<Value, Diagnostic> {
        let is_indirect = matches!(callee.ty.get_kind(self.store), TypeKind::Callable(..));
        let func_name = if is_indirect {
            None
        } else if let ast::ExprKind::Variable(name) = &callee.kind {
            Some(name)
        } else {
            return Err(unsupported(
                callee.span,
                format!("Unsupported callee: {:?}", callee.kind),
            ));
        };
        let foreign = func_name.and_then(|name| self.fn_env.foreign.get(name).cloned());
        let foreign_result = foreign.as_ref().and_then(|abi| abi.result.as_ref());
        let result = self.layouts.get(result_ty, self.store)?;
        let destination =
            (result.indirect() && foreign_result.is_none()).then(|| self.alloc_or(dest, &result));
        let indirect_target = is_indirect.then(|| self.eval_arg(callee)).transpose()?;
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
            let value = self.eval_arg(arg)?;
            let layout = self.layouts.value(&arg.ty, self.store)?;
            if let Some(aggregate) = foreign.as_ref().and_then(|abi| abi.params[index].as_ref()) {
                arg_values.extend(self.pack_foreign(value, &layout, aggregate));
                continue;
            }
            let mode = index
                .checked_sub(captures)
                .and_then(|i| signature.params.get(i))
                .map(|p| p.mode);
            let value = match mode {
                Some(ast::ParamMode::Mutate) if !layout.indirect() => {
                    let addr = self.allocate(&layout);
                    self.write_at(addr, value, &layout);
                    writebacks.push((arg, addr, layout));
                    addr
                }
                Some(ast::ParamMode::Mutate) => value,
                _ if !layout.indirect() || self.produces_fresh_slot(arg) => value,
                Some(ast::ParamMode::Consume)
                    if self.can_pass_without_snapshot(arg)
                        && !Self::has_conflicting_mutate_arg(
                            args,
                            captures,
                            &signature.params,
                            index,
                            arg,
                        ) =>
                {
                    value
                }
                None | Some(ast::ParamMode::Borrow) if self.can_pass_without_snapshot(arg) => value,
                _ => self.snapshot(value, &layout),
            };
            arg_values.push(value);
        }

        let returned = if let Some(target) = indirect_target {
            self.invoke_function_value(target, &arg_values, destination.is_some(), result.scalar)
        } else {
            let func_name = func_name.expect("direct callee checked above");
            if let Some(value) =
                self.translate_builtin(func_name.as_str(), &arg_values, callee.span)?
            {
                Some(value)
            } else {
                let func_ref = self.lookup_func(*func_name, callee.span)?;
                let inst = self.builder.ins().call(func_ref, &arg_values);
                if let Some(aggregate) = foreign_result {
                    let lanes = self.builder.inst_results(inst).to_vec();
                    Some(self.unpack_foreign(&lanes, &result, aggregate))
                } else {
                    self.builder.inst_results(inst).first().copied()
                }
            }
        };
        for (arg, addr, layout) in writebacks {
            let value = self.read_at(addr, &layout);
            self.assign_value(arg, value)?;
        }
        for expr in args.iter().rev().chain([callee]) {
            if let ast::ExprKind::Temporary(_, _, cleanup) = &expr.kind {
                for destructor in cleanup {
                    self.translate_expr(destructor)?;
                }
            }
        }
        Ok(destination.or(returned).unwrap_or_else(|| self.null()))
    }

    pub(super) fn alloc_or(&mut self, dest: Option<Value>, layout: &Layout) -> Value {
        dest.unwrap_or_else(|| self.allocate(layout))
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
            Some(ty) => self.builder.ins().load(ty, MemFlags::trusted(), addr, 0),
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
                MemFlags::trusted(),
            );
        } else {
            self.builder
                .ins()
                .store(MemFlags::trusted(), value, addr, 0);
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
        dest: Option<Value>,
    ) -> Result<Value, Diagnostic> {
        let layout = self.layouts.value(ty, self.store)?;
        if layout.fields.len() != values.len() {
            return Err(unsupported(
                ty.span,
                "Record initializer does not match layout",
            ));
        }
        if layout.scalar.is_some() {
            return self.translate_expr(values.next().unwrap());
        }
        let storage = self.alloc_or(dest, &layout);
        for ((_, offset, field), expr) in layout.fields.iter().zip(values) {
            let addr = self.field_addr(storage, *offset);
            let value = self.translate_expr_into(expr, field.indirect().then_some(addr))?;
            if value != addr {
                self.write_at(addr, value, field);
            }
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
        else_: &[ast::Stmt],
    ) -> Result<(), Diagnostic> {
        let then_bb = self.builder.create_block();
        let else_bb = self.builder.create_block();
        let cond = self.translate_expr(cond)?;
        self.builder.ins().brif(cond, then_bb, &[], else_bb, &[]);
        self.builder.seal_block(else_bb);
        self.builder.seal_block(then_bb);

        self.builder.switch_to_block(then_bb);
        self.translate_block_decls(then)?;
        // If the then arm returns, the else arm can fall through directly.
        let merge = (!self.terminated()).then(|| {
            let block = self.builder.create_block();
            self.builder.ins().jump(block, &[]);
            block
        });

        self.builder.switch_to_block(else_bb);
        self.translate_block_decls(else_)?;
        if let Some(block) = merge {
            if !self.terminated() {
                self.builder.ins().jump(block, &[]);
            }
            self.builder.seal_block(block);
            self.builder.switch_to_block(block);
        }
        Ok(())
    }

    fn translate_block_decls(&mut self, decls: &[ast::Stmt]) -> Result<(), Diagnostic> {
        self.value_env.enter_scope();
        for decl in decls {
            self.translate_decl(decl)?;
        }
        self.value_env.exit_scope();
        Ok(())
    }

    fn translate_loop(
        &mut self,
        init: Option<&ast::Stmt>,
        cond: &ast::Expr,
        inc: Option<&ast::Expr>,
        body: &[ast::Stmt],
    ) -> Result<(), Diagnostic> {
        if let Some(init) = init {
            self.value_env.enter_scope();
            self.translate_decl(init)?;
        }
        let header_bb = self.builder.create_block();
        let body_bb = self.builder.create_block();
        let end_bb = self.builder.create_block();
        let next_bb = if inc.is_some() {
            self.builder.create_block()
        } else {
            header_bb
        };

        self.builder.ins().jump(header_bb, &[]);
        self.builder.switch_to_block(header_bb);
        let cond = self.translate_expr(cond)?;
        self.builder.ins().brif(cond, body_bb, &[], end_bb, &[]);

        self.loop_env.push(LoopTargets {
            exit: end_bb,
            next: next_bb,
        });
        self.builder.seal_block(body_bb);
        self.builder.switch_to_block(body_bb);
        self.translate_block_decls(body)?;
        if !self.terminated() {
            self.builder.ins().jump(next_bb, &[]);
        }
        self.loop_env.pop();

        if let Some(inc) = inc {
            self.builder.seal_block(next_bb);
            self.builder.switch_to_block(next_bb);
            if !self.builder.is_unreachable() {
                self.translate_expr(inc)?;
                self.builder.ins().jump(header_bb, &[]);
            }
        }

        self.builder.seal_block(header_bb);
        self.builder.seal_block(end_bb);
        self.builder.switch_to_block(end_bb);
        if init.is_some() {
            self.value_env.exit_scope();
        }
        Ok(())
    }

    fn translate_let(&mut self, var_name: &Symbol, value: &ast::Expr) -> Result<(), Diagnostic> {
        let layout = self.layouts.value(&value.ty, self.store)?;
        let val = if layout.indirect() {
            if self.produces_fresh_slot(value) {
                self.translate_expr_into(value, None)?
            } else {
                let slot = self.allocate(&layout);
                let val = self.translate_expr_into(value, Some(slot))?;
                if val != slot {
                    self.write_at(slot, val, &layout);
                }
                slot
            }
        } else {
            self.translate_expr(value)?
        };
        self.define_local(*var_name, val);
        Ok(())
    }

    fn translate_loop_jump(&mut self, exit: bool, span: SimpleSpan) -> Result<(), Diagnostic> {
        let targets = self
            .loop_env
            .last()
            .ok_or_else(|| unsupported(span, "Loop jump outside a loop"))?;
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
        dest: Option<Value>,
    ) -> Result<Value, Diagnostic> {
        let layout = self.layouts.get(&expr.ty, self.store)?;
        let slot = layout.indirect().then(|| self.alloc_or(dest, &layout));
        let then_bb = self.builder.create_block();
        let else_bb = self.builder.create_block();
        let end_bb = self.builder.create_block();
        let condition = self.translate_expr(cond)?;
        self.builder
            .ins()
            .brif(condition, then_bb, &[], else_bb, &[]);
        if let Some(ty) = layout.scalar {
            let merged = self.builder.append_block_param(end_bb, ty);
            for (block, arm) in [(then_bb, then), (else_bb, other)] {
                self.builder.seal_block(block);
                self.builder.switch_to_block(block);
                let value = self.translate_expr(arm)?;
                self.builder.ins().jump(end_bb, &[value]);
            }
            self.builder.seal_block(end_bb);
            self.builder.switch_to_block(end_bb);
            Ok(merged)
        } else if let Some(slot) = slot {
            for (block, arm) in [(then_bb, then), (else_bb, other)] {
                self.builder.seal_block(block);
                self.builder.switch_to_block(block);
                let value = self.translate_expr_into(arm, Some(slot))?;
                if value != slot {
                    self.write_at(slot, value, &layout);
                }
                self.builder.ins().jump(end_bb, &[]);
            }
            self.builder.seal_block(end_bb);
            self.builder.switch_to_block(end_bb);
            Ok(slot)
        } else {
            for (block, arm) in [(then_bb, then), (else_bb, other)] {
                self.builder.seal_block(block);
                self.builder.switch_to_block(block);
                self.translate_expr(arm)?;
                self.builder.ins().jump(end_bb, &[]);
            }
            self.builder.seal_block(end_bb);
            self.builder.switch_to_block(end_bb);
            Ok(self.null())
        }
    }

    fn translate_logical_expr(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        is_and: bool,
    ) -> Result<Value, Diagnostic> {
        let rhs_bb = self.builder.create_block();
        let merge_bb = self.builder.create_block();
        let lhs_value = self.translate_expr(lhs)?;
        let value_type = self.builder.func.dfg.value_type(lhs_value);
        let merge_param = self.builder.append_block_param(merge_bb, value_type);
        let cond = if is_and {
            lhs_value
        } else {
            self.builder.ins().icmp_imm(IntCC::Equal, lhs_value, 0)
        };
        self.builder
            .ins()
            .brif(cond, rhs_bb, &[], merge_bb, &[lhs_value]);

        self.builder.seal_block(rhs_bb);
        self.builder.switch_to_block(rhs_bb);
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
    ) -> Result<Value, Diagnostic> {
        let layout = self.layouts.value(&lvalue.ty, self.store)?;
        let (offset, child) = layout.field(field, lvalue.span)?;
        let value = self.translate_expr(lvalue)?;
        if layout.scalar.is_some() {
            return Ok(value);
        }
        let addr = self.field_addr(value, offset);
        Ok(self.read_at(addr, child))
    }

    fn assign_value(&mut self, lhs: &ast::Expr, rhs: Value) -> Result<(), Diagnostic> {
        let layout = self.layouts.value(&lhs.ty, self.store)?;
        match &lhs.kind {
            ast::ExprKind::Variable(name) => match self.resolve_var(name, lhs.span)? {
                Binding::Global(addr) => self.write_at(addr, rhs, &layout),
                Binding::Local(var) if layout.indirect() => {
                    let addr = self.builder.use_var(var);
                    self.write_at(addr, rhs, &layout);
                }
                Binding::Local(var) => self.builder.def_var(var, rhs),
            },
            ast::ExprKind::Access(base, field) => {
                let parent = self.layouts.value(&base.ty, self.store)?;
                if parent.scalar.is_some() {
                    return self.assign_value(base, rhs);
                }
                let (offset, _) = parent.field(field, lhs.span)?;
                let base = self.translate_expr(base)?;
                let addr = self.field_addr(base, offset);
                self.write_at(addr, rhs, &layout);
            }
            i => {
                return Err(unsupported(
                    lhs.span,
                    format!("Unsupported assignment target: {i:?}"),
                ));
            }
        }
        Ok(())
    }

    fn finish_return(&mut self, values: &[Value]) {
        for &(var, addr) in &self.writebacks {
            let value = self.builder.use_var(var);
            self.builder
                .ins()
                .store(MemFlags::trusted(), value, addr, 0);
        }
        self.builder.ins().return_(values);
    }

    fn translate_return(&mut self, expr: &Option<ast::Expr>) -> Result<(), Diagnostic> {
        let value = if let Some(expr) = expr {
            if let Some(aggregate) = self.foreign_result.clone() {
                let value = self.translate_expr(expr)?;
                let layout = self.layouts.value(&expr.ty, self.store)?;
                self.pack_foreign(value, &layout, &aggregate)
            } else if let Some(destination) = self.return_slot {
                let value = self.translate_expr_into(expr, Some(destination))?;
                if value != destination {
                    let layout = self.layouts.value(&expr.ty, self.store)?;
                    self.write_at(destination, value, &layout);
                }
                vec![]
            } else {
                vec![self.translate_expr(expr)?]
            }
        } else {
            vec![]
        };

        self.finish_return(&value);
        Ok(())
    }

    fn resolve_var(&mut self, name: &Symbol, span: SimpleSpan) -> Result<Binding, Diagnostic> {
        if let Some(&var) = self.value_env.lookup(name) {
            return Ok(Binding::Local(var));
        }
        let data_id = self
            .global_vars
            .get(name)
            .ok_or_else(|| Diagnostic::error(span, format!("Undefined variable: {name}")))?;
        let global_ptr = self
            .module
            .declare_data_in_func(*data_id, self.builder.func);
        Ok(Binding::Global(
            self.builder.ins().global_value(self.ptr_type, global_ptr),
        ))
    }

    fn lookup_func(
        &mut self,
        name: Symbol,
        span: SimpleSpan,
    ) -> Result<cranelift_codegen::ir::FuncRef, Diagnostic> {
        let id = self
            .fn_env
            .ids
            .get(&name)
            .ok_or_else(|| Diagnostic::error(span, format!("Undefined function: {name}")))?;
        Ok(self.module.declare_func_in_func(*id, self.builder.func))
    }

    fn make_signature(&self, args: &[Value], result: Option<Type>) -> Signature {
        let mut sig = self.module.make_signature();
        sig.params.extend(
            args.iter()
                .map(|arg| AbiParam::new(self.builder.func.dfg.value_type(*arg))),
        );
        sig.returns.extend(result.map(AbiParam::new));
        sig
    }

    fn call_imported(
        &mut self,
        name: &str,
        args: &[Value],
        result: Option<Type>,
        span: SimpleSpan,
    ) -> Result<Option<Value>, Diagnostic> {
        let sig = self.make_signature(args, result);
        let id = self
            .module
            .declare_function(name, Linkage::Import, &sig)
            .map_err(module_error(span))?;
        let func_ref = self.module.declare_func_in_func(id, self.builder.func);
        let call = self.builder.ins().call(func_ref, args);
        Ok(self.builder.inst_results(call).first().copied())
    }

    fn call_imported_val(
        &mut self,
        name: &str,
        args: &[Value],
        result: Type,
        span: SimpleSpan,
    ) -> Result<Value, Diagnostic> {
        Ok(self.call_imported(name, args, Some(result), span)?.unwrap())
    }

    fn field_addr(&mut self, base: Value, offset: u32) -> Value {
        self.builder.ins().iadd_imm(base, i64::from(offset))
    }

    fn load_ptr(&mut self, base: Value, offset: i32) -> Value {
        self.builder
            .ins()
            .load(self.ptr_type, MemFlags::trusted(), base, offset)
    }

    fn try_emit_if(
        &mut self,
        cond: Value,
        body: impl FnOnce(&mut Self) -> Result<(), Diagnostic>,
    ) -> Result<(), Diagnostic> {
        let then_bb = self.builder.create_block();
        let done_bb = self.builder.create_block();
        self.builder.ins().brif(cond, then_bb, &[], done_bb, &[]);
        self.builder.seal_block(then_bb);
        self.builder.switch_to_block(then_bb);
        body(self)?;
        self.builder.ins().jump(done_bb, &[]);
        self.builder.seal_block(done_bb);
        self.builder.switch_to_block(done_bb);
        Ok(())
    }

    fn emit_if(&mut self, cond: Value, body: impl FnOnce(&mut Self)) {
        let _ = self.try_emit_if(cond, |this| {
            body(this);
            Ok(())
        });
    }

    fn trap_if(&mut self, lhs: Value, cc: IntCC, rhs: Value, code: TrapCode) {
        let bad = self.builder.ins().icmp(cc, lhs, rhs);
        self.builder.ins().trapnz(bad, code);
    }

    fn trap_if_imm(&mut self, value: Value, cc: IntCC, imm: i64, code: TrapCode) {
        let bad = self.builder.ins().icmp_imm(cc, value, imm);
        self.builder.ins().trapnz(bad, code);
    }

    fn define_local(&mut self, name: Symbol, value: Value) -> Variable {
        let var = self.new_variable(name, self.builder.func.dfg.value_type(value));
        self.builder.def_var(var, value);
        var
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
