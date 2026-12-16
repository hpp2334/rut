//! Operand helpers: the register/type operand scanners, the baked-repr
//! check, and the layout law's spelling comparison.
use rut_ir::ops::Op;
use rut_ir::program::FuncCode;
use rut_ir::types::{ElemRepr, TyKind};

/// Is `repr` a legal baked element repr for an array op over elements
/// of type `ety`? Two element reprs name one backing when they are the
/// same mode over the same payload: `OptValue` and `OptRaw` are the two
/// register conventions over ONE `[?p]` backing, so the peephole's fold
/// from the one to the other is legal on a read and on a store alike
/// (the opcode gives the direction). Any other pairing — a `Plain` over
/// an opt backing, an opt form over a plain backing, a payload-prim
/// mismatch — is a miscompile and must fail verification.
pub(super) fn elem_repr_ok(
    types: &rut_ir::types::TypeTable,
    ety: rut_ir::types::TypeId,
    repr: ElemRepr,
) -> bool {
    match (types.elem_of(ety), repr) {
        (ElemRepr::Plain(want), ElemRepr::Plain(got)) => want == got,
        (ElemRepr::OptValue(p), ElemRepr::OptValue(q) | ElemRepr::OptRaw(q)) => p == q,
        _ => false,
    }
}

/// The layout law's structural comparison: two type rows name the same
/// layout when their `(name.id, inst, kind)` agree — recursively through
/// every nested type leaf (`Fn` params, `Array`/`Opt` elements, record
/// fields, interface base/args), bounded on recursive records.
pub(crate) fn spelling_same(
    types: &rut_ir::types::TypeTable,
    a: rut_ir::types::TypeId,
    b: rut_ir::types::TypeId,
) -> bool {
    row_same(types, a, b, 32)
}

fn row_same(
    types: &rut_ir::types::TypeTable,
    a: rut_ir::types::TypeId,
    b: rut_ir::types::TypeId,
    depth: u32,
) -> bool {
    if a == b {
        return true;
    }
    if depth == 0 {
        return false;
    }
    let (Some(ra), Some(rb)) = (types.try_type_at(a), types.try_type_at(b)) else {
        return false;
    };
    if ra.name.id != rb.name.id {
        return false;
    }
    match (&ra.inst, &rb.inst) {
        (None, None) => {}
        (Some(x), Some(y)) => {
            if x.args.len() != y.args.len()
                || (ra.name.id != rut_ir::sym::FUTURE
                    && !row_same(types, x.base, y.base, depth - 1))
                || !x
                    .args
                    .iter()
                    .zip(y.args.iter())
                    .all(|(&p, &q)| row_same(types, p, q, depth - 1))
            {
                return false;
            }
        }
        _ => return false,
    }
    kind_same(types, &ra.kind, &rb.kind, depth)
}

fn kind_same(types: &rut_ir::types::TypeTable, x: &TyKind, y: &TyKind, depth: u32) -> bool {
    if depth == 0 {
        return true;
    }
    let d = depth - 1;
    match (x, y) {
        (TyKind::Nil, TyKind::Nil)
        | (TyKind::Str, TyKind::Str)
        | (TyKind::Bytes, TyKind::Bytes)
        | (TyKind::Opaque, TyKind::Opaque)
        | (TyKind::Err, TyKind::Err) => true,
        (TyKind::Prim(p), TyKind::Prim(q)) => p == q,
        (TyKind::Array { elem: p }, TyKind::Array { elem: q })
        | (TyKind::Opt { elem: p }, TyKind::Opt { elem: q }) => row_same(types, *p, *q, d),
        (TyKind::Map { key: kx, val: vx }, TyKind::Map { key: ky, val: vy }) => {
            row_same(types, *kx, *ky, d) && row_same(types, *vx, *vy, d)
        }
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
            px.len() == py.len()
                && px
                    .iter()
                    .zip(py.iter())
                    .all(|(&p, &q)| row_same(types, p, q, d))
                && row_same(types, *rx, *ry, d)
        }
        (TyKind::Struct { fields: fx }, TyKind::Struct { fields: fy }) => {
            fx.len() == fy.len()
                && fx
                    .iter()
                    .zip(fy.iter())
                    .all(|(p, q)| p.name.id == q.name.id && row_same(types, p.ty, q.ty, d))
        }
        (
            TyKind::AsyncFrame {
                fields: fx,
                host: hx,
            },
            TyKind::AsyncFrame {
                fields: fy,
                host: hy,
            },
        ) => {
            hx == hy
                && fx.len() == fy.len()
                && fx
                    .iter()
                    .zip(fy.iter())
                    .all(|(p, q)| p.name.id == q.name.id && row_same(types, p.ty, q.ty, d))
        }
        (TyKind::Enum { members: mx }, TyKind::Enum { members: my }) => {
            mx.len() == my.len()
                && mx
                    .iter()
                    .zip(my.iter())
                    .all(|((n, v), (m, w))| n.id == m.id && v == w)
        }
        (
            TyKind::IfaceObj {
                base: bx, args: ax, ..
            },
            TyKind::IfaceObj {
                base: by, args: ay, ..
            },
        ) => {
            bx == by
                && ax.len() == ay.len()
                && ax
                    .iter()
                    .zip(ay.iter())
                    .all(|(&p, &q)| row_same(types, p, q, d))
        }
        (TyKind::Param { name: nx }, TyKind::Param { name: ny }) => nx.id == ny.id,
        _ => false,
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
        | Op::OptCmp { dst, a, b, .. }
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
        Op::MapNew { dst, cap, .. } => {
            push(*dst);
            push(*cap);
        }
        Op::MapEntries { dst, map, .. } => {
            push(*dst);
            push(*map);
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
        | Op::DecodeUtf8 { ty, .. }
        | Op::MapNew { ty, .. }
        | Op::MapEntries { ty, .. } => vec![*ty],
        _ => Vec::new(),
    }
}
