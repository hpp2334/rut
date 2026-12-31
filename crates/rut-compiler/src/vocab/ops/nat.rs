/// The float math natives reached through the `primitive float32`/`float64`
/// member tables: one variant per member and width. The width rides the
/// variant (the float32 slot is widened at rest); the lowering table is
/// `crate::vocab::primitives::float_member`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Nat {
    /// `x.sqrt()` through `x.signum()` — the f64 rows: the Rust method
    /// on the widened slot (`pow` → `powf`, `fma` → `mul_add`,
    /// `signum` keeps the JS `Math.sign` law). recv = the receiver,
    /// args = the member's operand tail, `dst` is the float64 answer.
    F64Sqrt,
    F64Floor,
    F64Ceil,
    F64Round,
    F64Trunc,
    F64Exp,
    F64Ln,
    F64Log2,
    F64Log10,
    F64Sin,
    F64Cos,
    F64Tan,
    F64Asin,
    F64Acos,
    F64Atan,
    F64Sinh,
    F64Cosh,
    F64Tanh,
    /// `x.pow(y)` — `f64::powf(y)`
    F64Pow,
    /// `x.atan2(y)` — the receiver is the `y` of `atan2(y, x)`
    /// (`f64::atan2(y)`; the old host row's operand order)
    F64Atan2,
    F64Hypot,
    F64Copysign,
    /// `x.fma(y, z)` — `x.mul_add(y, z)`
    F64Fma,
    F64Abs,
    F64Min,
    F64Max,
    /// JS `Math.sign` law: ±0 stay 0, NaN passes through
    F64Signum,
    /// the float32 twins: the same members, computed through the `float32`
    /// method and stored WIDENED (read the slot, round through `float32`,
    /// `Slot::float` the widened answer — the arithmetic law)
    F32Sqrt,
    F32Floor,
    F32Ceil,
    F32Round,
    F32Trunc,
    F32Exp,
    F32Ln,
    F32Log2,
    F32Log10,
    F32Sin,
    F32Cos,
    F32Tan,
    F32Asin,
    F32Acos,
    F32Atan,
    F32Sinh,
    F32Cosh,
    F32Tanh,
    F32Pow,
    F32Atan2,
    F32Hypot,
    F32Copysign,
    F32Fma,
    F32Abs,
    F32Min,
    F32Max,
    F32Signum,
}
