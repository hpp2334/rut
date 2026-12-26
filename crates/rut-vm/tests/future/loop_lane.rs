//! The loop lane: tasks, timers and host futures drain to idle; the
//! NonBlock policy; the pending-tasks terms; the parked-stack charge;
//! a host body's nested `vm.call`.

use super::{log_const, log_hosts, log_row, Prog};
use rut_ir::ops::{Nat, Op, NOREG};
use rut_ir::types::{TY_I32, TY_I64, TY_NIL, TY_OPAQUE, TY_U32};
use rut_vm::interp::{HostRegistry, Idle, Wait};
use rut_vm::Completer;
use std::sync::mpsc;
use std::time::Duration;

/// `run_until_idle(Block)` drains a timer task AND a host future: the
/// deadline jump runs the clock out, the worker's late settle still
/// finishes the drain.
#[test]
fn the_loop_drains_tasks_timers_and_host_futures_to_idle() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fi64 = p.fut_ty(TY_I64);
    let fnil = p.fut_ty(TY_NIL);
    let (tx, rx) = mpsc::channel::<Completer<i64>>();
    let mut hosts = HostRegistry::new();
    rut_vm::register_async!(
        hosts, "hp", () -> i64,
        move |c: Completer<i64>| {
            let _ = tx.send(c);
        }
    );
    let hp_start = p.host_row("hp__start", vec![], TY_OPAQUE);
    let hp_yield = p.host_row("hp__yield", vec![TY_OPAQUE], TY_I32);
    let hp_take = p.host_row("hp__take", vec![TY_OPAQUE], TY_I64);
    let hp_cancel = p.host_row("hp__cancel", vec![TY_OPAQUE], TY_NIL);
    // the timer task: sleeps 50, logs 7
    let timer_job = p.body(
        "timer_job",
        vec![],
        vec![TY_U32, fnil, TY_NIL, TY_I64],
        TY_NIL,
        [
            vec![
                Op::ConstRaw { dst: 0, bits: 50 },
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
        vec![3],
    );
    // the host job: awaits the host future, logs the answer
    let host_job = p.body(
        "host_job",
        vec![],
        vec![TY_OPAQUE, fi64, TY_I64],
        TY_NIL,
        vec![
            Op::Call {
                func: hp_start,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::HostFuture {
                dst: 1,
                cell: 0,
                poll: hp_yield,
                take: hp_take,
                cancel: hp_cancel,
            },
            Op::Await { fut: 1, dst: 2 },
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
    let main = p.body(
        "main",
        vec![],
        vec![fi64, fi64],
        TY_NIL,
        vec![
            Op::MakeFuture {
                dst: 0,
                func: timer_job,
                argv_off: 0,
                argc: 0,
            },
            Op::MakeFuture {
                dst: 1,
                func: host_job,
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
            Op::CallNat {
                nat: Nat::FutureLaunch,
                recv: 1,
                argv_off: 0,
                argc: 0,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![],
    );
    p.offer("main", main);
    let (log_reg, logs) = log_hosts();
    let _ = log_reg;
    let sink = logs.clone();
    hosts.register::<_, (i64,), (), _>("futlog", move |_vm: &mut rut_vm::interp::Vm, x: i64| {
        sink.borrow_mut().push(x);
    });
    let mut vm = p.boot(hosts);
    vm.call::<_, ()>("main", ()).expect("main runs");
    // the jobs run in run_ready: the timer task parks, the host job
    // parks (its __start row mints the completer here)
    vm.run_ready().expect("both tasks park");
    let cell = rx.try_recv().expect("the start row minted the completer");
    // the worker settles AFTER the deadline: the bounded park runs the
    // clock out first, the Block park catches the late settle
    let worker = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(80));
        cell.complete(42);
    });
    let idle = vm.run_until_idle(Wait::Block).expect("clean run");
    worker.join().expect("the worker thread");
    assert_eq!(idle, Idle::Drained);
    assert_eq!(
        vm.now_ms(),
        50,
        "the clock sits at the deadline it jumped to"
    );
    assert_eq!(&*logs.borrow(), &[7, 42], "both lots drained");
    assert_eq!(vm.pending_tasks(), 0);
}

/// `NonBlock` answers `WouldBlock` with only host work left; the
/// settle then finishes the drain.
#[test]
fn nonblock_answers_wouldblock_with_only_host_work_left() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fi64 = p.fut_ty(TY_I64);
    let (tx, rx) = mpsc::channel::<Completer<i64>>();
    let mut hosts = HostRegistry::new();
    rut_vm::register_async!(
        hosts, "hp", () -> i64,
        move |c: Completer<i64>| {
            let _ = tx.send(c);
        }
    );
    let hp_start = p.host_row("hp__start", vec![], TY_OPAQUE);
    let hp_yield = p.host_row("hp__yield", vec![TY_OPAQUE], TY_I32);
    let hp_take = p.host_row("hp__take", vec![TY_OPAQUE], TY_I64);
    let hp_cancel = p.host_row("hp__cancel", vec![TY_OPAQUE], TY_NIL);
    let job = p.body(
        "host_job",
        vec![],
        vec![TY_OPAQUE, fi64, TY_I64],
        TY_NIL,
        vec![
            Op::Call {
                func: hp_start,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::HostFuture {
                dst: 1,
                cell: 0,
                poll: hp_yield,
                take: hp_take,
                cancel: hp_cancel,
            },
            Op::Await { fut: 1, dst: 2 },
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
    let (log_reg, logs) = log_hosts();
    let _ = log_reg;
    let sink = logs.clone();
    hosts.register::<_, (i64,), (), _>("futlog", move |_vm: &mut rut_vm::interp::Vm, x: i64| {
        sink.borrow_mut().push(x);
    });
    let mut vm = p.boot(hosts);
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_ready().expect("the task parks on the host future");
    let idle = vm.run_until_idle(Wait::NonBlock).expect("no trap");
    assert_eq!(
        idle,
        Idle::WouldBlock,
        "only host-parked work remains and NonBlock never parks"
    );
    let cell = rx.try_recv().expect("the completer");
    cell.complete(9);
    let idle = vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(idle, Idle::Drained);
    assert_eq!(&*logs.borrow(), &[9]);
    assert_eq!(vm.pending_tasks(), 0);
}

/// `pending_tasks` counts each term: ready tasks, timer futures, the
/// host poll set, and a fuel-parked task.
#[test]
fn pending_tasks_counts_ready_timers_host_and_fuel() {
    // the ready term: a launched task nobody has driven
    {
        let mut p = Prog::new();
        let fi64 = p.fut_ty(TY_I64);
        let job = p.body(
            "job",
            vec![],
            vec![TY_I64],
            TY_NIL,
            vec![Op::Ret { val: None }],
            vec![],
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
        let (hosts, _logs) = log_hosts();
        let mut vm = p.boot(hosts);
        vm.call::<_, ()>("main", ()).expect("main runs");
        assert_eq!(vm.pending_tasks(), 1, "one ready task");
    }
    // the timer + host terms
    {
        let mut p = Prog::new();
        let fi64 = p.fut_ty(TY_I64);
        let fnil = p.fut_ty(TY_NIL);
        let (tx, rx) = mpsc::channel::<Completer<i64>>();
        let mut hosts = HostRegistry::new();
        rut_vm::register_async!(
            hosts, "hp", () -> i64,
            move |c: Completer<i64>| {
                let _ = tx.send(c);
            }
        );
        let hp_start = p.host_row("hp__start", vec![], TY_OPAQUE);
        let hp_yield = p.host_row("hp__yield", vec![TY_OPAQUE], TY_I32);
        let hp_take = p.host_row("hp__take", vec![TY_OPAQUE], TY_I64);
        let hp_cancel = p.host_row("hp__cancel", vec![TY_OPAQUE], TY_NIL);
        let timer_job = p.body(
            "timer_job",
            vec![],
            vec![TY_U32, fnil, TY_NIL],
            TY_NIL,
            vec![
                Op::ConstRaw { dst: 0, bits: 5 },
                Op::CallNat {
                    nat: Nat::Sleep,
                    recv: 0,
                    argv_off: 0,
                    argc: 0,
                    dst: 1,
                },
                Op::Await { fut: 1, dst: 2 },
                Op::Ret { val: None },
            ],
            vec![],
        );
        let host_job = p.body(
            "host_job",
            vec![],
            vec![TY_OPAQUE, fi64, TY_NIL],
            TY_NIL,
            vec![
                Op::Call {
                    func: hp_start,
                    argv_off: 0,
                    argc: 0,
                    dst: 0,
                },
                Op::HostFuture {
                    dst: 1,
                    cell: 0,
                    poll: hp_yield,
                    take: hp_take,
                    cancel: hp_cancel,
                },
                Op::Await { fut: 1, dst: 2 },
                Op::Ret { val: None },
            ],
            vec![],
        );
        let main = p.body(
            "main",
            vec![],
            vec![fi64, fi64],
            TY_NIL,
            vec![
                Op::MakeFuture {
                    dst: 0,
                    func: timer_job,
                    argv_off: 0,
                    argc: 0,
                },
                Op::MakeFuture {
                    dst: 1,
                    func: host_job,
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
                Op::CallNat {
                    nat: Nat::FutureLaunch,
                    recv: 1,
                    argv_off: 0,
                    argc: 0,
                    dst: NOREG,
                },
                Op::Ret { val: None },
            ],
            vec![],
        );
        p.offer("main", main);
        let mut vm = p.boot(hosts);
        vm.call::<_, ()>("main", ()).expect("main runs");
        let _ = rx; // the completer rides in its channel
        vm.run_ready().expect("both tasks park");
        assert_eq!(
            vm.pending_tasks(),
            2,
            "one armed timer future + one host future in the poll set"
        );
        let cell = rx.try_recv().expect("the completer");
        cell.complete(1);
        vm.set_now(5);
        vm.run_until_idle(Wait::NonBlock).expect("clean drain");
        assert_eq!(vm.pending_tasks(), 0);
    }
    // the fuel term
    {
        let mut p = Prog::new();
        let fi64 = p.fut_ty(TY_I64);
        let job = p.body(
            "job",
            vec![],
            vec![TY_I64],
            TY_NIL,
            vec![
                Op::ConstRaw { dst: 0, bits: 1 },
                Op::ConstRaw { dst: 0, bits: 2 },
                Op::ConstRaw { dst: 0, bits: 3 },
                Op::Ret { val: None },
            ],
            vec![],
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
        let (hosts, _logs) = log_hosts();
        // fuel 3: main's three ops run, the task parks at its first op
        let mut vm = p.boot_limited(hosts, Some(3), None);
        vm.call::<_, ()>("main", ()).expect("main runs");
        let err = vm.run_ready().expect_err("the task fuel-parks");
        assert_eq!(err.kind, rut_vm::TrapKind::OutOfFuel);
        assert_eq!(
            vm.pending_tasks(),
            1,
            "the fuel-parked task counts once (it sits in no queue)"
        );
    }
}

/// The budget sees a parked task: `heap_usage` rises at the park and
/// falls at the wake — and falls at the death (an abort).
#[test]
fn a_parked_stack_is_charged_and_refunded() {
    let mut p = Prog::new();
    let fi64 = p.fut_ty(TY_I64);
    let fnil = p.fut_ty(TY_NIL);
    let sleeper = p.body(
        "sleeper",
        vec![],
        vec![TY_U32, fnil, TY_NIL],
        TY_NIL,
        vec![
            Op::ConstRaw { dst: 0, bits: 5 },
            Op::CallNat {
                nat: Nat::Sleep,
                recv: 0,
                argv_off: 0,
                argc: 0,
                dst: 1,
            },
            Op::Await { fut: 1, dst: 2 },
            Op::Ret { val: None },
        ],
        vec![],
    );
    let main = p.body(
        "main",
        vec![],
        vec![fi64],
        TY_NIL,
        vec![
            Op::MakeFuture {
                dst: 0,
                func: sleeper,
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
    let (hosts, _logs) = log_hosts();
    let mut vm = p.boot(hosts);
    // the base predates the call: the future cell and its thunk are
    // part of what the run allocates and must release
    let base = vm.heap_usage();
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_ready().expect("the task parks");
    assert!(
        vm.heap_usage() > base,
        "the parked stack is heap-charged: {} > {base}",
        vm.heap_usage()
    );
    // the wake refunds (the task runs, then dies clean)
    vm.set_now(5);
    vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(vm.heap_usage(), base, "the charge refunded at the wake");

    // the death path: a parked task cancelled releases its charge
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fi64 = p.fut_ty(TY_I64);
    let fnil = p.fut_ty(TY_NIL);
    let sleeper = p.body(
        "sleeper",
        vec![],
        vec![TY_U32, fnil, TY_NIL],
        TY_NIL,
        vec![
            Op::ConstRaw { dst: 0, bits: 50 },
            Op::CallNat {
                nat: Nat::Sleep,
                recv: 0,
                argv_off: 0,
                argc: 0,
                dst: 1,
            },
            Op::Await { fut: 1, dst: 2 },
            Op::Ret { val: None },
        ],
        vec![],
    );
    let aborter = p.body(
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
        vec![TY_U32, fi64, fi64],
        TY_NIL,
        vec![
            Op::ConstRaw { dst: 0, bits: 50 },
            Op::MakeFuture {
                dst: 1,
                func: sleeper,
                argv_off: 0,
                argc: 0,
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
    vm.run_ready().expect("both tasks park");
    assert!(vm.heap_usage() > base, "two parked stacks charged");
    vm.set_now(1);
    vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(
        &*logs.borrow(),
        &[1],
        "the abort ran; the cancelled task's charge refunded at its death"
    );
    assert_eq!(vm.heap_usage(), base, "the charge refunded at the death");
}

/// A host body may call back into the machine from a task: the nested
/// `vm.call` nests on the active stack.
#[test]
fn a_host_body_may_call_back_into_the_machine_from_a_task() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fi64 = p.fut_ty(TY_I64);
    let mut hosts = HostRegistry::new();
    let nlog = p.body(
        "nlog",
        vec![],
        vec![TY_I64],
        TY_NIL,
        log_const(0, 77, log, 0)
            .into_iter()
            .chain(vec![Op::Ret { val: None }])
            .collect(),
        vec![0],
    );
    p.offer("nlog", nlog);
    hosts.register::<_, (), (), _>("nested", |vm: &mut rut_vm::interp::Vm| {
        vm.call::<_, ()>("nlog", ())
    });
    let nested = p.host_row("nested", vec![], TY_NIL);
    let job = p.body(
        "job",
        vec![],
        vec![TY_I64, TY_I64],
        TY_NIL,
        [
            log_const(0, 1, log, 0),
            vec![
                Op::Call {
                    func: nested,
                    argv_off: 0,
                    argc: 0,
                    dst: NOREG,
                },
                Op::Ret { val: None },
            ],
        ]
        .concat(),
        vec![0],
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
    let (log_reg, logs) = log_hosts();
    let _ = log_reg;
    let sink = logs.clone();
    hosts.register::<_, (i64,), (), _>("futlog", move |_vm: &mut rut_vm::interp::Vm, x: i64| {
        sink.borrow_mut().push(x);
    });
    let mut vm = p.boot(hosts);
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(
        &*logs.borrow(),
        &[1, 77],
        "the nested call ran INSIDE the task's step, before the continuation"
    );
    assert_eq!(vm.pending_tasks(), 0);
}
