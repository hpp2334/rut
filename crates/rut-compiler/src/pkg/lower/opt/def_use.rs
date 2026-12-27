//! The op-shape readers: jump-target marking, the destination-slot lens, the def/use read, and the read-operand rewrite.

use super::*;

pub(super) fn mark(targets: &mut [bool], t: u32, n: usize) {
    let t = (t as usize).min(n);
    targets[t] = true;
}

/// The destination register slot of an op, if it defines one.
pub(super) fn dst_slot(op: &mut Op) -> Option<&mut u16> {
    match op {
        Op::Mov { dst, .. }
        | Op::MovRef { dst, .. }
        | Op::Const { dst, .. }
        | Op::ConstRaw { dst, .. }
        | Op::StrCmp { dst, .. }
        | Op::ArrayCmp { dst, .. }
        | Op::RefEq { dst, .. }
        | Op::OptCmp { dst, .. }
        | Op::Not { dst, .. }
        | Op::AddF { dst, .. }
        | Op::SubF { dst, .. }
        | Op::MulF { dst, .. }
        | Op::DivF { dst, .. }
        | Op::ModF { dst, .. }
        | Op::NegF { dst, .. }
        | Op::EqF { dst, .. }
        | Op::NeF { dst, .. }
        | Op::LtF { dst, .. }
        | Op::GtF { dst, .. }
        | Op::LeF { dst, .. }
        | Op::GeF { dst, .. }
        | Op::AddI { dst, .. }
        | Op::SubI { dst, .. }
        | Op::MulI { dst, .. }
        | Op::DivI { dst, .. }
        | Op::ModI { dst, .. }
        | Op::WAddI { dst, .. }
        | Op::WSubI { dst, .. }
        | Op::WMulI { dst, .. }
        | Op::AndI { dst, .. }
        | Op::OrI { dst, .. }
        | Op::XorI { dst, .. }
        | Op::ShlI { dst, .. }
        | Op::ShrI { dst, .. }
        | Op::WrapShlI { dst, .. }
        | Op::EqI { dst, .. }
        | Op::NeI { dst, .. }
        | Op::LtI { dst, .. }
        | Op::GtI { dst, .. }
        | Op::LeI { dst, .. }
        | Op::GeI { dst, .. }
        | Op::NegI { dst, .. }
        | Op::NewCell { dst, .. }
        | Op::MakeRecord { dst, .. }
        | Op::GetF { dst, .. }
        | Op::Own { dst, .. }
        | Op::MakeOpt { dst, .. }
        | Op::MapNew { dst, .. }
        | Op::MapEntries { dst, .. }
        | Op::ArrNew { dst, .. }
        | Op::ArrLit { dst, .. }
        | Op::ArrGet { dst, .. }
        | Op::ArrGetF { dst, .. }
        | Op::EnumNew { dst, .. }
        | Op::Holds { dst, .. }
        | Op::Unbox { dst, .. }
        | Op::Box { dst, .. }
        | Op::MakeClosure { dst, .. }
        | Op::MakeFuture { dst, .. }
        | Op::MakeFutureI { dst, .. }
        | Op::Await { dst, .. }
        | Op::HostFuture { dst, .. }
        | Op::Conv { dst, .. }
        | Op::StrCodeAt { dst, .. } => Some(dst),
        Op::Call { dst, .. }
        | Op::CallI { dst, .. }
        | Op::CallNat { dst, .. }
        | Op::CallFn { dst, .. } => {
            if *dst != NOREG {
                Some(dst)
            } else {
                None
            }
        }
        _ => None,
    }
}

