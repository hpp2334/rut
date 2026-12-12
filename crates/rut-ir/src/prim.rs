//! The ambient primitive-member tables — the builtin surface the
//! engine lowers inline: the integer-method table ([`prim_methods`]),
//! the boot-primitive set, and the floating members' lowering/nat
//! bookkeeping.

use crate::ops::Intrinsic;
use crate::sym::{self, IdentId};

/// The integer primitives' numeric-method lowering table: `(receiver
/// prim, method name, intrinsic)` — one row per (prim × op). The
/// members are declared on the integer `primitive` bodies in
/// `rut/builtin/src/primitives.rut`; the checker validates the source
/// member set against this table and rut-lir expands the call inline
/// off the receiver's width. AMBIENT like the primitives themselves.
pub fn prim_methods() -> Vec<(crate::types::TypeId, IdentId, crate::ops::Intrinsic)> {
    use crate::ops::Intrinsic::*;
    use crate::types::{TY_I16, TY_I32, TY_I64, TY_I8, TY_U16, TY_U32, TY_U64, TY_U8};
    const OPS: &[(IdentId, Intrinsic)] = &[
        (sym::WRAPPING_ADD, WrappingAdd),
        (sym::WRAPPING_SUB, WrappingSub),
        (sym::WRAPPING_MUL, WrappingMul),
        (sym::WRAPPING_SHL, WrappingShl),
        (sym::SATURATING_ADD, SaturatingAdd),
        (sym::SATURATING_SUB, SaturatingSub),
        (sym::SATURATING_MUL, SaturatingMul),
        (sym::CHECKED_ADD, CheckedAdd),
        (sym::CHECKED_SUB, CheckedSub),
        (sym::CHECKED_MUL, CheckedMul),
    ];
    [TY_I8, TY_I16, TY_I32, TY_I64, TY_U8, TY_U16, TY_U32, TY_U64]
        .iter()
        .flat_map(|&prim| OPS.iter().map(move |&(name, i)| (prim, name, i)))
        .collect()
}

/// The boot primitive names a `primitive <name> { .. }` item may
/// declare (the plan's prelude is exactly this set). `str`, `bytes`,
/// `opaque`, and `map` declare members; the float primitives declare
/// the float math surface (`sqrt`..`signum`, engine-executed);
/// `bool`/`nil` declare none. `map` is the one generic boot primitive
/// (two type parameters); a set is not a primitive.
pub fn is_boot_primitive(name: IdentId) -> bool {
    use crate::types::{
        TY_BOOL, TY_BYTES, TY_F32, TY_F64, TY_I16, TY_I32, TY_I64, TY_I8, TY_NIL, TY_OPAQUE,
        TY_STR, TY_U16, TY_U32, TY_U64, TY_U8,
    };
    if name == sym::MAP {
        return true;
    }
    [
        TY_NIL, TY_BOOL, TY_STR, TY_BYTES, TY_F32, TY_F64, TY_I8, TY_I16, TY_I32, TY_I64, TY_U8,
        TY_U16, TY_U32, TY_U64, TY_OPAQUE,
    ]
    .iter()
    .any(|&t| sym::primitive_name(t) == Some(name))
}

/// Is `(prim, member)` a lowered primitive member? The source
/// `primitive` bodies may declare only these; anything else is a
/// compile error (the lowering table is the law).
pub fn is_lowered_prim_member(prim: IdentId, member: IdentId) -> bool {
    if prim == sym::MAP {
        return matches!(
            member,
            m if m == sym::NEW
                || m == sym::WITH_CAPACITY
                || m == sym::PUT
                || m == sym::GET
                || m == sym::HAS
                || m == sym::REMOVE
                || m == sym::LEN
        );
    }
    if prim == sym::STR {
        return matches!(
            member,
            m if m == sym::LEN
                || m == sym::CODE_AT
                || m == sym::SLICE
                || m == sym::STARTS_WITH
                || m == sym::FROM_CODE
                || m == sym::JOIN
        );
    }
    if prim == sym::BYTES {
        return matches!(
            member,
            m if m == sym::LEN
                || m == sym::SLICE
                || m == sym::ZEROED
                || m == sym::FROM
                || m == sym::CONCAT
        );
    }
    if prim == sym::OPAQUE {
        return member == sym::DOWNCAST;
    }
    // the float primitives' member surface: the one table answers
    // both widths (`primitive f32`/`f64` declare the float math
    // members; the checker validates the bodies against this)
    if prim == sym::F32 || prim == sym::F64 {
        return float_member(prim, member).is_some();
    }
    prim_methods()
        .iter()
        .any(|(recv, n, _)| sym::primitive_name(*recv) == Some(prim) && *n == member)
}

