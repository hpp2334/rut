//! Operand helpers: the register/type operand scanners, the baked-repr
//! check, and the layout law's spelling comparison.
use rut_ir::ops::Op;
use rut_ir::program::FuncCode;
use rut_ir::types::{Repr, TyKind};

/// Is `repr` a legal baked element representation for an array op over
/// elements of type `ety`? Either the plain resolution
/// (`arr_elem_repr` — the emit sites' choice) or, post-peephole, the
/// refinement forms with the SAME payload prim: `OptPrimRaw` on stores
/// (the MakeOpt elision) and `OptPrimLoad` on reads (the deref fold).
/// A refinement onto a non-`?prim` element, or a payload-prim mismatch,
/// is a miscompile and must fail verification.
pub(super) fn elem_repr_ok(
    types: &rut_ir::types::TypeTable,
    ety: rut_ir::types::TypeId,
    repr: Repr,
    is_store: bool,
) -> bool {
    if rut_ir::types::arr_elem_repr(types, ety) == repr {
        return true;
    }
    let Some(p) = repr.opt_prim() else {
        return false;
    };
    let TyKind::Opt { elem } = types.kind(ety) else {
        return false;
    };
    let TyKind::Prim(q) = types.kind(*elem) else {
        return false;
    };
    if p != *q {
        return false;
    }
    match repr {
        Repr::OptPrimRaw(_) => is_store,
        Repr::OptPrimLoad(_) => !is_store,
        _ => false,
    }
}

/// The layout law's spelling comparison (the MakeRecord crossing): two
/// type rows name the same layout when their NAMES agree and their KINDS
/// agree — recursively, so nested synthesized rows (a `Fn`'s params, an
/// `Array`'s element, a record's fields) compare by their own spellings
/// and never by two units' dense ids. (A Debug render of a kind embeds
/// the nested rows' ids — `Fn { params: [141] }` vs `[152]` for one
/// spelling — which is why the walk is structural.)
pub(crate) fn spelling_same(
    types: &rut_ir::types::TypeTable,
    interner: &rut_ir::Interner,
    a: rut_ir::types::TypeId,
    b: rut_ir::types::TypeId,
) -> bool {
    if interner.name(types.type_at(a).name) != interner.name(types.type_at(b).name) {
        return false;
    }
    kind_same(types, interner, a, b, 32)
}

fn kind_same(
    types: &rut_ir::types::TypeTable,
    interner: &rut_ir::Interner,
    a: rut_ir::types::TypeId,
    b: rut_ir::types::TypeId,
    depth: u32,
) -> bool {
    if a == b || depth == 0 {
        return true;
    }
    // the single-element carriers first (one shape helper, never
    // cross-variant or-patterns: an `Array` row must not match an `Opt`)
    match (elem_ty(types.kind(a)), elem_ty(types.kind(b))) {
        (Some(x), Some(y)) => return kind_same(types, interner, x, y, depth - 1),
        (Some(_), None) | (None, Some(_)) => return false,
        (None, None) => {}
    }
    match (types.kind(a), types.kind(b)) {
        (
            TyKind::Fn {
                params: px,
                ret: rx,
            },
            TyKind::Fn {
                params: py,
                ret: ry,
            },
        ) => {
            kind_same(types, interner, *rx, *ry, depth - 1)
                && px.len() == py.len()
                && px
                    .iter()
                    .zip(py.iter())
                    .all(|(x, y)| kind_same(types, interner, *x, *y, depth - 1))
        }
        // record cells: same-kind pairs only (a Struct row must not
        // match an AsyncFrame row — the no-cross-variant law above);
        // the select frames unify cross-unit through this arm
        (TyKind::Struct { fields: fx }, TyKind::Struct { fields: fy })
        | (
            TyKind::AsyncFrame {
                fields: fx,
                host: _,
            },
            TyKind::AsyncFrame {
                fields: fy,
                host: _,
            },
        ) => {
            fx.len() == fy.len()
                && fx.iter().zip(fy.iter()).all(|(x, y)| {
                    x.ty == y.ty
                        || (interner.name(x.name) == interner.name(y.name)
                            && kind_same(types, interner, x.ty, y.ty, depth - 1))
                })
        }
        (TyKind::Map { key: kx, val: vx }, TyKind::Map { key: ky, val: vy }) => {
            kind_same(types, interner, *kx, *ky, depth - 1)
                && kind_same(types, interner, *vx, *vy, depth - 1)
        }
        (TyKind::Prim(x), TyKind::Prim(y)) => x == y,
        (TyKind::Enum { members: mx }, TyKind::Enum { members: my }) => mx == my,
        (TyKind::IfaceObj { iface_id: x }, TyKind::IfaceObj { iface_id: y }) => x == y,
        (x, y) => std::mem::discriminant(x) == std::mem::discriminant(y),
    }
}

/// The one-element type carriers (`Array`/`Opt`) — the kinds whose whole
/// shape is one nested row.
fn elem_ty(k: &TyKind) -> Option<rut_ir::types::TypeId> {
    match k {
        TyKind::Array { elem } | TyKind::Opt { elem } => Some(*elem),
        _ => None,
    }
}

