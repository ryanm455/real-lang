//! Compiler-private operations used by the standard library's Array<T>.
use super::*;
use cranelift_codegen::ir::TrapCode;
use syntax::ty::BufferOp;

// A single allocation holds an i64 owner count followed by aligned data.
// All supported native element alignments are at most eight bytes.
const HEADER: i32 = 8;
const IMMORTAL: i64 = -1;

impl FunctionTranslator<'_> {
    fn empty_buffer(&mut self, span: SimpleSpan) -> Result<Value, Diagnostic> {
        let id = match self.module.get_name(".Lempty_buffer") {
            Some(cranelift_module::FuncOrDataId::Data(id)) => id,
            Some(_) => {
                return Err(unsupported(
                    span,
                    "Symbol .Lempty_buffer is already declared as a function",
                ));
            }
            None => {
                let id = self
                    .module
                    .declare_data(".Lempty_buffer", Linkage::Local, false, false)
                    .map_err(module_error(span))?;
                let mut data = DataDescription::new();
                data.set_align(8);
                data.define(IMMORTAL.to_le_bytes().as_slice().into());
                self.module
                    .define_data(id, &data)
                    .map_err(module_error(span))?;
                id
            }
        };
        let global = self.module.declare_data_in_func(id, self.builder.func);
        let base = self.builder.ins().global_value(self.ptr_type, global);
        Ok(self.builder.ins().iadd_imm(base, i64::from(HEADER)))
    }

    fn immortal_buffer(&mut self, bytes: &[u8], span: SimpleSpan) -> Result<Value, Diagnostic> {
        if bytes.is_empty() {
            return self.empty_buffer(span);
        }
        let id = self
            .module
            .declare_anonymous_data(false, false)
            .map_err(module_error(span))?;
        let mut raw = Vec::with_capacity(HEADER as usize + bytes.len());
        raw.extend_from_slice(&IMMORTAL.to_le_bytes());
        raw.extend_from_slice(bytes);
        let mut data = DataDescription::new();
        data.set_align(8);
        data.define(raw.into_boxed_slice());
        self.module
            .define_data(id, &data)
            .map_err(module_error(span))?;
        let global = self.module.declare_data_in_func(id, self.builder.func);
        let base = self.builder.ins().global_value(self.ptr_type, global);
        Ok(self.builder.ins().iadd_imm(base, i64::from(HEADER)))
    }

    pub(super) fn free_buffer(
        &mut self,
        ptr: Value,
        span: SimpleSpan,
    ) -> Result<Value, Diagnostic> {
        let base = self.builder.ins().iadd_imm(ptr, -i64::from(HEADER));
        self.call_imported("free", &[base], None, span)?;
        Ok(self.null())
    }

    fn bytes(&mut self, count: Value, layout: &Layout, checked: bool) -> Value {
        if checked {
            // An unsigned comparison rejects negative counts as well as overflow.
            let max = (isize::MAX as i64 - i64::from(HEADER)) / i64::from(layout.size);
            self.trap_if_imm(
                count,
                IntCC::UnsignedGreaterThan,
                max,
                TrapCode::IntegerOverflow,
            );
        }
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
    ) -> Result<Value, Diagnostic> {
        let is_empty = self.builder.ins().icmp_imm(IntCC::Equal, count, 0);
        let empty_bb = self.builder.create_block();
        let alloc_bb = self.builder.create_block();
        let done_bb = self.builder.create_block();
        let result = self.builder.append_block_param(done_bb, self.ptr_type);
        self.builder
            .ins()
            .brif(is_empty, empty_bb, &[], alloc_bb, &[]);

        self.builder.seal_block(empty_bb);
        self.builder.switch_to_block(empty_bb);
        let empty = self.empty_buffer(span)?;
        self.builder.ins().jump(done_bb, &[empty]);

        self.builder.seal_block(alloc_bb);
        self.builder.switch_to_block(alloc_bb);
        let bytes = self.bytes(count, layout, true);
        let size = self.builder.ins().iadd_imm(bytes, i64::from(HEADER));
        let base = self.call_imported_val("malloc", &[size], self.ptr_type, span)?;
        self.builder.ins().trapz(base, TrapCode::User(1));
        let one = self.builder.ins().iconst(types::I64, 1);
        self.builder.ins().store(MemFlags::trusted(), one, base, 0);
        let data = self.builder.ins().iadd_imm(base, i64::from(HEADER));
        self.builder.ins().jump(done_bb, &[data]);

        self.builder.seal_block(done_bb);
        self.builder.switch_to_block(done_bb);
        Ok(result)
    }

    pub(super) fn copy_value(&mut self, source: Value, layout: &Layout) -> Value {
        let copy = self.snapshot(source, layout);
        self.retain_fields(copy, layout);
        copy
    }

    pub(super) fn retain_fields(&mut self, addr: Value, layout: &Layout) {
        if layout.callable {
            let ptr = self.load_ptr(addr, self.ptr_type.bytes() as i32);
            self.emit_if(ptr, |this| {
                this.buffer_ownership(BufferOp::Retain, ptr);
            });
            return;
        }
        if let Some(offset) = layout.array_storage {
            let ptr = self.load_ptr(addr, offset as i32);
            self.buffer_ownership(BufferOp::Retain, ptr);
            return;
        }
        if let Some(niche) = &layout.niche {
            if !layout.has_buffers {
                return;
            }
            let ptr = self.load_ptr(addr, niche.offset as i32);
            self.emit_if(ptr, |this| this.retain_fields(addr, &layout.fields[0].2));
            return;
        }
        for (name, offset, field) in &layout.fields {
            if !field.has_buffers {
                continue;
            }
            let child = self.field_addr(addr, *offset);
            if let Some(index) = layout.cases.iter().position(|case| case == name) {
                let tag = self
                    .builder
                    .ins()
                    .load(types::I8, MemFlags::trusted(), addr, 0);
                let selected = self.builder.ins().icmp_imm(IntCC::Equal, tag, index as i64);
                self.emit_if(selected, |this| this.retain_fields(child, field));
            } else {
                self.retain_fields(child, field);
            }
        }
    }

    pub(super) fn buffer_ownership(&mut self, op: BufferOp, ptr: Value) -> Value {
        let owners = self
            .builder
            .ins()
            .load(types::I64, MemFlags::trusted(), ptr, -HEADER);
        match op {
            BufferOp::IsUnique => self.builder.ins().icmp_imm(IntCC::Equal, owners, 1),
            BufferOp::Retain => {
                let is_heap = self
                    .builder
                    .ins()
                    .icmp_imm(IntCC::SignedGreaterThan, owners, 0);
                self.emit_if(is_heap, |this| {
                    // i64 owner count cannot physically overflow in addressable memory.
                    let next = this.builder.ins().iadd_imm(owners, 1);
                    this.builder
                        .ins()
                        .store(MemFlags::trusted(), next, ptr, -HEADER);
                });
                self.null()
            }
            BufferOp::Release => {
                let is_heap = self
                    .builder
                    .ins()
                    .icmp_imm(IntCC::SignedGreaterThan, owners, 0);
                let heap_bb = self.builder.create_block();
                let done_bb = self.builder.create_block();
                let released = self.builder.append_block_param(done_bb, types::I8);
                let zero = self.builder.ins().iconst(types::I8, 0);
                self.builder
                    .ins()
                    .brif(is_heap, heap_bb, &[], done_bb, &[zero]);

                self.builder.seal_block(heap_bb);
                self.builder.switch_to_block(heap_bb);
                let next = self.builder.ins().iadd_imm(owners, -1);
                self.builder
                    .ins()
                    .store(MemFlags::trusted(), next, ptr, -HEADER);
                let is_zero = self.builder.ins().icmp_imm(IntCC::Equal, next, 0);
                self.builder.ins().jump(done_bb, &[is_zero]);

                self.builder.seal_block(done_bb);
                self.builder.switch_to_block(done_bb);
                released
            }
            _ => unreachable!("expected an ownership operation"),
        }
    }

    fn check_range(&mut self, start: Value, end: Value, limit: Value) {
        // Treat all endpoints as unsigned: negative positions and overflowing
        // signed endpoint arithmetic cannot fit within a live buffer.
        self.trap_if(
            start,
            IntCC::UnsignedGreaterThan,
            end,
            TrapCode::HeapOutOfBounds,
        );
        self.trap_if(
            end,
            IntCC::UnsignedGreaterThan,
            limit,
            TrapCode::HeapOutOfBounds,
        );
    }

    pub(super) fn buffer_call(
        &mut self,
        op: BufferOp,
        element: &ty::Type,
        values: &[Value],
        checked: bool,
        span: SimpleSpan,
        dest: Option<Value>,
    ) -> Result<Value, Diagnostic> {
        let layout = self.layouts.value(element, self.store)?;
        match (op, values) {
            (BufferOp::Allocate, [count]) => self.buffer(*count, &layout, span),
            (BufferOp::Free, [ptr]) => self.free_buffer(*ptr, span),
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
            (BufferOp::Copy, [dest_ptr, dest_offset, src, src_offset, count]) => {
                let dest_bytes = self.bytes(*dest_offset, &layout, checked);
                let src_bytes = self.bytes(*src_offset, &layout, checked);
                let bytes = self.bytes(*count, &layout, checked);
                let nonempty = self.builder.ins().icmp_imm(IntCC::NotEqual, *count, 0);
                self.emit_if(nonempty, |this| {
                    let dest_addr = this.builder.ins().iadd(*dest_ptr, dest_bytes);
                    let src_addr = this.builder.ins().iadd(*src, src_bytes);
                    this.builder.call_memcpy(
                        this.module.target_config(),
                        dest_addr,
                        src_addr,
                        bytes,
                    );
                });
                Ok(self.null())
            }
            (BufferOp::CheckRange, [start, end, limit]) => {
                if checked {
                    self.check_range(*start, *end, *limit);
                }
                Ok(self.null())
            }
            (BufferOp::MoveWithin, [ptr, source, dest_idx, count, capacity]) => {
                let zero = self.builder.ins().iconst(types::I64, 0);
                self.check_range(zero, *count, *capacity);
                let last_start = self.builder.ins().isub(*capacity, *count);
                self.check_range(zero, *source, last_start);
                self.check_range(zero, *dest_idx, last_start);
                let source_offset = self.bytes(*source, &layout, false);
                let dest_offset = self.bytes(*dest_idx, &layout, false);
                let bytes = self.bytes(*count, &layout, false);
                let source_addr = self.builder.ins().iadd(*ptr, source_offset);
                let dest_addr = self.builder.ins().iadd(*ptr, dest_offset);
                self.builder.call_memmove(
                    self.module.target_config(),
                    dest_addr,
                    source_addr,
                    bytes,
                );
                Ok(self.null())
            }
            (BufferOp::Load | BufferOp::Take | BufferOp::Store, [ptr, index, count, rest @ ..]) => {
                if checked {
                    self.trap_if(
                        *index,
                        IntCC::UnsignedGreaterThanOrEqual,
                        *count,
                        TrapCode::HeapOutOfBounds,
                    );
                }
                let offset = self.bytes(*index, &layout, checked);
                let addr = self.builder.ins().iadd(*ptr, offset);
                if let [value] = rest {
                    self.write_at(addr, *value, &layout);
                    Ok(self.null())
                } else {
                    let value = self.read_at(addr, &layout);
                    // A taken aggregate must be independent before another
                    // element is shifted into its old slot. Do not retain.
                    if op == BufferOp::Take && layout.indirect() {
                        let slot = self.alloc_or(dest, &layout);
                        self.write_at(slot, value, &layout);
                        Ok(slot)
                    } else {
                        Ok(value)
                    }
                }
            }
            _ => Err(unsupported(
                span,
                format!("Invalid buffer operation {op:?}"),
            )),
        }
    }

    pub(super) fn array_literal(
        &mut self,
        elem_ty: &ty::Type,
        layout: &Layout,
        items: &[Value],
        span: SimpleSpan,
        dest: Option<Value>,
    ) -> Result<Value, Diagnostic> {
        let item = self.layouts.value(elem_ty, self.store)?;
        let count = self.builder.ins().iconst(types::I64, items.len() as i64);
        let ptr = if items.is_empty() {
            self.empty_buffer(span)?
        } else {
            self.buffer(count, &item, span)?
        };
        for (i, &value) in items.iter().enumerate() {
            let addr = self
                .builder
                .ins()
                .iadd_imm(ptr, i as i64 * i64::from(item.size));
            self.write_at(addr, value, &item);
        }
        self.finish_array(layout, ptr, count, span, dest)
    }

    pub(super) fn string_bytes(
        &mut self,
        layout: &Layout,
        bytes: &[u8],
        span: SimpleSpan,
        dest: Option<Value>,
    ) -> Result<Value, Diagnostic> {
        let count = self.builder.ins().iconst(types::I64, bytes.len() as i64);
        let ptr = self.immortal_buffer(bytes, span)?;
        self.finish_array(layout, ptr, count, span, dest)
    }

    fn finish_array(
        &mut self,
        layout: &Layout,
        ptr: Value,
        count: Value,
        span: SimpleSpan,
        dest: Option<Value>,
    ) -> Result<Value, Diagnostic> {
        let result = self.alloc_or(dest, layout);
        for (name, offset, _) in &layout.fields {
            let value = match name.as_str() {
                "count" | "reserved" => count,
                "storage" => ptr,
                _ => {
                    return Err(unsupported(span, format!("Unknown array field {name}")));
                }
            };
            self.builder
                .ins()
                .store(MemFlags::trusted(), value, result, *offset as i32);
        }
        Ok(result)
    }
}
