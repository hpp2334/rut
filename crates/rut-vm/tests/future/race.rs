//! Races: first-ready wins with the winner's index and the losers
//! cancelled; a failed child fails the race; all-cancelled children
//! cancel the race.

use super::{log_hosts, log_row, Prog};
use rut_ir::ops::{Nat, Op, NOREG};
use rut_ir::types::{TY_I32, TY_I64, TY_NIL, TY_OPAQUE, TY_U32};
use rut_vm::interp::Wait;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc;

/// `race2` over a settled completer and a timer: the winner's index is
/// 0, the loser (the timer) is cancelled — its timer entry is gone
/// (`next_deadline` answers `None`).
#[test]
fn a_race_settles_with_the_first_done_index_and_cancels_the_rest() {
    // ---- race2 ----
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fnil = p.fut_ty(TY_NIL);
    let fu32 = p.fut_ty(TY_U32);
    let job = p.body(
        "race_job",
        vec![],
        vec![fnil, fnil, fu32, TY_U32, TY_U32, TY_NIL, TY_I64, TY_I64],
        TY_NIL,
        vec![
            Op::CallNat {
                nat: Nat::CompleterNew,
                recv: NOREG,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            // settle child 0 at once (resolve with nil: r6 rides argv)
            Op::ConstRaw { dst: 6, bits: 0 },
            Op::CallNat {
                nat: Nat::CompleterResolve,
                recv: 0,
                argv_off: 0,
                argc: 1,
                dst: NOREG,
            },
            // child 1: a timer at now+50
            Op::ConstRaw { dst: 4, bits: 50 },
            Op::CallNat {
                nat: Nat::Sleep,
                recv: 4,
                argv_off: 0,
                argc: 0,
                dst: 1,
            },
            // the race over (child0, child1) — child1 rides argv
            Op::CallNat {
                nat: Nat::Race2,
                recv: 0,
                argv_off: 1,
                argc: 1,
                dst: 2,
            },
            Op::Await { fut: 2, dst: 3 },
            Op::Call {
                func: log,
                argv_off: 2,
                argc: 1,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![6, 1, 3], // [the resolve's value: r6], [race2's child: r1], [the log's r3]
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
    assert_eq!(&*logs.borrow(), &[0], "the settled child won with index 0");
    assert_eq!(
        vm.next_deadline(),
        None,
        "the loser's timer was cancelled out of the clock"
    );
    assert_eq!(vm.pending_tasks(), 0);

    // ---- race_all over the same cohort ----
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fnil = p.fut_ty(TY_NIL);
    let fu32 = p.fut_ty(TY_U32);
    let arr_ty = p.ty("[Future<nil>]", rut_ir::types::TyKind::Array { elem: fnil });
    let job = p.body(
        "race_all_job",
        vec![],
        vec![fnil, fnil, arr_ty, fu32, TY_U32, TY_U32, TY_NIL, TY_I64],
        TY_NIL,
        vec![
            Op::CallNat {
                nat: Nat::CompleterNew,
                recv: NOREG,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::ConstRaw { dst: 6, bits: 0 },
            Op::CallNat {
                nat: Nat::CompleterResolve,
                recv: 0,
                argv_off: 0,
                argc: 1,
                dst: NOREG,
            },
            Op::ConstRaw { dst: 4, bits: 50 },
            Op::CallNat {
                nat: Nat::Sleep,
                recv: 4,
                argv_off: 0,
                argc: 0,
                dst: 1,
            },
            // the cohort array [child0, child1]
            Op::ArrLit {
                dst: 2,
                ty: arr_ty,
                argv_off: 1,
                argc: 2,
            },
            Op::CallNat {
                nat: Nat::RaceAll,
                recv: 2,
                argv_off: 0,
                argc: 0,
                dst: 3,
            },
            Op::Await { fut: 3, dst: 4 },
            Op::Call {
                func: log,
                argv_off: 3,
                argc: 1,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![6, 0, 1, 4], // [the resolve's value: r6], [cohort: r0, r1], [log r4]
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
    assert_eq!(&*logs.borrow(), &[0], "race_all's winner index is 0 too");
    assert_eq!(vm.next_deadline(), None, "the loser's timer was cancelled");
    assert_eq!(vm.pending_tasks(), 0);
}

/// A race over a FAILED child fails (the trap re-raises in the race's
/// awaiter); a race whose every child is cancelled cancels.
#[test]
fn a_race_over_a_failed_child_fails_and_over_all_cancelled_children_cancels() {
    // ---- the failed child ----
    let mut p = Prog::new();
    // the host row family: __start mints the wake-wired completer
    // (channeled to the test), __yield/__take/__cancel drive it
    let (tx, rx) = mpsc::channel::<rut_vm::Completer<i64>>();
    let mut hosts = rut_vm::interp::HostRegistry::new();
    let aborts = Rc::new(Cell::new(0usize));
    let a = aborts.clone();
    rut_vm::register_async!(
        hosts, "hf", () -> i64,
        move |c: rut_vm::Completer<i64>| {
            let _ = tx.send(c);
        },
        move |_c: rut_vm::Completer<i64>| { a.set(a.get() + 1); }
    );
    let hf_start = p.host_row("hf__start", vec![], TY_OPAQUE);
    let hf_yield = p.host_row("hf__yield", vec![TY_OPAQUE], TY_I32);
    let hf_take = p.host_row("hf__take", vec![TY_OPAQUE], TY_I64);
    let hf_cancel = p.host_row("hf__cancel", vec![TY_OPAQUE], TY_NIL);
    let fi64 = p.fut_ty(TY_I64);
    let fnil = p.fut_ty(TY_NIL);
    let fu32 = p.fut_ty(TY_U32);
    // the job: mint the (failing) host future, pass it to a joiner (the
    // direct await parks it into the poll set), race it against a timer
    let joiner = p.body(
        "joiner",
        vec![fi64],
        vec![fi64, TY_I64],
        TY_NIL,
        vec![
            Op::Await { fut: 0, dst: 1 }, // never completes: the take fails
            Op::Ret { val: None },
        ],
        vec![],
    );
    let job = p.body(
        "fail_race_job",
        vec![],
        vec![TY_OPAQUE, fi64, fnil, fu32, TY_U32, fi64],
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
            // the race over (failing host future, a live timer)
            Op::ConstRaw { dst: 4, bits: 50 },
            Op::CallNat {
                nat: Nat::Sleep,
                recv: 4,
                argv_off: 0,
                argc: 0,
                dst: 2,
            },
            Op::CallNat {
                nat: Nat::Race2,
                recv: 1,
                argv_off: 0,
                argc: 1,
                dst: 3,
            },
            // the joiner parks the host future into the poll set
            Op::MakeFuture {
                dst: 5,
                func: joiner,
                argv_off: 1,
                argc: 1,
            },
            Op::CallNat {
                nat: Nat::FutureLaunch,
                recv: 5,
                argv_off: 0,
                argc: 0,
                dst: NOREG,
            },
            Op::Await { fut: 3, dst: 4 }, // never completes: the race fails
            Op::Ret { val: None },
        ],
        vec![2, 1],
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
    let mut vm = p.boot(hosts);
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_ready().expect("the race parks");
    let cell = rx.try_recv().expect("the fixture's completer");
    cell.fail("boom".into());
    let err = vm
        .run_until_idle(Wait::NonBlock)
        .expect_err("the failed child fails the race");
    assert!(
        err.msg.contains("boom"),
        "the failure re-raised through the race: {}",
        err.msg
    );
    assert_eq!(
        vm.next_deadline(),
        None,
        "the loser's timer was cancelled with the failure"
    );

    // ---- all cancelled children cancel the race ----
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fnil = p.fut_ty(TY_NIL);
    let fu32 = p.fut_ty(TY_U32);
    // the waiter: awaits the race (started by its await), never logs
    let waiter = p.body(
        "waiter",
        vec![fu32],
        vec![fu32, TY_U32],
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
    // the aborter: sleeps 1, aborts the race future (captured), logs true
    let aborter = p.body(
        "aborter",
        vec![fu32],
        vec![fu32, TY_U32, fnil, TY_NIL, TY_I64],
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
    // main: two never-resolved manual futures, the race over them,
    // the waiter and the aborter over the race
    let main = p.body(
        "main",
        vec![],
        vec![fnil, fnil, fu32, fu32, fu32],
        TY_NIL,
        vec![
            Op::CallNat {
                nat: Nat::CompleterNew,
                recv: NOREG,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::CallNat {
                nat: Nat::CompleterNew,
                recv: NOREG,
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
            Op::MakeFuture {
                dst: 3,
                func: waiter,
                argv_off: 2,
                argc: 1,
            },
            Op::MakeFuture {
                dst: 4,
                func: aborter,
                argv_off: 2,
                argc: 1,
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
        vec![1, 2, 2],
    );
    p.offer("main", main);
    let (hosts, logs) = log_hosts();
    let mut vm = p.boot(hosts);
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(
        &*logs.borrow(),
        &[1],
        "the abort answered true; the race cancelled with its children and the waiter never logged"
    );
    assert_eq!(vm.pending_tasks(), 0);
    assert_eq!(
        vm.next_deadline(),
        None,
        "no stray timers: the cancelled children left nothing armed"
    );
}

/// A6: a race cell owns its children until it dies. Both children's
/// register handles are dropped right after the mint (the race holds
/// the only references); when the timer wins, the completer loser is
/// cancelled THROUGH its live cell and the whole cohort releases with
/// the race.
#[test]
fn a_race_loser_owned_only_by_the_race_is_cancelled_through_a_live_cell() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fnil = p.fut_ty(TY_NIL);
    let fi64 = p.fut_ty(TY_I64);
    let job = p.body(
        "job",
        vec![],
        vec![TY_U32, fnil, fnil, fi64, TY_NIL, TY_I64],
        TY_NIL,
        vec![
            // the winner: a timer at now+5
            Op::ConstRaw { dst: 0, bits: 5 },
            Op::CallNat {
                nat: Nat::Sleep,
                recv: 0,
                argv_off: 0,
                argc: 0,
                dst: 1,
            },
            // the loser: a never-resolved manual future
            Op::CallNat {
                nat: Nat::CompleterNew,
                recv: NOREG,
                argv_off: 0,
                argc: 0,
                dst: 2,
            },
            // the race over (loser, winner)
            Op::CallNat {
                nat: Nat::Race2,
                recv: 2,
                argv_off: 0,
                argc: 1,
                dst: 3,
            },
            // drop BOTH register handles: the race holds the only refs
            Op::ConstRaw { dst: 4, bits: 0 },
            Op::MovRef { dst: 2, src: 4 },
            Op::MovRef { dst: 1, src: 4 },
            Op::Await { fut: 3, dst: 5 },
            Op::Call {
                func: log,
                argv_off: 1,
                argc: 1,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![1, 5],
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
    let base = vm.heap_usage();
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(
        &*logs.borrow(),
        &[1],
        "the timer (index 1) won; the race-owned completer loser was cancelled"
    );
    assert_eq!(
        vm.next_deadline(),
        None,
        "the loser left nothing armed; the winner's timer fired"
    );
    assert_eq!(vm.pending_tasks(), 0);
    assert_eq!(
        vm.heap_usage(),
        base,
        "the race cell released its whole cohort at its death"
    );
}

/// A8: a cold race child is STARTED, not merely given a listener — a
/// race over an unstarted race must not hang waiting on it. The outer
/// race's first child is itself a cold `race2` (never launched, never
/// awaited); the second is a settled completer. The await starts the
/// outer race: the inner race STARTS (its children get their
/// listeners), the settled completer wins index 1 at once, and the
/// await answers without a park.
#[test]
fn a_race_over_an_unstarted_race_starts_it() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fnil = p.fut_ty(TY_NIL);
    let fu32 = p.fut_ty(TY_U32);
    let job = p.body(
        "job",
        vec![],
        vec![fnil, fnil, fu32, fnil, fu32, fnil, TY_U32, TY_I64],
        TY_NIL,
        vec![
            // the inner race's children: two never-resolved completers
            Op::CallNat {
                nat: Nat::CompleterNew,
                recv: NOREG,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::CallNat {
                nat: Nat::CompleterNew,
                recv: NOREG,
                argv_off: 0,
                argc: 0,
                dst: 1,
            },
            // the inner race: a cold race over (c1, c2) — c2 rides argv
            Op::CallNat {
                nat: Nat::Race2,
                recv: 0,
                argv_off: 0,
                argc: 1,
                dst: 2,
            },
            // the outer race's second side: a completer settled below
            Op::CallNat {
                nat: Nat::CompleterNew,
                recv: NOREG,
                argv_off: 0,
                argc: 0,
                dst: 3,
            },
            // the outer race: a cold race over (inner, c3) — c3 rides argv
            Op::CallNat {
                nat: Nat::Race2,
                recv: 2,
                argv_off: 2,
                argc: 1,
                dst: 4,
            },
            // settle c3 BEFORE the await: the outer's decision pass
            // starts the cold inner race and answers index 1 at once
            Op::ConstRaw { dst: 6, bits: 0 },
            Op::CallNat {
                nat: Nat::CompleterResolve,
                recv: 3,
                argv_off: 1,
                argc: 1,
                dst: NOREG,
            },
            Op::Await { fut: 4, dst: 7 },
            Op::Call {
                func: log,
                argv_off: 3,
                argc: 1,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![1, 6, 3, 7], // [the inner race's c2: r1], [the resolve's value: r6], [the outer race's c3: r3], [the log's r7]
    );
    let main = p.body(
        "main",
        vec![],
        vec![fu32],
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
        &[1],
        "the settled completer (index 1) won; the cold inner race was started, not hung on"
    );
    assert_eq!(vm.pending_tasks(), 0);
}
