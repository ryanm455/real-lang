//! First-class callable handles: code, a nullable environment, and its drop thunk.
use super::*;
use syntax::ty::BufferOp;

impl FunctionTranslator<'_> {
    fn function_address(&mut self, name: Symbol, span: SimpleSpan) -> Result<Value, Diagnostic> {
        let reference = self.lookup_func(name, span)?;
        Ok(self.builder.ins().func_addr(self.ptr_type, reference))
    }

    fn write_callable(
        &mut self,
        layout: &Layout,
        code: Value,
        environment: Value,
        destructor: Value,
        dest: Option<Value>,
    ) -> Value {
        let addr = self.alloc_or(dest, layout);
        for ((_, offset, _), value) in layout.fields.iter().zip([code, environment, destructor]) {
            self.builder
                .ins()
                .store(MemFlags::trusted(), value, addr, *offset as i32);
        }
        addr
    }

    pub(super) fn make_function_value(
        &mut self,
        name: Symbol,
        layout: &Layout,
        span: SimpleSpan,
        dest: Option<Value>,
    ) -> Result<Value, Diagnostic> {
        if self.fn_env.foreign.contains_key(&name) {
            return Err(unsupported(
                span,
                "C aggregate functions must be called by name or through an ordinary Real wrapper",
            ));
        }
        let code = self.function_address(name, span)?;
        let nil = self.null();
        Ok(self.write_callable(layout, code, nil, nil, dest))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn make_closure_value(
        &mut self,
        name: Symbol,
        captures: &[Value],
        environment: ty::Type,
        destructor: Symbol,
        callable_layout: &Layout,
        span: SimpleSpan,
        dest: Option<Value>,
        stack_env: Option<Value>,
    ) -> Result<Value, Diagnostic> {
        let layout = self.layouts.value(&environment, self.store)?;
        let addr = if let Some(slot) = stack_env {
            // Non-escaping closure promoted to stack storage: no malloc, no refcount header.
            slot
        } else {
            let one = self.builder.ins().iconst(types::I64, 1);
            self.buffer(one, &layout, span)?
        };
        for (&capture, (_, offset, field)) in captures.iter().zip(&layout.fields) {
            let value = if stack_env.is_some() {
                capture
            } else {
                self.copy_value(capture, field)
            };
            let destination = self.field_addr(addr, *offset);
            self.write_at(destination, value, field);
        }
        let code = self.function_address(name, span)?;
        let dtor = if stack_env.is_some() {
            self.null()
        } else {
            self.function_address(destructor, span)?
        };
        Ok(self.write_callable(callable_layout, code, addr, dtor, dest))
    }

    pub(super) fn release_closure(
        &mut self,
        addr: Value,
        span: SimpleSpan,
    ) -> Result<(), Diagnostic> {
        let width = self.ptr_type.bytes() as i32;
        let environment = self.load_ptr(addr, width);
        self.try_emit_if(environment, |this| {
            let last = this.buffer_ownership(BufferOp::Release, environment);
            this.try_emit_if(last, |this| {
                let destructor = this.load_ptr(addr, 2 * width);
                this.call_callable_address(destructor, &[environment], None);
                this.free_buffer(environment, span)?;
                Ok(())
            })
        })
    }

    fn call_callable_address(
        &mut self,
        code: Value,
        args: &[Value],
        result: Option<Type>,
    ) -> Option<Value> {
        let sig = self.make_signature(args, result);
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
        let code = self.load_ptr(callable, 0);
        let environment = self.load_ptr(callable, self.ptr_type.bytes() as i32);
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
