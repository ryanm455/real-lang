use super::*;

impl FunctionTranslator<'_> {
    pub(super) fn translate_case(
        &mut self,
        layout: &Layout,
        (case, payload): &(Symbol, ast::Expr),
        dest: Option<Value>,
    ) -> Result<Value, Diagnostic> {
        let storage = self.alloc_or(dest, layout);
        if let Some(niche) = &layout.niche {
            if *case == niche.empty_case {
                let null = self.null();
                self.builder
                    .ins()
                    .store(MemFlags::trusted(), null, storage, niche.offset as i32);
            } else {
                let (_, offset, field) = &layout.fields[0];
                let addr = self.field_addr(storage, *offset);
                if field.indirect() {
                    let value = self.translate_expr_into(payload, Some(addr))?;
                    if value != addr {
                        self.write_at(addr, value, field);
                    }
                } else {
                    let value = self.translate_expr_into(payload, None)?;
                    self.write_at(addr, value, field);
                }
            }
            return Ok(storage);
        }
        let index = layout.cases.iter().position(|c| c == case).unwrap();
        let tag = self.builder.ins().iconst(types::I8, index as i64);
        self.builder
            .ins()
            .store(MemFlags::trusted(), tag, storage, 0);
        if let Some((_, offset, field)) = layout.fields.iter().find(|(n, _, _)| n == case) {
            let addr = self.field_addr(storage, *offset);
            if field.indirect() {
                let value = self.translate_expr_into(payload, Some(addr))?;
                if value != addr {
                    self.write_at(addr, value, field);
                }
            } else {
                let value = self.translate_expr_into(payload, None)?;
                self.write_at(addr, value, field);
            }
        }
        Ok(storage)
    }

    pub(super) fn translate_match(
        &mut self,
        expr: &ast::Expr,
        m: &ast::MatchExpr,
        dest: Option<Value>,
    ) -> Result<Value, Diagnostic> {
        let subject = self.translate_expr(&m.subject)?;
        let layout = self.layouts.value(&m.subject.ty, self.store)?;
        let result = self.layouts.get(&expr.ty, self.store)?;
        let is_scalar = result.scalar.is_some();
        let slot = result.indirect().then(|| self.alloc_or(dest, &result));
        let end = self.builder.create_block();
        let merged = result
            .scalar
            .map(|ty| self.builder.append_block_param(end, ty));
        let mut blocks = Vec::with_capacity(m.arms.len());
        if let Some(niche) = &layout.niche {
            let ptr = self.builder.ins().load(
                self.ptr_type,
                MemFlags::trusted(),
                subject,
                niche.offset as i32,
            );
            let mut payload_block = None;
            let mut empty_block = None;
            for arm in &m.arms {
                let block = self.builder.create_block();
                blocks.push(block);
                if arm.case == niche.payload_case {
                    payload_block = Some(block);
                } else if arm.case == niche.empty_case {
                    empty_block = Some(block);
                }
            }
            let (Some(payload_block), Some(empty_block)) = (payload_block, empty_block) else {
                return Err(unsupported(
                    expr.span,
                    "Non-exhaustive match on niche-optimized enum",
                ));
            };
            self.builder
                .ins()
                .brif(ptr, payload_block, &[], empty_block, &[]);
        } else {
            let tag = self
                .builder
                .ins()
                .load(types::I8, MemFlags::trusted(), subject, 0);
            let mut dispatch = cranelift::frontend::Switch::new();
            for arm in &m.arms {
                let index = layout.cases.iter().position(|c| *c == arm.case).unwrap();
                let block = self.builder.create_block();
                blocks.push(block);
                dispatch.set_entry(index as u128, block);
            }
            let invalid = self.builder.create_block();
            dispatch.emit(&mut self.builder, tag, invalid);
            self.builder.seal_block(invalid);
            self.builder.switch_to_block(invalid);
            self.builder
                .ins()
                .trap(cranelift_codegen::ir::TrapCode::User(2));
        }
        for (arm, block) in m.arms.iter().zip(blocks) {
            self.builder.seal_block(block);
            self.builder.switch_to_block(block);
            self.value_env.enter_scope();
            if let Some(local) = arm.binding {
                let (offset, field) = layout.field(&arm.case, arm.value.span)?;
                let addr = self.field_addr(subject, offset);
                let payload = self.read_at(addr, field);
                self.define_local(local, payload);
            }
            let jump_arg = if is_scalar {
                let value = self.translate_expr(&arm.value)?;
                for cleanup in &arm.cleanup {
                    self.translate_expr(cleanup)?;
                }
                Some(value)
            } else if let Some(slot) = slot {
                let value = self.translate_expr_into(&arm.value, Some(slot))?;
                if value != slot {
                    self.write_at(slot, value, &result);
                }
                for cleanup in &arm.cleanup {
                    self.translate_expr(cleanup)?;
                }
                None
            } else {
                self.translate_expr(&arm.value)?;
                for cleanup in &arm.cleanup {
                    self.translate_expr(cleanup)?;
                }
                None
            };
            self.value_env.exit_scope();
            if let Some(value) = jump_arg {
                self.builder.ins().jump(end, &[value]);
            } else {
                self.builder.ins().jump(end, &[]);
            }
        }
        self.builder.seal_block(end);
        self.builder.switch_to_block(end);
        Ok(merged.or(slot).unwrap_or_else(|| self.null()))
    }
}
