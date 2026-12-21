//! The unified frame stack's own pins, driven on a hand-built program
//! through the public machine doors: a nested call inside a host crossing
//! runs above it and returns normally, `resume` refuses while crossing,
//! a root run leaves the machine unparked, a fuel-limited run parks and
//! `resume` finishes it after `add_fuel`, and a crossing whose nested run
//! relocates the one stack leaves the caller's registers true. The
//! end-to-end shapes of these laws ride
//! `crates/rut-cli/tests/reentrancy.rs`.

use std::rc::Rc;

use rut_ir::ops::Op;
use rut_ir::program::{FuncCode, Program};
use rut_ir::types::{PrimTy, TypeTable, TY_BOOL, TY_I64, TY_NIL};

use rut_vm::interp::{HostRegistry, Limits, Vm};
use rut_vm::{Trap, TrapKind};

/// A minimal machine: `funcs[0]` is the offer `t` — a body of one `Ret`,
/// answering nil; `funcs[1]` the joined `t::hop` host thunk; `funcs[2]`
/// the offer `run_hop` calling that thunk through the one rut body.
fn vm_with_hop(registry: HostRegistry) -> Vm {
    let mut prog = Program {
        name: "unit".to_string(),
        types: TypeTable::boot(),
        ..Program::default()
    };
    prog.funcs.push(FuncCode {
        name: "t".into(),
        params: vec![],
        ret: TY_NIL,
        n_captures: 0,
        regs: vec![],
        argv: vec![],
        labels: vec![],
        code: vec![Op::Ret { val: None }],
        spans: vec![],
        pos: vec![],
        host: None,
    });
    prog.funcs.push(FuncCode {
        name: "t::hop".into(),
        params: vec![],
        ret: TY_I64,
        n_captures: 0,
        regs: vec![],
        argv: vec![],
        labels: vec![],
        code: vec![],
        spans: vec![],
        pos: vec![],
        host: Some("t::hop".into()),
    });
    prog.funcs.push(FuncCode {
        name: "run_hop".into(),
        params: vec![],
        ret: TY_I64,
        n_captures: 0,
        regs: vec![TY_I64],
        argv: vec![],
        labels: vec![],
        code: vec![
            Op::Call {
                func: 1,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::Ret { val: Some(0) },
        ],
        spans: vec![],
        pos: vec![],
        host: None,
    });
    prog.offers.push(("t".into(), 0));
    prog.offers.push(("run_hop".into(), 2));
    prog.finish();
    Vm::builder()
        .program(Rc::new(prog))
        .hosts(registry)
        .build()
        .expect("test fixture boots")
}

/// A crossing runs its body above the caller: the nested rut call works
/// while the crossing is active, `resume` refuses with nothing to resume,
/// and the outer offer returns the crossing's answer.
#[test]
fn a_crossing_is_one_host_frame_and_rut_runs_stack_above_it() {
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::hop", () -> i64, |vm: &mut Vm| -> Result<i64, Trap> {
        assert!(!vm.is_parked(), "a crossing never parks");

        // resume mid-crossing refuses: the machine is running, not parked
        let err = vm.resume::<i64>().unwrap_err();
        assert_eq!(err.kind, TrapKind::Invalid, "{}", err.msg);
        assert!(err.msg.contains("nothing to resume"), "{}", err.msg);

        // a nested root run stacks ABOVE the crossing and completes
        let () = vm.call("t", ()).expect("the nested run");
        assert!(!vm.is_parked(), "the nested return left the crossing intact");
        Ok(7)
    });
    let mut vm = vm_with_hop(hosts);
    assert!(!vm.is_parked());

    let v: i64 = vm.call("run_hop", ()).expect("the crossing");
    assert_eq!(v, 7);
    assert!(!vm.is_parked(), "the crossing popped with the body");
}

/// A root run answers through its frame and leaves the machine unparked;
/// `resume` on a quiet machine is the loud refusal.
#[test]
fn a_root_run_leaves_no_frames_and_a_fresh_machine_never_parks() {
    // the boot join demands every declared row be bound; this body is
    // never dispatched — the pins run on rut frames only
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::hop", () -> i64, |_vm: &mut Vm| Ok(0));
    let mut vm = vm_with_hop(hosts);
    assert!(!vm.is_parked());

    let () = vm.call("t", ()).expect("the root run");
    assert!(!vm.is_parked(), "the root ret popped its own frame");

    let err = vm.resume::<i64>().unwrap_err();
    assert_eq!(err.kind, TrapKind::Invalid, "{}", err.msg);
    assert!(err.msg.contains("nothing to resume"), "{}", err.msg);
}

