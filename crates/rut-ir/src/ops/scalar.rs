//! Specialized scalar-op constructors.
//!
//! The frontend resolves `prim` before emitting, so it names the exact opcode
//! directly — no separate `specialize` pass and no runtime `op` selector.
//! `is_float` picks the int/float family; `prim` carries the width.

use super::{Op, Reg};
use crate::types::PrimTy;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArithOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BitOp {
    And,
    Or,
    Xor,
    Shl,
    Shr,
    /// wrapping `calc::wrapping_shl`: left shift
    /// truncated to the operand width — never traps, unlike `Shl`
    WrapShl,
}

/// Trapping arithmetic (`+ - * / %`) for int or float `prim`.
pub fn arith(op: ArithOp, prim: PrimTy, dst: Reg, a: Reg, b: Reg) -> Op {
    if prim.is_float() {
        match op {
            ArithOp::Add => Op::AddF { prim, dst, a, b },
            ArithOp::Sub => Op::SubF { prim, dst, a, b },
            ArithOp::Mul => Op::MulF { prim, dst, a, b },
            ArithOp::Div => Op::DivF { prim, dst, a, b },
            ArithOp::Mod => Op::ModF { prim, dst, a, b },
        }
    } else {
        match op {
            ArithOp::Add => Op::AddI { prim, dst, a, b },
            ArithOp::Sub => Op::SubI { prim, dst, a, b },
            ArithOp::Mul => Op::MulI { prim, dst, a, b },
            ArithOp::Div => Op::DivI { prim, dst, a, b },
            ArithOp::Mod => Op::ModI { prim, dst, a, b },
        }
    }
}

/// Wrapping arithmetic (`calc::wrapping_add/sub/mul`) — a no-op for
/// floats. `&/`/`&%` were never spellable, so there is no wrapping div/rem.
pub fn wrap_arith(op: ArithOp, prim: PrimTy, dst: Reg, a: Reg, b: Reg) -> Op {
    if prim.is_float() {
        return arith(op, prim, dst, a, b);
    }
    match op {
        ArithOp::Add => Op::WAddI { prim, dst, a, b },
        ArithOp::Sub => Op::WSubI { prim, dst, a, b },
        ArithOp::Mul => Op::WMulI { prim, dst, a, b },
        ArithOp::Div | ArithOp::Mod => unreachable!("no wrapping division"),
    }
}

pub fn bitop(op: BitOp, prim: PrimTy, dst: Reg, a: Reg, b: Reg) -> Op {
    match op {
        BitOp::And => Op::AndI { prim, dst, a, b },
        BitOp::Or => Op::OrI { prim, dst, a, b },
        BitOp::Xor => Op::XorI { prim, dst, a, b },
        BitOp::Shl => Op::ShlI { prim, dst, a, b },
        BitOp::Shr => Op::ShrI { prim, dst, a, b },
        BitOp::WrapShl => Op::WrapShlI { prim, dst, a, b },
    }
}

/// Compare. Floats compare in the f64 slot (no width); ints carry `prim` so
/// unsigned widths order unsigned; bool/char compare as their integer slot.
pub fn cmpop(op: CmpOp, prim: PrimTy, dst: Reg, a: Reg, b: Reg) -> Op {
    if prim.is_float() {
        match op {
            CmpOp::Eq => Op::EqF { dst, a, b },
            CmpOp::Ne => Op::NeF { dst, a, b },
            CmpOp::Lt => Op::LtF { dst, a, b },
            CmpOp::Gt => Op::GtF { dst, a, b },
            CmpOp::Le => Op::LeF { dst, a, b },
            CmpOp::Ge => Op::GeF { dst, a, b },
        }
    } else {
        match op {
            CmpOp::Eq => Op::EqI { prim, dst, a, b },
            CmpOp::Ne => Op::NeI { prim, dst, a, b },
            CmpOp::Lt => Op::LtI { prim, dst, a, b },
            CmpOp::Gt => Op::GtI { prim, dst, a, b },
            CmpOp::Le => Op::LeI { prim, dst, a, b },
            CmpOp::Ge => Op::GeI { prim, dst, a, b },
        }
    }
}

pub fn negop(prim: PrimTy, dst: Reg, a: Reg) -> Op {
    if prim.is_float() {
        Op::NegF { prim, dst, a }
    } else {
        Op::NegI { prim, dst, a }
    }
}
