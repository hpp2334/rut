//! Fuel: a fuel park inside a task keeps the stack parked at its pc and
//! `resume()` continues it — never restarts; the loop's doors refuse
//! re-entry from a host body.

use super::{log_const, log_hosts, log_row, Prog};
use rut_ir::ops::{Nat, Op, NOREG};
use rut_ir::types::{TY_I32, TY_I64, TY_NIL, TY_OPAQUE};
use rut_vm::interp::Idle;
use rut_vm::interp::{HostRegistry, Wait};

/// A task fuel-parks mid-body: `run_ready` answers `OutOfFuel`,
/// `is_parked()` holds, `add_fuel` + `resume` continues AT the pc —
/// the pre-park log appears exactly once.
#[test]
fn a_fuel_park_inside_a_task_stays_parked_and_resume_continues_it() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fi64 = p.fut_ty(TY_I64);
    let job = p.body(
        "job",
        vec![],
        vec![TY_I64],
        TY_NIL,
        [
            log_const(0, 1, log, 0), // op 0-1: const + host call
            log_const(0, 2, log, 0), // op 2-3: the fuel park lands here
            vec![Op::Ret { val: None }],
        ]
        .concat(),
        vec![0, 0],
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
    // fuel 5: main's three ops run, the task's first pair runs, and the
    // park lands at the second const
    let mut vm = p.boot_limited(hosts, Some(5), None);
    vm.call::<_, ()>("main", ()).expect("main runs");
    let err = vm.run_ready().expect_err("the task fuel-parks");
    assert_eq!(err.kind, rut_vm::TrapKind::OutOfFuel);
    assert!(vm.is_parked(), "the fuel park keeps the frame parked");
    assert_eq!(&*logs.borrow(), &[1], "the pre-park log ran exactly once");
    vm.add_fuel(10);
    vm.resume::<()>().expect("the resume continues the task");
    assert_eq!(
        &*logs.borrow(),
        &[1, 2],
        "the resume CONTINUED at the pc — the body never restarted"
    );
    // the task finished: drain the rest clean
    vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(vm.pending_tasks(), 0);
    assert!(vm.fuel_used() > 0);
}

