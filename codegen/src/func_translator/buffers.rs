//! Compiler-private operations used by the standard library's Array<T>.
use super::*;
use cranelift_codegen::ir::TrapCode;
use syntax::ty::BufferOp;

// A single allocation holds an i64 owner count followed by aligned data.
// All supported native element alignments are at most eight bytes.
pub(super) const HEADER: i32 = 8;

impl FunctionTranslator<'_> {
    pub(super) fn allocator(
        &mut self,
        name: &str,
        arg: Value,
        span: SimpleSpan,
    ) -> Result<Value, Located<CodegenError>> {
        let mut sig = self.module.make_signature();
        sig.params.push(AbiParam::new(self.ptr_type));
        if name == "malloc" {
            sig.returns.push(AbiParam::new(self.ptr_type));
        }
        let id = self
            .module
            .declare_function(name, Linkage::Import, &sig)
            .map_err(|e| {
                Located::new(
                    CodegenError::UnsupportedOperation {
                        message: e.to_string(),
                    },
                    span,
                )
            })?;
        let f = self.module.declare_func_in_func(id, self.builder.func);
        let call = self.builder.ins().call(f, &[arg]);
        if name == "free" {
            return Ok(self.null());
        }
        let ptr = self.builder.inst_results(call)[0];
        self.builder.ins().trapz(ptr, TrapCode::User(1));
        Ok(ptr)
    }

    fn bytes(&mut self, count: Value, layout: &Layout) -> Value {
        // An unsigned comparison rejects negative counts as well as overflow.
        let max = (isize::MAX as i64 - i64::from(HEADER)) / i64::from(layout.size);
        let invalid = self
            .builder
            .ins()
            .icmp_imm(IntCC::UnsignedGreaterThan, count, max);
        self.builder
            .ins()
            .trapnz(invalid, TrapCode::IntegerOverflow);
        let bytes = self.builder.ins().imul_imm(count, i64::from(layout.size));
        if self.ptr_type == types::I64 {
            bytes
        } else {
            self.builder.ins().ireduce(self.ptr_type, bytes)
        }
    }

    pub(super) fn buffer(
        &mut self,
        count: Value,
        layout: &Layout,
        span: SimpleSpan,
    ) -> Result<Value, Located<CodegenError>> {
        let bytes = self.bytes(count, layout);
        let size = self.builder.ins().iadd_imm(bytes, i64::from(HEADER));
        let base = self.allocator("malloc", size, span)?;
        let one = self.builder.ins().iconst(types::I64, 1);
        self.builder.ins().store(MemFlags::new(), one, base, 0);
        Ok(self.builder.ins().iadd_imm(base, i64::from(HEADER)))
    }

    pub(super) fn copy_value(&mut self, source: Value, layout: &Layout) -> Value {
        let copy = self.snapshot(source, layout);
        self.retain_fields(copy, layout);
        copy
    }

    fn retain_fields(&mut self, addr: Value, layout: &Layout) {
        if layout.callable {
            let ptr = self.builder.ins().load(
                self.ptr_type,
                MemFlags::new(),
                addr,
                self.ptr_type.bytes() as i32,
            );
            let retain = self.builder.create_block();
            let done = self.builder.create_block();
            self.builder.ins().brif(ptr, retain, &[], done, &[]);
            self.builder.seal_block(retain);
            self.builder.switch_to_block(retain);
            self.buffer_ownership(BufferOp::Retain, ptr);
            self.builder.ins().jump(done, &[]);
            self.builder.seal_block(done);
            self.builder.switch_to_block(done);
            return;
        }
        if let Some(offset) = layout.array_storage {
            let ptr = self
                .builder
                .ins()
                .load(self.ptr_type, MemFlags::new(), addr, offset as i32);
            self.buffer_ownership(BufferOp::Retain, ptr);
            return;
        }
        for (name, offset, field) in &layout.fields {
            if !field.has_buffers {
                continue;
            }
            let next = if let Some(index) = layout.cases.iter().position(|case| case == name) {
                let active = self.builder.create_block();
                let done = self.builder.create_block();
                let tag = self.builder.ins().load(types::I8, MemFlags::new(), addr, 0);
                let selected = self.builder.ins().icmp_imm(IntCC::Equal, tag, index as i64);
                self.builder.ins().brif(selected, active, &[], done, &[]);
                self.builder.seal_block(active);
                self.builder.switch_to_block(active);
                Some(done)
            } else {
                None
            };
            let child = self.builder.ins().iadd_imm(addr, i64::from(*offset));
            self.retain_fields(child, field);
            if let Some(done) = next {
                self.builder.ins().jump(done, &[]);
                self.builder.seal_block(done);
                self.builder.switch_to_block(done);
            }
        }
    }

    pub(super) fn buffer_ownership(&mut self, op: BufferOp, ptr: Value) -> Value {
        let owners = self
            .builder
            .ins()
            .load(types::I64, MemFlags::new(), ptr, -HEADER);
        let delta = match op {
            BufferOp::Retain => 1,
            BufferOp::Release => -1,
            BufferOp::IsUnique => return self.builder.ins().icmp_imm(IntCC::Equal, owners, 1),
            _ => unreachable!("expected an ownership operation"),
        };
        let next = self.builder.ins().iadd_imm(owners, delta);
        let overflow = self.builder.ins().icmp_imm(IntCC::SignedLessThan, next, 0);
        self.builder
            .ins()
            .trapnz(overflow, TrapCode::IntegerOverflow);
        self.builder
            .ins()
            .store(MemFlags::new(), next, ptr, -HEADER);
        if op == BufferOp::Release {
            self.builder.ins().icmp_imm(IntCC::Equal, next, 0)
        } else {
            self.null()
        }
    }

    fn check_range(&mut self, start: Value, end: Value, limit: Value) {
        // Treat all endpoints as unsigned: negative positions and overflowing
        // signed endpoint arithmetic cannot fit within a live buffer.
        let reversed = self
            .builder
            .ins()
            .icmp(IntCC::UnsignedGreaterThan, start, end);
        let beyond = self
            .builder
            .ins()
            .icmp(IntCC::UnsignedGreaterThan, end, limit);
        let invalid = self.builder.ins().bor(reversed, beyond);
        self.builder
            .ins()
            .trapnz(invalid, TrapCode::HeapOutOfBounds);
    }

    pub(super) fn buffer_call(
        &mut self,
        op: BufferOp,
        element: &ty::Type,
        args: &[ast::Expr],
        span: SimpleSpan,
    ) -> Result<Value, Located<CodegenError>> {
        let layout = self.layouts.value(element, self.store)?;
        let values = args
            .iter()
            .map(|a| self.translate_expr(a))
            .collect::<Result<Vec<_>, _>>()?;
        match (op, values.as_slice()) {
            (BufferOp::Allocate, [count]) => self.buffer(*count, &layout, span),
            (BufferOp::Free, [ptr]) => {
                let base = self.builder.ins().iadd_imm(*ptr, -i64::from(HEADER));
                self.allocator("free", base, span)
            }
            (BufferOp::Retain | BufferOp::Release | BufferOp::IsUnique, [ptr]) => {
                Ok(self.buffer_ownership(op, *ptr))
            }
            (BufferOp::NeedsDrop, []) => Ok(self
                .builder
                .ins()
                .iconst(types::I8, i64::from(self.store.requires_drop(*element)))),
            (BufferOp::SizeOf, []) => Ok(self
                .builder
                .ins()
                .iconst(types::I64, i64::from(layout.size))),
            (BufferOp::Copy, [dest, src, count]) => {
                let bytes = self.bytes(*count, &layout);
                self.builder
                    .call_memcpy(self.module.target_config(), *dest, *src, bytes);
                Ok(self.null())
            }
            (BufferOp::CheckRange, [start, end, limit]) => {
                self.check_range(*start, *end, *limit);
                Ok(self.null())
            }
            (BufferOp::MoveWithin, [ptr, source, dest, count, capacity]) => {
                let zero = self.builder.ins().iconst(types::I64, 0);
                self.check_range(zero, *count, *capacity);
                let last_start = self.builder.ins().isub(*capacity, *count);
                self.check_range(zero, *source, last_start);
                self.check_range(zero, *dest, last_start);
                let source_offset = self.bytes(*source, &layout);
                let dest_offset = self.bytes(*dest, &layout);
                let bytes = self.bytes(*count, &layout);
                let source_addr = self.builder.ins().iadd(*ptr, source_offset);
                let dest_addr = self.builder.ins().iadd(*ptr, dest_offset);
                // The source and destination can overlap. This transfers raw
                // ownership. The caller must have made the buffer unique,
                // move only initialized slots, and adjust which slots are live.
                self.builder.call_memmove(
                    self.module.target_config(),
                    dest_addr,
                    source_addr,
                    bytes,
                );
                Ok(self.null())
            }
            (
                BufferOp::Load | BufferOp::Take | BufferOp::Store | BufferOp::Destroy,
                [ptr, index, count, rest @ ..],
            ) => {
                let bad =
                    self.builder
                        .ins()
                        .icmp(IntCC::UnsignedGreaterThanOrEqual, *index, *count);
                self.builder.ins().trapnz(bad, TrapCode::HeapOutOfBounds);
                let offset = self.bytes(*index, &layout);
                let addr = self.builder.ins().iadd(*ptr, offset);
                if let [value] = rest {
                    self.write_at(addr, *value, &layout);
                    Ok(self.null())
                } else {
                    let value = self.read_at(addr, &layout);
                    // A taken aggregate must be independent before another
                    // element is shifted into its old slot. Do not retain.
                    Ok(if op == BufferOp::Take {
                        self.snapshot(value, &layout)
                    } else {
                        value
                    })
                }
            }
            _ => Err(Located::new(
                CodegenError::UnsupportedOperation {
                    message: format!("Invalid buffer operation {op:?}"),
                },
                span,
            )),
        }
    }

    pub(super) fn array_literal(
        &mut self,
        expr: &ast::Expr,
        items: &[ast::Expr],
    ) -> Result<Value, Located<CodegenError>> {
        let layout = self.layouts.value(&expr.ty, self.store)?;
        let TypeKind::CompositeInstance(def) = expr.ty.get_kind(self.store) else {
            unreachable!()
        };
        let element = def.borrow().types[&Symbol::intern("Element")];
        let item = self.layouts.value(&element, self.store)?;
        let count = self.builder.ins().iconst(types::I64, items.len() as i64);
        let ptr = self.buffer(count, &item, expr.span)?;
        for (i, expr) in items.iter().enumerate() {
            let value = self.translate_expr(expr)?;
            let addr = self
                .builder
                .ins()
                .iadd_imm(ptr, i as i64 * i64::from(item.size));
            self.write_at(addr, value, &item);
        }
        self.finish_array(expr, &layout, ptr, count)
    }

    pub(super) fn string_bytes(
        &mut self,
        expr: &ast::Expr,
        bytes: &[u8],
    ) -> Result<Value, Located<CodegenError>> {
        let layout = self.layouts.value(&expr.ty, self.store)?;
        let count = self.builder.ins().iconst(types::I64, bytes.len() as i64);
        let ptr = self.buffer(count, &Layout::scalar(types::I8), expr.span)?;
        if !bytes.is_empty() {
            let error = |e: cranelift_module::ModuleError| {
                Located::new(
                    CodegenError::UnsupportedOperation {
                        message: e.to_string(),
                    },
                    expr.span,
                )
            };
            let id = self
                .module
                .declare_anonymous_data(false, false)
                .map_err(error)?;
            let mut data = DataDescription::new();
            data.define(bytes.into());
            self.module.define_data(id, &data).map_err(error)?;
            let global = self.module.declare_data_in_func(id, self.builder.func);
            let src = self.builder.ins().global_value(self.ptr_type, global);
            let size = self.builder.ins().iconst(self.ptr_type, bytes.len() as i64);
            self.builder
                .call_memcpy(self.module.target_config(), ptr, src, size);
        }
        self.finish_array(expr, &layout, ptr, count)
    }

    fn finish_array(
        &mut self,
        expr: &ast::Expr,
        layout: &Layout,
        ptr: Value,
        count: Value,
    ) -> Result<Value, Located<CodegenError>> {
        let result = self.allocate(layout);
        for (name, offset, _) in &layout.fields {
            let value = match name.as_str() {
                "count" | "reserved" => count,
                "storage" => ptr,
                _ => {
                    return Err(Located::new(
                        CodegenError::UnsupportedOperation {
                            message: format!("Unknown array field {name}"),
                        },
                        expr.span,
                    ));
                }
            };
            self.builder
                .ins()
                .store(MemFlags::new(), value, result, *offset as i32);
        }
        Ok(result)
    }
}
