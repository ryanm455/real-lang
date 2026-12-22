use super::*;
use crate::ffi::RegisterAggregate;

impl FunctionTranslator<'_> {
    // Load actual leaves rather than copying their padding into registers.
    pub(super) fn pack_foreign(
        &mut self,
        storage: Value,
        layout: &Layout,
        aggregate: &RegisterAggregate,
    ) -> Vec<Value> {
        if let Some(scalar) = layout.scalar {
            let lane = aggregate.lanes[0].ty;
            return vec![if scalar == lane {
                storage
            } else {
                self.builder.ins().uextend(lane, storage)
            }];
        }
        aggregate
            .lanes
            .iter()
            .map(|lane| {
                if lane.ty == types::F64 {
                    return self.builder.ins().load(
                        types::F64,
                        MemFlags::trusted(),
                        storage,
                        lane.fields[0].internal_offset as i32,
                    );
                }
                let mut word = self.builder.ins().iconst(types::I64, 0);
                for field in &lane.fields {
                    let mut bits = self.builder.ins().load(
                        field.ty,
                        MemFlags::trusted(),
                        storage,
                        field.internal_offset as i32,
                    );
                    if field.ty != types::I64 {
                        bits = self.builder.ins().uextend(types::I64, bits);
                    }
                    if field.abi_offset != lane.offset {
                        bits = self
                            .builder
                            .ins()
                            .ishl_imm(bits, i64::from((field.abi_offset - lane.offset) * 8));
                    }
                    word = self.builder.ins().bor(word, bits);
                }
                word
            })
            .collect()
    }

    pub(super) fn unpack_foreign(
        &mut self,
        values: &[Value],
        layout: &Layout,
        aggregate: &RegisterAggregate,
    ) -> Value {
        if let Some(scalar) = layout.scalar {
            let lane = aggregate.lanes[0].ty;
            return if scalar == lane {
                values[0]
            } else {
                self.builder.ins().ireduce(scalar, values[0])
            };
        }
        let storage = self.allocate(layout);
        for (lane, &value) in aggregate.lanes.iter().zip(values) {
            if lane.ty == types::F64 {
                self.builder.ins().store(
                    MemFlags::trusted(),
                    value,
                    storage,
                    lane.fields[0].internal_offset as i32,
                );
                continue;
            }
            for field in &lane.fields {
                let mut bits = value;
                if field.abi_offset != lane.offset {
                    bits = self
                        .builder
                        .ins()
                        .ushr_imm(bits, i64::from((field.abi_offset - lane.offset) * 8));
                }
                if field.ty != types::I64 {
                    bits = self.builder.ins().ireduce(field.ty, bits);
                }
                self.builder.ins().store(
                    MemFlags::trusted(),
                    bits,
                    storage,
                    field.internal_offset as i32,
                );
            }
        }
        storage
    }
}
