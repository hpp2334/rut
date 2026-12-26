//! Cancellation: an abort after a park unwinds the parked stack (the
//! `[disposal]` bodies run in the drain) and cascades to waiters; an
//! abort before the first step never runs the body; an abort of an
//! in-flight task tears it down at its park and a repeat abort answers
//! `false`.

use super::{log_const, log_hosts, log_row, Prog};
use rut_ir::ops::{Nat, Op, NOREG};
use rut_ir::sym;
use rut_ir::types::{FieldInfo, FieldVis, TyKind, TY_I64, TY_NIL, TY_OPAQUE, TY_U32};
use rut_vm::interp::Wait;

/// The fixture's `Buf` (a `[disposal]` impl target), the
/// `DisposalContext` row, and the dispose body — logging 99.
fn disposal_parts(p: &mut Prog, log: u32) -> rut_ir::types::TypeId {
    let n = p.name_of("n");
    let token = p.name_of("token");
    let buf = p.ty(
        "Buf",
        TyKind::Struct {
            fields: vec![FieldInfo {
                name: n,
                ty: TY_I64,
                vis: FieldVis::Pub,
                is_const: false,
            }],
        },
    );
    let dcx = p.ty(
        "DisposalContext",
        TyKind::Struct {
            fields: vec![FieldInfo {
                name: token,
                ty: TY_OPAQUE,
                vis: FieldVis::Pub,
                is_const: false,
            }],
        },
    );
    // the drain looks the context up by the well-known symbol
    p.set_row_name(dcx, "DisposalContext", sym::DISPOSAL_CONTEXT);
    let dispose = p.body(
        "dispose",
        vec![buf, dcx],
        vec![buf, dcx, TY_I64],
        TY_NIL,
        vec![
            Op::ConstRaw { dst: 2, bits: 99 },
            Op::Call {
                func: log,
                argv_off: 0,
                argc: 1,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![2],
    );
    p.disposal_of(buf, dispose);
    buf
}

/// An abort after a park releases the parked stacks (both the aborted
/// task's and a waiter's — their `[disposal]` bodies run in the drain)
/// and cascades: the waiter on the aborted future is cancelled too.
#[test]
fn an_abort_after_a_park_releases_the_stack_and_cascades_to_waiters() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let buf = disposal_parts(&mut p, log);
    let fi64 = p.fut_ty(TY_I64);
    let fnil = p.fut_ty(TY_NIL);
    // the body: alloc a Buf, park on a timer, never return
    let holder = p.body(
        "holder",
        vec![TY_U32],
        vec![TY_U32, buf, fnil, TY_NIL, TY_I64],
        TY_I64,
        vec![
            Op::NewCell { dst: 1, ty: buf },
            Op::CallNat {
                nat: Nat::Sleep,
                recv: 0,
                argv_off: 0,
                argc: 0,
                dst: 2,
            },
            Op::Await { fut: 2, dst: 3 },
            Op::ConstRaw { dst: 4, bits: 5 },
            Op::Ret { val: Some(4) },
        ],
        vec![],
    );
    // the waiter: alloc its own Buf, await the shared future, never log
    let waiter = p.body(
        "waiter",
        vec![fi64],
        vec![fi64, buf, TY_I64],
        TY_NIL,
        vec![
            Op::NewCell { dst: 1, ty: buf },
            Op::Await { fut: 0, dst: 2 },
            Op::Call {
                func: log,
                argv_off: 0,
                argc: 1,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![2], // never runs — the log reads r2
    );
    // the driver: launches the shared future
    let driver = p.body(
        "driver",
        vec![fi64],
        vec![fi64],
        TY_NIL,
        vec![
            Op::CallNat {
                nat: Nat::FutureLaunch,
                recv: 0,
                argv_off: 0,
                argc: 0,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![],
    );
    // the aborter: sleeps 1, aborts the shared future, logs the answer
    let ab = p.body(
        "aborter",
        vec![fi64],
        vec![fi64, TY_U32, fnil, TY_NIL, TY_I64],
        TY_NIL,
        vec![
            Op::ConstRaw { dst: 1, bits: 1 },
            Op::CallNat {
                nat: Nat::Sleep,
                recv: 1,
                argv_off: 0,
                argc: 0,
                dst: 2,
            },
            Op::Await { fut: 2, dst: 3 },
            Op::CallNat {
                nat: Nat::FutureAbort,
                recv: 0,
                argv_off: 0,
                argc: 0,
                dst: 4,
            },
            Op::Call {
                func: log,
                argv_off: 0,
                argc: 1,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![4],
    );
    let main = p.body(
        "main",
        vec![],
        vec![TY_U32, fi64, fi64, fi64, fi64],
        TY_NIL,
        vec![
            Op::ConstRaw { dst: 0, bits: 50 },
            Op::MakeFuture {
                dst: 1,
                func: holder,
                argv_off: 0,
                argc: 1,
            },
            Op::MakeFuture {
                dst: 2,
                func: driver,
                argv_off: 1,
                argc: 1,
            },
            Op::MakeFuture {
                dst: 3,
                func: waiter,
                argv_off: 1,
                argc: 1,
            },
            Op::MakeFuture {
                dst: 4,
                func: ab,
                argv_off: 1,
                argc: 1,
            },
            // launch order matters: the driver first (so the future is
            // Running when the waiter parks on it), then waiter, aborter
            Op::CallNat {
                nat: Nat::FutureLaunch,
                recv: 2,
                argv_off: 0,
                argc: 0,
                dst: NOREG,
            },
            Op::CallNat {
                nat: Nat::FutureLaunch,
                recv: 3,
                argv_off: 0,
                argc: 0,
                dst: NOREG,
            },
            Op::CallNat {
                nat: Nat::FutureLaunch,
                recv: 4,
                argv_off: 0,
                argc: 0,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![0, 1, 1, 1], // [ms], [driver f], [waiter f], [aborter f]
    );
    p.offer("main", main);
    let (hosts, logs) = log_hosts();
    let mut vm = p.boot(hosts);
    let base = vm.heap_usage();
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(
        &*logs.borrow(),
        &[1, 99, 99],
        "the abort answered true; BOTH parked stacks released their Bufs (dispose 99 twice); the waiter never logged"
    );
    assert_eq!(vm.pending_tasks(), 0, "every task is gone");
    assert_eq!(
        vm.heap_usage(),
        base,
        "the cancelled cells released cleanly"
    );
}

/// An abort before the first step never runs the body and answers
/// `true`.
#[test]
fn an_abort_before_the_first_step_never_runs_the_body() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fi64 = p.fut_ty(TY_I64);
    let body = p.body(
        "loggy",
        vec![],
        vec![TY_I64],
        TY_I64,
        [
            vec![Op::ConstRaw { dst: 0, bits: 5 }],
            log_const(0, 5, log, 0),
            vec![Op::Ret { val: Some(0) }],
        ]
        .concat(),
        vec![0],
    );
    let main = p.body(
        "main",
        vec![],
        vec![fi64, TY_I64],
        TY_NIL,
        vec![
            Op::MakeFuture {
                dst: 0,
                func: body,
                argv_off: 0,
                argc: 0,
            },
            Op::CallNat {
                nat: Nat::FutureAbort,
                recv: 0,
                argv_off: 0,
                argc: 0,
                dst: 1,
            },
            Op::Call {
                func: log,
                argv_off: 0,
                argc: 1,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![1],
    );
    p.offer("main", main);
    let (hosts, logs) = log_hosts();
    let mut vm = p.boot(hosts);
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(
        &*logs.borrow(),
        &[1],
        "the abort answered true and the body never ran (no 5 logged)"
    );
    assert_eq!(vm.pending_tasks(), 0);
}

/// An abort of an in-flight task tears it down at its park; the future
/// settles Cancelled; a repeat abort answers `false`.
#[test]
fn an_abort_of_the_running_task_lands_at_its_next_park() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fi64 = p.fut_ty(TY_I64);
    let fnil = p.fut_ty(TY_NIL);
    // the in-flight body: sleeps 20, returns 7
    let leaf = p.body(
        "leaf",
        vec![TY_U32],
        vec![TY_U32, fnil, TY_NIL, TY_I64],
        TY_I64,
        vec![
            Op::CallNat {
                nat: Nat::Sleep,
                recv: 0,
                argv_off: 0,
                argc: 0,
                dst: 1,
            },
            Op::Await { fut: 1, dst: 2 },
            Op::ConstRaw { dst: 3, bits: 7 },
            Op::Ret { val: Some(3) },
        ],
        vec![],
    );
    // the waiter: joins the future; cancelled by the abort, never logs
    let waiter = p.body(
        "waiter",
        vec![fi64],
        vec![fi64, TY_I64],
        TY_NIL,
        vec![
            Op::Await { fut: 0, dst: 1 },
            Op::Call {
                func: log,
                argv_off: 0,
                argc: 1,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![1],
    );
    // the aborter: sleeps 1, aborts, logs true; sleeps again, aborts
    // the settled future, logs false
    let aborter = p.body(
        "aborter",
        vec![fi64],
        vec![fi64, TY_U32, fnil, TY_NIL, TY_I64, TY_I64],
        TY_NIL,
        vec![
            Op::ConstRaw { dst: 1, bits: 1 },
            Op::CallNat {
                nat: Nat::Sleep,
                recv: 1,
                argv_off: 0,
                argc: 0,
                dst: 2,
            },
            Op::Await { fut: 2, dst: 3 },
            Op::CallNat {
                nat: Nat::FutureAbort,
                recv: 0,
                argv_off: 0,
                argc: 0,
                dst: 4,
            },
            Op::Call {
                func: log,
                argv_off: 0,
                argc: 1,
                dst: NOREG,
            },
            Op::CallNat {
                nat: Nat::FutureAbort,
                recv: 0,
                argv_off: 0,
                argc: 0,
                dst: 5,
            },
            Op::Call {
                func: log,
                argv_off: 1,
                argc: 1,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![4, 5],
    );
    let main = p.body(
        "main",
        vec![],
        vec![TY_U32, fi64, fi64, fi64],
        TY_NIL,
        vec![
            Op::ConstRaw { dst: 0, bits: 20 },
            Op::MakeFuture {
                dst: 1,
                func: leaf,
                argv_off: 0,
                argc: 1,
            },
            Op::MakeFuture {
                dst: 2,
                func: waiter,
                argv_off: 1,
                argc: 1,
            },
            Op::MakeFuture {
                dst: 3,
                func: aborter,
                argv_off: 1,
                argc: 1,
            },
            Op::CallNat {
                nat: Nat::FutureLaunch,
                recv: 1,
                argv_off: 0,
                argc: 0,
                dst: NOREG,
            },
            Op::CallNat {
                nat: Nat::FutureLaunch,
                recv: 2,
                argv_off: 0,
                argc: 0,
                dst: NOREG,
            },
            Op::CallNat {
                nat: Nat::FutureLaunch,
                recv: 3,
                argv_off: 0,
                argc: 0,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![0, 1, 1],
    );
    p.offer("main", main);
    let (hosts, logs) = log_hosts();
    let mut vm = p.boot(hosts);
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(
        &*logs.borrow(),
        &[1, 0],
        "the abort of the in-flight task answered true (it died at its park), the repeat false; the waiter was cancelled (never logged)"
    );
    assert_eq!(vm.pending_tasks(), 0);
}

/// A task woken (Ready, its wake reference already retained) but not
/// yet run is cancelled by a sibling: the loop keeps running (no
/// stale-id panic), the wake reference releases (the heap returns to
/// its pre-wake level), and the sibling completes.
#[test]
fn a_cancelled_task_that_was_already_woken_leaves_no_stale_id_and_releases_its_wake() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fi64 = p.fut_ty(TY_I64);
    let fnil = p.fut_ty(TY_NIL);
    // B: parks on the manual future F at its first step
    let b_body = p.body(
        "b_body",
        vec![fnil],
        vec![fnil, TY_NIL, TY_I64],
        TY_NIL,
        [
            vec![Op::Await { fut: 0, dst: 1 }],
            log_const(2, 9, log, 0), // never runs
        ]
        .concat(),
        vec![2],
    );
    // A: sleeps 1, then RESOLVES F inside its step — B wakes (Ready,
    // enqueued behind nothing) — and, still inside the same step,
    // aborts B's future BEFORE B's step ever runs
    let a_body = p.body(
        "a_body",
        vec![fi64, fnil],
        vec![fi64, fnil, TY_U32, fnil, TY_NIL, TY_I64, TY_I64],
        TY_NIL,
        vec![
            Op::ConstRaw { dst: 2, bits: 1 },
            Op::CallNat {
                nat: Nat::Sleep,
                recv: 2,
                argv_off: 0,
                argc: 0,
                dst: 3,
            },
            Op::Await { fut: 3, dst: 4 },
            Op::ConstRaw { dst: 5, bits: 0 },
            Op::CallNat {
                nat: Nat::CompleterResolve,
                recv: 1,
                argv_off: 0,
                argc: 1,
                dst: NOREG,
            },
            Op::CallNat {
                nat: Nat::FutureAbort,
                recv: 0,
                argv_off: 0,
                argc: 0,
                dst: 6,
            },
            Op::Call {
                func: log,
                argv_off: 1,
                argc: 1,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![5, 6],
    );
    let main = p.body(
        "main",
        vec![],
        vec![fnil, fi64, fi64],
        TY_NIL,
        vec![
            Op::CallNat {
                nat: Nat::CompleterNew,
                recv: NOREG,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            // B captures [F]; A captures [B's future, F]
            Op::MakeFuture {
                dst: 1,
                func: b_body,
                argv_off: 0,
                argc: 1,
            },
            Op::MakeFuture {
                dst: 2,
                func: a_body,
                argv_off: 1,
                argc: 2,
            },
            Op::CallNat {
                nat: Nat::FutureLaunch,
                recv: 1,
                argv_off: 0,
                argc: 0,
                dst: NOREG,
            },
            Op::CallNat {
                nat: Nat::FutureLaunch,
                recv: 2,
                argv_off: 0,
                argc: 0,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![0, 1, 0],
    );
    p.offer("main", main);
    let (hosts, logs) = log_hosts();
    let mut vm = p.boot(hosts);
    // the baseline predates the call: everything the run mints (the
    // manual future, both task futures, the woken task's held wake)
    // must be dead by the end
    let base = vm.heap_usage();
    vm.call::<_, ()>("main", ()).expect("main runs");
    let idle = vm
        .run_until_idle(Wait::NonBlock)
        .expect("the loop keeps running");
    assert_eq!(idle, rut_vm::interp::Idle::Drained);
    assert_eq!(
        &*logs.borrow(),
        &[1],
        "A's abort answered true; the cancelled B never logged"
    );
    assert_eq!(vm.pending_tasks(), 0, "no stale id survived in the queue");
    assert_eq!(
        vm.heap_usage(),
        base,
        "the cancelled task's wake reference released cleanly"
    );
}

/// A5: a task parks on a manual completer future whose ONLY handle is
/// the awaiter's parked register; aborting the awaiter removes the
/// listener entry FIRST (while the cell is alive), then unwinds —
/// the future is freed untouched, the loop keeps running, and the
/// aborted task's own future settles `Cancelled` (a repeat abort
/// answers `false`).
#[test]
fn cancelling_the_last_waiter_of_a_manual_future_never_touches_a_freed_cell() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fi64 = p.fut_ty(TY_I64);
    let fnil = p.fut_ty(TY_NIL);
    // the awaiter: parks on F (its capture r0 is F's last handle)
    let waiter = p.body(
        "waiter",
        vec![fnil],
        vec![fnil, TY_NIL],
        TY_NIL,
        vec![Op::Await { fut: 0, dst: 1 }, Op::Ret { val: None }],
        vec![],
    );
    // the aborter: sleeps 1, aborts the awaiter's future twice
    let aborter = p.body(
        "aborter",
        vec![fi64],
        vec![fi64, TY_U32, fnil, TY_NIL, TY_I64, TY_I64],
        TY_NIL,
        vec![
            Op::ConstRaw { dst: 1, bits: 1 },
            Op::CallNat {
                nat: Nat::Sleep,
                recv: 1,
                argv_off: 0,
                argc: 0,
                dst: 2,
            },
            Op::Await { fut: 2, dst: 3 },
            Op::CallNat {
                nat: Nat::FutureAbort,
                recv: 0,
                argv_off: 0,
                argc: 0,
                dst: 4,
            },
            Op::Call {
                func: log,
                argv_off: 0,
                argc: 1,
                dst: NOREG,
            },
            Op::CallNat {
                nat: Nat::FutureAbort,
                recv: 0,
                argv_off: 0,
                argc: 0,
                dst: 5,
            },
            Op::Call {
                func: log,
                argv_off: 1,
                argc: 1,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![4, 5],
    );
    let main = p.body(
        "main",
        vec![],
        vec![fnil, fi64, fi64],
        TY_NIL,
        vec![
            Op::CallNat {
                nat: Nat::CompleterNew,
                recv: NOREG,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::MakeFuture {
                dst: 1,
                func: waiter,
                argv_off: 0,
                argc: 1,
            },
            Op::MakeFuture {
                dst: 2,
                func: aborter,
                argv_off: 1,
                argc: 1,
            },
            Op::CallNat {
                nat: Nat::FutureLaunch,
                recv: 1,
                argv_off: 0,
                argc: 0,
                dst: NOREG,
            },
            Op::CallNat {
                nat: Nat::FutureLaunch,
                recv: 2,
                argv_off: 0,
                argc: 0,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![0, 1],
    );
    p.offer("main", main);
    let (hosts, logs) = log_hosts();
    let mut vm = p.boot(hosts);
    let base = vm.heap_usage();
    vm.call::<_, ()>("main", ()).expect("main runs");
    let idle = vm
        .run_until_idle(Wait::NonBlock)
        .expect("the loop keeps running");
    assert_eq!(idle, rut_vm::interp::Idle::Drained);
    assert_eq!(
        &*logs.borrow(),
        &[1, 0],
        "the abort answered true and the aborted task's future settled Cancelled (the repeat answers false)"
    );
    assert_eq!(vm.pending_tasks(), 0);
    assert_eq!(vm.heap_usage(), base, "every cell released cleanly");
}
