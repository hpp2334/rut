//! The verifier's pins: the body law's refusals (a bodyless fn and a body
//! not ending in Ret), the legal host thunk, the signature type-id gates
//! (caller and thunk), the element law the two-repr rewrite is
//! measured against, and the shape rows — one refusal per op row and the
//! native-signature table (receiver, argc, argument kinds, the closed
//! key set).

use std::rc::Rc;

use rut_ir::ops::{Nat, Op};
use rut_ir::program::{FuncCode, Program};
use rut_ir::sym::Interner;
use rut_ir::types::{
    ElemRepr, FieldInfo, FieldVis, PrimTy, Repr, RutType, TyKind, TypeId, TypeTable, TY_BYTES,
    TY_F64, TY_I64, TY_NIL, TY_STR, TY_U8,
};
use rut_vm::interp::{Vm, VmErrorKind};

/// The load gate's verdict for one program (empty when it verifies):
/// the builder's verifier runs before boot, so a boot error still means
/// the program verified.
fn verify(prog: &Program) -> Result<(), String> {
    match Vm::builder().program(Rc::new(prog.clone())).build() {
        Ok(_)
        | Err(rut_vm::interp::VmError {
            kind: VmErrorKind::Boot,
            ..
        }) => Ok(()),
        Err(e) => Err(e.msg),
    }
}

fn empty_func(name: &str, host: Option<&str>) -> FuncCode {
    FuncCode {
        name: name.into(),
        params: Vec::new(),
        ret: TypeId::from_bits(0),
        n_captures: 0,
        regs: Vec::new(),
        argv: Vec::new(),
        labels: Vec::new(),
        code: Vec::new(),
        spans: Vec::new(),
        pos: Vec::new(),
        host: host.map(Into::into),
    }
}

/// `main` aiming one zero-arg `Op::Call` at func #1 (the callee),
/// then `Ret` — the shape law: every body ends in its implicit Ret.
fn prog_with_call(callee_name: &str, callee_host: Option<&str>) -> Program {
    let main = FuncCode {
        name: "main".into(),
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
        host: None,
    };
    let callee = empty_func(callee_name, callee_host);
    Program {
        funcs: vec![main, callee],
        types: rut_ir::types::TypeTable::boot(),
        ..Default::default()
    }
}

#[test]
fn a_bodyless_fn_refuses_on_its_own_row() {
    let prog = prog_with_call("HashMap$new", None);
    let err = verify(&prog).expect_err("a bodyless, non-host function must refuse");
    assert!(err.contains("function HashMap$new (#1)"), "{err}");
    assert!(err.contains("bodyless fn"), "{err}");
    assert!(!err.contains("op @"), "{err}");
}