pub(crate) fn def_use(op: &Op, argv: &[Reg]) -> (Vec<u16>, Vec<u16>) {
    let mut d = Vec::new();
    let mut u = Vec::new();
    // pooled operand lists first (the span covers every list-carrying op)
    if let Some((off, argc)) = op.argv_span() {
        u.extend(
            argv[off as usize..off as usize + argc as usize]
                .iter()
                .copied(),
        );
    }
    match op {
        Op::Mov { dst, src } | Op::MovRef { dst, src } => {
            d.push(*dst);
            u.push(*src);
        }
        // MakeOpt defs a fresh box
        Op::MakeOpt { dst, src, .. } => {
            d.push(*dst);
            u.push(*src);
        }
        // DecodeUtf8 defs the fresh tuple and reads the bytes
        Op::DecodeUtf8 { dst, src, .. } => {
            d.push(*dst);
            u.push(*src);
        }
        // the map ops def their answer and read the capacity / the map
        Op::MapNew { dst, cap, .. } => {
            d.push(*dst);
            u.push(*cap);
        }
        Op::MapEntries { dst, map, .. } => {
            d.push(*dst);
            u.push(*map);
        }
        Op::Const { dst, .. }
        | Op::ConstRaw { dst, .. }
        | Op::NewCell { dst, .. }
        | Op::EnumNew { dst, .. } => d.push(*dst),
        // `len` IS a read: recording it lets the copy fold eliminate the
        // mov that materializes a constant/propagated length (the fresh
        // compile's shape). The pack must be fresher than this change —
        // bundles packed by an older compiler carry the unfolded mov and
        // fail the dir/bundle parity gate until repacked
        // (the package release workflow / release packer).
        Op::ArrNew { dst, len, .. } => {
            d.push(*dst);
            u.push(*len);
        }
        Op::ArrLit { dst, .. } | Op::MakeRecord { dst, .. } => d.push(*dst),
        Op::StrCmp { dst, a, b, .. }
        | Op::ArrayCmp { dst, a, b, .. }
        | Op::RefEq { dst, a, b, .. }
        | Op::OptCmp { dst, a, b, .. }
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
            d.push(*dst);
            u.push(*a);
            u.push(*b);
        }
        Op::Not { dst, a } | Op::NegF { dst, a, .. } | Op::NegI { dst, a, .. } => {
            d.push(*dst);
            u.push(*a);
        }
        Op::Br { cond, .. } => u.push(*cond),
        Op::BrTable { idx, .. } => u.push(*idx),
        Op::Call { dst, .. } | Op::CallI { dst, .. } | Op::CallFn { dst, .. } => {
            if *dst != NOREG {
                d.push(*dst);
            }
        }
        Op::CallNat { recv, dst, .. } => {
            if *recv != NOREG {
                u.push(*recv);
            }
            if *dst != NOREG {
                d.push(*dst);
            }
        }
        Op::Ret { val } => {
            if let Some(x) = val {
                u.push(*x);
            }
        }
        Op::GetF { dst, obj, .. } => {
            d.push(*dst);
            u.push(*obj);
        }
        Op::SetF { obj, val, .. } => {
            u.push(*obj);
            u.push(*val);
        }
        Op::Own { dst, src, .. } => {
            d.push(*dst);
            u.push(*src);
        }
        Op::ArrGet { dst, arr, idx, .. } => {
            d.push(*dst);
            u.push(*arr);
            u.push(*idx);
        }
        Op::ArrSet { arr, idx, val, .. } => {
            u.push(*arr);
            u.push(*idx);
            u.push(*val);
        }
        Op::ArrGetF { dst, obj, idx, .. } => {
            d.push(*dst);
            u.push(*obj);
            u.push(*idx);
        }
        Op::ArrSetF { obj, idx, val, .. } => {
            u.push(*obj);
            u.push(*idx);
            u.push(*val);
        }
        Op::Holds { dst, obj, .. } => {
            d.push(*dst);
            u.push(*obj);
        }
        Op::Unbox { dst, box_, .. } => {
            d.push(*dst);
            u.push(*box_);
        }
        Op::Box { dst, val, .. } => {
            d.push(*dst);
            u.push(*val);
        }
        Op::MakeClosure { dst, .. } => d.push(*dst),
        // the future ops: the mints def the fresh future (the pooled
        // span's reads were recorded above); the await defs the answer
        // and reads the future
        Op::MakeFuture { dst, .. } | Op::MakeFutureI { dst, .. } => d.push(*dst),
        Op::Await { fut, dst } => {
            d.push(*dst);
            u.push(*fut);
        }
        Op::HostFuture { dst, cell, .. } => {
            d.push(*dst);
            u.push(*cell);
        }
        Op::Panic { msg } => u.push(*msg),
        Op::Conv { dst, src, .. } => {
            d.push(*dst);
            u.push(*src);
        }
        Op::StrCodeAt { dst, s, idx } => {
            d.push(*dst);
            u.push(*s);
            u.push(*idx);
        }
        Op::Jmp { .. } | Op::LoopHead => {}
        #[allow(unreachable_patterns)]
        Op::Pad { .. } => unreachable!("layout pin, never constructed"),
    }
    (d, u)
}

