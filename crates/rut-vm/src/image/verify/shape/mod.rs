//! Op-shape checks by family. `mod.rs` is the dispatch, and it is
//! EXHAUSTIVE: control flow and calls go to `call`, data shapes to
//! `data`, scalar shapes to `scalar`, native signatures to `native`;
//! the ops with no precondition today join one explicit `Ok(())` arm.
//! A new `Op` variant does not compile until it is classified.
use rut_ir::ops::Op;
use rut_ir::program::{FuncCode, Program};

mod call;
mod data;
mod native;
mod scalar;

pub(super) fn check(prog: &Program, f: &FuncCode, op: &Op) -> Result<(), String> {
    match op {
        Op::Jmp { .. }
        | Op::Br { .. }
        | Op::BrTable { .. }
        | Op::Call { .. }
        | Op::CallI { .. }
        | Op::CallFn { .. }
        | Op::MakeClosure { .. }
        | Op::Panic { .. } => call::check(prog, f, op),
        Op::EnumNew { .. }
        | Op::GetF { .. }
        | Op::SetF { .. }
        | Op::ArrGet { .. }
        | Op::ArrSet { .. }
        | Op::ArrNew { .. }
        | Op::ArrGetF { .. }
        | Op::ArrSetF { .. }
        | Op::MakeRecord { .. }
        | Op::NewCell { .. }
        | Op::ArrLit { .. }
        | Op::MakeOpt { .. }
        | Op::DecodeUtf8 { .. }
        | Op::MapNew { .. }
        | Op::MapEntries { .. }
        | Op::Own { .. } => data::check(prog, f, op),
        Op::StrCmp { .. }
        | Op::ArrayCmp { .. }
        | Op::StrCodeAt { .. }
        | Op::AddF { .. }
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
        Op::CallNat {
            nat,
            recv,
            argv_off,
            argc,
            ..
        } => native::check(prog, f, *nat, *recv, *argv_off, *argc),
        // the ops with no precondition today — the one explicit
        // no-shape arm (a new variant may not hide here: the match is
        // exhaustive, so admitting one is a deliberate edit)
        Op::Mov { .. }
        | Op::MovRef { .. }
        | Op::Const { .. }
        | Op::ConstRaw { .. }
        | Op::Not { .. }
        | Op::RefEq { .. }
        | Op::OptCmp { .. }
        | Op::Ret { .. }
        | Op::WeakNew { .. }
        | Op::WeakUpgrade { .. }
        | Op::TidOf { .. }
        | Op::Unbox { .. }
        | Op::Box { .. }
        | Op::LoopHead
        | Op::Pad { .. } => Ok(()),
    }
}
