//! The host future: one host async row answering `Future<T>` — the
//! handler's Rust future is polled by the engine, settles the rut future,
//! its `Err` traps at the await, and its cancellation is a drop.

use super::{log_row, Prog};
use rut_ir::ops::{Nat, Op, NOREG};
use rut_ir::types::{TY_I64, TY_NIL, TY_U32};
use rut_vm::interp::{HostRegistry, Wait};
use rut_vm::Sender;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc;

fn pending_i64_handler(
    chan: mpsc::Sender<Sender<i64>>,
) -> impl FnMut() -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<i64, rut_vm::Trap>>>>
{
    move || {
        let (tx, rx) = rut_vm::oneshot::<i64>();
        let _ = chan.send(tx);
        Box::pin(async move {
            rx.await
                .map_err(|_| rut_vm::Trap::new(rut_vm::TrapKind::Invalid, "boom".to_string()))
        })
    }
}

#[allow(clippy::type_complexity)] // the fixture's observed log + sender channel
fn hf_hosts() -> (
    HostRegistry,
    Rc<RefCell<Vec<i64>>>,
    mpsc::Receiver<Sender<i64>>,
) {
    let mut hosts = HostRegistry::new();
    let (tx, rx) = mpsc::channel::<Sender<i64>>();
    rut_vm::register_async!(hosts, super::bid("hf"), () -> i64, pending_i64_handler(tx));
    let (log_reg, logs) = super::log_hosts();
    let _ = log_reg;
    let sink = logs.clone();
    hosts.register::<_, (i64,), (), _>(
        super::bid("futlog"),
        move |_vm: &mut rut_vm::interp::Vm, x: i64| {
            sink.borrow_mut().push(x);
        },
    );
    (hosts, logs, rx)
}

/// A1: `FutureLaunch` on a host future WATCHES it into the poll set —
/// `pending_tasks()` counts it with no awaiter, and the loop's poll
/// settles it end to end.
#[test]
fn a_launched_host_future_settles_without_an_awaiter() {
    let mut p = Prog::new();
    let fi64 = p.fut_ty(TY_I64);
    let hf = p.host_row("hf", vec![], fi64);
    let main = p.body(
        "main",
        vec![],
        vec![fi64],
        TY_NIL,
        vec![
            Op::Call {
                func: hf,
                argv_off: 0,
                argc: 0,
                dst: 0,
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
    let (hosts, logs, rx) = hf_hosts();
    let mut vm = p.boot(hosts);
    vm.call::<_, ()>("main", ()).expect("main runs");
    let tx = rx
        .try_recv()
        .expect("the handler minted the oneshot sender");
    assert_eq!(
        vm.pending_tasks(),
        1,
        "the launched host future counts with no awaiter"
    );
    vm.run_ready().expect("the poll spin");
    assert_eq!(vm.pending_tasks(), 1, "still pending: the sender holds");
    tx.send(42).expect("send");
    let idle = vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(idle, rut_vm::interp::Idle::Drained);
    assert_eq!(
        vm.pending_tasks(),
        0,
        "the settled future left the poll set"
    );
    assert!(logs.borrow().is_empty(), "no waiter ever logged");
}

/// A1: a race over two host futures polls BOTH children — neither is
/// awaited directly; the first settle wins the index and the loser is
/// cancelled (its receiver drops, so its sender fails).
#[test]
fn a_race_over_two_host_futures_polls_its_children() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fi64 = p.fut_ty(TY_I64);
    let fu32 = p.fut_ty(TY_U32);
    let hf = p.host_row("hf", vec![], fi64);
    let job = p.body(
        "job",
        vec![],
        vec![fi64, fi64, fu32, TY_U32, TY_I64],
        TY_NIL,
        vec![
            Op::Call {
                func: hf,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::Call {
                func: hf,
                argv_off: 0,
                argc: 0,
                dst: 1,
            },
            Op::CallNat {
                nat: Nat::Race2,
                recv: 0,
                argv_off: 0,
                argc: 1,
                dst: 2,
            },
            Op::Await { fut: 2, dst: 3 },
            Op::Call {
                func: log,
                argv_off: 1,
                argc: 1,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![1, 3],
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
    let (hosts, logs, rx) = hf_hosts();
    let mut vm = p.boot(hosts);
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_ready().expect("the job parks on the race");
    let tx0 = rx.try_recv().expect("child 0's sender");
    let tx1 = rx.try_recv().expect("child 1's sender");
    assert_eq!(
        vm.pending_tasks(),
        2,
        "both host children joined the poll set — neither awaited directly"
    );
    tx0.send(42).expect("first child settles");
    let idle = vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(idle, rut_vm::interp::Idle::Drained);
    assert_eq!(&*logs.borrow(), &[0], "the first settle won with index 0");
    assert!(
        tx1.send(0).is_err(),
        "the loser was cancelled — its dropped handler future dropped the receiver"
    );
    assert_eq!(vm.pending_tasks(), 0);
}

struct HfMachine {
    vm: rut_vm::interp::Vm,
    logs: Rc<RefCell<Vec<i64>>>,
    rx: mpsc::Receiver<Sender<i64>>,
}

fn hf_machine() -> HfMachine {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fi64 = p.fut_ty(TY_I64);
    let fnil = p.fut_ty(TY_NIL);
    let hf = p.host_row("hf", vec![], fi64);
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
        vec![fi64, fi64, fi64],
        TY_NIL,
        vec![
            Op::Call {
                func: hf,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::MakeFuture {
                dst: 1,
                func: job,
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
        vec![0, 0],
    );
    p.offer("main", main);
    let (hosts, logs, rx) = hf_hosts();
    let vm = p.boot(hosts);
    HfMachine { vm, logs, rx }
}

/// Poll, take, and cancel through the one row; a handler future's `Err`
/// traps at the await.
#[test]
fn a_host_future_polls_takes_and_cancels_through_its_row() {
    // ---- poll + take ----
    let HfMachine {
        mut vm, logs, rx, ..
    } = hf_machine();
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_ready().expect("the job parks on the host future");
    let tx = rx.try_recv().expect("the handler minted the sender");
    tx.send(42).expect("send");
    let idle = vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(idle, rut_vm::interp::Idle::Drained);
    assert_eq!(
        &*logs.borrow(),
        &[42, 0],
        "the poll took 42 and the later abort answered false"
    );
    assert_eq!(vm.pending_tasks(), 0);

    // ---- fail traps at the await ----
    let HfMachine {
        mut vm, logs, rx, ..
    } = hf_machine();
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_ready().expect("the job parks on the host future");
    let tx = rx.try_recv().expect("the handler minted the sender");
    drop(tx); // the handler future's receiver answers Canceled -> Err("boom")
    let err = vm
        .run_until_idle(Wait::NonBlock)
        .expect_err("the failed handler future traps");
    assert!(
        err.msg.contains("boom"),
        "the failure re-raised in the waiter: {}",
        err.msg
    );
    assert!(
        logs.borrow().is_empty(),
        "the cancelled awaiter never logged"
    );

    // ---- cancel drops the handler future ----
    let HfMachine {
        mut vm, logs, rx, ..
    } = hf_machine();
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(
        &*logs.borrow(),
        &[1],
        "the abort answered true and the awaiter was cancelled (never logged)"
    );
    let tx = rx.try_recv().expect("the handler minted the sender");
    assert!(
        tx.send(0).is_err(),
        "the cancelled handler future was dropped — its receiver is gone"
    );
    assert_eq!(vm.pending_tasks(), 0);
}
