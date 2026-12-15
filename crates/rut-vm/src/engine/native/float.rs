//! The float math natives — the float primitives' own member surface
//! (`x.sqrt()`), reached from `call_nat`. The f64 rows apply the Rust
//! method to the widened slot; the f32 twins compute through the `f32`
//! method and store WIDENED — the slot is an f64 at rest, the width
//! rides the op, never the value (the arithmetic law). Semantics carry
//! over exactly from the retired host rows: `pow` → `powf`, `fma` →
//! `mul_add`, `atan2` keeps the `y`-first operand order (the receiver
//! IS the `y`), and `signum` keeps the JS `Math.sign` law (±0 stay 0,
//! NaN passes through — Rust's `signum` would map +0.0 to 1.0).
use super::*;

/// JS `Math.sign` semantics (the retired host row's law), one body at
/// both widths — the f32 row rides the f64 law and rounds back.
fn signum_js(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else if x == 0.0 {
        0.0
    } else {
        x // NaN
    }
}

/// one unary row: the nat and the Rust method that answers it
type UnaryRow<T> = (Nat, fn(T) -> T);

/// The 18 unary libm members, one row per nat with the Rust method as
/// the body — the retired host table's shape (one list per width,
/// surface order). The binary/ternary/helper rows read their operand
/// tail and are spelled beside the dispatch below.
const F64_UNARY: &[UnaryRow<f64>] = &[
    (Nat::F64Sqrt, f64::sqrt),
    (Nat::F64Floor, f64::floor),
    (Nat::F64Ceil, f64::ceil),
    (Nat::F64Round, f64::round),
    (Nat::F64Trunc, f64::trunc),
    (Nat::F64Exp, f64::exp),
    (Nat::F64Ln, f64::ln),
    (Nat::F64Log2, f64::log2),
    (Nat::F64Log10, f64::log10),
    (Nat::F64Sin, f64::sin),
    (Nat::F64Cos, f64::cos),
    (Nat::F64Tan, f64::tan),
    (Nat::F64Asin, f64::asin),
    (Nat::F64Acos, f64::acos),
    (Nat::F64Atan, f64::atan),
    (Nat::F64Sinh, f64::sinh),
    (Nat::F64Cosh, f64::cosh),
    (Nat::F64Tanh, f64::tanh),
];

/// the f32 twins — the same 18 members on `f32` (the row order is the
/// f64 table's)
const F32_UNARY: &[UnaryRow<f32>] = &[
    (Nat::F32Sqrt, f32::sqrt),
    (Nat::F32Floor, f32::floor),
    (Nat::F32Ceil, f32::ceil),
    (Nat::F32Round, f32::round),
    (Nat::F32Trunc, f32::trunc),
    (Nat::F32Exp, f32::exp),
    (Nat::F32Ln, f32::ln),
    (Nat::F32Log2, f32::log2),
    (Nat::F32Log10, f32::log10),
    (Nat::F32Sin, f32::sin),
    (Nat::F32Cos, f32::cos),
    (Nat::F32Tan, f32::tan),
    (Nat::F32Asin, f32::asin),
    (Nat::F32Acos, f32::acos),
    (Nat::F32Atan, f32::atan),
    (Nat::F32Sinh, f32::sinh),
    (Nat::F32Cosh, f32::cosh),
    (Nat::F32Tanh, f32::tanh),
];

impl Vm {
    pub(super) fn call_float_nat(
        &mut self,
        nat: Nat,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let x = self.reg(recv.unwrap());
        let r = match nat {
            // the binary members: the receiver leads, the operand tail
            // follows (`x.atan2(y)` — the receiver is the `y` of
            // atan2(y, x), the old host row's operand order)
            Nat::F64Pow => {
                let y = unsafe { self.reg(args[0]).f };
                Slot::float(unsafe { x.f }.powf(y))
            }
            Nat::F64Atan2 => {
                let x2 = unsafe { self.reg(args[0]).f };
                Slot::float(unsafe { x.f }.atan2(x2))
            }
            Nat::F64Hypot => {
                let y = unsafe { self.reg(args[0]).f };
                Slot::float(unsafe { x.f }.hypot(y))
            }
            Nat::F64Copysign => {
                let y = unsafe { self.reg(args[0]).f };
                Slot::float(unsafe { x.f }.copysign(y))
            }
            // the ternary fma: x.mul_add(y, z)
            Nat::F64Fma => {
                let y = unsafe { self.reg(args[0]).f };
                let z = unsafe { self.reg(args[1]).f };
                Slot::float(unsafe { x.f }.mul_add(y, z))
            }
            Nat::F64Abs => Slot::float(unsafe { x.f }.abs()),
            Nat::F64Min => {
                let y = unsafe { self.reg(args[0]).f };
                Slot::float(unsafe { x.f }.min(y))
            }
            Nat::F64Max => {
                let y = unsafe { self.reg(args[0]).f };
                Slot::float(unsafe { x.f }.max(y))
            }
            // the JS `Math.sign` law (±0 stay 0, NaN passes through)
            Nat::F64Signum => Slot::float(signum_js(unsafe { x.f })),
            Nat::F32Pow => {
                let y = unsafe { self.reg(args[0]).f } as f32;
                Slot::float((unsafe { x.f } as f32).powf(y) as f64)
            }
            Nat::F32Atan2 => {
                let x2 = unsafe { self.reg(args[0]).f } as f32;
                Slot::float((unsafe { x.f } as f32).atan2(x2) as f64)
            }
            Nat::F32Hypot => {
                let y = unsafe { self.reg(args[0]).f } as f32;
                Slot::float((unsafe { x.f } as f32).hypot(y) as f64)
            }
            Nat::F32Copysign => {
                let y = unsafe { self.reg(args[0]).f } as f32;
                Slot::float((unsafe { x.f } as f32).copysign(y) as f64)
            }
            Nat::F32Fma => {
                let y = unsafe { self.reg(args[0]).f } as f32;
                let z = unsafe { self.reg(args[1]).f } as f32;
                Slot::float((unsafe { x.f } as f32).mul_add(y, z) as f64)
            }
            Nat::F32Abs => Slot::float((unsafe { x.f } as f32).abs() as f64),
            Nat::F32Min => {
                let y = unsafe { self.reg(args[0]).f } as f32;
                Slot::float((unsafe { x.f } as f32).min(y) as f64)
            }
            Nat::F32Max => {
                let y = unsafe { self.reg(args[0]).f } as f32;
                Slot::float((unsafe { x.f } as f32).max(y) as f64)
            }
            Nat::F32Signum => Slot::float(signum_js(unsafe { x.f }) as f32 as f64),
            // the 18 unary rows ride their per-width table: the f64 row
            // applies the method to the widened slot, the f32 twin
            // rounds through f32 and stores widened
            _ => {
                let f64_row = F64_UNARY.iter().find(|(n, _)| *n == nat);
                let f32_row = F32_UNARY.iter().find(|(n, _)| *n == nat);
                match (f64_row, f32_row) {
                    (Some((_, m)), None) => Slot::float(m(unsafe { x.f })),
                    (None, Some((_, m))) => Slot::float(m(unsafe { x.f } as f32) as f64),
                    _ => unreachable!("call_float_nat: not a float-math nat"),
                }
            }
        };
        self.store_result(dst, r)
    }
}
