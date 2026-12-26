//! The await lane: an await on a cold body runs it INLINE on the
//! awaiting task's own stack; a timer park is a real park; nested
//! awaits share one stack; an `Await` outside any task traps.

use super::{log_const, log_hosts, log_row, Prog};
use rut_ir::ops::{Nat, Op, NOREG};
use rut_ir::types::{TY_I64, TY_NIL, TY_U32};
use rut_vm::interp::{Idle, Wait};

/// A launched task whose body awaits a cold `Future<i64>`: the body
/// runs inline on the awaiting task's stack and the await's dst takes
/// the body's return.
#[test]
fn an_await_on_a_cold_body_runs_it_inline_on_the_same_stack() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fut = p.fut_ty(TY_I64);
    let body = p.body(
        "ret42",
        vec![],
        vec![TY_I64],
        TY_I64,
        vec![Op::ConstRaw { dst: 0, bits: 42 }, Op::Ret { val: Some(0) }],
        vec![],
    );
    let job = p.body(
        "job",
        vec![],
        vec![fut, TY_I64],
        TY_NIL,
        [vec![
            Op::MakeFuture {
                dst: 0,
                func: body,
                argv_off: 0,
                argc: 0,
            },
            Op::Await { fut: 0, dst: 1 },
            Op::Call {
                func: log,
                argv_off: 0,
                argc: 1,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ]]
        .concat(),
        vec![1], // the log call's argv span: [r1 = the answer]
    );
    let main = p.body(
        "main",
        vec![],
        vec![fut],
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
    assert_eq!(&*logs.borrow(), &[42], "the await's dst took the return");
    assert_eq!(vm.pending_tasks(), 0);
}

/// An await on a timer future parks the task: `run_ready` answers with
/// the task parked on the clock, `next_deadline` + `set_now` wake it,
/// and the answer (nil) lands.
#[test]
fn an_await_on_a_timer_future_parks_the_task_and_the_clock_wakes_it() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fut = p.fut_ty(TY_NIL);
    let sleepy = p.body(
        "sleepy",
        vec![TY_U32],
        vec![TY_U32, fut, TY_NIL, TY_I64],
        TY_NIL,
        [
            vec![
                Op::CallNat {
                    nat: Nat::Sleep,
                    recv: 0,
                    argv_off: 0,
                    argc: 0,
                    dst: 1,
                },
                Op::Await { fut: 1, dst: 2 },
            ],
            log_const(3, 7, log, 0),
            vec![Op::Ret { val: None }],
        ]
        .concat(),
        vec![3], // the log call's argv span: [r3]
    );
    let main = p.body(
        "main",
        vec![],
        vec![TY_U32, fut],
        TY_NIL,
        vec![
            Op::ConstRaw { dst: 0, bits: 5 },
            Op::MakeFuture {
                dst: 1,
                func: sleepy,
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
        vec![0], // the MakeFuture's capture span: [r0 = ms]
    );
    p.offer("main", main);
    let (hosts, logs) = log_hosts();
    let mut vm = p.boot(hosts);
    vm.call::<_, ()>("main", ()).expect("main runs");
    let n = vm.run_ready().expect("the first step parks");
    assert_eq!(n, 1, "one task step ran");
    assert_eq!(vm.next_deadline(), Some(5), "the timer is armed at now+5");
    assert_eq!(vm.pending_tasks(), 1, "the parked task counts");
    vm.set_now(5);
    let idle = vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(idle, Idle::Drained);
    assert_eq!(&*logs.borrow(), &[7], "the clock wake resumed the task");
    assert_eq!(vm.pending_tasks(), 0);
}

/// Nested awaits — `job` awaiting `outer` awaiting `inner` awaiting a
/// timer — are ONE task and ONE stack: the inner body's answer flows
/// back through both awaits, resumed in place.
#[test]
fn nested_awaits_are_one_stack_and_one_task() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fnil = p.fut_ty(TY_NIL);
    let fi64 = p.fut_ty(TY_I64);
    let inner = p.body(
        "inner",
        vec![],
        vec![TY_U32, fnil, TY_NIL, TY_I64],
        TY_I64,
        [
            vec![
                Op::ConstRaw { dst: 0, bits: 1 },
                Op::CallNat {
                    nat: Nat::Sleep,
                    recv: 0,
                    argv_off: 0,
                    argc: 0,
                    dst: 1,
                },
                Op::Await { fut: 1, dst: 2 },
                Op::ConstRaw { dst: 3, bits: 9 },
            ],
            vec![Op::Ret { val: Some(3) }],
        ]
        .concat(),
        vec![],
    );
    let outer = p.body(
        "outer",
        vec![],
        vec![fi64, TY_I64],
        TY_I64,
        vec![
            Op::MakeFuture {
                dst: 0,
                func: inner,
                argv_off: 0,
                argc: 0,
            },
            Op::Await { fut: 0, dst: 1 },
            Op::Ret { val: Some(1) },
        ],
        vec![],
    );
    let job = p.body(
        "job",
        vec![],
        vec![fi64, TY_I64],
        TY_NIL,
        [
            vec![
                Op::MakeFuture {
                    dst: 0,
                    func: outer,
                    argv_off: 0,
                    argc: 0,
                },
                Op::Await { fut: 0, dst: 1 },
                Op::Call {
                    func: log,
                    argv_off: 0,
                    argc: 1,
                    dst: NOREG,
                },
            ],
            vec![Op::Ret { val: None }],
        ]
        .concat(),
        vec![1],
    );
    let main = p.body(
        "main",
        vec![],
        vec![fi64],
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
    // the park happens INSIDE the nested body — one parked task
    vm.run_ready().expect("the step parks");
    assert_eq!(vm.pending_tasks(), 1, "one task, parked mid-stack");
    vm.set_now(1);
    vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(
        &*logs.borrow(),
        &[9],
        "the answer flowed through both awaits"
    );
    assert_eq!(vm.pending_tasks(), 0);
}

/// An `Await` on the root stack — no task running — traps.
#[test]
fn await_outside_a_task_traps() {
    let mut p = Prog::new();
    let fut = p.fut_ty(TY_I64);
    let body = p.body(
        "ret42",
        vec![],
        vec![TY_I64],
        TY_I64,
        vec![Op::ConstRaw { dst: 0, bits: 42 }, Op::Ret { val: Some(0) }],
        vec![],
    );
    let main = p.body(
        "main",
        vec![],
        vec![fut, TY_I64],
        TY_I64,
        vec![
            Op::MakeFuture {
                dst: 0,
                func: body,
                argv_off: 0,
                argc: 0,
            },
            Op::Await { fut: 0, dst: 1 },
            Op::Ret { val: Some(1) },
        ],
        vec![],
    );
    p.offer("main", main);
    let (hosts, _logs) = log_hosts();
    let mut vm = p.boot(hosts);
    let err = vm.call::<_, i64>("main", ()).expect_err("the await traps");
    assert_eq!(err.kind, rut_vm::TrapKind::Invalid);
    assert!(
        err.msg.contains("await outside an async body"),
        "the trap names the law: {}",
        err.msg
    );
}
