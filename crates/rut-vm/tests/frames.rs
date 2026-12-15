//! The unified frame stack's own pins, driven on a hand-built program:
//! the crossing IS one `Frame::Host` push (popped after the body), rut
//! runs stack above it, a nested return STOPS at it (the crossing stays
//! intact for its caller), and `is_parked` reads the frame shape — a
//! live rut frame parks, a crossing or a quiet machine does not. The
//! end-to-end shapes of these laws ride `crates/rut-cli/tests/reentrancy.rs`.

use rut_ir::program::{FuncCode, Program};
use rut_ir::types::{TypeTable, TY_I64, TY_NIL};

use rut_vm::interp::{HostRegistry, Vm};
use rut_vm::testing::{self, boot, call_row, Frame, RootRet};
use rut_vm::{Slot, Trap, TrapKind, Value};

/// A minimal machine: `funcs[0]` is the bodyless offer `t` (empty code
/// with no params — the verifier's sanctioned bodyless shape; the run
/// loop answers its implicit ret), `funcs[1]` the joined `t::hop` host
/// thunk the crossing pins drive through.
fn vm_with_hop(registry: HostRegistry) -> Vm {
    let mut prog = Program {
        name: "unit".to_string(),
        types: TypeTable::boot(),
        ..Program::default()
    };
    let t = prog.interner.intern("t");
    let hop = prog.interner.intern("t::hop");
    prog.funcs.push(FuncCode {
        name: t,
        params: vec![],
        ret: TY_NIL,
        n_captures: 0,
        regs: vec![],
        argv: vec![],
        labels: vec![],
        code: vec![],
        spans: vec![],
        pos: vec![],
        host_id: None,
    });
    prog.funcs.push(FuncCode {
        name: hop,
        params: vec![],
        ret: TY_I64,
        n_captures: 0,
        regs: vec![],
        argv: vec![],
        labels: vec![],
        code: vec![],
        spans: vec![],
        pos: vec![],
        host_id: Some(hop),
    });
    prog.offers.push((t, 0));
    boot(prog, registry)
}

/// The crossing is ONE host frame: pushed for the body's duration, the
/// stack top inside the body, gone after it. A nested root run stacks
/// above the crossing, and its return STOPS there — the crossing stays
/// intact for its caller instead of answering as the run's root.
#[test]
fn a_crossing_is_one_host_frame_and_rut_runs_stack_above_it() {
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::hop", () -> i64, |vm: &mut Vm| -> Result<i64, Trap> {
        // the crossing IS the stack top: exactly one host frame over the
        // quiet machine, and a crossing never parks
        assert_eq!(testing::vm_frames(vm).len(), 1, "the quiet machine holds only the crossing");
        assert!(
            matches!(testing::vm_frames(vm).last(), Some(Frame::Host { .. })),
            "the crossing is a Frame::Host"
        );
        assert!(!vm.is_parked(), "a crossing never parks");

        // resume mid-crossing refuses: the machine is running, not parked
        let err = vm.resume::<i64>().unwrap_err();
        assert_eq!(err.kind, TrapKind::Invalid, "{}", err.msg);
        assert!(err.msg.contains("nothing to resume"), "{}", err.msg);

        // a nested root run stacks ABOVE the crossing...
        let RootRet { slot, .. } = testing::vm_call_slot(vm, "t", &[]).expect("the nested run");
        assert_eq!(unsafe { slot.i }, 0, "the bodyless offer's implicit ret");
        // ...and its return STOPPED at the crossing: it is intact
        assert_eq!(testing::vm_frames(vm).len(), 1, "the nested return left the crossing standing");
        assert!(matches!(testing::vm_frames(vm).last(), Some(Frame::Host { .. })));
        Ok(7)
    });
    let mut vm = vm_with_hop(hosts);
    assert!(
        testing::vm_frames(&vm).is_empty(),
        "a fresh machine holds no frames"
    );
    assert!(!vm.is_parked());

    let v = call_row(&mut vm, "t::hop", &[]).expect("the crossing");
    assert_eq!(v, Value::I64(7));
    // the body ended: the crossing popped with it — the machine is quiet
    assert!(
        testing::vm_frames(&vm).is_empty(),
        "the crossing left with the body"
    );
    assert!(!vm.is_parked());
}

/// A root run enters one rut frame, answers through it, and empties the
/// stack; `resume` on a quiet machine is the loud refusal.
#[test]
fn a_root_run_leaves_no_frames_and_a_fresh_machine_never_parks() {
    // the boot join demands every declared row be bound; this body is
    // never dispatched — the pins run on rut frames only
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::hop", () -> i64, |_vm: &mut Vm| Ok(0));
    let mut vm = vm_with_hop(hosts);
    assert!(testing::vm_frames(&vm).is_empty());
    assert!(!vm.is_parked());

    let RootRet { .. } = testing::vm_call_slot(&mut vm, "t", &[]).expect("the root run");
    assert!(
        testing::vm_frames(&vm).is_empty(),
        "the root ret popped its own frame"
    );
    assert!(!vm.is_parked());

    let err = vm.resume::<i64>().unwrap_err();
    assert_eq!(err.kind, TrapKind::Invalid, "{}", err.msg);
    assert!(err.msg.contains("nothing to resume"), "{}", err.msg);
}

/// `is_parked` reads the live rut frame: a machine whose stack holds a
/// rut frame reports parked (the resume door's shape), and the frame's
/// plain ret empties the stack again.
#[test]
fn is_parked_reads_the_live_rut_frame() {
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::hop", () -> i64, |_vm: &mut Vm| Ok(0));
    let mut vm = vm_with_hop(hosts);
    assert!(!vm.is_parked(), "no frames, no park");

    // park a rut frame by hand (func 0's regs are empty — nothing to
    // release): the frame's PRESENCE is the park, nothing else
    testing::vm_enter(&mut vm, 0, Vec::new(), None);
    assert!(vm.is_parked(), "a live rut frame IS the parked run");
    assert!(matches!(
        testing::vm_frames(&vm).last(),
        Some(Frame::Rut(_))
    ));

    // the plain return: the frame pops, the answer is the root, and the
    // machine stops reporting parked
    let answer = testing::vm_do_ret(&mut vm, Slot::int(0));
    assert!(answer.is_some(), "the popped frame's answer is the root");
    assert!(testing::vm_frames(&vm).is_empty());
    assert!(!vm.is_parked(), "the stack emptied — no park");
}
