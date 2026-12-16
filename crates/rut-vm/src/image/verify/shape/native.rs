//! The native-signature gate: one exhaustive `match nat` stating, for
//! every `CallNat` body, the receiver register's static type, the
//! argument count, and the argument registers' static types the engine
//! relies on. Sources: the engine bodies in
//! `engine/native/{array,str,bytes,map,float}.rs` (the shapes each
//! extracts, the `args[n]` each indexes) and the `Nat` docs
//! (`rut_ir::ops::nat`). The float arity is rut-ir's own table
//! (`float_member_args`) — the same data the lowering lane's arity gate
//! reads; it is not restated here.
use rut_ir::ops::{Nat, NOREG};
use rut_ir::primitives::float_member_args;
use rut_ir::program::{FuncCode, Program};
use rut_ir::types::{
    PrimTy, TyKind, TypeId, TY_BOOL, TY_BYTES, TY_F32, TY_F64, TY_I16, TY_I32, TY_I64, TY_I8,
    TY_NIL, TY_STR, TY_U16, TY_U32, TY_U64, TY_U8,
};

use super::super::operands::spelling_same;

pub(super) fn check(
    prog: &Program,
    f: &FuncCode,
    nat: Nat,
    recv: u16,
    argv_off: u32,
    argc: u16,
) -> Result<(), String> {
    // the pool span was bounds-checked by the operand gate before this
    // runs — the slice is safe to take
    let args = &f.argv[argv_off as usize..argv_off as usize + argc as usize];
    // a register's kind, spelled once (every row speaks in kinds)
    let kind = |r: u16| prog.types.kind(f.regs[r as usize]);
    let int_arg = |i: usize| matches!(kind(args[i]), TyKind::Prim(p) if p.is_int());
    let want_args = |want: usize| -> Result<(), String> {
        if args.len() == want {
            Ok(())
        } else {
            Err(format!(
                "{nat:?} takes {want} argument{}, got {}",
                if want == 1 { "" } else { "s" },
                args.len()
            ))
        }
    };
    // the receiver register's id — every receiver row reads it
    let recv_reg = |name: String| -> Result<u16, String> {
        if recv == NOREG {
            Err(format!("{name} on an absent receiver"))
        } else {
            Ok(recv)
        }
    };
    match nat {
        // ---- the heap sequence: `[T]` and its `bytes` spelling ----
        Nat::ArrLen => {
            let r = recv_reg("ArrLen on an absent receiver".into())?;
            if !matches!(kind(r), TyKind::Array { .. } | TyKind::Bytes) {
                return Err("ArrLen on a non-sequence receiver".into());
            }
            want_args(0)?;
        }
        Nat::ArrSlice => {
            let r = recv_reg("ArrSlice on an absent receiver".into())?;
            if !matches!(kind(r), TyKind::Array { .. } | TyKind::Bytes) {
                return Err("ArrSlice on a non-sequence receiver".into());
            }
            want_args(3)?;
            for i in 0..3 {
                if !int_arg(i) {
                    return Err(format!("ArrSlice argument {} is not an integer", i + 1));
                }
            }
        }
        Nat::ArrPush => {
            let r = recv_reg("ArrPush on an absent receiver".into())?;
            let TyKind::Array { elem } = kind(r) else {
                return Err("ArrPush on a non-array receiver".into());
            };
            want_args(1)?;
            // The emission's admission law is the checker's `widens_val`
            // (`lir/call/mod.rs`): `widens` — one spelling, or the
            // declared (type × interface) pair for a concrete value
            // flowing into a trait-typed element (`shapes.push(circle)`)
            // — PLUS two BOXED passes the register type cannot carry:
            // boxed cross-iface (`widen_boxed`, the box's payload origin
            // declares the element's iface) and origin-directed unbox
            // (`origins == [elem]`, the box's payload IS the concrete
            // element). The origins proof lives per-value at the boxing
            // site and the verifier holds no origins table, so the two
            // boxed shapes have no true static row — GATE-DEFERRED
            // RESIDUE (the plan's S-list): an interface-boxed argument
            // register admits against any element (the erased-type
            // recovery semantic — the same deferral G8 makes for
            // interface-typed field indices; the payload's row is
            // recovered from the cell at run time). The provable static
            // facts stay rows: one spelling, or the declared pair.
            let arg_ty = f.regs[args[0] as usize];
            let boxed = matches!(prog.types.kind(arg_ty), TyKind::IfaceObj { .. });
            let conformance = match prog.types.kind(*elem) {
                TyKind::IfaceObj { iface_id, .. } => prog.type_impls.contains(&(arg_ty, *iface_id)),
                _ => false,
            };
            if !boxed
                && arg_ty != *elem
                && !spelling_same(&prog.types, arg_ty, *elem)
                && !conformance
            {
                return Err("ArrPush argument 1 is not the element type".into());
            }
        }
        Nat::ArrPop => {
            let r = recv_reg("ArrPop on an absent receiver".into())?;
            if !matches!(kind(r), TyKind::Array { .. }) {
                return Err("ArrPop on a non-array receiver".into());
            }
            want_args(0)?;
        }
        // ---- the string surface ----
        Nat::Str => {
            want_args(1)?;
            if !matches!(
                kind(args[0]),
                TyKind::Prim(_) | TyKind::Str | TyKind::Enum { .. }
            ) {
                return Err(
                    "Str argument 1 is not formattable (a primitive, `str`, or an enum)".into(),
                );
            }
        }
        Nat::StrFromCode => {
            want_args(1)?;
            if !int_arg(0) {
                return Err("StrFromCode argument 1 is not an integer".into());
            }
        }
        Nat::Concat => {
            if args.is_empty() {
                return Err("Concat takes at least one argument".into());
            }
            for (i, a) in args.iter().enumerate() {
                if !matches!(kind(*a), TyKind::Str) {
                    return Err(format!("Concat argument {} is not a `str`", i + 1));
                }
            }
        }
        Nat::StrLen => {
            let r = recv_reg("StrLen on an absent receiver".into())?;
            if !matches!(kind(r), TyKind::Str) {
                return Err("StrLen on a non-string receiver".into());
            }
            want_args(0)?;
        }
        Nat::StrJoin => {
            want_args(1)?;
            match kind(args[0]) {
                TyKind::Array { elem } if matches!(prog.types.kind(*elem), TyKind::Str) => {}
                _ => return Err("StrJoin argument 1 is not an array of `str`".into()),
            }
        }
        Nat::StrSlice => {
            let r = recv_reg("StrSlice on an absent receiver".into())?;
            if !matches!(kind(r), TyKind::Str) {
                return Err("StrSlice on a non-string receiver".into());
            }
            want_args(2)?;
            for i in 0..2 {
                if !int_arg(i) {
                    return Err(format!("StrSlice argument {} is not an integer", i + 1));
                }
            }
        }
        Nat::StrStartsWith => {
            let r = recv_reg("StrStartsWith on an absent receiver".into())?;
            if !matches!(kind(r), TyKind::Str) {
                return Err("StrStartsWith on a non-string receiver".into());
            }
            want_args(1)?;
            if !matches!(kind(args[0]), TyKind::Str) {
                return Err("StrStartsWith argument 1 is not a `str`".into());
            }
        }
        // ---- the bytes surface ----
        Nat::BytesConcat => {
            let r = recv_reg("BytesConcat on an absent receiver".into())?;
            if !matches!(kind(r), TyKind::Bytes) {
                return Err("BytesConcat on a non-bytes receiver".into());
            }
            want_args(1)?;
            if !matches!(kind(args[0]), TyKind::Bytes) {
                return Err("BytesConcat argument 1 is not `bytes`".into());
            }
        }
        Nat::DecodeUtf8Lossy => {
            let r = recv_reg("DecodeUtf8Lossy on an absent receiver".into())?;
            if !matches!(kind(r), TyKind::Bytes) {
                return Err("DecodeUtf8Lossy on a non-bytes receiver".into());
            }
            want_args(0)?;
        }
        // ---- the keyed table `map<K, V>` family ----
        Nat::TablePut => {
            let (key, val) = map_recv(prog, f, recv, nat)?;
            want_args(if val == TY_NIL { 1 } else { 2 })?;
            key_arg(prog, f, key, args)?;
        }
        Nat::TableGet | Nat::TableHas | Nat::TableRemove => {
            let (key, _) = map_recv(prog, f, recv, nat)?;
            want_args(1)?;
            key_arg(prog, f, key, args)?;
        }
        Nat::TableLen => {
            map_recv(prog, f, recv, nat)?;
            want_args(0)?;
        }
        // ---- the float math surface: the f64 rows and their f32
        //      twins — the receiver's width is every argument's ----
        Nat::F64Sqrt
        | Nat::F64Floor
        | Nat::F64Ceil
        | Nat::F64Round
        | Nat::F64Trunc
        | Nat::F64Exp
        | Nat::F64Ln
        | Nat::F64Log2
        | Nat::F64Log10
        | Nat::F64Sin
        | Nat::F64Cos
        | Nat::F64Tan
        | Nat::F64Asin
        | Nat::F64Acos
        | Nat::F64Atan
        | Nat::F64Sinh
        | Nat::F64Cosh
        | Nat::F64Tanh
        | Nat::F64Pow
        | Nat::F64Atan2
        | Nat::F64Hypot
        | Nat::F64Copysign
        | Nat::F64Fma
        | Nat::F64Abs
        | Nat::F64Min
        | Nat::F64Max
        | Nat::F64Signum => {
            float_recv(prog, f, recv, nat, TY_F64)?;
            want_args(float_member_args(nat) as usize)?;
            for (i, a) in args.iter().enumerate() {
                if !matches!(kind(*a), TyKind::Prim(p) if *p == PrimTy::F64) {
                    return Err(format!("{nat:?} argument {} is not an f64", i + 1));
                }
            }
        }
        Nat::F32Sqrt
        | Nat::F32Floor
        | Nat::F32Ceil
        | Nat::F32Round
        | Nat::F32Trunc
        | Nat::F32Exp
        | Nat::F32Ln
        | Nat::F32Log2
        | Nat::F32Log10
        | Nat::F32Sin
        | Nat::F32Cos
        | Nat::F32Tan
        | Nat::F32Asin
        | Nat::F32Acos
        | Nat::F32Atan
        | Nat::F32Sinh
        | Nat::F32Cosh
        | Nat::F32Tanh
        | Nat::F32Pow
        | Nat::F32Atan2
        | Nat::F32Hypot
        | Nat::F32Copysign
        | Nat::F32Fma
        | Nat::F32Abs
        | Nat::F32Min
        | Nat::F32Max
        | Nat::F32Signum => {
            float_recv(prog, f, recv, nat, TY_F32)?;
            want_args(float_member_args(nat) as usize)?;
            for (i, a) in args.iter().enumerate() {
                if !matches!(kind(*a), TyKind::Prim(p) if *p == PrimTy::F32) {
                    return Err(format!("{nat:?} argument {} is not an f32", i + 1));
                }
            }
        }
        // the trace family moved behind the engine's `builtin` rows: the
        // compiler emits the host call, never a native — the gate refuses
        // the unreachable vocabulary on its own row (the same verdict the
        // engine's `call_nat` arm answers at run time)
        Nat::CaptureTrace
        | Nat::TraceLen
        | Nat::TraceName
        | Nat::TraceLine
        | Nat::TraceCol
        | Nat::TraceRender => {
            return Err(
                "the trace natives are `builtin` rows now — the compiler emits the host call"
                    .into(),
            );
        }
    }
    Ok(())
}