/// Replace exactly the read operands equal to `from` with `to` (defs are
/// never touched).
pub(super) fn replace_reads(op: &mut Op, pools: &mut Pools, from: u16, to: u16) {
    let f = |r: &mut u16| {
        if *r == from {
            *r = to;
        }
    };
    // pooled lists are cloned, remapped, and re-interned — a shared entry
    // remapped to itself re-interns to the same span, so sharing survives
    if let Some((off, argc)) = op.argv_span() {
        let mut v = pools.argv[off as usize..off as usize + argc as usize].to_vec();
        v.iter_mut().for_each(f);
        let (o2, c2) = pools.args(&v);
        if let Some((dst_off, dst_argc)) = op.argv_span_mut() {
            *dst_off = o2;
            *dst_argc = c2;
        }
    }
    match op {
        Op::StrCmp { a, b, .. }
        | Op::ArrayCmp { a, b, .. }
        | Op::RefEq { a, b, .. }
        | Op::OptCmp { a, b, .. }
        | Op::AddF { a, b, .. }
        | Op::SubF { a, b, .. }
        | Op::MulF { a, b, .. }
        | Op::DivF { a, b, .. }
        | Op::ModF { a, b, .. }
        | Op::EqF { a, b, .. }
        | Op::NeF { a, b, .. }
        | Op::LtF { a, b, .. }
        | Op::GtF { a, b, .. }
        | Op::LeF { a, b, .. }
        | Op::GeF { a, b, .. }
        | Op::AddI { a, b, .. }
        | Op::SubI { a, b, .. }
        | Op::MulI { a, b, .. }
        | Op::DivI { a, b, .. }
        | Op::ModI { a, b, .. }
        | Op::WAddI { a, b, .. }
        | Op::WSubI { a, b, .. }
        | Op::WMulI { a, b, .. }
        | Op::AndI { a, b, .. }
        | Op::OrI { a, b, .. }
        | Op::XorI { a, b, .. }
        | Op::ShlI { a, b, .. }
        | Op::ShrI { a, b, .. }
        | Op::WrapShlI { a, b, .. }
        | Op::EqI { a, b, .. }
        | Op::NeI { a, b, .. }
        | Op::LtI { a, b, .. }
        | Op::GtI { a, b, .. }
        | Op::LeI { a, b, .. }
        | Op::GeI { a, b, .. } => {
            f(a);
            f(b);
        }
        Op::Not { a, .. } | Op::NegF { a, .. } | Op::NegI { a, .. } => f(a),
        Op::Mov { src, .. } | Op::MovRef { src, .. } => f(src),
        Op::MakeOpt { src, .. } => f(src),
        Op::Br { cond, .. } => f(cond),
        Op::BrTable { idx, .. } => f(idx),
        Op::CallNat { recv, .. } => f(recv),
        Op::CallFn { fval, .. } => f(fval),
        Op::Ret { val: Some(x) } => f(x),
        Op::Ret { val: None } => {}
        Op::GetF { obj, .. } => f(obj),
        Op::SetF { obj, val, .. } => {
            f(obj);
            f(val);
        }
        Op::Own { src, .. } => f(src),
        Op::ArrNew { len, .. } => f(len),
        Op::MapNew { cap, .. } => f(cap),
        Op::MapEntries { map, .. } => f(map),

        Op::ArrGet { arr, idx, .. } => {
            f(arr);
            f(idx);
        }
        Op::ArrSet { arr, idx, val, .. } => {
            f(arr);
            f(idx);
            f(val);
        }
        Op::ArrGetF { obj, idx, .. } => {
            f(obj);
            f(idx);
        }
        Op::ArrSetF { obj, idx, val, .. } => {
            f(obj);
            f(idx);
            f(val);
        }
        Op::Holds { obj, .. } => f(obj),
        Op::Unbox { box_, .. } => f(box_),
        Op::Box { val, .. } => f(val),
        // the await reads the future register (the mints read only their
        // pooled spans, handled above)
        Op::Await { fut, .. } => f(fut),
        Op::HostFuture { cell, .. } => f(cell),

        Op::Panic { msg } => f(msg),
        Op::Conv { src, .. } => f(src),
        Op::StrCodeAt { s, idx, .. } => {
            f(s);
            f(idx);
        }
        _ => {}
    }
}