/// A host body (called from a task) may not re-enter the driving loop.
#[test]
fn a_re_entrant_drive_traps() {
    let mut p = Prog::new();
    let fi64 = p.fut_ty(TY_I64);
    let mut hosts = HostRegistry::new();
    // the re-entrant row: the body tries to drive the loop
    hosts.register::<_, (), (), _>("reenter", |vm: &mut rut_vm::interp::Vm| {
        vm.run_ready().map(|_| ())
    });
    let reenter = p.host_row("reenter", vec![], TY_NIL);
    let job = p.body(
        "job",
        vec![],
        vec![TY_I64],
        TY_NIL,
        vec![
            Op::Call {
                func: reenter,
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
    let mut vm = p.boot(hosts);
    vm.call::<_, ()>("main", ()).expect("main runs");
    let err = vm
        .run_until_idle(Wait::NonBlock)
        .expect_err("the re-entrant drive traps");
    assert_eq!(err.kind, rut_vm::TrapKind::Invalid);
    assert!(
        err.msg.contains("already running"),
        "the trap names the law: {}",
        err.msg
    );
}

/// A4: a fuel-parked task the next drive step finds is ABANDONED —
/// the abandonment cancels it: its future settles `Cancelled`, its
/// charge refunds, and the queued task runs. `resume()` is the one
/// door that continues a fuel park.
#[test]
fn a_fuel_parked_task_abandoned_by_a_later_step_is_cancelled() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fi64 = p.fut_ty(TY_I64);
    // A: a pure fuel-burn body — parks mid-body at the budget
    let a_body = p.body(
        "a_body",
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
    // W: parks as a listener on A's future; cancelled when A settles
    // `Cancelled` (it never logs)
    let w_body = p.body(
        "w_body",
        vec![fi64],
        vec![fi64, TY_I64],
        TY_NIL,
        vec![Op::Await { fut: 0, dst: 1 }, Op::Ret { val: None }],
        vec![],
    );
    // B: runs after the abandonment
    let b_body = p.body(
        "b_body",
        vec![],
        vec![TY_I64],
        TY_NIL,
        log_const(0, 7, log, 0)
            .into_iter()
            .chain(vec![Op::Ret { val: None }])
            .collect(),
        vec![0],
    );
    let main = p.body(
        "main",
        vec![],
        vec![fi64, fi64, fi64],
        TY_NIL,
        vec![
            Op::MakeFuture {
                dst: 0,
                func: a_body,
                argv_off: 0,
                argc: 0,
            },
            Op::MakeFuture {
                dst: 1,
                func: w_body,
                argv_off: 0,
                argc: 1,
            },
            Op::MakeFuture {
                dst: 2,
                func: b_body,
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
            Op::CallNat {
                nat: Nat::FutureLaunch,
                recv: 2,
                argv_off: 0,
                argc: 0,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![0],
    );
    p.offer("main", main);
    let (hosts, logs) = log_hosts();
    // fuel 9: main's root step burns 7, A's step burns 2 and parks at
    // its third op — mid-body
    let mut vm = p.boot_limited(hosts, Some(9), None);
    // the baseline predates the call: everything the run mints must
    // be dead by the end (the abandoned task's stack included)
    let base = vm.heap_usage();
    vm.call::<_, ()>("main", ()).expect("main runs");
    let err1 = vm.run_ready().expect_err("task A fuel-parks");
    assert_eq!(err1.kind, rut_vm::TrapKind::OutOfFuel);
    assert_eq!(
        vm.pending_tasks(),
        3,
        "A (fuel-parked) + the two queued tasks count"
    );
    // re-enter the loop WITHOUT resume: the embedder refuels and
    // re-drives — the abandoned park is a cancellation at the top of
    // B's drive step (A settles `Cancelled`, its listener W is
    // cancelled too, the charge refunds, B runs)
    vm.add_fuel(10);
    vm.run_ready().expect("task B runs after the abandonment");
    let idle = vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(idle, Idle::Drained);
    assert_eq!(
        &*logs.borrow(),
        &[7],
        "B ran; the cancelled A and its listener never logged"
    );
    assert_eq!(
        vm.pending_tasks(),
        0,
        "no stuck fuel-parked task: the charge refunded, the id is gone"
    );
    assert_eq!(vm.heap_usage(), base, "the abandoned task released cleanly");
}

/// A8: a re-raised `OutOfFuel` is a failure, not a park — a wake that
/// carries a failed future's trap fails the task (`fail_task`), never
/// the fuel-park arm (`is_parked()` is true right after a wake). The
/// host future's `__take` errs `OutOfFuel`; the parked waiter wakes
/// with the re-raise and DIES: the loop answers the trap, the task is
/// gone, nothing stays fuel-parked.
#[test]
fn a_reraised_out_of_fuel_trap_fails_the_task() {
    let mut p = Prog::new();
    let fi64 = p.fut_ty(TY_I64);
    // the row family: the start mints a state box, the yield answers
    // ready, the take errs OutOfFuel — the trap the wake re-raises
    let (hosts, _logs) = log_hosts();
    let mut hosts = hosts;
    hosts.register::<_, (), rut_vm::OpaqueRef, _>(
        "rr__start",
        |vm: &mut rut_vm::interp::Vm| -> Result<rut_vm::OpaqueRef, rut_vm::Trap> {
            vm.alloc_opaque_str("state".into())
        },
    );
    hosts.register::<_, (rut_vm::OpaqueRef,), i32, _>(
        "rr__yield",
        |_vm: &mut rut_vm::interp::Vm, _s: rut_vm::OpaqueRef| -> Result<i32, rut_vm::Trap> {
            Ok(1)
        },
    );
    hosts.register::<_, (rut_vm::OpaqueRef,), i64, _>(
        "rr__take",
        |_vm: &mut rut_vm::interp::Vm, _s: rut_vm::OpaqueRef| -> Result<i64, rut_vm::Trap> {
            Err(rut_vm::Trap::new(
                rut_vm::TrapKind::OutOfFuel,
                "fuel-reraise".to_string(),
            ))
        },
    );
    hosts.register::<_, (rut_vm::OpaqueRef,), (), _>(
        "rr__cancel",
        |_vm: &mut rut_vm::interp::Vm, _s: rut_vm::OpaqueRef| -> Result<(), rut_vm::Trap> {
            Ok(())
        },
    );
    let start = p.host_row("rr__start", vec![], TY_OPAQUE);
    let yield_fid = p.host_row("rr__yield", vec![TY_OPAQUE], TY_I32);
    let take = p.host_row("rr__take", vec![TY_OPAQUE], TY_I64);
    let cancel = p.host_row("rr__cancel", vec![TY_OPAQUE], TY_NIL);
    // the job: mint the host future and await it — the park is the
    // waiter whose wake will carry the re-raise
    let job = p.body(
        "job",
        vec![],
        vec![TY_OPAQUE, fi64, TY_I64],
        TY_NIL,
        vec![
            Op::Call {
                func: start,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::HostFuture {
                dst: 1,
                cell: 0,
                poll: yield_fid,
                take,
                cancel,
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
    let mut vm = p.boot(hosts);
    vm.call::<_, ()>("main", ()).expect("main runs");
    // the poll fires in the first spin (the yield answers ready): the
    // take errs OutOfFuel, the parked waiter wakes with the re-raise,
    // and the delivery FAILS the task — the loop answers the trap and
    // the task is gone (the fuel-park arm never consults)
    let err = vm
        .run_until_idle(Wait::NonBlock)
        .expect_err("the re-raised trap propagates");
    assert_eq!(err.kind, rut_vm::TrapKind::OutOfFuel);
    assert!(
        err.msg.contains("fuel-reraise"),
        "the re-raise carries the take's trap: {}",
        err.msg
    );
    assert_eq!(
        vm.pending_tasks(),
        0,
        "the task failed and freed — never fuel-parked"
    );
}

/// A8: the charge bookkeeping follows a SUCCESSFUL charge — a refused
/// park charge (`OutOfMemory`) leaves `charged_bytes` at zero, so the
/// task's later death refunds nothing and the heap never undercounts.
#[test]
fn a_refused_charge_leaves_no_charged_bytes_behind() {
    let mut p = Prog::new();
    let fi64 = p.fut_ty(TY_I64);
    // the parker: awaits a manual future (captured) — 3000 extra
    // registers make the parked stack's charge exceed the budget
    let mut regs = vec![fi64, TY_I64];
    regs.resize(3002, TY_I64);
    let parker = p.body(
        "parker",
        vec![fi64],
        regs,
        TY_NIL,
        vec![Op::Await { fut: 0, dst: 1 }, Op::Ret { val: None }],
        vec![1],
    );
    // the aborter: cancels the parked task's future
    let aborter = p.body(
        "aborter",
        vec![fi64],
        vec![fi64, TY_I64],
        TY_NIL,
        vec![
            Op::CallNat {
                nat: Nat::FutureAbort,
                recv: 0,
                argv_off: 0,
                argc: 0,
                dst: 1,
            },
            Op::Ret { val: None },
        ],
        vec![],
    );
    let main = p.body(
        "main",
        vec![],
        vec![fi64, fi64, fi64],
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
                func: parker,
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
        vec![0, 1], // [the parker's capture: r0], [the aborter's capture: r1]
    );
    p.offer("main", main);
    let (hosts, _logs) = log_hosts();
    // the budget: the boot's live cells fit; the parked stack (~24k of
    // registers) does not
    let mut vm = p.boot_limited(hosts, None, Some(8 * 1024));
    let base = vm.heap_usage();
    vm.call::<_, ()>("main", ()).expect("main runs");
    let err = vm.run_ready().expect_err("the park's charge refuses");
    assert_eq!(err.kind, rut_vm::TrapKind::OutOfMemory);
    // the aborter still runs: the task dies, and its refund subtracts
    // only what a SUCCESSFUL charge had added — the heap returns to
    // its pre-run mark (a phantom refund would undercount the live
    // cells below it)
    vm.run_until_idle(Wait::NonBlock)
        .expect("the aborter drains after the refusal");
    assert_eq!(vm.pending_tasks(), 0, "the failed park's task is gone");
    assert_eq!(
        vm.heap_usage(),
        base,
        "the refused charge left no charged bytes behind"
    );
}