/// A fuel-limited loop traps `OutOfFuel` with its frame parked; `add_fuel`
/// followed by `resume` finishes the same frame and answers its result.
fn vm_with_loop(fuel: Option<u64>) -> Vm {
    let mut prog = Program {
        name: "unit".to_string(),
        types: TypeTable::boot(),
        ..Program::default()
    };
    prog.funcs.push(FuncCode {
        name: "t".into(),
        params: vec![],
        ret: TY_I64,
        n_captures: 0,
        regs: vec![TY_I64, TY_I64, TY_BOOL, TY_I64],
        argv: vec![],
        labels: vec![],
        code: vec![
            Op::ConstRaw { dst: 0, bits: 0 },
            Op::ConstRaw {
                dst: 1,
                bits: 10_000,
            },
            Op::ConstRaw { dst: 3, bits: 1 },
            Op::LoopHead,
            Op::LtI {
                prim: PrimTy::I64,
                dst: 2,
                a: 0,
                b: 1,
            },
            Op::Br {
                cond: 2,
                then_t: 6,
                else_t: 8,
            },
            Op::AddI {
                prim: PrimTy::I64,
                dst: 0,
                a: 0,
                b: 3,
            },
            Op::Jmp { target: 3 },
            Op::Ret { val: Some(0) },
        ],
        spans: vec![],
        pos: vec![],
        host: None,
    });
    prog.offers.push(("t".into(), 0));
    prog.finish();
    Vm::builder()
        .program(Rc::new(prog))
        .limits(Limits {
            fuel,
            heap_limit_bytes: None,
        })
        .hosts(HostRegistry::new())
        .build()
        .expect("test fixture boots")
}

#[test]
fn is_parked_reads_the_live_rut_frame() {
    let mut vm = vm_with_loop(Some(16));
    assert!(!vm.is_parked(), "no frames, no park");

    let err = vm.call::<_, i64>("t", ()).unwrap_err();
    assert_eq!(err.kind, TrapKind::OutOfFuel, "{}", err.msg);
    assert!(vm.is_parked(), "a fuel-limited run keeps its frame parked");

    vm.add_fuel(1_000_000);
    let answer: i64 = vm.resume().expect("the refuelled resume");
    assert_eq!(answer, 10_000);
    assert!(
        !vm.is_parked(),
        "the resumed run completed — no frames left"
    );
}

/// The relocation pin's machine: `t` (func 0) calls the host `t::hop`
/// (func 1) and then computes on registers live across the crossing;
/// `wide` (func 2) is a 32 768-register body whose window forces the one
/// stack to reallocate while the crossing's caller is suspended.
fn vm_with_relocation(registry: HostRegistry) -> Vm {
    let mut prog = Program {
        name: "unit".to_string(),
        types: TypeTable::boot(),
        ..Program::default()
    };
    prog.funcs.push(FuncCode {
        name: "t".into(),
        params: vec![],
        ret: TY_I64,
        n_captures: 0,
        regs: vec![TY_I64; 3],
        argv: vec![],
        labels: vec![],
        code: vec![
            Op::Call {
                func: 1,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::ConstRaw { dst: 1, bits: 7 },
            Op::AddI {
                prim: PrimTy::I64,
                dst: 2,
                a: 0,
                b: 1,
            },
            Op::Ret { val: Some(2) },
        ],
        spans: vec![(0, 0, 0); 4],
        pos: vec![(0, 0); 4],
        host: None,
    });
    prog.funcs.push(FuncCode {
        name: "t::hop".into(),
        params: vec![],
        ret: TY_I64,
        n_captures: 0,
        regs: vec![],
        argv: vec![],
        labels: vec![],
        code: vec![],
        spans: vec![],
        pos: vec![],
        host: Some("t::hop".into()),
    });
    prog.funcs.push(FuncCode {
        name: "wide".into(),
        params: vec![],
        ret: TY_NIL,
        n_captures: 0,
        regs: vec![TY_I64; 32_768],
        argv: vec![],
        labels: vec![],
        code: vec![Op::Ret { val: None }],
        spans: vec![(0, 0, 0)],
        pos: vec![(0, 0)],
        host: None,
    });
    prog.offers.push(("t".into(), 0));
    prog.offers.push(("wide".into(), 2));
    prog.finish();
    Vm::builder()
        .program(Rc::new(prog))
        .hosts(registry)
        .build()
        .expect("test fixture boots")
}

/// A crossing that relocates the stack leaves the caller true: the nested
/// wide call succeeds, and the caller's registers read true after the
/// crossing.
#[test]
fn a_crossing_that_relocates_the_stack_leaves_the_caller_true() {
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::hop", () -> i64, |vm: &mut Vm| -> Result<i64, Trap> {
        let () = vm.call("wide", ()).expect("the nested wide run");
        Ok(35)
    });
    let mut vm = vm_with_relocation(hosts);
    let answer: i64 = vm.call("t", ()).expect("the root run");
    assert_eq!(answer, 42, "35 from the crossing + 7 held in r1 across it");
    assert!(!vm.is_parked());
}
