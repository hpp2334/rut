//! The clock lane's `sleep` native: `sleep(0)` is `sleep(1)` — a real
//! yield armed one tick out.

use super::{log_const, log_hosts, log_row, Prog};
use rut_ir::ops::{Nat, Op, NOREG};
use rut_ir::types::{TY_I64, TY_NIL, TY_U32};
use rut_vm::interp::Wait;

/// `Sleep` with `ms = 0` arms the deadline at `now + 1`.
#[test]
fn sleep_zero_arms_one_tick() {
    let mut p = Prog::new();
    let log = log_row(&mut p);
    let fut = p.fut_ty(TY_NIL);
    let job = p.body(
        "job",
        vec![],
        vec![TY_U32, fut, TY_NIL, TY_I64],
        TY_NIL,
        [
            vec![
                Op::ConstRaw { dst: 0, bits: 0 }, // ms = 0
                Op::CallNat {
                    nat: Nat::Sleep,
                    recv: 0,
                    argv_off: 0,
                    argc: 0,
                    dst: 1,
                },
                Op::Await { fut: 1, dst: 2 },
            ],
            log_const(3, 8, log, 0),
            vec![Op::Ret { val: None }],
        ]
        .concat(),
        vec![3],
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
    vm.run_ready().expect("the step parks");
    assert_eq!(vm.now_ms(), 0);
    assert_eq!(
        vm.next_deadline(),
        Some(1),
        "sleep(0) armed one tick out, not zero"
    );
    vm.set_now(1);
    vm.run_until_idle(Wait::NonBlock).expect("clean drain");
    assert_eq!(
        &*logs.borrow(),
        &[8],
        "the zero sleep still yields a full park"
    );
    assert_eq!(vm.pending_tasks(), 0);
}
