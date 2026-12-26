//! Cell death: a future cell releases its children with itself — a
//! ref-typed capture, a settled reference answer, a race's cohort —
//! and the heap returns to its pre-mint mark.

use super::{log_hosts, log_row, Prog};
use rut_ir::ops::{Nat, Op, NOREG};
use rut_ir::types::{TY_I64, TY_NIL, TY_STR, TY_U32};
use rut_vm::interp::Wait;

/// A future cell holding a `str` capture dies with its register: the
/// thunk closure, the cell, and the capture release together.
#[test]
fn a_future_cell_releases_its_children_at_death() {
    // ---- the capture ----
    let mut p = Prog::new();
    let fi64 = p.fut_ty(TY_I64);
    let k = p.str_const("payload");
    let body = p.body(
        "cap_body",
        vec![TY_STR],
        vec![TY_I64],
        TY_I64,
        vec![Op::ConstRaw { dst: 0, bits: 1 }, Op::Ret { val: Some(0) }],
        vec![],
    );
    let main = p.body(
        "main",
        vec![],
        vec![TY_STR, fi64, TY_I64],
        TY_NIL,
        vec![
            Op::Const { dst: 0, k },
            // the future captures the str (a ref-typed capture)
            Op::MakeFuture {
                dst: 1,
                func: body,
                argv_off: 0,
                argc: 1,
            },
            // drop the future: the cell, the thunk, and the capture
            // release together
            Op::ConstRaw { dst: 2, bits: 0 },
            Op::MovRef { dst: 1, src: 2 },
            Op::Ret { val: None },
        ],
        vec![0],
    );
    p.offer("main", main);
    let (hosts, _logs) = log_hosts();
    let mut vm = p.boot(hosts);
    let base = vm.heap_usage();
    vm.call::<_, ()>("main", ()).expect("main runs");
    assert_eq!(
        vm.heap_usage(),
        base,
        "the future cell, its thunk and the str capture died with the register"
    );

    // ---- the settled answer ----
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fstr = p.fut_ty(TY_STR);
    let k = p.str_const("answer");
    let ret_str = p.body(
        "ret_str",
        vec![],
        vec![TY_STR],
        TY_STR,
        vec![Op::Const { dst: 0, k }, Op::Ret { val: Some(0) }],
        vec![],
    );
    // the joiner: awaits the future (its answer is a str), logs its len
    let joiner = p.body(
        "joiner",
        vec![],
        vec![TY_U32, fstr, TY_STR, TY_I64],
        TY_NIL,
        vec![
            Op::ConstRaw { dst: 0, bits: 1 },
            Op::MakeFuture {
                dst: 1,
                func: ret_str,
                argv_off: 0,
                argc: 0,
            },
            Op::CallNat {
                nat: Nat::FutureLaunch,
                recv: 1,
                argv_off: 0,
                argc: 0,
                dst: NOREG,
            },
            Op::Await { fut: 1, dst: 2 },
            Op::CallNat {
                nat: Nat::StrLen,
                recv: 2,
                argv_off: 0,
                argc: 0,
                dst: 3,
            },
            Op::Call {
                func: log,
                argv_off: 1,
                argc: 1,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        vec![0, 3],
    );
    let main = p.body(
        "main",
        vec![],
        vec![fstr],
        TY_NIL,
        vec![
            Op::MakeFuture {
                dst: 0,
                func: joiner,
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
        &[6],
        "the settled str answer reached the log"
    );
    assert_eq!(
        vm.heap_usage(),
        base,
        "the future, its thunk, the settled answer and the joiner's registers all released"
    );

    // ---- the race's cohort ----
    let mut p = Prog::new();
    let fnil = p.fut_ty(TY_NIL);
    let fu32 = p.fut_ty(TY_U32);
    let racer = p.body(
        "racer",
        vec![],
        vec![TY_U32, fnil, fnil, fu32, TY_U32],
        TY_NIL,
        vec![
            Op::ConstRaw { dst: 0, bits: 1 },
            Op::CallNat {
                nat: Nat::Sleep,
                recv: 0,
                argv_off: 0,
                argc: 0,
                dst: 1,
            },
            Op::ConstRaw { dst: 0, bits: 2 },
            Op::CallNat {
                nat: Nat::Sleep,
                recv: 0,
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
            Op::Await { fut: 3, dst: 4 },
            Op::Ret { val: None },
        ],
        vec![2],
    );
    let main = p.body(
        "main",
        vec![],
        vec![fnil],
        TY_NIL,
        vec![
            Op::MakeFuture {
                dst: 0,
                func: racer,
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
    let base = vm.heap_usage();
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(
        vm.heap_usage(),
        base,
        "the race, its cohort (winner and cancelled loser) all released"
    );
    assert_eq!(vm.pending_tasks(), 0);
}
