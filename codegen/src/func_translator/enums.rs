use super::*;

impl FunctionTranslator<'_> {
    pub(super) fn translate_case(
        &mut self,
        layout: &Layout,
        case: Symbol,
        payload: Option<Value>,
        dest: Option<Value>,
    ) -> Value {
        let storage = self.alloc_or(dest, layout);
        if let Some(niche) = &layout.niche {
            if case == niche.empty_case {
                let null = self.null();
                self.builder
                    .ins()
                    .store(MemFlags::trusted(), null, storage, niche.offset as i32);
            } else if let Some(val) = payload {
                let (_, offset, field) = &layout.fields[0];
                let addr = self.field_addr(storage, *offset);
                self.write_at(addr, val, field);
            }
            return storage;
        }
        let index = layout.cases.iter().position(|c| *c == case).unwrap();
        let tag = self.builder.ins().iconst(types::I8, index as i64);
        self.builder
            .ins()
            .store(MemFlags::trusted(), tag, storage, 0);
        if let Some(val) = payload
            && let Some((_, offset, field)) = layout.fields.iter().find(|(n, _, _)| *n == case)
        {
            let addr = self.field_addr(storage, *offset);
            self.write_at(addr, val, field);
        }
        storage
    }

    pub(super) fn translate_switch(
        &mut self,
        subject: Value,
        layout: &Layout,
        arms: &[(Symbol, BlockId)],
        span: SimpleSpan,
    ) -> Result<(), Diagnostic> {
        if let Some(niche) = &layout.niche {
            let ptr = self.builder.ins().load(
                self.ptr_type,
                MemFlags::trusted(),
                subject,
                niche.offset as i32,
            );
            let mut payload_block = None;
            let mut empty_block = None;
            for &(case, bb) in arms {
                if case == niche.payload_case {
                    payload_block = Some(self.block(bb));
                } else if case == niche.empty_case {
                    empty_block = Some(self.block(bb));
                }
            }
            let (Some(payload_block), Some(empty_block)) = (payload_block, empty_block) else {
                return Err(unsupported(
                    span,
                    "Non-exhaustive match on niche-optimized enum",
                ));
            };
            self.builder
                .ins()
                .brif(ptr, payload_block, &[], empty_block, &[]);
            return Ok(());
        }

        let tag = self
            .builder
            .ins()
            .load(types::I8, MemFlags::trusted(), subject, 0);
        let mut dispatch = cranelift::frontend::Switch::new();
        for &(case, bb) in arms {
            let index = layout.cases.iter().position(|c| *c == case).unwrap();
            dispatch.set_entry(index as u128, self.block(bb));
        }
        let invalid = self.builder.create_block();
        dispatch.emit(&mut self.builder, tag, invalid);
        self.builder.seal_block(invalid);
        self.builder.switch_to_block(invalid);
        self.builder
            .ins()
            .trap(cranelift_codegen::ir::TrapCode::User(2));
        Ok(())
    }
}
