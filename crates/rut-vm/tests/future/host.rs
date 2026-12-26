//! The host future: `HostFuture` over a registered row family — poll,
//! take, cancel — and the `fail` trap at the take.

use super::{log_hosts, log_row, Prog};
use rut_ir::ops::{Nat, Op, NOREG};
use rut_ir::types::{TY_I32, TY_I64, TY_NIL, TY_OPAQUE, TY_U32};
use rut_vm::interp::{HostRegistry, Wait};
use rut_vm::Completer;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc;

struct HfMachine {
    vm: rut_vm::interp::Vm,
    logs: Rc<std::cell::RefCell<Vec<i64>>>,
    rx: mpsc::Receiver<Completer<i64>>,
    aborts: Rc<Cell<usize>>,
}

/// The row family (`register_async!`) + the program: the job mints the
/// `HostFuture`, awaits it, logs the answer; an aborter joins the same
/// future and aborts it at the clock tick.
fn hf_machine() -> HfMachine {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fi64 = p.fut_ty(TY_I64);
    let fnil = p.fut_ty(TY_NIL);
    let (tx, rx) = mpsc::channel::<Completer<i64>>();
    let mut hosts = HostRegistry::new();
    let aborts = Rc::new(Cell::new(0usize));
    let a = aborts.clone();
    rut_vm::register_async!(
        hosts, "hf", () -> i64,
        move |c: Completer<i64>| {
            let _ = tx.send(c);
        },
        move |_c: Completer<i64>| { a.set(a.get() + 1); }
    );
    let (log_reg, logs) = log_hosts();
    let _ = log_reg;
    let hf_start = p.host_row("hf__start", vec![], TY_OPAQUE);
    let hf_yield = p.host_row("hf__yield", vec![TY_OPAQUE], TY_I32);
    let hf_take = p.host_row("hf__take", vec![TY_OPAQUE], TY_I64);
    let hf_cancel = p.host_row("hf__cancel", vec![TY_OPAQUE], TY_NIL);
    // the job: awaits the host future (captured), logs the answer
    let job = p.body(
        "hf_job",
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
    // the aborter: sleeps 1, aborts the joined host future, logs the answer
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
    // main mints the host future itself, hands it to both tasks, launches
    let main = p.body(
        "main",
        vec![],
        vec![TY_OPAQUE, fi64, fi64, fi64],
        TY_NIL,
        vec![
            Op::Call {
                func: hf_start,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::HostFuture {
                dst: 1,
                cell: 0,
                poll: hf_yield,
                take: hf_take,
                cancel: hf_cancel,
            },
            Op::MakeFuture {
                dst: 2,
                func: job,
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
        vec![1, 1],
    );
    p.offer("main", main);
    // the hf family and the log binding live on ONE registry
    let sink = logs.clone();
    hosts.register::<_, (i64,), (), _>("futlog", move |_vm: &mut rut_vm::interp::Vm, x: i64| {
        sink.borrow_mut().push(x);
    });
    let vm = p.boot(hosts);
    HfMachine {
        vm,
        logs,
        rx,
        aborts,
    }
}

/// The hf row family + the log binding on ONE fresh registry, with the
/// completer channel and the abort counter out for custom programs.
#[allow(clippy::type_complexity)]
fn hf_hosts() -> (
    HostRegistry,
    Rc<std::cell::RefCell<Vec<i64>>>,
    mpsc::Receiver<Completer<i64>>,
    Rc<Cell<usize>>,
) {
    let mut hosts = HostRegistry::new();
    let (tx, rx) = mpsc::channel::<Completer<i64>>();
    let aborts = Rc::new(Cell::new(0usize));
    let a = aborts.clone();
    rut_vm::register_async!(
        hosts, "hf", () -> i64,
        move |c: Completer<i64>| {
            let _ = tx.send(c);
        },
        move |_c: Completer<i64>| { a.set(a.get() + 1); }
    );
    let (log_reg, logs) = super::log_hosts();
    let _ = log_reg;
    let sink = logs.clone();
    hosts.register::<_, (i64,), (), _>("futlog", move |_vm: &mut rut_vm::interp::Vm, x: i64| {
        sink.borrow_mut().push(x);
    });
    (hosts, logs, rx, aborts)
}

/// The `hf` family's program-side rows: `__start`/`__yield`/`__take`/
/// `__cancel` at their fixture fids.
fn hf_rows(p: &mut Prog) -> (u32, u32, u32, u32) {
    (
        p.host_row("hf__start", vec![], TY_OPAQUE),
        p.host_row("hf__yield", vec![TY_OPAQUE], TY_I32),
        p.host_row("hf__take", vec![TY_OPAQUE], TY_I64),
        p.host_row("hf__cancel", vec![TY_OPAQUE], TY_NIL),
    )
}

/// A1: `FutureLaunch` on a host future WATCHES it into the poll set —
/// `pending_tasks()` counts it with no awaiter, and the loop's poll
/// settles it end to end.
#[test]
fn a_launched_host_future_settles_without_an_awaiter() {
    let mut p = Prog::new();
    let fi64 = p.fut_ty(TY_I64);
    let (hf_start, hf_yield, hf_take, hf_cancel) = hf_rows(&mut p);
    let main = p.body(
        "main",
        vec![],
        vec![TY_OPAQUE, fi64],
        TY_NIL,
        vec![
            Op::Call {
                func: hf_start,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::HostFuture {
                dst: 1,
                cell: 0,
                poll: hf_yield,
                take: hf_take,
                cancel: hf_cancel,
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
    let (hosts, logs, rx, aborts) = hf_hosts();
    let mut vm = p.boot(hosts);
    vm.call::<_, ()>("main", ()).expect("main runs");
    let cell = rx.try_recv().expect("the start row minted the completer");
    assert_eq!(
        vm.pending_tasks(),
        1,
        "the launched host future counts with no awaiter"
    );
    vm.run_ready().expect("the poll spin");
    assert_eq!(vm.pending_tasks(), 1, "still pending: the completer holds");
    // the poll settles it end to end — no waiter anywhere
    cell.complete(42);
    let idle = vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(idle, rut_vm::interp::Idle::Drained);
    assert_eq!(
        vm.pending_tasks(),
        0,
        "the settled future left the poll set"
    );
    assert!(logs.borrow().is_empty(), "no waiter ever logged");
    assert_eq!(aborts.get(), 0, "the cancel row never ran");
}

/// A1: a race over two host futures polls BOTH children — neither is
/// awaited directly; the first settle wins the index and the loser is
/// cancelled.
#[test]
fn a_race_over_two_host_futures_polls_its_children() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fi64 = p.fut_ty(TY_I64);
    let fu32 = p.fut_ty(TY_U32);
    let (hf_start, hf_yield, hf_take, hf_cancel) = hf_rows(&mut p);
    let job = p.body(
        "job",
        vec![],
        vec![TY_OPAQUE, fi64, TY_OPAQUE, fi64, fu32, TY_U32, TY_I64],
        TY_NIL,
        vec![
            Op::Call {
                func: hf_start,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::HostFuture {
                dst: 1,
                cell: 0,
                poll: hf_yield,
                take: hf_take,
                cancel: hf_cancel,
            },
            Op::Call {
                func: hf_start,
                argv_off: 0,
                argc: 0,
                dst: 2,
            },
            Op::HostFuture {
                dst: 3,
                cell: 2,
                poll: hf_yield,
                take: hf_take,
                cancel: hf_cancel,
            },
            Op::CallNat {
                nat: Nat::Race2,
                recv: 1,
                argv_off: 0,
                argc: 1,
                dst: 4,
            },
            Op::Await { fut: 4, dst: 5 },
            Op::Call {
                func: log,
                argv_off: 1,
                argc: 1,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![3, 5],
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
    let (hosts, logs, rx, aborts) = hf_hosts();
    let mut vm = p.boot(hosts);
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_ready().expect("the job parks on the race");
    let c0 = rx.try_recv().expect("child 0's completer");
    let c1 = rx.try_recv().expect("child 1's completer");
    assert_eq!(
        vm.pending_tasks(),
        2,
        "both host children joined the poll set — neither awaited directly"
    );
    // the first settle wins
    c0.complete(42);
    let idle = vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(idle, rut_vm::interp::Idle::Drained);
    assert_eq!(&*logs.borrow(), &[0], "the first settle won with index 0");
    assert_eq!(
        c1.poll(),
        0,
        "PENDING — the loser was cancelled, never settled"
    );
    assert_eq!(aborts.get(), 1, "the loser's cancel row ran exactly once");
    assert_eq!(vm.pending_tasks(), 0);
}

/// Poll, take, and cancel through the rows; a `fail` traps at the take.
#[test]
fn a_host_future_polls_takes_and_cancels_through_its_rows() {
    // ---- poll + take ----
    let HfMachine {
        mut vm,
        logs,
        rx,
        aborts,
    } = hf_machine();
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_ready().expect("the job parks on the host future");
    let cell = rx.try_recv().expect("the start row minted the completer");
    cell.complete(42);
    let idle = vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(idle, rut_vm::interp::Idle::Drained);
    assert_eq!(
        &*logs.borrow(),
        &[42, 0],
        "the poll took 42 through __take and the later abort answered false"
    );
    assert_eq!(aborts.get(), 0, "the cancel row never ran");
    assert_eq!(vm.pending_tasks(), 0);

    // ---- fail traps at the take ----
    let HfMachine {
        mut vm,
        logs,
        rx,
        aborts,
    } = hf_machine();
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_ready().expect("the job parks on the host future");
    let cell = rx.try_recv().expect("the start row minted the completer");
    cell.fail("boom".into());
    let err = vm
        .run_until_idle(Wait::NonBlock)
        .expect_err("the failed take traps");
    assert!(
        err.msg.contains("boom"),
        "the failure re-raised in the waiter: {}",
        err.msg
    );
    assert_eq!(aborts.get(), 0);
    assert!(
        logs.borrow().is_empty(),
        "the cancelled awaiter never logged"
    );

    // ---- cancel through the rows ----
    let HfMachine {
        mut vm,
        logs,
        aborts,
        ..
    } = hf_machine();
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(
        &*logs.borrow(),
        &[1],
        "the abort answered true and the awaiter was cancelled (never logged)"
    );
    assert_eq!(aborts.get(), 1, "the cancel row ran exactly once");
    assert_eq!(vm.pending_tasks(), 0);
}
