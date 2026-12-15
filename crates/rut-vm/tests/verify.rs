//! The verifier's pins: the bodyless-stub refusal, the legal host thunk,
//! the signature type-id gates (caller and thunk), and the element law
//! the two-repr rewrite is measured against.

use rut_ir::ops::Op;
use rut_ir::program::{FuncCode, Program};
use rut_ir::sym::{IdentId, Interner};
use rut_ir::types::{ElemRepr, PrimTy, Repr, RutType, TyKind, TypeId, TypeTable, TY_I64};
use rut_vm::testing::{verify, Image, ImageError};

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
    let err = match Image::build(&prog) {
        Err(e) => e,
        Ok(_) => panic!("an op operand into an unmounted scope must refuse at the load gate"),
    };
    let ImageError::Verify(msg) = err;
    assert!(
        msg.contains("type id 9437184 (scope 9, local 0) names no mounted row"),
        "{msg}"
    );
    assert!(msg.contains("op @0"), "{msg}");
}

/// A world whose own block (scope 1) interns `?i64` (r0 = `[?i64]`,
/// r1 = an index, r2 = a value, r3 = a `?i64` destination, r4 = `[i64]`),
/// and one function `main` running exactly `ops`.
fn elem_world(ops: Vec<Op>) -> Program {
    let mut interner = Interner::new();
    let mut types = TypeTable::new_module(1);
    let opt = types.intern(RutType {
        name: interner.intern("?i64"),
        kind: TyKind::Opt { elem: TY_I64 },
    });
    let arr_opt = types.intern(RutType {
        name: interner.intern("[?i64]"),
        kind: TyKind::Array { elem: opt },
    });
    let arr_plain = types.intern(RutType {
        name: interner.intern("[i64]"),
        kind: TyKind::Array { elem: TY_I64 },
    });
    let main = FuncCode {
        name: interner.intern("main"),
        params: Vec::new(),
        ret: TypeId::from_bits(0),
        n_captures: 0,
        regs: vec![arr_opt, TY_I64, TY_I64, opt, arr_plain],
        argv: Vec::new(),
        labels: Vec::new(),
        code: ops,
        spans: Vec::new(),
        pos: Vec::new(),
        host_id: None,
    };
    Program {
        interner,
        funcs: vec![main],
        types,
        ..Default::default()
    }
}

fn elem_set(repr: ElemRepr) -> Vec<Op> {
    vec![
        Op::ArrSet {
            arr: 0,
            idx: 1,
            val: 2,
            repr,
        },
        Op::Ret { val: None },
    ]
}

fn elem_get(repr: ElemRepr) -> Vec<Op> {
    vec![
        Op::ArrGet {
            dst: 3,
            arr: 0,
            idx: 1,
            repr,
        },
        Op::Ret { val: None },
    ]
}

/// The load gate's verdict text for one program (empty when it verifies).
fn elem_refusal(ops: Vec<Op>) -> String {
    match Image::build(&elem_world(ops)) {
        Ok(_) => String::new(),
        Err(ImageError::Verify(msg)) => msg,
    }
}

/// A refusal at `main`'s op 0 carrying `message` verbatim.
fn assert_elem_refused(ops: Vec<Op>, message: &str) {
    let msg = elem_refusal(ops);
    assert!(
        msg.starts_with(&format!("function main (#0): op @0: {message}")),
        "{msg}"
    );
}

#[test]
fn the_element_law_accepts_the_emit_form_and_the_folded_form() {
    // the two register conventions over the one `[?i64]` backing — the
    // value form and the raw form — on a read and on a store alike
    assert!(Image::build(&elem_world(elem_set(ElemRepr::OptValue(PrimTy::I64)))).is_ok());
    assert!(Image::build(&elem_world(elem_set(ElemRepr::OptRaw(PrimTy::I64)))).is_ok());
    assert!(Image::build(&elem_world(elem_get(ElemRepr::OptValue(PrimTy::I64)))).is_ok());
    assert!(Image::build(&elem_world(elem_get(ElemRepr::OptRaw(PrimTy::I64)))).is_ok());
}

#[test]
fn the_element_law_refuses_a_payload_prim_mismatch() {
    assert_elem_refused(
        elem_set(ElemRepr::OptRaw(PrimTy::I32)),
        "array op repr does not match the element type",
    );
}

#[test]
fn the_element_law_refuses_a_plain_repr_over_an_opt_backing() {
    assert_elem_refused(
        elem_get(ElemRepr::Plain(Repr::Ref)),
        "array op repr does not match the element type",
    );
}

#[test]
fn the_element_law_refuses_an_opt_form_over_a_plain_backing() {
    assert_elem_refused(
        vec![
            Op::ArrGet {
                dst: 2,
                arr: 4,
                idx: 1,
                repr: ElemRepr::OptRaw(PrimTy::I64),
            },
            Op::Ret { val: None },
        ],
        "array op repr does not match the element type",
    );
}
