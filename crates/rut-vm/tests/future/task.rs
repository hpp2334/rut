//! Task lifetime: a launched body is its own task and settles its
//! future; a waiter joins a running future; a second launch traps; a
//! launch of a source-driven future is a no-op.

use super::{log_hosts, log_row, Prog};
use rut_ir::ops::{Nat, Op, NOREG};
use rut_ir::types::{TY_I64, TY_NIL, TY_U32};
use rut_vm::interp::Wait;

/// `FutureLaunch` on a cold body mints its own task; the body runs to
/// completion, the future settles Done, the task is gone, and the heap
/// comes back to its pre-run mark (nothing leaked).
#[test]
fn a_launched_body_is_its_own_task_and_settles_its_future() {
    let mut p = Prog::new();
    let fut = p.fut_ty(TY_I64);
    let body = {
        let fnil = p.fut_ty(TY_NIL);
        p.body(
            "slow7",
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
        )
    };
    let main = p.body(
        "main",
        vec![],
        vec![TY_U32, fut],
        TY_NIL,
        vec![
            Op::ConstRaw { dst: 0, bits: 1 },
            Op::MakeFuture {
                dst: 1,
                func: body,
                argv_off: 0,
                argc: 1,
            },
            Op::CallNat {
                nat: Nat::FutureLaunch,
                recv: 1,
                argv_off: 0,
                argc: 0,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![0],
    );
    p.offer("main", main);
    let (hosts, _logs) = log_hosts();
    let mut vm = p.boot(hosts);
    let base = vm.heap_usage();
    vm.call::<_, ()>("main", ()).expect("main runs");
    let idle = vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(idle, rut_vm::interp::Idle::Drained);
    assert_eq!(vm.pending_tasks(), 0, "the task is gone");
    assert_eq!(
        vm.heap_usage(),
        base,
        "the settled future and the task's stack released cleanly"
    );
}

/// A second awaiter on a launched future parks as a listener and reads
/// the same answer — the join.
#[test]
fn a_waiter_joins_a_running_future() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fi64 = p.fut_ty(TY_I64);
    let fnil = p.fut_ty(TY_NIL);
    let body = p.body(
        "slow7",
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
    // the launch drives it, the await waits for it
    let join_job = p.body(
        "join_job",
        vec![],
        vec![TY_U32, fi64, TY_I64],
        TY_NIL,
        vec![
            Op::ConstRaw { dst: 0, bits: 1 },
            Op::MakeFuture {
                dst: 1,
                func: body,
                argv_off: 0,
                argc: 1,
            },
            Op::CallNat {
                nat: Nat::FutureLaunch,
                recv: 1,
                argv_off: 0,
                argc: 0,
                dst: NOREG,
            },
            Op::Await { fut: 1, dst: 2 },
            Op::Call {
                func: log,
                argv_off: 1,
                argc: 1,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![0, 2], // [capture span ms], [the log's r2]
    );
    let main = p.body(
        "main",
        vec![],
        vec![fi64],
        TY_NIL,
        vec![
            Op::MakeFuture {
                dst: 0,
                func: join_job,
                argv_off: 0,
                argc: 0,
            },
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
    p.offer("main", main);
    let (hosts, logs) = log_hosts();
    let mut vm = p.boot(hosts);
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(
        &*logs.borrow(),
        &[7],
        "the waiter joined and read the answer"
    );
    assert_eq!(vm.pending_tasks(), 0);
}

/// `FutureLaunch` on an already task-driven future traps.
#[test]
fn launching_a_driven_future_traps() {
    let mut p = Prog::new();
    let fi64 = p.fut_ty(TY_I64);
    let fnil = p.fut_ty(TY_NIL);
    let body = p.body(
        "slow7",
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
    // a: launches the shared future; b: parks, then launches it again
    let a_job = p.body(
        "a_job",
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
    let b_job = p.body(
        "b_job",
        vec![fi64],
        vec![fi64, TY_U32, fnil, TY_NIL],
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
    let main = p.body(
        "main",
        vec![],
        vec![TY_U32, fi64, fi64, fi64],
        TY_NIL,
        vec![
            Op::ConstRaw { dst: 0, bits: 3 },
            Op::MakeFuture {
                dst: 1,
                func: body,
                argv_off: 0,
                argc: 1,
            },
            Op::MakeFuture {
                dst: 2,
                func: a_job,
                argv_off: 1,
                argc: 1,
            },
            Op::MakeFuture {
                dst: 3,
                func: b_job,
                argv_off: 1,
                argc: 1,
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
        vec![0, 1, 1], // [ms], [a's capture f], [b's capture f]
    );
    p.offer("main", main);
    let (hosts, _logs) = log_hosts();
    let mut vm = p.boot(hosts);
    vm.call::<_, ()>("main", ()).expect("main runs");
    let err = vm
        .run_until_idle(Wait::NonBlock)
        .expect_err("the second launch traps");
    assert_eq!(err.kind, rut_vm::TrapKind::Invalid);
    assert!(
        err.msg.contains("already driven or settled"),
        "the trap names the law: {}",
        err.msg
    );
}

/// `FutureLaunch` on a source-driven (timer) future is a no-op: the
/// timer still fires, the await still completes.
#[test]
fn launching_a_source_future_is_a_no_op() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fnil = p.fut_ty(TY_NIL);
    let job = p.body(
        "job",
        vec![],
        vec![TY_U32, fnil, fnil, TY_NIL, TY_I64],
        TY_NIL,
        [
            vec![
                Op::ConstRaw { dst: 0, bits: 2 },
                Op::CallNat {
                    nat: Nat::Sleep,
                    recv: 0,
                    argv_off: 0,
                    argc: 0,
                    dst: 1,
                },
                // launch the timer future twice: both no-ops
                Op::CallNat {
                    nat: Nat::FutureLaunch,
                    recv: 1,
                    argv_off: 0,
                    argc: 0,
                    dst: NOREG,
                },
                Op::CallNat {
                    nat: Nat::FutureLaunch,
                    recv: 1,
                    argv_off: 0,
                    argc: 0,
                    dst: NOREG,
                },
                // the timer is untouched: the await still completes
                Op::Await { fut: 1, dst: 3 },
            ],
            super::log_const(4, 6, log, 0),
            vec![Op::Ret { val: None }],
        ]
        .concat(),
        vec![4],
    );
    let main = p.body(
        "main",
        vec![],
        vec![fnil],
        TY_NIL,
        vec![
            Op::MakeFuture {
                dst: 0,
                func: job,
                argv_off: 0,
                argc: 0,
            },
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
    p.offer("main", main);
    let (hosts, logs) = log_hosts();
    let mut vm = p.boot(hosts);
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(
        &*logs.borrow(),
        &[6],
        "the timer fired despite the launches"
    );
    assert_eq!(vm.pending_tasks(), 0);
}

/// A trap in a task settles its future `Failed` and the loop answers
/// the trap; each waiter on that future re-raises it.
#[test]
fn a_trap_in_a_task_settles_failed_and_reraises_in_its_waiters() {
    let mut p = Prog::new();
    let fi64 = p.fut_ty(TY_I64);
    let k = p.str_const("boom");
    let boom = p.body(
        "boom",
        vec![],
        vec![rut_ir::types::TY_STR],
        TY_I64,
        vec![Op::Const { dst: 0, k }, Op::Panic { msg: 0 }],
        vec![],
    );
    let waiter = p.body(
        "waiter",
        vec![fi64],
        vec![fi64, TY_I64],
        TY_I64,
        vec![Op::Await { fut: 0, dst: 1 }, Op::Ret { val: Some(1) }],
        vec![],
    );
    let main = p.body(
        "main",
        vec![],
        vec![fi64, fi64, fi64],
        TY_NIL,
        vec![
            Op::MakeFuture {
                dst: 0,
                func: boom,
                argv_off: 0,
                argc: 0,
            },
            Op::MakeFuture {
                dst: 1,
                func: waiter,
                argv_off: 0,
                argc: 1,
            },
            Op::MakeFuture {
                dst: 2,
                func: waiter,
                argv_off: 1,
                argc: 1,
            },
            Op::CallNat {
                nat: Nat::FutureLaunch,
                recv: 0,
                argv_off: 0,
                argc: 0,
                dst: NOREG,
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
        vec![0, 1, 1],
    );
    p.offer("main", main);
    let (hosts, _logs) = log_hosts();
    let mut vm = p.boot(hosts);
    vm.call::<_, ()>("main", ()).expect("main runs");
    // the failing task's trap answers the loop first
    let e1 = vm
        .run_until_idle(Wait::NonBlock)
        .expect_err("the trap answers the loop");
    assert_eq!(e1.kind, rut_vm::TrapKind::Panic);
    assert!(
        e1.msg.contains("boom"),
        "the trap carries the body's message: {}",
        e1.msg
    );
    // each waiter re-raises the same trap
    let e2 = vm.run_ready().expect_err("waiter 1 re-raises");
    assert!(e2.msg.contains("boom"), "waiter 1 re-raised: {}", e2.msg);
    let e3 = vm.run_ready().expect_err("waiter 2 re-raises");
    assert!(e3.msg.contains("boom"), "waiter 2 re-raised: {}", e3.msg);
    assert_eq!(vm.pending_tasks(), 0, "every task is gone");
}
