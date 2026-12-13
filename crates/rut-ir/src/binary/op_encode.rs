use super::cursor::Enc;
use crate::ops::Op;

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
            e.u32(ty.as_bits());
        }
        Op::MakeRecord {
            dst,
            ty,
            argv_off,
            argc,
        } => {
            e.u8(49);
            e.u16(*dst);
            e.u32(ty.as_bits());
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
            e.u32(ty.as_bits());
        }
        Op::MakeOpt { dst, src, ty } => {
            e.u8(89);
            e.u16(*dst);
            e.u16(*src);
            e.u32(ty.as_bits());
        }
        Op::WeakNew { dst, src, ty } => {
            e.u8(92);
            e.u16(*dst);
            e.u16(*src);
            e.u32(ty.as_bits());
        }
        Op::WeakUpgrade { recv, dst, ty } => {
            e.u8(93);
            e.u16(*recv);
            e.u16(*dst);
            e.u32(ty.as_bits());
        }
        Op::DecodeUtf8 { dst, src, ty } => {
            e.u8(94);
            e.u16(*dst);
            e.u16(*src);
            e.u32(ty.as_bits());
        }
        Op::ArrNew { dst, ty, len, repr } => {
            e.u8(25);
            e.u16(*dst);
            e.u32(ty.as_bits());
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
            e.u32(ty.as_bits());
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
            e.u32(ty.as_bits());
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
            e.u32(ty.as_bits());
        }
        Op::Box { dst, val, ty } => {
            e.u8(42);
            e.u16(*dst);
            e.u16(*val);
            e.u32(ty.as_bits());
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
