use super::*;
use cranelift_codegen::ir::{TrapCode, condcodes::FloatCC};

impl FunctionTranslator<'_> {
    pub(super) fn translate_numeric_builtin(
        &mut self,
        name: &str,
        args: &[Value],
    ) -> Option<Value> {
        let name = name.strip_prefix("Builtin_")?;
        match *args {
            [a, b] => {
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
                    return Some(self.builder.ins().icmp(cc, a, b));
                }
                if let Some(op) = name.strip_prefix("float64_")
                    && let Some((_, cc)) = cmp(op)
                {
                    return Some(self.builder.ins().fcmp(cc, a, b));
                }
                if matches!(name, "int64_shl" | "int64_shr") {
                    self.trap_if_imm(b, IntCC::UnsignedGreaterThan, 63, TrapCode::IntegerOverflow);
                }
                let ins = self.builder.ins();
                Some(match name {
                    "int64_add" => ins.iadd(a, b),
                    "int64_sub" => ins.isub(a, b),
                    "int64_mul" => ins.imul(a, b),
                    "int64_div" => ins.sdiv(a, b),
                    "int64_rem" => ins.srem(a, b),
                    "int64_and" => ins.band(a, b),
                    "int64_or" => ins.bor(a, b),
                    "int64_xor" => ins.bxor(a, b),
                    "int64_shl" => ins.ishl(a, b),
                    "int64_shr" => ins.sshr(a, b),
                    "float64_add" => ins.fadd(a, b),
                    "float64_sub" => ins.fsub(a, b),
                    "float64_mul" => ins.fmul(a, b),
                    "float64_div" => ins.fdiv(a, b),
                    _ => return None,
                })
            }
            [v] => {
                let ins = self.builder.ins();
                Some(match name {
                    "int_to_byte" => ins.ireduce(types::I8, v),
                    "byte_to_int" => ins.uextend(types::I64, v),
                    "int64_not" => ins.bnot(v),
                    "float64_abs" => ins.fabs(v),
                    "float64_sqrt" => ins.sqrt(v),
                    "float64_floor" => ins.floor(v),
                    "float64_ceil" => ins.ceil(v),
                    "float64_nearest" => ins.nearest(v),
                    "float64_trunc" => ins.trunc(v),
                    "int64_to_float64" => ins.fcvt_from_sint(types::F64, v),
                    "float64_to_int64" => ins.fcvt_to_sint(types::I64, v),
                    _ => return None,
                })
            }
            _ => None,
        }
    }
}
