//! Op-shape checks by family. `mod.rs` is the dispatch: control flow and
//! calls go to `call`, data shapes to `data`, scalar shapes to `scalar`;
//! every shape without a dedicated check falls through.
use rut_core::binary::{FuncCode, Program};
use rut_core::ops::Op;

mod call;
mod data;
mod scalar;

pub(super) fn check(prog: &Program, f: &FuncCode, op: &Op) -> Result<(), String> {
    match op {
        Op::Jmp { .. }
        | Op::Br { .. }
        | Op::BrTable { .. }
        | Op::Call { .. }
        | Op::CallI { .. }
        | Op::MakeClosure { .. } => call::check(prog, f, op),
        Op::EnumNew { .. }
        | Op::GetF { .. }
        | Op::SetF { .. }
        | Op::ArrGet { .. }
        | Op::ArrSet { .. }
        | Op::ArrNew { .. }
        | Op::ArrGetF { .. }
        | Op::ArrSetF { .. }
        | Op::MakeRecord { .. } => data::check(prog, f, op),
        Op::AddF { .. }
        | Op::SubF { .. }
        | Op::MulF { .. }
        | Op::DivF { .. }
        | Op::ModF { .. }
        | Op::NegF { .. }
        | Op::EqF { .. }
        | Op::NeF { .. }
        | Op::LtF { .. }
        | Op::GtF { .. }
        | Op::LeF { .. }
        | Op::GeF { .. }
        | Op::AddI { .. }
        | Op::SubI { .. }
        | Op::MulI { .. }
        | Op::DivI { .. }
        | Op::ModI { .. }
        | Op::WAddI { .. }
        | Op::WSubI { .. }
        | Op::WMulI { .. }
        | Op::AndI { .. }
        | Op::OrI { .. }
        | Op::XorI { .. }
        | Op::ShlI { .. }
        | Op::ShrI { .. }
        | Op::WrapShlI { .. }
        | Op::EqI { .. }
        | Op::NeI { .. }
        | Op::LtI { .. }
        | Op::GtI { .. }
        | Op::LeI { .. }
        | Op::GeI { .. }
        | Op::NegI { .. }
        | Op::Conv { .. } => scalar::check(prog, f, op),
        _ => Ok(()),
    }
}