/// A `map`-receiver native: the register holds the `map<K, V>` spelling
/// and `K` sits inside the closed key set (`heap/map.rs` `KeyKind`).
/// The engine extracts the table cell directly — a violated kind is a
/// miscompile, so the gate states the shape here.
fn map_recv(prog: &Program, f: &FuncCode, recv: u16, nat: Nat) -> Result<(TypeId, TypeId), String> {
    if recv == NOREG {
        return Err(format!("{nat:?} on an absent receiver"));
    }
    let TyKind::Map { key, val } = prog.types.kind(f.regs[recv as usize]) else {
        return Err(format!("{nat:?} on a non-map receiver"));
    };
    // the closed key set: the integer primitives, `bool`, `str`,
    // `bytes` — the boot ids are fixed in every linked table (the dense
    // prefix), the same ids `KeyKind::of_ty` answers on
    let admitted = matches!(
        *key,
        TY_I8
            | TY_I16
            | TY_I32
            | TY_I64
            | TY_U8
            | TY_U16
            | TY_U32
            | TY_U64
            | TY_BOOL
            | TY_STR
            | TY_BYTES
    );
    if !admitted {
        return Err(format!(
            "map: key type #{key} outside the closed key set — the integer primitives, `bool`, `str`, `bytes`"
        ));
    }
    Ok((*key, *val))
}

/// A keyed probe's key register: its static type spells the map's `K`
/// (the checker keeps keys homogeneous per map by construction).
fn key_arg(prog: &Program, f: &FuncCode, key: TypeId, args: &[u16]) -> Result<(), String> {
    let arg_ty = f.regs[args[0] as usize];
    if arg_ty != key && !spelling_same(&prog.types, arg_ty, key) {
        return Err("the map's key argument is not the key type".into());
    }
    Ok(())
}

/// A float member's receiver register: the member's own width (`TY_F64`
/// or `TY_F32` — the slot is widened at rest, the width rides the nat).
fn float_recv(
    prog: &Program,
    f: &FuncCode,
    recv: u16,
    nat: Nat,
    width: TypeId,
) -> Result<(), String> {
    if recv == NOREG {
        return Err(format!("{nat:?} on an absent receiver"));
    }
    let want = if width == TY_F64 {
        PrimTy::F64
    } else {
        PrimTy::F32
    };
    let word = if width == TY_F64 { "f64" } else { "f32" };
    match prog.types.kind(f.regs[recv as usize]) {
        TyKind::Prim(p) if *p == want => {}
        _ => return Err(format!("{nat:?} on a non-{word} receiver")),
    }
    Ok(())
}
