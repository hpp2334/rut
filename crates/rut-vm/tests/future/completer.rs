//! The manual resolver: `CompleterNew` mints a running manual future,
//! `CompleterResolve` settles it and wakes its waiter, and a second
//! resolve answers `false`.

use super::{log_hosts, log_row, Prog};
use rut_ir::ops::{Nat, Op, NOREG};
use rut_ir::types::{TY_I64, TY_NIL};
use rut_vm::interp::Wait;

#[test]
fn a_completer_future_resolves_and_wakes_its_waiter() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fi64 = p.fut_ty(TY_I64);
    // the waiter: awaits the manual future (captured), logs the answer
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
    // main: mint the manual future, launch the waiter, resolve twice
    let main = p.body(
        "main",
        vec![],
        vec![fi64, TY_I64, TY_I64, TY_I64, fi64],
        TY_NIL,
        vec![
            Op::CallNat {
                nat: Nat::CompleterNew,
                recv: NOREG,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::ConstRaw { dst: 1, bits: 42 },
            Op::CallNat {
                nat: Nat::CompleterResolve,
                recv: 0,
                argv_off: 0,
                argc: 1,
                dst: 2,
            },
            Op::Call {
                func: log,
                argv_off: 1,
                argc: 1,
                dst: NOREG,
            },
            Op::ConstRaw { dst: 1, bits: 43 },
            Op::CallNat {
                nat: Nat::CompleterResolve,
                recv: 0,
                argv_off: 2,
                argc: 1,
                dst: 3,
            },
            Op::Call {
                func: log,
                argv_off: 3,
                argc: 1,
                dst: NOREG,
            },
            Op::MakeFuture {
                dst: 4,
                func: waiter,
                argv_off: 4,
                argc: 1,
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
        vec![1, 2, 1, 3, 0],
    );
    p.offer("main", main);
    let (hosts, logs) = log_hosts();
    let mut vm = p.boot(hosts);
    vm.call::<_, ()>("main", ()).expect("main runs");
    vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(
        &*logs.borrow(),
        &[1, 0, 42],
        "the first resolve answered true, the second false, the waiter woke with 42"
    );
    assert_eq!(vm.pending_tasks(), 0);
}
