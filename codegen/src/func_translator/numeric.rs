use super::*;
use cranelift_codegen::ir::{TrapCode, condcodes::FloatCC};
use ir::Intrinsic;

impl FunctionTranslator<'_> {
    pub(super) fn translate_numeric_intrinsic(
        &mut self,
        op: Intrinsic,
        args: &[Value],
    ) -> Option<Value> {
        use Intrinsic::*;
        match (op, args) {
            (IntEq | BoolEq, [a, b]) => Some(self.builder.ins().icmp(IntCC::Equal, *a, *b)),
            (IntNe | BoolNe, [a, b]) => Some(self.builder.ins().icmp(IntCC::NotEqual, *a, *b)),
            (IntLt, [a, b]) => Some(self.builder.ins().icmp(IntCC::SignedLessThan, *a, *b)),
            (IntGt, [a, b]) => Some(self.builder.ins().icmp(IntCC::SignedGreaterThan, *a, *b)),
            (IntLe, [a, b]) => Some(
                self.builder
                    .ins()
                    .icmp(IntCC::SignedLessThanOrEqual, *a, *b),
            ),
            (IntGe, [a, b]) => Some(self.builder.ins().icmp(
                IntCC::SignedGreaterThanOrEqual,
                *a,
                *b,
            )),
            (FloatEq, [a, b]) => Some(self.builder.ins().fcmp(FloatCC::Equal, *a, *b)),
            (FloatNe, [a, b]) => Some(self.builder.ins().fcmp(FloatCC::NotEqual, *a, *b)),
            (FloatLt, [a, b]) => Some(self.builder.ins().fcmp(FloatCC::LessThan, *a, *b)),
            (FloatGt, [a, b]) => Some(self.builder.ins().fcmp(FloatCC::GreaterThan, *a, *b)),
            (FloatLe, [a, b]) => Some(self.builder.ins().fcmp(FloatCC::LessThanOrEqual, *a, *b)),
            (FloatGe, [a, b]) => Some(self.builder.ins().fcmp(FloatCC::GreaterThanOrEqual, *a, *b)),
            (IntAdd, [a, b]) => Some(self.builder.ins().iadd(*a, *b)),
            (IntSub, [a, b]) => Some(self.builder.ins().isub(*a, *b)),
            (IntMul, [a, b]) => Some(self.builder.ins().imul(*a, *b)),
            (IntDiv, [a, b]) => Some(self.builder.ins().sdiv(*a, *b)),
            (IntRem, [a, b]) => Some(self.builder.ins().srem(*a, *b)),
            (IntAnd, [a, b]) => Some(self.builder.ins().band(*a, *b)),
            (IntOr, [a, b]) => Some(self.builder.ins().bor(*a, *b)),
            (IntXor, [a, b]) => Some(self.builder.ins().bxor(*a, *b)),
            (IntShl, [a, b]) => {
                self.trap_if_imm(
                    *b,
                    IntCC::UnsignedGreaterThan,
                    63,
                    TrapCode::IntegerOverflow,
                );
                Some(self.builder.ins().ishl(*a, *b))
            }
            (IntShr, [a, b]) => {
                self.trap_if_imm(
                    *b,
                    IntCC::UnsignedGreaterThan,
                    63,
                    TrapCode::IntegerOverflow,
                );
                Some(self.builder.ins().sshr(*a, *b))
            }
            (FloatAdd, [a, b]) => Some(self.builder.ins().fadd(*a, *b)),
            (FloatSub, [a, b]) => Some(self.builder.ins().fsub(*a, *b)),
            (FloatMul, [a, b]) => Some(self.builder.ins().fmul(*a, *b)),
            (FloatDiv, [a, b]) => Some(self.builder.ins().fdiv(*a, *b)),
            (IntToByte, [v]) => Some(self.builder.ins().ireduce(types::I8, *v)),
            (ByteToInt, [v]) => Some(self.builder.ins().uextend(types::I64, *v)),
            (IntNot, [v]) => Some(self.builder.ins().bnot(*v)),
            (FloatAbs, [v]) => Some(self.builder.ins().fabs(*v)),
            (FloatSqrt, [v]) => Some(self.builder.ins().sqrt(*v)),
            (FloatFloor, [v]) => Some(self.builder.ins().floor(*v)),
            (FloatCeil, [v]) => Some(self.builder.ins().ceil(*v)),
            (FloatNearest, [v]) => Some(self.builder.ins().nearest(*v)),
            (FloatTrunc, [v]) => Some(self.builder.ins().trunc(*v)),
            (IntToFloat, [v]) => Some(self.builder.ins().fcvt_from_sint(types::F64, *v)),
            (FloatToInt, [v]) => Some(self.builder.ins().fcvt_to_sint(types::I64, *v)),
            _ => None,
        }
    }
}
