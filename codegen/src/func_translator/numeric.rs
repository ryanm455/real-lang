use super::*;
use cranelift_codegen::ir::{TrapCode, condcodes::FloatCC};

impl FunctionTranslator<'_> {
    pub(super) fn translate_numeric_builtin(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Option<Value> {
        Some(match (name, args) {
            ("Builtin_int_to_byte", [value]) => self.builder.ins().ireduce(types::I8, *value),
            ("Builtin_byte_to_int", [byte]) => self.builder.ins().uextend(types::I64, *byte),
            ("Builtin_int64_add", [a, b]) => self.builder.ins().iadd(*a, *b),
            ("Builtin_int64_sub", [a, b]) => self.builder.ins().isub(*a, *b),
            ("Builtin_int64_mul", [a, b]) => self.builder.ins().imul(*a, *b),
            ("Builtin_int64_div", [a, b]) => self.builder.ins().sdiv(*a, *b),
            ("Builtin_int64_rem", [a, b]) => self.builder.ins().srem(*a, *b),
            ("Builtin_int64_and", [a, b]) => self.builder.ins().band(*a, *b),
            ("Builtin_int64_or", [a, b]) => self.builder.ins().bor(*a, *b),
            ("Builtin_int64_xor", [a, b]) => self.builder.ins().bxor(*a, *b),
            ("Builtin_int64_not", [value]) => self.builder.ins().bnot(*value),
            ("Builtin_int64_shl" | "Builtin_int64_shr", [value, count]) => {
                let invalid = self
                    .builder
                    .ins()
                    .icmp_imm(IntCC::UnsignedGreaterThan, *count, 63);
                self.builder
                    .ins()
                    .trapnz(invalid, TrapCode::IntegerOverflow);
                if name == "Builtin_int64_shl" {
                    self.builder.ins().ishl(*value, *count)
                } else {
                    self.builder.ins().sshr(*value, *count)
                }
            }
            ("Builtin_int64_eq" | "Builtin_bool_eq", [a, b]) => {
                self.builder.ins().icmp(IntCC::Equal, *a, *b)
            }
            ("Builtin_float64_eq", [a, b]) => self.builder.ins().fcmp(FloatCC::Equal, *a, *b),
            ("Builtin_int64_ne" | "Builtin_bool_neq", [a, b]) => {
                self.builder.ins().icmp(IntCC::NotEqual, *a, *b)
            }
            ("Builtin_float64_ne", [a, b]) => self.builder.ins().fcmp(FloatCC::NotEqual, *a, *b),
            ("Builtin_int64_lt", [a, b]) => self.builder.ins().icmp(IntCC::SignedLessThan, *a, *b),
            ("Builtin_float64_lt", [a, b]) => self.builder.ins().fcmp(FloatCC::LessThan, *a, *b),
            ("Builtin_int64_gt", [a, b]) => {
                self.builder.ins().icmp(IntCC::SignedGreaterThan, *a, *b)
            }
            ("Builtin_float64_gt", [a, b]) => self.builder.ins().fcmp(FloatCC::GreaterThan, *a, *b),
            ("Builtin_int64_le", [a, b]) => {
                self.builder
                    .ins()
                    .icmp(IntCC::SignedLessThanOrEqual, *a, *b)
            }
            ("Builtin_float64_le", [a, b]) => {
                self.builder.ins().fcmp(FloatCC::LessThanOrEqual, *a, *b)
            }
            ("Builtin_int64_ge", [a, b]) => {
                self.builder
                    .ins()
                    .icmp(IntCC::SignedGreaterThanOrEqual, *a, *b)
            }
            ("Builtin_float64_ge", [a, b]) => {
                self.builder.ins().fcmp(FloatCC::GreaterThanOrEqual, *a, *b)
            }
            ("Builtin_float64_add", [a, b]) => self.builder.ins().fadd(*a, *b),
            ("Builtin_float64_sub", [a, b]) => self.builder.ins().fsub(*a, *b),
            ("Builtin_float64_mul", [a, b]) => self.builder.ins().fmul(*a, *b),
            ("Builtin_float64_div", [a, b]) => self.builder.ins().fdiv(*a, *b),
            ("Builtin_float64_abs", [value]) => self.builder.ins().fabs(*value),
            ("Builtin_float64_sqrt", [value]) => self.builder.ins().sqrt(*value),
            ("Builtin_float64_floor", [value]) => self.builder.ins().floor(*value),
            ("Builtin_float64_ceil", [value]) => self.builder.ins().ceil(*value),
            ("Builtin_float64_nearest", [value]) => self.builder.ins().nearest(*value),
            ("Builtin_float64_trunc", [value]) => self.builder.ins().trunc(*value),
            ("Builtin_int64_to_float64", [value]) => {
                self.builder.ins().fcvt_from_sint(types::F64, *value)
            }
            ("Builtin_float64_to_int64", [value]) => {
                self.builder.ins().fcvt_to_sint(types::I64, *value)
            }
            _ => return None,
        })
    }
}
