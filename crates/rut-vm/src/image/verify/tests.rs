//! The verifier's pins: the bodyless-stub refusal, the legal host thunk,
//! and the signature type-id gates (caller and thunk).

use super::verify;
use rut_ir::ops::Op;
use rut_ir::program::{FuncCode, Program};
use rut_ir::sym::{IdentId, Interner};
use rut_ir::types::TypeId;

fn empty_func(name: IdentId, host_id: Option<IdentId>) -> FuncCode {
    FuncCode {
        name,
        params: Vec::new(),
        ret: TypeId::from_bits(0),
        n_captures: 0,
        regs: Vec::new(),
        argv: Vec::new(),
        labels: Vec::new(),
        code: Vec::new(),
        spans: Vec::new(),
        pos: Vec::new(),
        host_id,
    }
}

/// `main` aiming one zero-arg `Op::Call` at func #1 (the callee),
/// then `Ret` — the shape law: every body ends in its implicit Ret.
fn prog_with_call(callee_name: &str, callee_host: Option<&str>) -> Program {
    let mut interner = Interner::new();
    let main_id = interner.intern("main");
    let callee_id = interner.intern(callee_name);
    let host_id = callee_host.map(|h| interner.intern(h));
    let main = FuncCode {
        name: main_id,
        params: Vec::new(),
        ret: TypeId::from_bits(0),
        n_captures: 0,
        regs: vec![TypeId::from_bits(0)],
        argv: Vec::new(),
        labels: Vec::new(),
        code: vec![
            Op::Call {
                func: 1,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::Ret { val: None },
        ],
        spans: Vec::new(),
        pos: Vec::new(),
        host_id: None,
    };
    let callee = empty_func(callee_id, host_id);
    Program {
        interner,
        funcs: vec![main, callee],
        types: rut_ir::types::TypeTable::boot(),
        ..Default::default()
    }
}

#[test]
fn a_call_to_a_bodyless_unbound_callee_refuses() {
    let prog = prog_with_call("HashMap$new", None);
    let err = verify(&prog).expect_err("a bodyless, host-unbound callee must refuse");
    assert!(err.contains("bodyless stub"), "{err}");
    assert!(err.contains("HashMap$new"), "{err}");
}

#[test]
fn a_call_to_a_bodyless_host_thunk_verifies() {
    let prog = prog_with_call("map_new", Some("map_new"));
    verify(&prog).expect("a host thunk is the one legal bodyless callee");
}

#[test]
fn a_signature_type_id_outside_the_table_refuses() {
    // an id into an unmounted scope — the per-block gate refuses it,
    // never a silent read of an unrelated row (the id law)
    let t = TypeId::pack(9, 0);
    let unmounted = "type id 9437184 (scope 9, local 0) names no mounted row";
    let mut prog = prog_with_call("map_new", Some("map_new"));
    prog.funcs[0].regs = vec![t];
    let err = verify(&prog).expect_err("a register naming no mounted row must refuse");
    assert!(err.contains(&format!("register r0: {unmounted}")), "{err}");
    let mut prog = prog_with_call("map_new", Some("map_new"));
    prog.funcs[0].params = vec![t];
    let err = verify(&prog).expect_err("a param naming no mounted row must refuse");
    assert!(err.contains(&format!("param #0: {unmounted}")), "{err}");
    let mut prog = prog_with_call("map_new", Some("map_new"));
    prog.funcs[0].ret = t;
    let err = verify(&prog).expect_err("a return naming no mounted row must refuse");
    assert!(err.contains(&format!("return: {unmounted}")), "{err}");
    // and the boot scope's own overrun: local `BOOT_LEN` is outside the
    // boot block (per-block bounds, not one flat length)
    let over = TypeId::from_bits(rut_ir::types::BOOT_LEN);
    let mut prog = prog_with_call("map_new", Some("map_new"));
    prog.funcs[0].regs = vec![over];
    let err = verify(&prog).expect_err("a register outside the boot block must refuse");
    assert!(
        err.contains(&format!(
            "register r0: type id {} (scope 0, local {}) names no mounted row",
            over.as_bits(),
            rut_ir::types::BOOT_LEN
        )),
        "{err}"
    );
}

#[test]
fn a_host_thunk_signature_type_id_outside_the_table_refuses() {
    let t = TypeId::pack(9, 0);
    let unmounted = "type id 9437184 (scope 9, local 0) names no mounted row";
    let mut prog = prog_with_call("map_new", Some("map_new"));
    // the caller's arity matches, so the ONLY thing this pin exercises
    // is the thunk's own signature — an id naming no mounted row
    prog.funcs[1].params = vec![t];
    prog.funcs[0].argv = vec![0];
    prog.funcs[0].code[0] = Op::Call {
        func: 1,
        argv_off: 0,
        argc: 1,
        dst: 0,
    };
    let err = verify(&prog).expect_err("a host thunk's param naming no mounted row must refuse");
    assert!(err.contains(&format!("param #0: {unmounted}")), "{err}");
    let mut prog = prog_with_call("map_new", Some("map_new"));
    prog.funcs[1].ret = t;
    let err = verify(&prog).expect_err("a host thunk's return naming no mounted row must refuse");
    assert!(err.contains(&format!("return: {unmounted}")), "{err}");
}

/// THE ID LAW'S FALSIFIER (the plan's): an op operand naming an
/// unmounted scope — `TypeId::pack(9, 0)` with no scope-9 block — is a
/// load-gate refusal, never a silent densify through base 0 into the
/// boot prefix. `Image::build` is the one door, so no image and no `Vm`
/// exists over the program.
#[test]
fn an_op_operand_into_an_unmounted_scope_refuses() {
    let mut interner = Interner::new();
    let main = FuncCode {
        name: interner.intern("main"),
        params: Vec::new(),
        ret: TypeId::from_bits(0),
        n_captures: 0,
        regs: vec![TypeId::from_bits(0)],
        argv: Vec::new(),
        labels: Vec::new(),
        code: vec![
            Op::MakeRecord {
                dst: 0,
                ty: TypeId::pack(9, 0),
                argv_off: 0,
                argc: 0,
            },
            Op::Ret { val: None },
        ],
        spans: Vec::new(),
        pos: Vec::new(),
        host_id: None,
    };
    let prog = Program {
        interner,
        funcs: vec![main],
        types: rut_ir::types::TypeTable::boot(),
        ..Default::default()
    };
    let err = match crate::image::Image::build(&prog) {
        Err(e) => e,
        Ok(_) => panic!("an op operand into an unmounted scope must refuse at the load gate"),
    };
    let crate::image::ImageError::Verify(msg) = err else {
        panic!("the refusal is the gate's verdict, not a shape mismatch");
    };
    assert!(
        msg.contains("type id 9437184 (scope 9, local 0) names no mounted row"),
        "{msg}"
    );
    assert!(msg.contains("op @0"), "{msg}");
}
