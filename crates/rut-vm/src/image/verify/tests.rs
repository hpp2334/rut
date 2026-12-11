//! The verifier's pins: the bodyless-stub refusal, the legal host thunk,
//! and the signature type-id gates (caller and thunk).

use super::verify;
use rut_core::binary::{FuncCode, Program};
use rut_core::ops::Op;
use rut_core::sym::{IdentId, Interner};

fn empty_func(name: IdentId, host_id: Option<IdentId>) -> FuncCode {
    FuncCode {
        name,
        params: Vec::new(),
        ret: 0,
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
        ret: 0,
        n_captures: 0,
        regs: vec![0],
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
        types: rut_core::types::TypeTable::boot(),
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
    let rows = rut_core::types::TypeTable::boot().types.len();
    let n = rows as u32;
    let mut prog = prog_with_call("map_new", Some("map_new"));
    prog.funcs[0].regs = vec![n];
    let err = verify(&prog).expect_err("a register naming a row outside the table must refuse");
    assert!(
        err.contains(&format!(
            "register r0 type id {n} out of range ({rows} rows)"
        )),
        "{err}"
    );
    let mut prog = prog_with_call("map_new", Some("map_new"));
    prog.funcs[0].params = vec![n];
    let err = verify(&prog).expect_err("a param naming a row outside the table must refuse");
    assert!(
        err.contains(&format!("param #0 type id {n} out of range ({rows} rows)")),
        "{err}"
    );
    let mut prog = prog_with_call("map_new", Some("map_new"));
    prog.funcs[0].ret = n;
    let err = verify(&prog).expect_err("a return naming a row outside the table must refuse");
    assert!(
        err.contains(&format!("return type id {n} out of range ({rows} rows)")),
        "{err}"
    );
}

#[test]
fn a_host_thunk_signature_type_id_outside_the_table_refuses() {
    let rows = rut_core::types::TypeTable::boot().types.len();
    let n = rows as u32;
    let mut prog = prog_with_call("map_new", Some("map_new"));
    // the caller's arity matches, so the ONLY thing this pin exercises
    // is the thunk's own signature — an id outside the table
    prog.funcs[1].params = vec![n];
    prog.funcs[0].argv = vec![0];
    prog.funcs[0].code[0] = Op::Call {
        func: 1,
        argv_off: 0,
        argc: 1,
        dst: 0,
    };
    let err = verify(&prog).expect_err("a host thunk's param outside the table must refuse");
    assert!(
        err.contains(&format!("param #0 type id {n} out of range ({rows} rows)")),
        "{err}"
    );
    let mut prog = prog_with_call("map_new", Some("map_new"));
    prog.funcs[1].ret = n;
    let err = verify(&prog).expect_err("a host thunk's return outside the table must refuse");
    assert!(
        err.contains(&format!("return type id {n} out of range ({rows} rows)")),
        "{err}"
    );
}
