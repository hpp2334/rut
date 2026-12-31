use crate::vocab::ops::Intrinsic;
use rut_ast::sym;
use rut_ast::IdentId;

/// The integer primitives' numeric-method lowering table: `(receiver
/// prim, method name, intrinsic)` — one row per (prim × op). The
/// members are declared on the integer `primitive` bodies in
/// `crates/rut-driver/builtin/src/primitives.rut`; the checker validates the source
/// member set against this table and rut-compiler expands the call inline
/// off the receiver's width. AMBIENT like the primitives themselves.
pub(crate) fn prim_methods() -> Vec<(
    crate::vocab::types::TypeId,
    IdentId,
    crate::vocab::ops::Intrinsic,
)> {
    use crate::vocab::ops::Intrinsic::*;
    use crate::vocab::types::{TY_I16, TY_I32, TY_I64, TY_I8, TY_U16, TY_U32, TY_U64, TY_U8};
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
/// declare (the plan's prelude is exactly this set). `string`, `boolean`,
/// `int8`..`float64`, `bytes`, `opaque`, and `map` declare members; the float primitives declare
/// the float math surface (`sqrt`..`signum`, engine-executed);
/// `boolean`/`nil` declare none. `map` is the one generic boot primitive
/// (two type parameters); a set is not a primitive.
pub(crate) fn is_boot_primitive(name: IdentId) -> bool {
    use crate::vocab::types::{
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
    .any(|&t| primitive_name(t) == Some(name))
}

/// Is `(prim, member)` a lowered primitive member? The source
/// `primitive` bodies may declare only these; anything else is a
/// compile error (the lowering table is the law).
pub(crate) fn is_lowered_prim_member(prim: IdentId, member: IdentId) -> bool {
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
    // both widths (`primitive float32`/`float64` declare the float math
    // members; the checker validates the bodies against this)
    if prim == sym::F32 || prim == sym::F64 {
        return float_member(prim, member).is_some();
    }
    prim_methods()
        .iter()
        .any(|(recv, n, _)| primitive_name(*recv) == Some(prim) && *n == member)
}

/// The float primitives' numeric-method lowering table: `(receiver
/// prim, member) -> the per-width native`. ONE home — the checker
/// validates the `primitive float32`/`float64` bodies' declared members
/// against it (`is_lowered_prim_member`) and rut-compiler lowers the
/// receiver call off it. AMBIENT like the primitives themselves; the
/// width rides the answered `Nat` (the f32 slot is widened at rest).
/// The row order is the surface order: the 18 unary libm members,
/// then `pow`/`atan2`/`hypot`/`copysign`, then `fma`, then the float
/// helpers `abs`/`min`/`max`/`signum`.
pub(crate) fn float_member(prim: IdentId, member: IdentId) -> Option<crate::vocab::ops::Nat> {
    use crate::vocab::ops::Nat;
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
pub(crate) fn float_member_args(nat: crate::vocab::ops::Nat) -> u8 {
    use crate::vocab::ops::Nat;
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

/// The type a primitive name denotes (`sym::I32` -> `TY_I32`), or
/// `None` for non-type names. Mirrors the resolver's primitive table.
pub(crate) fn primitive_ty(id: IdentId) -> Option<crate::vocab::types::TypeId> {
    use crate::vocab::types::*;
    Some(match id {
        sym::NIL => TY_NIL,
        sym::BOOL => TY_BOOL,
        sym::STR => TY_STR,
        sym::BYTES => TY_BYTES,
        sym::F32 => TY_F32,
        sym::F64 => TY_F64,
        sym::I8 => TY_I8,
        sym::I16 => TY_I16,
        sym::I32 => TY_I32,
        sym::I64 => TY_I64,
        sym::U8 => TY_U8,
        sym::U16 => TY_U16,
        sym::U32 => TY_U32,
        sym::U64 => TY_U64,
        _ => return None,
    })
}

/// The primitive name a boot type id denotes (`TY_I32` -> `sym::I32`),
/// or `None` for a non-primitive row. The inverse of [`primitive_ty`],
/// plus `opaque` (the erasure box is a boot primitive with one member
/// but no `primitive_ty` row).
pub(crate) fn primitive_name(id: crate::vocab::types::TypeId) -> Option<IdentId> {
    use crate::vocab::types::*;
    Some(match id {
        TY_NIL => sym::NIL,
        TY_BOOL => sym::BOOL,
        TY_STR => sym::STR,
        TY_BYTES => sym::BYTES,
        TY_F32 => sym::F32,
        TY_F64 => sym::F64,
        TY_I8 => sym::I8,
        TY_I16 => sym::I16,
        TY_I32 => sym::I32,
        TY_I64 => sym::I64,
        TY_U8 => sym::U8,
        TY_U16 => sym::U16,
        TY_U32 => sym::U32,
        TY_U64 => sym::U64,
        TY_OPAQUE => sym::OPAQUE,
        _ => return None,
    })
}
