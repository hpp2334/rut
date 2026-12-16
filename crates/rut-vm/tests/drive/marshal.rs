//! The row family's marshal lane: the sugar rows the
//! `register_async!` weave emits, probed through the public typed
//! `Vm::call` offers on a minted state cell — the pending answer, the
//! premature take's trap, the settled yield/take pair, and the decl
//! row's teaching trap.

use super::fixture::HostMachine;
use rut_vm::interp::{PENDING, READY};

/// The row family marshals: before the settle `__yield` answers
/// pending and `__take` traps; after it the probe pair answers
/// ready and lands the answer; the decl row itself never
/// dispatches — its body is the teaching trap.
#[test]
fn the_row_family_probes_marshals_and_teaches() {
    let mut m = HostMachine::new();
    let (cell, completer) = m.mint_state();

    // before the settle: the resumption probe answers pending
    let v: i32 =
        m.vm.call("probe__yield", (cell.clone(),))
            .expect("the resumption probe");
    assert_eq!(v, PENDING, "an unsettled future's probe answers pending");

    // before the settle: the take marshal traps — take polls first
    let err =
        m.vm.call::<_, i64>("probe__take", (cell.clone(),))
            .expect_err("the premature take traps");
    assert!(err.msg.contains("still pending"), "{}", err.msg);

    // the settle lands, and the probe pair answers it
    completer.complete(42);
    let v: i32 =
        m.vm.call("probe__yield", (cell.clone(),))
            .expect("the resumption probe after the settle");
    assert_eq!(v, READY, "a settled future's probe answers ready");
    let v: i64 = m.vm.call("probe__take", (cell,)).expect("the take marshal");
    assert_eq!(v, 42, "the take marshal lands the answer");

    // the decl row itself is the teaching trap: the weave mints
    // the future at the call site, it never dispatches this row
    let err =
        m.vm.call::<_, i64>("probe", ())
            .expect_err("the decl row traps");
    assert!(
        err.msg.contains("called through its decl row"),
        "{}",
        err.msg
    );
}
