//! First-class callable handles: code, a nullable environment, and its drop thunk.
use super::*;
use syntax::ty::BufferOp;

impl FunctionTranslator<'_> {
    fn function_address(
        &mut self,
        name: Symbol,
        span: SimpleSpan,
    ) -> Result<Value, Located<CodegenError>> {
        let id = self.fn_env.ids.get(&name).ok_or_else(|| {
            Located::new(
                CodegenError::UndefinedFunction {
                    name: name.to_string(),
                },
                span,
            )
        })?;
        let reference = self.module.declare_func_in_func(*id, self.builder.func);
        Ok(self.builder.ins().func_addr(self.ptr_type, reference))
    }

    fn write_callable(
        &mut self,
        expr: &ast::Expr,
        code: Value,
        environment: Value,
        destructor: Value,
    ) -> Result<Value, Located<CodegenError>> {
        let layout = self.layouts.value(&expr.ty, self.store)?;
        let addr = self.allocate(&layout);
        let width = self.ptr_type.bytes() as i32;
        for (offset, value) in [(0, code), (width, environment), (2 * width, destructor)] {
            self.builder
                .ins()
                .store(MemFlags::new(), value, addr, offset);
        }
        Ok(addr)
    }

    pub(super) fn make_function_value(
        &mut self,
        name: Symbol,
        expr: &ast::Expr,
    ) -> Result<Value, Located<CodegenError>> {
        if self.fn_env.foreign.contains_key(&name) {
            return Err(Located::new(
                CodegenError::UnsupportedOperation {
                    message: "C aggregate functions must be called by name or through an ordinary Real wrapper".into(),
                },
                expr.span,
            ));
        }
        let code = self.function_address(name, expr.span)?;
        let nil = self.null();
        self.write_callable(expr, code, nil, nil)
    }

    pub(super) fn make_closure_value(
        &mut self,
        name: Symbol,
        captures: &[ast::Expr],
        environment: ty::Type,
        destructor: Symbol,
        expr: &ast::Expr,
    ) -> Result<Value, Located<CodegenError>> {
        let layout = self.layouts.value(&environment, self.store)?;
        let one = self.builder.ins().iconst(types::I64, 1);
        let addr = self.buffer(one, &layout, expr.span)?;
        for (capture, (_, offset, field)) in captures.iter().zip(&layout.fields) {
            let value = self.translate_expr(capture)?;
            let value = self.copy_value(value, field);
            let destination = self.builder.ins().iadd_imm(addr, i64::from(*offset));
            self.write_at(destination, value, field);
        }
        let code = self.function_address(name, expr.span)?;
        let destructor = self.function_address(destructor, expr.span)?;
        self.write_callable(expr, code, addr, destructor)
    }

    pub(super) fn release_closure(
        &mut self,
        value: &ast::Expr,
    ) -> Result<Value, Located<CodegenError>> {
        let addr = self.translate_expr(value)?;
        let width = self.ptr_type.bytes() as i32;
        let environment = self
            .builder
            .ins()
            .load(self.ptr_type, MemFlags::new(), addr, width);
        let drop = self.builder.create_block();
        let destroy = self.builder.create_block();
        let done = self.builder.create_block();
        self.builder.ins().brif(environment, drop, &[], done, &[]);
        self.builder.seal_block(drop);
        self.builder.switch_to_block(drop);
        let last = self.buffer_ownership(BufferOp::Release, environment);
        self.builder.ins().brif(last, destroy, &[], done, &[]);
        self.builder.seal_block(destroy);
        self.builder.switch_to_block(destroy);
        let destructor = self
            .builder
            .ins()
            .load(self.ptr_type, MemFlags::new(), addr, 2 * width);
        self.call_callable_address(destructor, &[environment], None);
        let base = self
            .builder
            .ins()
            .iadd_imm(environment, -i64::from(super::buffers::HEADER));
        self.allocator("free", base, value.span)?;
        self.builder.ins().jump(done, &[]);
        self.builder.seal_block(done);
        self.builder.switch_to_block(done);
        Ok(self.null())
    }

    fn call_callable_address(
        &mut self,
        code: Value,
        args: &[Value],
        result: Option<Type>,
    ) -> Option<Value> {
        let mut sig = self.module.make_signature();
        sig.params.extend(
            args.iter()
                .map(|arg| AbiParam::new(self.builder.func.dfg.value_type(*arg))),
        );
        sig.returns.extend(result.map(AbiParam::new));
        let signature = self.builder.import_signature(sig);
        let call = self.builder.ins().call_indirect(signature, code, args);
        self.builder.inst_results(call).first().copied()
    }

    pub(super) fn invoke_function_value(
        &mut self,
        callable: Value,
        args: &[Value],
        has_result_slot: bool,
        result: Option<Type>,
    ) -> Option<Value> {
        let width = self.ptr_type.bytes() as i32;
        let code = self
            .builder
            .ins()
            .load(self.ptr_type, MemFlags::new(), callable, 0);
        let environment = self
            .builder
            .ins()
            .load(self.ptr_type, MemFlags::new(), callable, width);
        let captured = self.builder.create_block();
        let plain = self.builder.create_block();
        let done = self.builder.create_block();
        let joined = result.map(|ty| self.builder.append_block_param(done, ty));
        self.builder
            .ins()
            .brif(environment, captured, &[], plain, &[]);

        self.builder.seal_block(captured);
        self.builder.switch_to_block(captured);
        let mut captured_args = args.to_vec();
        captured_args.insert(usize::from(has_result_slot), environment);
        let result_with_captures = self.call_callable_address(code, &captured_args, result);
        self.builder
            .ins()
            .jump(done, result_with_captures.as_slice());

        self.builder.seal_block(plain);
        self.builder.switch_to_block(plain);
        let result_without_captures = self.call_callable_address(code, args, result);
        self.builder
            .ins()
            .jump(done, result_without_captures.as_slice());

        self.builder.seal_block(done);
        self.builder.switch_to_block(done);
        joined
    }
}