pub(super) fn regs_of(op: &Op, f: &FuncCode) -> Vec<u16> {
    let mut v = Vec::new();
    // pooled operand lists first (the span covers every list-carrying op)
    if let Some((off, argc)) = op.argv_span() {
        v.extend_from_slice(&f.argv[off as usize..off as usize + argc as usize]);
    }
    let mut push = |r: u16| v.push(r);
    match op {
        // single-dst ops
        Op::Mov { dst, src } | Op::MovRef { dst, src } => {
            push(*dst);
            push(*src);
        }
        Op::Const { dst, .. }
        | Op::ConstRaw { dst, .. }
        | Op::NewCell { dst, .. }
        | Op::ArrNew { dst, .. }
        | Op::ArrLit { dst, .. }
        | Op::EnumNew { dst, .. }
        | Op::Panic { msg: dst } => push(*dst),
        Op::MakeRecord { dst, .. } => push(*dst),
        // two-operand scalar ops
        Op::Not { dst, a } | Op::NegF { dst, a, .. } | Op::NegI { dst, a, .. } => {
            push(*dst);
            push(*a);
        }
        // three-operand ops
        Op::StrCmp { dst, a, b, .. }
        | Op::RefEq { dst, a, b, .. }
        | Op::ArrayCmp { dst, a, b, .. }
        | Op::ArrGet {
            dst,
            arr: a,
            idx: b,
            ..
        }
        | Op::ArrGetF {
            dst,
            obj: a,
            idx: b,
            ..
        }
        | Op::AddF { dst, a, b, .. }
        | Op::SubF { dst, a, b, .. }
        | Op::MulF { dst, a, b, .. }
        | Op::DivF { dst, a, b, .. }
        | Op::ModF { dst, a, b, .. }
        | Op::EqF { dst, a, b, .. }
        | Op::NeF { dst, a, b, .. }
        | Op::LtF { dst, a, b, .. }
        | Op::GtF { dst, a, b, .. }
        | Op::LeF { dst, a, b, .. }
        | Op::GeF { dst, a, b, .. }
        | Op::AddI { dst, a, b, .. }
        | Op::SubI { dst, a, b, .. }
        | Op::MulI { dst, a, b, .. }
        | Op::DivI { dst, a, b, .. }
        | Op::ModI { dst, a, b, .. }
        | Op::WAddI { dst, a, b, .. }
        | Op::WSubI { dst, a, b, .. }
        | Op::WMulI { dst, a, b, .. }
        | Op::AndI { dst, a, b, .. }
        | Op::OrI { dst, a, b, .. }
        | Op::XorI { dst, a, b, .. }
        | Op::ShlI { dst, a, b, .. }
        | Op::ShrI { dst, a, b, .. }
        | Op::WrapShlI { dst, a, b, .. }
        | Op::EqI { dst, a, b, .. }
        | Op::NeI { dst, a, b, .. }
        | Op::LtI { dst, a, b, .. }
        | Op::GtI { dst, a, b, .. }
        | Op::LeI { dst, a, b, .. }
        | Op::GeI { dst, a, b, .. } => {
            push(*dst);
            push(*a);
            push(*b);
        }
        Op::Own { dst, src, .. } => {
            push(*dst);
            push(*src);
        }
        Op::MakeOpt { dst, src, .. } => {
            push(*dst);
            push(*src);
        }
        Op::WeakNew { dst, src, .. } => {
            push(*dst);
            push(*src);
        }
        Op::WeakUpgrade { recv, dst, .. } => {
            push(*recv);
            push(*dst);
        }
        Op::DecodeUtf8 { dst, src, .. } => {
            push(*dst);
            push(*src);
        }
        Op::SetF { obj, val, .. } => {
            push(*obj);
            push(*val);
        }
        Op::ArrSet { arr, idx, val, .. } => {
            push(*arr);
            push(*idx);
            push(*val);
        }
        Op::ArrSetF { obj, idx, val, .. } => {
            push(*obj);
            push(*idx);
            push(*val);
        }
        Op::Unbox { dst, box_: a, .. } => {
            push(*dst);
            push(*a);
        }
        Op::Box { dst, val, .. } => {
            push(*dst);
            push(*val);
        }
        Op::TidOf { dst, obj } => {
            push(*dst);
            push(*obj);
        }
        Op::Br { cond, .. } => push(*cond),
        Op::BrTable { idx, .. } => push(*idx),
        Op::Call { dst, .. } | Op::CallI { dst, .. } | Op::CallFn { dst, .. } => {
            if *dst != rut_ir::ops::NOREG {
                v.push(*dst);
            }
        }
        Op::CallNat { recv, dst, .. } => {
            if *recv != rut_ir::ops::NOREG {
                v.push(*recv);
            }
            if *dst != rut_ir::ops::NOREG {
                v.push(*dst);
            }
        }
        Op::Ret { val } => val.iter().for_each(|r| v.push(*r)),
        Op::GetF { dst, obj, .. } => {
            push(*dst);
            push(*obj);
        }
        Op::MakeClosure { dst, .. } => push(*dst),
        Op::Conv { dst, src, .. } => {
            push(*dst);
            push(*src);
        }
        Op::StrCodeAt { dst, s, idx } => {
            push(*dst);
            push(*s);
            push(*idx);
        }
        Op::Jmp { .. } | Op::LoopHead => {}
        #[allow(unreachable_patterns)]
        Op::Pad { .. } => unreachable!("layout pin, never constructed"),
    }
    v
}

pub(super) fn tys_of(op: &Op) -> Vec<rut_ir::types::TypeId> {
    match op {
        Op::NewCell { ty, .. }
        | Op::Own { ty, .. }
        | Op::ArrNew { ty, .. }
        | Op::ArrLit { ty, .. }
        | Op::EnumNew { ty, .. }
        | Op::Unbox { ty, .. }
        | Op::Box { ty, .. }
        | Op::MakeRecord { ty, .. }
        | Op::MakeOpt { ty, .. }
        | Op::WeakNew { ty, .. }
        | Op::WeakUpgrade { ty, .. }
        | Op::DecodeUtf8 { ty, .. } => vec![*ty],
        _ => Vec::new(),
    }
}