/// The float primitives' numeric-method lowering table: `(receiver
/// prim, member) -> the per-width native`. ONE home — the checker
/// validates the `primitive f32`/`f64` bodies' declared members
/// against it (`is_lowered_prim_member`) and rut-lir lowers the
/// receiver call off it. AMBIENT like the primitives themselves; the
/// width rides the answered `Nat` (the f32 slot is widened at rest).
/// The row order is the surface order: the 18 unary libm members,
/// then `pow`/`atan2`/`hypot`/`copysign`, then `fma`, then the float
/// helpers `abs`/`min`/`max`/`signum`.
pub fn float_member(prim: IdentId, member: IdentId) -> Option<crate::ops::Nat> {
    use crate::ops::Nat;
    let (f64_row, member_of) = match prim {
        p if p == sym::F64 => (true, member),
        p if p == sym::F32 => (false, member),
        _ => return None,
    };
    let nat = match member_of {
        m if m == sym::SQRT => Nat::F64Sqrt,
        m if m == sym::FLOOR => Nat::F64Floor,
        m if m == sym::CEIL => Nat::F64Ceil,
        m if m == sym::ROUND => Nat::F64Round,
        m if m == sym::TRUNC => Nat::F64Trunc,
        m if m == sym::EXP => Nat::F64Exp,
        m if m == sym::LN => Nat::F64Ln,
        m if m == sym::LOG2 => Nat::F64Log2,
        m if m == sym::LOG10 => Nat::F64Log10,
        m if m == sym::SIN => Nat::F64Sin,
        m if m == sym::COS => Nat::F64Cos,
        m if m == sym::TAN => Nat::F64Tan,
        m if m == sym::ASIN => Nat::F64Asin,
        m if m == sym::ACOS => Nat::F64Acos,
        m if m == sym::ATAN => Nat::F64Atan,
        m if m == sym::SINH => Nat::F64Sinh,
        m if m == sym::COSH => Nat::F64Cosh,
        m if m == sym::TANH => Nat::F64Tanh,
        m if m == sym::POW => Nat::F64Pow,
        m if m == sym::ATAN2 => Nat::F64Atan2,
        m if m == sym::HYPOT => Nat::F64Hypot,
        m if m == sym::COPYSIGN => Nat::F64Copysign,
        m if m == sym::FMA => Nat::F64Fma,
        m if m == sym::ABS => Nat::F64Abs,
        m if m == sym::MIN => Nat::F64Min,
        m if m == sym::MAX => Nat::F64Max,
        m if m == sym::SIGNUM => Nat::F64Signum,
        _ => return None,
    };
    Some(match (f64_row, nat) {
        // the f32 twin is the same member one block down (the enum's
        // two 27-variant blocks answer each other 1:1)
        (false, n) => match n {
            Nat::F64Sqrt => Nat::F32Sqrt,
            Nat::F64Floor => Nat::F32Floor,
            Nat::F64Ceil => Nat::F32Ceil,
            Nat::F64Round => Nat::F32Round,
            Nat::F64Trunc => Nat::F32Trunc,
            Nat::F64Exp => Nat::F32Exp,
            Nat::F64Ln => Nat::F32Ln,
            Nat::F64Log2 => Nat::F32Log2,
            Nat::F64Log10 => Nat::F32Log10,
            Nat::F64Sin => Nat::F32Sin,
            Nat::F64Cos => Nat::F32Cos,
            Nat::F64Tan => Nat::F32Tan,
            Nat::F64Asin => Nat::F32Asin,
            Nat::F64Acos => Nat::F32Acos,
            Nat::F64Atan => Nat::F32Atan,
            Nat::F64Sinh => Nat::F32Sinh,
            Nat::F64Cosh => Nat::F32Cosh,
            Nat::F64Tanh => Nat::F32Tanh,
            Nat::F64Pow => Nat::F32Pow,
            Nat::F64Atan2 => Nat::F32Atan2,
            Nat::F64Hypot => Nat::F32Hypot,
            Nat::F64Copysign => Nat::F32Copysign,
            Nat::F64Fma => Nat::F32Fma,
            Nat::F64Abs => Nat::F32Abs,
            Nat::F64Min => Nat::F32Min,
            Nat::F64Max => Nat::F32Max,
            Nat::F64Signum => Nat::F32Signum,
            _ => unreachable!("float_member: non-float row"),
        },
        (true, n) => n,
    })
}

/// The argument tail a float member takes (the receiver excluded):
/// the unary libm members and the helpers take none, the binary
/// members one, `fma` two. The lowering lane's arity gate reads this —
/// the signature data rides beside the table.
pub fn float_member_args(nat: crate::ops::Nat) -> u8 {
    use crate::ops::Nat;
    match nat {
        Nat::F64Fma | Nat::F32Fma => 2,
        Nat::F64Pow
        | Nat::F32Pow
        | Nat::F64Atan2
        | Nat::F32Atan2
        | Nat::F64Hypot
        | Nat::F32Hypot
        | Nat::F64Copysign
        | Nat::F32Copysign
        | Nat::F64Min
        | Nat::F32Min
        | Nat::F64Max
        | Nat::F32Max => 1,
        _ => 0,
    }
}