#[test]
fn a_body_whose_last_op_is_not_ret_refuses() {
    let mut prog = prog_with_call("map_new", Some("map_new"));
    prog.funcs[0].code.pop();
    let err = verify(&prog).expect_err("a body not ending in Ret must refuse");
    assert!(
        err.contains("function main (#0): function must end in Ret"),
        "{err}"
    );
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
/// boot prefix. The builder's verifier is the one door, so no image and
/// no `Vm` exists over the program.
#[test]
fn an_op_operand_into_an_unmounted_scope_refuses() {
    let main = FuncCode {
        name: "main".into(),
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
        host: None,
    };
    let prog = Program {
        funcs: vec![main],
        types: rut_ir::types::TypeTable::boot(),
        ..Default::default()
    };
    let msg = verify(&prog)
        .expect_err("an op operand into an unmounted scope must refuse at the load gate");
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
        name: rut_ir::Name::new(interner.intern("?i64"), "?i64"),
        inst: None,
        kind: TyKind::Opt { elem: TY_I64 },
    });
    let arr_opt = types.intern(RutType {
        name: rut_ir::Name::new(interner.intern("[?i64]"), "[?i64]"),
        inst: None,
        kind: TyKind::Array { elem: opt },
    });
    let arr_plain = types.intern(RutType {
        name: rut_ir::Name::new(interner.intern("[i64]"), "[i64]"),
        inst: None,
        kind: TyKind::Array { elem: TY_I64 },
    });
    let main = FuncCode {
        name: "main".into(),
        params: Vec::new(),
        ret: TypeId::from_bits(0),
        n_captures: 0,
        regs: vec![arr_opt, TY_I64, TY_I64, opt, arr_plain],
        argv: Vec::new(),
        labels: Vec::new(),
        code: ops,
        spans: Vec::new(),
        pos: Vec::new(),
        host: None,
    };
    Program {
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
    verify(&elem_world(ops)).err().unwrap_or_default()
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
    assert!(verify(&elem_world(elem_set(ElemRepr::OptValue(PrimTy::I64)))).is_ok());
    assert!(verify(&elem_world(elem_set(ElemRepr::OptRaw(PrimTy::I64)))).is_ok());
    assert!(verify(&elem_world(elem_get(ElemRepr::OptValue(PrimTy::I64)))).is_ok());
    assert!(verify(&elem_world(elem_get(ElemRepr::OptRaw(PrimTy::I64)))).is_ok());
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

// ---- the shape rows: one refusal pin per row, plus the emission ----
// ---- shapes they must keep admitting                              ----

/// The shape pins' compound rows, interned into a scope-1 table (the
/// table moves into the fixture program; the ids name its rows).
struct ShapeIds {
    /// a 3-member enum — the weave's checkpoint shape
    enum3: TypeId,
    /// `[i64]`
    arr_i64: TypeId,
    /// `[u8]` — `bytes`' other spelling (the one-sequence law)
    arr_u8: TypeId,
    /// `map<i64, nil>` — a key inside the closed set
    map_i64: TypeId,
    /// `map<f64, nil>` — a key OUTSIDE the closed set
    map_f64: TypeId,
}

fn shape_world() -> (TypeTable, ShapeIds) {
    let mut interner = Interner::new();
    let name = |i: &mut Interner, s: &str| rut_ir::Name::new(i.intern(s), s);
    let mut types = TypeTable::new_module(1);
    let enum3 = types.intern(RutType {
        name: name(&mut interner, "Color"),
        inst: None,
        kind: TyKind::Enum {
            members: vec![
                (name(&mut interner, "Red"), 0),
                (name(&mut interner, "Green"), 1),
                (name(&mut interner, "Blue"), 2),
            ],
        },
    });
    let arr_i64 = types.intern(RutType {
        name: name(&mut interner, "[i64]"),
        inst: None,
        kind: TyKind::Array { elem: TY_I64 },
    });
    let arr_u8 = types.intern(RutType {
        name: name(&mut interner, "[u8]"),
        inst: None,
        kind: TyKind::Array { elem: TY_U8 },
    });
    let map_i64 = types.intern(RutType {
        name: name(&mut interner, "map_i64"),
        inst: None,
        kind: TyKind::Map {
            key: TY_I64,
            val: TY_NIL,
        },
    });
    let map_f64 = types.intern(RutType {
        name: name(&mut interner, "map_f64"),
        inst: None,
        kind: TyKind::Map {
            key: TY_F64,
            val: TY_NIL,
        },
    });
    (
        types,
        ShapeIds {
            enum3,
            arr_i64,
            arr_u8,
            map_i64,
            map_f64,
        },
    )
}

/// One function `main` running `ops` over the given register file,
/// argv pool, and label pool — the shape rows' hand-built fixture.
fn shape_prog(
    types: TypeTable,
    regs: Vec<TypeId>,
    argv: Vec<u16>,
    labels: Vec<u32>,
    ops: Vec<Op>,
) -> Program {
    let main = FuncCode {
        name: "main".into(),
        params: Vec::new(),
        ret: TypeId::from_bits(0),
        n_captures: 0,
        regs,
        argv,
        labels,
        code: ops,
        spans: Vec::new(),
        pos: Vec::new(),
        host: None,
    };
    Program {
        funcs: vec![main],
        types,
        ..Default::default()
    }
}

/// The gate's verdict for a shape fixture: the refusal text, empty
/// when the program verifies.
fn shape_verdict(prog: &Program) -> String {
    verify(prog).err().unwrap_or_default()
}

fn assert_refused(prog: &Program, message: &str) {
    let err = verify(prog).expect_err("the shape row must refuse the program");
    assert!(
        err.contains(&format!("function main (#0): op @0: {message}")),
        "{err}"
    );
}

#[test]
fn newcell_over_a_non_record_type_refuses() {
    let (types, _) = shape_world();
    let prog = shape_prog(
        types,
        vec![TY_I64],
        vec![],
        vec![],
        vec![Op::NewCell { dst: 0, ty: TY_I64 }, Op::Ret { val: None }],
    );
    assert_refused(&prog, "NewCell over a non-record type");
}

#[test]
fn arrlit_over_a_non_array_type_refuses() {
    let (types, _) = shape_world();
    let prog = shape_prog(
        types,
        vec![TY_I64],
        vec![0],
        vec![],
        vec![
            Op::ArrLit {
                dst: 0,
                ty: TY_I64,
                argv_off: 0,
                argc: 1,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(&prog, "ArrLit over a non-array type");
}

#[test]
fn makeopt_over_a_non_nullable_type_refuses() {
    let (types, _) = shape_world();
    let prog = shape_prog(
        types,
        vec![TY_I64],
        vec![],
        vec![],
        vec![
            Op::MakeOpt {
                dst: 0,
                src: 0,
                ty: TY_I64,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(&prog, "MakeOpt over a non-nullable type");
}

#[test]
fn decode_on_non_bytes_and_non_pair_types_refuse() {
    // the source register is not the `bytes` spelling
    let (types, _) = shape_world();
    let prog = shape_prog(
        types,
        vec![TY_STR],
        vec![],
        vec![],
        vec![
            Op::DecodeUtf8 {
                dst: 0,
                src: 0,
                ty: rut_ir::types::TY_OPT_STR,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(&prog, "decode on a non-bytes register");

    // the carried tuple is not a two-field record
    let (types, _) = shape_world();
    let prog = shape_prog(
        types,
        vec![TY_BYTES],
        vec![],
        vec![],
        vec![
            Op::DecodeUtf8 {
                dst: 0,
                src: 0,
                ty: TY_I64,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(&prog, "decode on a non-pair type");
}

#[test]
fn a_map_new_over_a_non_map_type_refuses() {
    let (types, _) = shape_world();
    let prog = shape_prog(
        types,
        vec![TY_I64, TY_I64],
        vec![],
        vec![],
        vec![
            Op::MapNew {
                dst: 0,
                ty: TY_I64,
                cap: 1,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(&prog, "MapNew over a non-map type");
}

#[test]
fn a_map_entries_pair_type_that_disagrees_with_the_map_refuses() {
    // the register is a real map (`map<i64, nil>`); the carried pair is a
    // `(str, str)` record — neither field matches
    let (mut types, ids) = shape_world();
    let mut interner = Interner::new();
    let name = |i: &mut Interner, s: &str| rut_ir::Name::new(i.intern(s), s);
    let field = |i: &mut Interner, n: &str, ty: TypeId| FieldInfo {
        name: name(i, n),
        ty,
        vis: FieldVis::Pub,
        is_const: false,
    };
    let wrong_pair = types.intern(RutType {
        name: name(&mut interner, "pair"),
        inst: None,
        kind: TyKind::Struct {
            fields: vec![
                field(&mut interner, "0", TY_STR),
                field(&mut interner, "1", TY_STR),
            ],
        },
    });
    let prog = shape_prog(
        types,
        vec![ids.map_i64, TY_I64],
        vec![],
        vec![],
        vec![
            Op::MapEntries {
                dst: 1,
                map: 0,
                ty: wrong_pair,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(
        &prog,
        "MapEntries pair type does not match the map's key and value",
    );
}

#[test]
fn own_over_a_foreign_type_refuses_and_the_bytes_spelling_verifies() {
    // the register's type and the op's type name different shapes
    let (types, _) = shape_world();
    let prog = shape_prog(
        types,
        vec![TY_I64],
        vec![],
        vec![],
        vec![
            Op::Own {
                dst: 0,
                src: 0,
                ty: TY_STR,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(&prog, "Own over a type the register does not hold");

    // `bytes.from`'s emission: the `bytes` spelling over a `[u8]`
    // register — one value shape under two spellings
    let (types, ids) = shape_world();
    let prog = shape_prog(
        types,
        vec![ids.arr_u8],
        vec![],
        vec![],
        vec![
            Op::Own {
                dst: 0,
                src: 0,
                ty: TY_BYTES,
            },
            Op::Ret { val: None },
        ],
    );
    assert!(shape_verdict(&prog).is_empty(), "bytes.from must verify");
}

#[test]
fn callfn_on_a_non_fn_register_refuses() {
    let (types, _) = shape_world();
    let prog = shape_prog(
        types,
        vec![TY_I64],
        vec![],
        vec![],
        vec![
            Op::CallFn {
                fval: 0,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(&prog, "CallFn on a non-fn register");
}

#[test]
fn brtable_over_a_non_enum_register_refuses() {
    let (types, _) = shape_world();
    let prog = shape_prog(
        types,
        vec![TY_I64],
        vec![],
        vec![0, 0],
        vec![
            Op::BrTable {
                idx: 0,
                table_off: 0,
                count: 2,
                default: 1,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(&prog, "BrTable over a non-enum register");
}

#[test]
fn brtable_arm_count_refuses_a_member_count_mismatch() {
    // the weave patches the checkpoint enum to exactly the arm count —
    // any other pairing is a miscompile
    let (types, ids) = shape_world();
    let prog = shape_prog(
        types,
        vec![ids.enum3],
        vec![],
        vec![0, 0],
        vec![
            Op::BrTable {
                idx: 0,
                table_off: 0,
                count: 2,
                default: 1,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(
        &prog,
        "BrTable arm count 2 does not match the enum's 3 members",
    );
}

#[test]
fn brtable_over_the_weave_shape_verifies() {
    // the emission: the checkpoint enum register, one member per arm
    let (types, ids) = shape_world();
    let prog = shape_prog(
        types,
        vec![ids.enum3],
        vec![],
        vec![1, 1, 1],
        vec![
            Op::BrTable {
                idx: 0,
                table_off: 0,
                count: 3,
                default: 1,
            },
            Op::Ret { val: None },
        ],
    );
    assert!(
        shape_verdict(&prog).is_empty(),
        "the weave shape must verify"
    );
}

#[test]
fn strcmp_on_a_non_str_register_refuses() {
    let (types, _) = shape_world();
    let prog = shape_prog(
        types,
        vec![TY_STR, TY_I64],
        vec![],
        vec![],
        vec![
            Op::StrCmp {
                eq: true,
                dst: 0,
                a: 0,
                b: 1,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(&prog, "StrCmp on a non-str register");
}

#[test]
fn arraycmp_on_mismatched_or_non_sequence_registers_refuses() {
    // a side that is no sequence at all
    let (types, _) = shape_world();
    let prog = shape_prog(
        types,
        vec![TY_STR, TY_STR],
        vec![],
        vec![],
        vec![
            Op::ArrayCmp {
                eq: true,
                dst: 0,
                a: 0,
                b: 1,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(&prog, "ArrayCmp on a non-sequence register");

    // a mixed pair: an array and bytes — the element kinds cannot agree
    let (types, ids) = shape_world();
    let prog = shape_prog(
        types,
        vec![ids.arr_i64, TY_BYTES],
        vec![],
        vec![],
        vec![
            Op::ArrayCmp {
                eq: true,
                dst: 0,
                a: 0,
                b: 1,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(&prog, "ArrayCmp operands are not the same sequence kind");

    // two arrays — the emission shape — verifies
    let (types, ids) = shape_world();
    let prog = shape_prog(
        types,
        vec![ids.arr_i64, ids.arr_i64],
        vec![],
        vec![],
        vec![
            Op::ArrayCmp {
                eq: true,
                dst: 0,
                a: 0,
                b: 1,
            },
            Op::Ret { val: None },
        ],
    );
    assert!(shape_verdict(&prog).is_empty(), "two arrays must verify");
}

#[test]
fn strcodeat_on_non_str_or_non_integer_registers_refuses() {
    // the string side is not a `str`
    let (types, _) = shape_world();
    let prog = shape_prog(
        types,
        vec![TY_I64, TY_I64],
        vec![],
        vec![],
        vec![
            Op::StrCodeAt {
                dst: 0,
                s: 0,
                idx: 1,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(&prog, "StrCodeAt on a non-str register");

    // the index side is not an integer primitive
    let (types, _) = shape_world();
    let prog = shape_prog(
        types,
        vec![TY_STR, TY_STR],
        vec![],
        vec![],
        vec![
            Op::StrCodeAt {
                dst: 0,
                s: 0,
                idx: 1,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(&prog, "StrCodeAt index is not an integer");
}

#[test]
fn panic_on_a_non_str_register_refuses() {
    let (types, _) = shape_world();
    let prog = shape_prog(
        types,
        vec![TY_I64],
        vec![],
        vec![],
        vec![Op::Panic { msg: 0 }, Op::Ret { val: None }],
    );
    assert_refused(&prog, "Panic on a non-str register");
}

// ---- the native-signature table: the four refusal shapes, plus the ----
// ---- emission shapes the table must keep admitting                ----

#[test]
fn a_native_on_the_wrong_receiver_kind_refuses() {
    let (types, _) = shape_world();
    let prog = shape_prog(
        types,
        vec![TY_STR],
        vec![],
        vec![],
        vec![
            Op::CallNat {
                nat: Nat::ArrLen,
                recv: 0,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(&prog, "ArrLen on a non-sequence receiver");
}

#[test]
fn a_native_with_the_wrong_argc_refuses() {
    let (types, _) = shape_world();
    let prog = shape_prog(
        types,
        vec![TY_STR],
        vec![0],
        vec![],
        vec![
            Op::CallNat {
                nat: Nat::StrLen,
                recv: 0,
                argv_off: 0,
                argc: 1,
                dst: 0,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(&prog, "StrLen takes 0 arguments, got 1");
}

#[test]
fn a_native_with_the_wrong_argument_kind_refuses() {
    let (types, _) = shape_world();
    let prog = shape_prog(
        types,
        vec![TY_STR, TY_I64],
        vec![1],
        vec![],
        vec![
            Op::CallNat {
                nat: Nat::StrStartsWith,
                recv: 0,
                argv_off: 0,
                argc: 1,
                dst: 0,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(&prog, "StrStartsWith argument 1 is not a `str`");
}

#[test]
fn a_key_outside_the_closed_set_refuses() {
    let (types, ids) = shape_world();
    let prog = shape_prog(
        types,
        vec![ids.map_f64, TY_F64],
        vec![1],
        vec![],
        vec![
            Op::CallNat {
                nat: Nat::TableGet,
                recv: 0,
                argv_off: 0,
                argc: 1,
                dst: 0,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(
        &prog,
        "map: key type #10 outside the closed key set — the integer primitives, `bool`, `str`, `bytes`",
    );
}

#[test]
fn the_legal_native_emissions_verify() {
    // one program walking the table's lanes: a str receiver, an array
    // receiver, a keyed probe over an admitted key, a float member, and
    // the no-receiver concat
    let (types, ids) = shape_world();
    let prog = shape_prog(
        types,
        vec![TY_STR, ids.arr_i64, TY_I64, ids.map_i64, TY_F64, TY_F64],
        vec![2, 0, 0],
        vec![],
        vec![
            Op::CallNat {
                nat: Nat::StrLen,
                recv: 0,
                argv_off: 0,
                argc: 0,
                dst: 2,
            },
            Op::CallNat {
                nat: Nat::ArrLen,
                recv: 1,
                argv_off: 0,
                argc: 0,
                dst: 2,
            },
            Op::CallNat {
                nat: Nat::TableGet,
                recv: 3,
                argv_off: 0,
                argc: 1,
                dst: rut_ir::ops::NOREG,
            },
            Op::CallNat {
                nat: Nat::F64Sqrt,
                recv: 4,
                argv_off: 0,
                argc: 0,
                dst: 5,
            },
            Op::CallNat {
                nat: Nat::Concat,
                recv: rut_ir::ops::NOREG,
                argv_off: 1,
                argc: 2,
                dst: 0,
            },
            Op::Ret { val: None },
        ],
    );
    assert!(shape_verdict(&prog).is_empty(), "the emissions must verify");
}

/// The widened-push emission's world: a `Shape` interface row (iface
/// 0) and a concrete `Circle` struct row over a scope-1 table, plus
/// `[Shape]` for the receiver. The conformance pair `(circle, 0)` is
/// the fixture's dial — set on the PROGRAM (`type_impls`), never the
/// table.
fn widening_world() -> (TypeTable, TypeId, TypeId, TypeId) {
    let mut interner = Interner::new();
    let name = |i: &mut Interner, s: &str| rut_ir::Name::new(i.intern(s), s);
    let mut types = TypeTable::new_module(1);
    let shape = types.intern(RutType {
        name: name(&mut interner, "Shape"),
        inst: None,
        kind: TyKind::IfaceObj {
            iface_id: 0,
            base: interner.intern("Shape"),
            args: Vec::new(),
        },
    });
    let circle = types.intern(RutType {
        name: name(&mut interner, "Circle"),
        inst: None,
        kind: TyKind::Struct {
            fields: vec![rut_ir::types::FieldInfo {
                name: name(&mut interner, "r"),
                ty: TY_F64,
                vis: rut_ir::types::FieldVis::Pub,
                is_const: false,
            }],
        },
    });
    let arr_shape = types.intern(RutType {
        name: name(&mut interner, "[Shape]"),
        inst: None,
        kind: TyKind::Array { elem: shape },
    });
    (types, shape, circle, arr_shape)
}

#[test]
fn arrpush_widened_argument_follows_the_conformance_law() {
    // the plain spelling: the register already names the element
    let (types, shape, _circle, arr_shape) = widening_world();
    let prog = shape_prog(
        types,
        vec![arr_shape, shape],
        vec![1],
        vec![],
        vec![
            Op::CallNat {
                nat: Nat::ArrPush,
                recv: 0,
                argv_off: 0,
                argc: 1,
                dst: rut_ir::ops::NOREG,
            },
            Op::Ret { val: None },
        ],
    );
    assert!(
        shape_verdict(&prog).is_empty(),
        "the plain spelling must verify"
    );

    // the book's emission — `shapes.push(Circle { .. })` — the
    // concrete-origin value rides the register with its OWN row and
    // admits through the declared (type × interface) pair
    let (types, _shape, circle, arr_shape) = widening_world();
    let mut prog = shape_prog(
        types,
        vec![arr_shape, circle],
        vec![1],
        vec![],
        vec![
            Op::CallNat {
                nat: Nat::ArrPush,
                recv: 0,
                argv_off: 0,
                argc: 1,
                dst: rut_ir::ops::NOREG,
            },
            Op::Ret { val: None },
        ],
    );
    let mut interner = Interner::new();
    prog.ifaces = vec![rut_ir::program::IfaceDesc {
        name: rut_ir::Name::new(interner.intern("Shape"), "Shape"),
        base: interner.intern("Shape"),
        args: Vec::new(),
        generics: 0,
        methods: Vec::new(),
    }];
    prog.type_impls = vec![(circle, 0)];
    assert!(
        shape_verdict(&prog).is_empty(),
        "the widened emission must verify"
    );

    // the same program WITHOUT the declared pair is a miscompile the
    // emission never produces — it refuses on the row
    let (types, _shape, _circle, arr_shape) = widening_world();
    let prog = shape_prog(
        types,
        vec![arr_shape, rut_ir::types::TY_I64],
        vec![1],
        vec![],
        vec![
            Op::CallNat {
                nat: Nat::ArrPush,
                recv: 0,
                argv_off: 0,
                argc: 1,
                dst: rut_ir::ops::NOREG,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(&prog, "ArrPush argument 1 is not the element type");
}

/// The boxed-push emission's world: two interfaces (`Draw` = iface 0,
/// `Tagged` = iface 1), a concrete `Circle` struct, the `Draw` box's
/// register row, and the two receivers `[Tagged]` / `[Circle]`. The
/// probed programs box at the binding: the argument register names the
/// BOX's iface — never the payload's origin row.
fn boxed_push_world() -> (TypeTable, TypeId, TypeId, TypeId, TypeId, TypeId) {
    let mut interner = Interner::new();
    let name = |i: &mut Interner, s: &str| rut_ir::Name::new(i.intern(s), s);
    let mut types = TypeTable::new_module(1);
    let draw = types.intern(RutType {
        name: name(&mut interner, "Draw"),
        inst: None,
        kind: TyKind::IfaceObj {
            iface_id: 0,
            base: interner.intern("Draw"),
            args: Vec::new(),
        },
    });
    let tagged = types.intern(RutType {
        name: name(&mut interner, "Tagged"),
        inst: None,
        kind: TyKind::IfaceObj {
            iface_id: 1,
            base: interner.intern("Tagged"),
            args: Vec::new(),
        },
    });
    let circle = types.intern(RutType {
        name: name(&mut interner, "Circle"),
        inst: None,
        kind: TyKind::Struct {
            fields: vec![rut_ir::types::FieldInfo {
                name: name(&mut interner, "r"),
                ty: TY_F64,
                vis: rut_ir::types::FieldVis::Pub,
                is_const: false,
            }],
        },
    });
    let arr_tagged = types.intern(RutType {
        name: name(&mut interner, "[Tagged]"),
        inst: None,
        kind: TyKind::Array { elem: tagged },
    });
    let arr_circle = types.intern(RutType {
        name: name(&mut interner, "[Circle]"),
        inst: None,
        kind: TyKind::Array { elem: circle },
    });
    (types, draw, tagged, circle, arr_tagged, arr_circle)
}

fn mount_two_ifaces(prog: &mut Program) {
    let mut interner = Interner::new();
    let desc = |interner: &mut Interner, text: &str| rut_ir::program::IfaceDesc {
        name: rut_ir::Name::new(interner.intern(text), text),
        base: interner.intern(text),
        args: Vec::new(),
        generics: 0,
        methods: Vec::new(),
    };
    prog.ifaces = vec![desc(&mut interner, "Draw"), desc(&mut interner, "Tagged")];
}

#[test]
fn arrpush_boxed_arguments_defer_to_the_origin_law() {
    // boxed cross-iface push — `d: Draw` (boxed at its binding over a
    // Circle origin) pushed into `[Tagged]`: the ledger carries
    // (Circle, Tagged), the register carries neither. The gate holds no
    // origins fact, so the box argument admits on its register shape.
    let (types, draw, _tagged, circle, arr_tagged, _arr_circle) = boxed_push_world();
    let mut prog = shape_prog(
        types,
        vec![arr_tagged, draw],
        vec![1],
        vec![],
        vec![
            Op::CallNat {
                nat: Nat::ArrPush,
                recv: 0,
                argv_off: 0,
                argc: 1,
                dst: rut_ir::ops::NOREG,
            },
            Op::Ret { val: None },
        ],
    );
    mount_two_ifaces(&mut prog);
    prog.type_impls = vec![(circle, 1)];
    assert!(
        shape_verdict(&prog).is_empty(),
        "the boxed cross-iface emission must verify"
    );

    // origin-directed unbox — the same `Draw` box pushed into
    // `[Circle]`, admitted by the checker because the box's tracked
    // origin IS the element row. No static fact connects the register
    // to the element; the gate defers.
    let (types, draw, _tagged, circle, _arr_tagged, arr_circle) = boxed_push_world();
    let mut prog = shape_prog(
        types,
        vec![arr_circle, draw],
        vec![1],
        vec![],
        vec![
            Op::CallNat {
                nat: Nat::ArrPush,
                recv: 0,
                argv_off: 0,
                argc: 1,
                dst: rut_ir::ops::NOREG,
            },
            Op::Ret { val: None },
        ],
    );
    mount_two_ifaces(&mut prog);
    prog.type_impls = vec![(circle, 0)];
    assert!(
        shape_verdict(&prog).is_empty(),
        "the origin-unbox emission must verify"
    );

    // the static row keeps its teeth: a concrete foreign register with
    // no declared pair is a miscompile the emission never produces
    let (types, _draw, _tagged, _circle, arr_tagged, _arr_circle) = boxed_push_world();
    let prog = shape_prog(
        types,
        vec![arr_tagged, TY_I64],
        vec![1],
        vec![],
        vec![
            Op::CallNat {
                nat: Nat::ArrPush,
                recv: 0,
                argv_off: 0,
                argc: 1,
                dst: rut_ir::ops::NOREG,
            },
            Op::Ret { val: None },
        ],
    );
    assert_refused(&prog, "ArrPush argument 1 is not the element type");
}
