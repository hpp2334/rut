//! The op codec — every `Op` arm has an encode/decode twin, and this
//! one file keeps that pair visible.

use super::bytes::{Dec, Enc};
use super::kind::{prim, repr};
use crate::ops::*;

pub(super) fn encode_op(e: &mut Enc, op: &Op) {
    match op {
        Op::Mov { dst, src } => {
            e.u8(0);
            e.u16(*dst);
            e.u16(*src);
        }
        Op::MovRef { dst, src } => {
            e.u8(1);
            e.u16(*dst);
            e.u16(*src);
        }
        Op::Const { dst, k } => {
            e.u8(2);
            e.u16(*dst);
            e.u32(*k);
        }
        Op::ConstRaw { dst, bits } => {
            e.u8(3);
            e.u16(*dst);
            e.u64(*bits);
        }
        Op::Not { dst, a } => {
            e.u8(8);
            e.u16(*dst);
            e.u16(*a);
        }
        Op::AddF { prim, dst, a, b } => {
            e.u8(50);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::SubF { prim, dst, a, b } => {
            e.u8(51);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::MulF { prim, dst, a, b } => {
            e.u8(52);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::DivF { prim, dst, a, b } => {
            e.u8(53);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::ModF { prim, dst, a, b } => {
            e.u8(54);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::NegF { prim, dst, a } => {
            e.u8(55);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
        }
        Op::EqF { dst, a, b } => {
            e.u8(56);
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::NeF { dst, a, b } => {
            e.u8(57);
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::LtF { dst, a, b } => {
            e.u8(58);
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::GtF { dst, a, b } => {
            e.u8(59);
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::LeF { dst, a, b } => {
            e.u8(60);
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::GeF { dst, a, b } => {
            e.u8(61);
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::AddI { prim, dst, a, b } => {
            e.u8(62);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::SubI { prim, dst, a, b } => {
            e.u8(63);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::MulI { prim, dst, a, b } => {
            e.u8(64);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::DivI { prim, dst, a, b } => {
            e.u8(65);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::ModI { prim, dst, a, b } => {
            e.u8(66);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::WAddI { prim, dst, a, b } => {
            e.u8(67);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::WSubI { prim, dst, a, b } => {
            e.u8(68);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::WMulI { prim, dst, a, b } => {
            e.u8(69);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::AndI { prim, dst, a, b } => {
            e.u8(72);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::OrI { prim, dst, a, b } => {
            e.u8(73);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::XorI { prim, dst, a, b } => {
            e.u8(74);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::ShlI { prim, dst, a, b } => {
            e.u8(75);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::ShrI { prim, dst, a, b } => {
            e.u8(76);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::WrapShlI { prim, dst, a, b } => {
            e.u8(77);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::EqI { prim, dst, a, b } => {
            e.u8(78);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::NeI { prim, dst, a, b } => {
            e.u8(79);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::LtI { prim, dst, a, b } => {
            e.u8(80);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::GtI { prim, dst, a, b } => {
            e.u8(81);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::LeI { prim, dst, a, b } => {
            e.u8(82);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::GeI { prim, dst, a, b } => {
            e.u8(83);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::NegI { prim, dst, a } => {
            e.u8(84);
            e.u8(prim.to_u8());
            e.u16(*dst);
            e.u16(*a);
        }
        Op::StrCmp { eq, dst, a, b } => {
            e.u8(10);
            e.u8(*eq as u8);
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::RefEq { eq, dst, a, b } => {
            e.u8(11);
            e.u8(*eq as u8);
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::Jmp { target } => {
            e.u8(12);
            e.u32(*target);
        }
        Op::Br {
            cond,
            then_t,
            else_t,
        } => {
            e.u8(13);
            e.u16(*cond);
            e.u32(*then_t);
            e.u32(*else_t);
        }
        Op::BrTable {
            idx,
            table_off,
            count,
            default,
        } => {
            e.u8(14);
            e.u16(*idx);
            e.u32(*table_off);
            e.u16(*count);
            e.u32(*default);
        }
        Op::Call {
            func,
            argv_off,
            argc,
            dst,
        } => {
            e.u8(15);
            e.u32(*func);
            e.u32(*argv_off);
            e.u16(*argc);
            e.u16(*dst);
        }
        Op::CallI {
            slot,
            argv_off,
            argc,
            dst,
        } => {
            e.u8(17);
            e.u32(*slot);
            e.u32(*argv_off);
            e.u16(*argc);
            e.u16(*dst);
        }
        Op::CallNat {
            nat,
            recv,
            argv_off,
            argc,
            dst,
        } => {
            e.u8(18);
            e.u8(*nat as u8);
            e.u16(*recv);
            e.u32(*argv_off);
            e.u16(*argc);
            e.u16(*dst);
        }
        Op::CallFn {
            fval,
            argv_off,
            argc,
            dst,
        } => {
            e.u8(19);
            e.u16(*fval);
            e.u32(*argv_off);
            e.u16(*argc);
            e.u16(*dst);
        }
        Op::Ret { val } => {
            e.u8(20);
            e.u8opt(val);
        }
        Op::NewCell { dst, ty } => {
            e.u8(21);
            e.u16(*dst);
            e.u32(*ty);
        }
        Op::MakeRecord {
            dst,
            ty,
            argv_off,
            argc,
        } => {
            e.u8(49);
            e.u16(*dst);
            e.u32(*ty);
            e.u32(*argv_off);
            e.u16(*argc);
        }
        Op::GetF {
            dst,
            obj,
            field,
            repr,
        } => {
            e.u8(22);
            e.u16(*dst);
            e.u16(*obj);
            e.u32(*field);
            e.u8(repr.to_u8());
        }
        Op::SetF {
            obj,
            field,
            val,
            repr,
        } => {
            e.u8(23);
            e.u16(*obj);
            e.u32(*field);
            e.u16(*val);
            e.u8(repr.to_u8());
        }
        Op::Own { dst, src, ty } => {
            e.u8(24);
            e.u16(*dst);
            e.u16(*src);
            e.u32(*ty);
        }
        Op::MakeOpt { dst, src, ty } => {
            e.u8(89);
            e.u16(*dst);
            e.u16(*src);
            e.u32(*ty);
        }
        Op::WeakNew { dst, src, ty } => {
            e.u8(92);
            e.u16(*dst);
            e.u16(*src);
            e.u32(*ty);
        }
        Op::WeakUpgrade { recv, dst, ty } => {
            e.u8(93);
            e.u16(*recv);
            e.u16(*dst);
            e.u32(*ty);
        }
        Op::DecodeUtf8 { dst, src, ty } => {
            e.u8(94);
            e.u16(*dst);
            e.u16(*src);
            e.u32(*ty);
        }
        Op::ArrNew { dst, ty, len, repr } => {
            e.u8(25);
            e.u16(*dst);
            e.u32(*ty);
            e.u16(*len);
            e.u8(repr.to_u8());
        }
        Op::ArrLit {
            dst,
            ty,
            argv_off,
            argc,
        } => {
            e.u8(26);
            e.u16(*dst);
            e.u32(*ty);
            e.u32(*argv_off);
            e.u16(*argc);
        }
        Op::ArrGet {
            dst,
            arr,
            idx,
            repr,
        } => {
            e.u8(27);
            e.u16(*dst);
            e.u16(*arr);
            e.u16(*idx);
            e.u8(repr.to_u8());
        }
        Op::ArrSet {
            arr,
            idx,
            val,
            repr,
        } => {
            e.u8(28);
            e.u16(*arr);
            e.u16(*idx);
            e.u16(*val);
            e.u8(repr.to_u8());
        }
        Op::EnumNew { dst, ty, member } => {
            e.u8(29);
            e.u16(*dst);
            e.u32(*ty);
            e.u32(*member);
        }
        Op::TidOf { dst, obj } => {
            e.u8(38);
            e.u16(*dst);
            e.u16(*obj);
        }
        Op::Unbox { dst, box_, ty } => {
            e.u8(41);
            e.u16(*dst);
            e.u16(*box_);
            e.u32(*ty);
        }
        Op::Box { dst, val, ty } => {
            e.u8(42);
            e.u16(*dst);
            e.u16(*val);
            e.u32(*ty);
        }
        Op::MakeClosure {
            dst,
            func,
            argv_off,
            argc,
        } => {
            e.u8(43);
            e.u16(*dst);
            e.u32(*func);
            e.u32(*argv_off);
            e.u16(*argc);
        }
        Op::Panic { msg } => {
            e.u8(44);
            e.u16(*msg);
        }
        Op::LoopHead => e.u8(46),
        Op::Conv { dst, src, from, to } => {
            e.u8(47);
            e.u16(*dst);
            e.u16(*src);
            e.u8(from.to_u8());
            e.u8(to.to_u8());
        }
        Op::StrCodeAt { dst, s, idx } => {
            e.u8(91);
            e.u16(*dst);
            e.u16(*s);
            e.u16(*idx);
        }
        Op::ArrayCmp { eq, dst, a, b } => {
            e.u8(85);
            e.u8(*eq as u8);
            e.u16(*dst);
            e.u16(*a);
            e.u16(*b);
        }
        Op::ArrGetF {
            dst,
            obj,
            field,
            idx,
            repr,
        } => {
            e.u8(87);
            e.u16(*dst);
            e.u16(*obj);
            e.u32(*field);
            e.u16(*idx);
            e.u8(repr.to_u8());
        }
        Op::ArrSetF {
            obj,
            field,
            idx,
            val,
            repr,
        } => {
            e.u8(88);
            e.u16(*obj);
            e.u32(*field);
            e.u16(*idx);
            e.u16(*val);
            e.u8(repr.to_u8());
        }
        Op::Pad { .. } => unreachable!("diagnostic-only variant"),
    }
}

pub(super) fn decode_op(d: &mut Dec) -> Result<Op, String> {
    Ok(match d.u8()? {
        0 => Op::Mov {
            dst: d.u16()?,
            src: d.u16()?,
        },
        1 => Op::MovRef {
            dst: d.u16()?,
            src: d.u16()?,
        },
        2 => Op::Const {
            dst: d.u16()?,
            k: d.u32()?,
        },
        3 => Op::ConstRaw {
            dst: d.u16()?,
            bits: d.u64()?,
        },
        8 => Op::Not {
            dst: d.u16()?,
            a: d.u16()?,
        },
        10 => Op::StrCmp {
            eq: d.u8()? != 0,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        11 => Op::RefEq {
            eq: d.u8()? != 0,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        12 => Op::Jmp { target: d.u32()? },
        13 => Op::Br {
            cond: d.u16()?,
            then_t: d.u32()?,
            else_t: d.u32()?,
        },
        14 => Op::BrTable {
            idx: d.u16()?,
            table_off: d.u32()?,
            count: d.u16()?,
            default: d.u32()?,
        },
        15 => Op::Call {
            func: d.u32()?,
            argv_off: d.u32()?,
            argc: d.u16()?,
            dst: d.u16()?,
        },
        // tag 16 is WITHDRAWN (v36 — the `CallM` opcode; `Call` is the
        // one direct call): the fall-through answers `bad opcode`,
        // never re-meaninged (the v32 probe precedent)
        17 => Op::CallI {
            slot: d.u32()?,
            argv_off: d.u32()?,
            argc: d.u16()?,
            dst: d.u16()?,
        },
        18 => Op::CallNat {
            nat: nat(d.u8()?)?,
            recv: d.u16()?,
            argv_off: d.u32()?,
            argc: d.u16()?,
            dst: d.u16()?,
        },
        19 => Op::CallFn {
            fval: d.u16()?,
            argv_off: d.u32()?,
            argc: d.u16()?,
            dst: d.u16()?,
        },
        20 => Op::Ret { val: d.u8opt()? },
        21 => Op::NewCell {
            dst: d.u16()?,
            ty: d.u32()?,
        },
        22 => Op::GetF {
            dst: d.u16()?,
            obj: d.u16()?,
            field: d.u32()?,
            repr: repr(d.u8()?)?,
        },
        23 => Op::SetF {
            obj: d.u16()?,
            field: d.u32()?,
            val: d.u16()?,
            repr: repr(d.u8()?)?,
        },
        24 => Op::Own {
            dst: d.u16()?,
            src: d.u16()?,
            ty: d.u32()?,
        },
        89 => Op::MakeOpt {
            dst: d.u16()?,
            src: d.u16()?,
            ty: d.u32()?,
        },
        25 => Op::ArrNew {
            dst: d.u16()?,
            ty: d.u32()?,
            len: d.u16()?,
            repr: repr(d.u8()?)?,
        },
        26 => Op::ArrLit {
            dst: d.u16()?,
            ty: d.u32()?,
            argv_off: d.u32()?,
            argc: d.u16()?,
        },
        27 => Op::ArrGet {
            dst: d.u16()?,
            arr: d.u16()?,
            idx: d.u16()?,
            repr: repr(d.u8()?)?,
        },
        28 => Op::ArrSet {
            arr: d.u16()?,
            idx: d.u16()?,
            val: d.u16()?,
            repr: repr(d.u8()?)?,
        },
        29 => Op::EnumNew {
            dst: d.u16()?,
            ty: d.u32()?,
            member: d.u32()?,
        },
        38 => Op::TidOf {
            dst: d.u16()?,
            obj: d.u16()?,
        },
        41 => Op::Unbox {
            dst: d.u16()?,
            box_: d.u16()?,
            ty: d.u32()?,
        },
        42 => Op::Box {
            dst: d.u16()?,
            val: d.u16()?,
            ty: d.u32()?,
        },
        43 => Op::MakeClosure {
            dst: d.u16()?,
            func: d.u32()?,
            argv_off: d.u32()?,
            argc: d.u16()?,
        },
        44 => Op::Panic { msg: d.u16()? },
        46 => Op::LoopHead,
        47 => Op::Conv {
            dst: d.u16()?,
            src: d.u16()?,
            from: prim(d.u8()?)?,
            to: prim(d.u8()?)?,
        },
        91 => Op::StrCodeAt {
            dst: d.u16()?,
            s: d.u16()?,
            idx: d.u16()?,
        },
        92 => Op::WeakNew {
            dst: d.u16()?,
            src: d.u16()?,
            ty: d.u32()?,
        },
        93 => Op::WeakUpgrade {
            recv: d.u16()?,
            dst: d.u16()?,
            ty: d.u32()?,
        },
        94 => Op::DecodeUtf8 {
            dst: d.u16()?,
            src: d.u16()?,
            ty: d.u32()?,
        },
        49 => Op::MakeRecord {
            dst: d.u16()?,
            ty: d.u32()?,
            argv_off: d.u32()?,
            argc: d.u16()?,
        },
        50 => Op::AddF {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        51 => Op::SubF {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        52 => Op::MulF {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        53 => Op::DivF {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        54 => Op::ModF {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        55 => Op::NegF {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
        },
        56 => Op::EqF {
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        57 => Op::NeF {
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        58 => Op::LtF {
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        59 => Op::GtF {
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        60 => Op::LeF {
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        61 => Op::GeF {
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        62 => Op::AddI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        63 => Op::SubI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        64 => Op::MulI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        65 => Op::DivI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        66 => Op::ModI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        67 => Op::WAddI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        68 => Op::WSubI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        69 => Op::WMulI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        72 => Op::AndI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        73 => Op::OrI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        74 => Op::XorI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        75 => Op::ShlI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        76 => Op::ShrI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        77 => Op::WrapShlI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        78 => Op::EqI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        79 => Op::NeI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        80 => Op::LtI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        81 => Op::GtI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        82 => Op::LeI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        83 => Op::GeI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        84 => Op::NegI {
            prim: prim(d.u8()?)?,
            dst: d.u16()?,
            a: d.u16()?,
        },
        85 => Op::ArrayCmp {
            eq: d.u8()? != 0,
            dst: d.u16()?,
            a: d.u16()?,
            b: d.u16()?,
        },
        87 => Op::ArrGetF {
            dst: d.u16()?,
            obj: d.u16()?,
            field: d.u32()?,
            idx: d.u16()?,
            repr: repr(d.u8()?)?,
        },
        88 => Op::ArrSetF {
            obj: d.u16()?,
            field: d.u32()?,
            idx: d.u16()?,
            val: d.u16()?,
            repr: repr(d.u8()?)?,
        },
        t => return Err(format!("bad opcode {t}")),
    })
}

pub(super) fn nat(b: u8) -> Result<Nat, String> {
    Ok(match b {
        0 => Nat::Str,
        1 => Nat::Concat,
        2 => Nat::StrLen,
        3 => Nat::ArrLen,
        4 => Nat::StrJoin,
        5 => Nat::StrSlice,
        6 => Nat::ArrSlice,
        7 => Nat::CaptureTrace,
        8 => Nat::TraceLen,
        9 => Nat::TraceName,
        10 => Nat::TraceLine,
        11 => Nat::TraceCol,
        12 => Nat::TraceRender,
        13 => Nat::StrStartsWith,
        14 => Nat::StrFromCode,
        15 => Nat::BytesConcat,
        16 => Nat::DecodeUtf8Lossy,
        17 => Nat::ArrPush,
        18 => Nat::ArrPop,
        19 => Nat::TableNew,
        20 => Nat::TablePut,
        21 => Nat::TableGet,
        22 => Nat::TableHas,
        23 => Nat::TableRemove,
        24 => Nat::TableLen,
        25 => Nat::TableEntries,
        26 => Nat::F64Sqrt,
        27 => Nat::F64Floor,
        28 => Nat::F64Ceil,
        29 => Nat::F64Round,
        30 => Nat::F64Trunc,
        31 => Nat::F64Exp,
        32 => Nat::F64Ln,
        33 => Nat::F64Log2,
        34 => Nat::F64Log10,
        35 => Nat::F64Sin,
        36 => Nat::F64Cos,
        37 => Nat::F64Tan,
        38 => Nat::F64Asin,
        39 => Nat::F64Acos,
        40 => Nat::F64Atan,
        41 => Nat::F64Sinh,
        42 => Nat::F64Cosh,
        43 => Nat::F64Tanh,
        44 => Nat::F64Pow,
        45 => Nat::F64Atan2,
        46 => Nat::F64Hypot,
        47 => Nat::F64Copysign,
        48 => Nat::F64Fma,
        49 => Nat::F64Abs,
        50 => Nat::F64Min,
        51 => Nat::F64Max,
        52 => Nat::F64Signum,
        53 => Nat::F32Sqrt,
        54 => Nat::F32Floor,
        55 => Nat::F32Ceil,
        56 => Nat::F32Round,
        57 => Nat::F32Trunc,
        58 => Nat::F32Exp,
        59 => Nat::F32Ln,
        60 => Nat::F32Log2,
        61 => Nat::F32Log10,
        62 => Nat::F32Sin,
        63 => Nat::F32Cos,
        64 => Nat::F32Tan,
        65 => Nat::F32Asin,
        66 => Nat::F32Acos,
        67 => Nat::F32Atan,
        68 => Nat::F32Sinh,
        69 => Nat::F32Cosh,
        70 => Nat::F32Tanh,
        71 => Nat::F32Pow,
        72 => Nat::F32Atan2,
        73 => Nat::F32Hypot,
        74 => Nat::F32Copysign,
        75 => Nat::F32Fma,
        76 => Nat::F32Abs,
        77 => Nat::F32Min,
        78 => Nat::F32Max,
        79 => Nat::F32Signum,
        _ => return Err("bad nat tag".into()),
    })
}
