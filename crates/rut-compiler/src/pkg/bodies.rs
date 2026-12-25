//! The package's bodies compile in bands, in fid order, never sorted:
//! the compilation roots — every `offer function` and every exported
//! non-generic body (the published band), then every private
//! non-generic body (the dead-code band). The closed-union
//! enumeration and the generic-body check live with their pass, in
//! `pkg/generic_check.rs`. The roots themselves are the ONE
//! root-admission predicate's answer — `pkg/roots.rs`.
use crate::graph::Emitter;
use crate::pkg::build::Build;
use crate::pkg::mono;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::{Inst, TcResult, Types};
use rut_ir::Interner;

/// One body band: every root's body compiles, in fid order —
/// `ensure_inst` reserves and the drain hands each instantiation to
/// the body compiler. The roots are `roots::published`'s /
/// `roots::private`'s answer, in declaration order.
pub(crate) fn run<'a>(
    scope: &PkgScope<'a>,
    names: &mut Interner,
    emit: &mut Emitter<'a>,
    types: &mut Types,
    build: &mut Build<'a, '_>,
    roots: Vec<Inst>,
) -> TcResult<()> {
    for root in roots {
        mono::compile_queue(scope, names, emit, types, build, root)?;
    }
    Ok(())
}
