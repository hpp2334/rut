//! Scalar-shape checks: float/int arithmetic, negate, compare, and the
//! numeric conversion's embedded primitives.
use rut_core::binary::{FuncCode, Program};
use rut_core::ops::Op;
use rut_core::types::TyKind;

pub(super) fn check(prog: &Program, f: &FuncCode, op: &Op) -> Result<(), String> {
    match op {
        Op::AddF { prim, a, b, .. }
        | Op::SubF { prim, a, b, .. }
        | Op::MulF { prim, a, b, .. }
        | Op::DivF { prim, a, b, .. }
        | Op::ModF { prim, a, b, .. } => {
            if !prim.is_float() {
                return Err("float arith op with a non-float primitive".into());
            }
            for r in [a, b] {
                match prog.types.kind(f.regs[*r as usize]) {
                    TyKind::Prim(p) if p == prim => {}
                    _ => return Err("float arith operand is not the embedded primitive".into()),
                }
            }
        }
        Op::NegF { prim, a, .. } => {
            if !prim.is_float() {
                return Err("float neg with a non-float primitive".into());
            }
            match prog.types.kind(f.regs[*a as usize]) {
                TyKind::Prim(p) if p == prim => {}
                _ => return Err("float neg operand is not the embedded primitive".into()),
            }
        }
        Op::EqF { a, b, .. }
        | Op::NeF { a, b, .. }
        | Op::LtF { a, b, .. }
        | Op::GtF { a, b, .. }
        | Op::LeF { a, b, .. }
        | Op::GeF { a, b, .. } => {
            for r in [a, b] {
                match prog.types.kind(f.regs[*r as usize]) {
                    TyKind::Prim(p) if p.is_float() => {}
                    _ => return Err("float compare operand is not a float".into()),
                }
            }
        }
        Op::AddI { prim, a, b, .. }
        | Op::SubI { prim, a, b, .. }
        | Op::MulI { prim, a, b, .. }
        | Op::DivI { prim, a, b, .. }
        | Op::ModI { prim, a, b, .. }
        | Op::WAddI { prim, a, b, .. }
        | Op::WSubI { prim, a, b, .. }
        | Op::WMulI { prim, a, b, .. }
        | Op::AndI { prim, a, b, .. }
        | Op::OrI { prim, a, b, .. }
        | Op::XorI { prim, a, b, .. }
        | Op::ShlI { prim, a, b, .. }
        | Op::ShrI { prim, a, b, .. }
        | Op::WrapShlI { prim, a, b, .. } => {
            if !prim.is_int() {
                return Err("int op with a non-integer primitive".into());
            }
            for r in [a, b] {
                match prog.types.kind(f.regs[*r as usize]) {
                    TyKind::Prim(p) if p == prim => {}
                    _ => return Err("int op operand is not the embedded primitive".into()),
                }
            }
        }
        Op::NegI { prim, a, .. } => {
            if !prim.is_int() {
                return Err("int neg with a non-integer primitive".into());
            }
            match prog.types.kind(f.regs[*a as usize]) {
                TyKind::Prim(p) if p == prim => {}
                _ => return Err("int neg operand is not the embedded primitive".into()),
            }
        }
        Op::EqI { prim, a, b, .. }
        | Op::NeI { prim, a, b, .. }
        | Op::LtI { prim, a, b, .. }
        | Op::GtI { prim, a, b, .. }
        | Op::LeI { prim, a, b, .. }
        | Op::GeI { prim, a, b, .. } => {
            if prim.is_float() {
                return Err("int compare with a float primitive".into());
            }
            for r in [a, b] {
                match prog.types.kind(f.regs[*r as usize]) {
                    TyKind::Prim(p) if p == prim => {}
                    _ => return Err("int compare operand is not the embedded primitive".into()),
                }
            }
        }
        Op::Conv {
            from, to, dst, src, ..
        } if !matches!(prog.types.kind(f.regs[*src as usize]), TyKind::Prim(p) if p == from)
            || !matches!(prog.types.kind(f.regs[*dst as usize]), TyKind::Prim(p) if p == to) =>
        {
            return Err("conv operand types do not match the embedded primitives".into());
        }
        _ => {}
    }
    Ok(())
}
