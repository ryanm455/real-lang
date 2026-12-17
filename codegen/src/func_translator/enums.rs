use super::*;

impl FunctionTranslator<'_> {
    pub(super) fn translate_case(
        &mut self,
        layout: &Layout,
        (case, payload): &(Symbol, ast::Expr),
    ) -> Result<Value, Located<CodegenError>> {
        let storage = self.allocate(layout);
        let index = layout.cases.iter().position(|c| c == case).unwrap();
        let tag = self.builder.ins().iconst(types::I8, index as i64);
        self.builder.ins().store(MemFlags::new(), tag, storage, 0);
        if let Some((_, offset, field)) = layout.fields.iter().find(|(n, _, _)| n == case) {
            let value = self.translate_expr(payload)?;
            let addr = self.builder.ins().iadd_imm(storage, i64::from(*offset));
            self.write_at(addr, value, field);
        }
        Ok(storage)
    }

    pub(super) fn translate_match(
        &mut self,
        expr: &ast::Expr,
        m: &ast::MatchExpr,
    ) -> Result<Value, Located<CodegenError>> {
        let subject = self.translate_expr(&m.subject)?;
        let layout = self.layouts.value(&m.subject.ty, self.store)?;
        let result = self.layouts.get(&expr.ty, self.store)?;
        let slot = (result.size > 0).then(|| self.allocate(&result));
        let tag = self
            .builder
            .ins()
            .load(types::I8, MemFlags::new(), subject, 0);
        let end = self.builder.create_block();
        let mut dispatch = cranelift::frontend::Switch::new();
        let mut blocks = vec![];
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
        for (arm, block) in m.arms.iter().zip(blocks) {
            self.builder.seal_block(block);
            self.builder.switch_to_block(block);
            self.value_env.enter_scope();
            if let Some(local) = arm.binding {
                let (_, offset, field) = layout
                    .fields
                    .iter()
                    .find(|(n, _, _)| *n == arm.case)
                    .unwrap();
                let addr = self.builder.ins().iadd_imm(subject, i64::from(*offset));
                let payload = self.read_at(addr, field);
                let var = self.new_variable(local, self.builder.func.dfg.value_type(payload));
                self.builder.def_var(var, payload);
            }
            let value = self.translate_expr(&arm.value)?;
            if let Some(slot) = slot {
                self.write_at(slot, value, &result);
            }
            for cleanup in &arm.cleanup {
                self.translate_expr(cleanup)?;
            }
            self.value_env.exit_scope();
            self.builder.ins().jump(end, &[]);
        }
        self.builder.seal_block(end);
        self.builder.switch_to_block(end);
        Ok(if let Some(slot) = slot {
            self.read_at(slot, &result)
        } else {
            self.null()
        })
    }
}
