use super::*;
use cranelift_codegen::ir::{TrapCode, condcodes::FloatCC};

impl FunctionTranslator<'_> {
    pub(super) fn translate_numeric_builtin(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Option<Value> {
        let name = name.strip_prefix("Builtin_")?;
        if let [a, b] = args {
            let cmp = |op| match op {
                "eq" => Some((IntCC::Equal, FloatCC::Equal)),
                "ne" | "neq" => Some((IntCC::NotEqual, FloatCC::NotEqual)),
                "lt" => Some((IntCC::SignedLessThan, FloatCC::LessThan)),
                "gt" => Some((IntCC::SignedGreaterThan, FloatCC::GreaterThan)),
                "le" => Some((IntCC::SignedLessThanOrEqual, FloatCC::LessThanOrEqual)),
                "ge" => Some((IntCC::SignedGreaterThanOrEqual, FloatCC::GreaterThanOrEqual)),
                _ => None,
            };
            if let Some(op) = name
                .strip_prefix("int64_")
                .or_else(|| name.strip_prefix("bool_"))
                && let Some((cc, _)) = cmp(op)
            {
                return Some(self.builder.ins().icmp(cc, *a, *b));
            }
            if let Some(op) = name.strip_prefix("float64_")
                && let Some((_, cc)) = cmp(op)
            {
                return Some(self.builder.ins().fcmp(cc, *a, *b));
            }
        }
        Some(match (name, args) {
            ("int_to_byte", [value]) => self.builder.ins().ireduce(types::I8, *value),
            ("byte_to_int", [byte]) => self.builder.ins().uextend(types::I64, *byte),
            ("int64_add", [a, b]) => self.builder.ins().iadd(*a, *b),
            ("int64_sub", [a, b]) => self.builder.ins().isub(*a, *b),
            ("int64_mul", [a, b]) => self.builder.ins().imul(*a, *b),
            ("int64_div", [a, b]) => self.builder.ins().sdiv(*a, *b),
            ("int64_rem", [a, b]) => self.builder.ins().srem(*a, *b),
            ("int64_and", [a, b]) => self.builder.ins().band(*a, *b),
            ("int64_or", [a, b]) => self.builder.ins().bor(*a, *b),
            ("int64_xor", [a, b]) => self.builder.ins().bxor(*a, *b),
            ("int64_not", [value]) => self.builder.ins().bnot(*value),
            ("int64_shl" | "int64_shr", [value, count]) => {
                self.trap_if_imm(*count, IntCC::UnsignedGreaterThan, 63, TrapCode::IntegerOverflow);
                if name == "int64_shl" {
                    self.builder.ins().ishl(*value, *count)
                } else {
                    self.builder.ins().sshr(*value, *count)
                }
            }
            ("float64_add", [a, b]) => self.builder.ins().fadd(*a, *b),
            ("float64_sub", [a, b]) => self.builder.ins().fsub(*a, *b),
            ("float64_mul", [a, b]) => self.builder.ins().fmul(*a, *b),
            ("float64_div", [a, b]) => self.builder.ins().fdiv(*a, *b),
            ("float64_abs", [value]) => self.builder.ins().fabs(*value),
            ("float64_sqrt", [value]) => self.builder.ins().sqrt(*value),
            ("float64_floor", [value]) => self.builder.ins().floor(*value),
            ("float64_ceil", [value]) => self.builder.ins().ceil(*value),
            ("float64_nearest", [value]) => self.builder.ins().nearest(*value),
            ("float64_trunc", [value]) => self.builder.ins().trunc(*value),
            ("int64_to_float64", [value]) => {
                self.builder.ins().fcvt_from_sint(types::F64, *value)
            }
            ("float64_to_int64", [value]) => {
                self.builder.ins().fcvt_to_sint(types::I64, *value)
            }
            _ => return None,
        })
    }
}
