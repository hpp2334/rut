//! The answer-lane tests (the legal-host-returns phase): the three boot
//! `?T` rows plus plain `bytes` cross back. Driven through hand-built
//! programs whose offered `main` calls the joined host row and answers its
//! result: the typed answers, the flat-nil misses, the lane trap, and the
//! heap balance are the subject.

use std::cell::Cell;
use std::rc::Rc;

use rut_ir::ops::Op;
use rut_ir::program::{FuncCode, Program};
use rut_ir::types::{
    FieldInfo, FieldVis, RutType, Shape, TyKind, TypeId, TypeTable, TY_BYTES, TY_I32, TY_I64,
    TY_OPAQUE, TY_OPT_BYTES, TY_OPT_I32, TY_OPT_OPAQUE, TY_OPT_STR,
};
use rut_ir::{sym, Interner, Name};

use rut_vm::interp::{Answer, CallArg, HostRegistry, Vm};
use rut_vm::{Opaque, OpaqueRef};

/// A VM whose offered `main` calls the `t::probe` host thunk and answers
/// its result; the boot table carries the `?str`/`?bytes`/`?opaque` rows.
fn vm_with_ret(registry: HostRegistry, ret: TypeId) -> Vm {
    let main = FuncCode {
        name: "main".into(),
        params: vec![],
        ret,
        n_captures: 0,
        regs: vec![ret],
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
    };
    let thunk = FuncCode {
        name: "t::probe".into(),
        params: vec![],
        ret,
        n_captures: 0,
        regs: vec![],
        argv: vec![],
        labels: vec![],
        code: vec![],
        spans: vec![],
        pos: vec![],
        host: Some("t::probe".into()),
    };
    let mut prog = Program {
        types: TypeTable::boot(),
        funcs: vec![main, thunk],
        ..Program::default()
    };
    prog.offers.push(("main".into(), 0));
    prog.finish();
    Vm::builder()
        .program(Rc::new(prog))
        .hosts(registry)
        .build()
        .expect("test fixture boots")
}

/// A VM whose `main` returns a zero-word (null) slot under a `bytes`
/// declared return type — the non-option declared shape with no payload.
fn vm_with_null_bytes_ret() -> Vm {
    let main = FuncCode {
        name: "main".into(),
        params: vec![],
        ret: TY_BYTES,
        n_captures: 0,
        regs: vec![TY_BYTES],
        argv: vec![],
        labels: vec![],
        code: vec![Op::ConstRaw { dst: 0, bits: 0 }, Op::Ret { val: Some(0) }],
        spans: vec![],
        pos: vec![],
        host: None,
    };
    let mut prog = Program {
        types: TypeTable::boot(),
        funcs: vec![main],
        ..Program::default()
    };
    prog.offers.push(("main".into(), 0));
    prog.finish();
    Vm::builder()
        .program(Rc::new(prog))
        .hosts(HostRegistry::new())
        .build()
        .expect("test fixture boots")
}

/// The fixture's type table: the boot rows plus the fixture's OWN
/// block at scope 2 — the tuple rows the hand-built fixtures intern
/// live there (the anonymous family, one row per table).
fn fixture_tables() -> (TypeTable, Interner) {
    (TypeTable::new_module(2), Interner::new())
}

/// The hand-interned `(i32, i64)` row — the anonymous tuple family,
/// ONE row per table, interned once into the fixture's own block.
fn intern_pair_row(types: &mut TypeTable, names: &mut Interner) -> TypeId {
    types.intern(RutType {
        name: Name::new(sym::TUPLE, "(i32, i64)"),
        inst: None,
        kind: TyKind::Struct {
            fields: vec![
                FieldInfo {
                    name: Name::new(names.intern("0"), "0"),
                    ty: TY_I32,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
                FieldInfo {
                    name: Name::new(names.intern("1"), "1"),
                    ty: TY_I64,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
            ],
        },
    })
}

/// The hand-interned `?(i32, i64)` row over [`intern_pair_row`]'s.
fn intern_qpair_row(types: &mut TypeTable, pair: TypeId) -> TypeId {
    types.intern(RutType {
        name: Name::new(sym::OPT, "?(i32, i64)"),
        inst: None,
        kind: TyKind::Opt { elem: pair },
    })
}

/// Boot a hand-built fixture: `main` is func 0 (the offered entry),
/// the host thunk is func 1.
fn boot_fixture(types: TypeTable, main: FuncCode, thunk: FuncCode, hosts: HostRegistry) -> Vm {
    boot_fixture_funcs(types, vec![main, thunk], hosts)
}

/// Boot a hand-built fixture over a whole func list (`main` first).
fn boot_fixture_funcs(types: TypeTable, funcs: Vec<FuncCode>, hosts: HostRegistry) -> Vm {
    let mut prog = Program {
        types,
        funcs,
        ..Program::default()
    };
    prog.offers.push(("main".into(), 0));
    // the finished-program law: a hand-built fixture fills the machine's
    // tables itself before the VM boots it
    prog.finish();
    Vm::builder()
        .program(Rc::new(prog))
        .hosts(hosts)
        .build()
        .expect("test fixture boots")
}

#[test]
fn the_answer_shapes_bind_structurally() {
    // the boot join compares SHAPES: the registry's Option SIG and
    // the decl row's shape spell the same structure per lane — no
    // host signature names an anonymous type by id
    assert_eq!(
        <Option<String> as Answer>::SHAPE,
        Shape::opt(Shape::elem(rut_ir::types::TY_STR)),
        "?str's shape is the opt of the str elem"
    );
    assert_eq!(
        <Option<Vec<u8>> as Answer>::SHAPE,
        Shape::opt(Shape::elem(rut_ir::types::TY_BYTES))
    );
    assert_eq!(
        <Option<OpaqueRef> as Answer>::SHAPE,
        Shape::opt(Shape::elem(TY_OPAQUE))
    );
    assert_eq!(
        <Option<Opaque<i64>> as Answer>::SHAPE,
        Shape::opt(Shape::elem(TY_OPAQUE))
    );
    // ?i32 spells the same shape as every other `?prim` — the shape
    // IS the lane now, one list, no per-impl table
    assert_eq!(
        <Option<i32> as Answer>::SHAPE,
        Shape::opt(Shape::elem(TY_I32))
    );
    assert_eq!(<Opaque<i64> as CallArg>::NAME, "Opaque");
}

#[test]
fn a_qstr_answer_mints_the_opt_box_and_reads_back_nil_flattened() {
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::probe", () -> Option<String>,
        move |_vm: &mut Vm| Ok(Some("ada".to_string())),
    );
    let mut vm = vm_with_ret(hosts, TY_OPT_STR);
    let base = vm.heap_usage();
    let answer: Option<String> = vm.call("main", ()).expect("the crossing");
    assert_eq!(
        answer,
        Some("ada".to_string()),
        "the owned copy crossed back"
    );
    assert_eq!(vm.heap_usage(), base, "the mint released exactly once");
}

#[test]
fn a_qstr_miss_answers_the_flat_nil_and_mints_nothing() {
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::probe", () -> Option<String>,
        move |_vm: &mut Vm| Ok(None),
    );
    let mut vm = vm_with_ret(hosts, TY_OPT_STR);
    let base = vm.heap_usage();
    let answer: Option<String> = vm.call("main", ()).expect("the crossing");
    assert_eq!(answer, None, "the miss is the flat nil");
    assert_eq!(vm.heap_usage(), base, "no cell minted for the miss");
}

#[test]
fn bytes_answers_are_the_owned_copy() {
    // plain `bytes` crosses back through the existing Vec<u8>
    // into_slot: one fresh cell per answer, its rc the caller's
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::probe", () -> Vec<u8>,
        move |_vm: &mut Vm| Ok(vec![1u8, 2, 3]),
    );
    let mut vm = vm_with_ret(hosts, TY_BYTES);
    let base = vm.heap_usage();
    let answer: Vec<u8> = vm.call("main", ()).expect("the crossing");
    assert_eq!(answer, vec![1u8, 2, 3], "the octets crossed");
    assert_eq!(
        vm.heap_usage(),
        base,
        "the answer cell released exactly once"
    );
}

#[test]
fn a_qbytes_answer_mints_under_the_bytes_lane() {
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::probe", () -> Option<Vec<u8>>,
        move |_vm: &mut Vm| Ok(Some(vec![9u8, 8])),
    );
    let mut vm = vm_with_ret(hosts, TY_OPT_BYTES);
    let base = vm.heap_usage();
    let answer: Option<Vec<u8>> = vm.call("main", ()).expect("the crossing");
    assert_eq!(answer, Some(vec![9u8, 8]));
    assert_eq!(vm.heap_usage(), base, "box + payload released exactly once");
}

#[test]
fn a_qopaque_answer_wraps_the_handle_and_the_nil_case_is_flat() {
    // the Some case: the handle's reference transfers into the box's
    // field 0 — identity preserved, the balance closes exactly
    let ptr: Rc<Cell<usize>> = Rc::new(Cell::new(0));
    let p2 = ptr.clone();
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::probe", () -> Option<Opaque<i64>>,
        move |vm: &mut Vm| {
            let b = Opaque::alloc(vm, 7i64)?;
            p2.set(b.handle().ptr() as usize);
            Ok(Some(b))
        },
    );
    let mut vm = vm_with_ret(hosts, TY_OPT_OPAQUE);
    let base = vm.heap_usage();
    let answer: Option<Opaque<i64>> = vm.call("main", ()).expect("the crossing");
    let boxed = answer.expect("the Some answer");
    assert_eq!(
        boxed.handle().ptr() as usize,
        ptr.get(),
        "the box field IS the minted handle's word (transferred, not copied)"
    );
    assert_eq!(boxed.with(|v| *v).unwrap(), 7);
    assert!(vm.heap_usage() > base, "the returned handle pins the entry");
    drop(boxed);
    assert_eq!(vm.heap_usage(), base, "box + entry released exactly once");

    // the nil case (the phase's law): None answers the flat nil —
    // the caller's `== nil` test reads the zero word
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::probe", () -> Option<Opaque<i64>>,
        move |_vm: &mut Vm| Ok(None),
    );
    let mut vm = vm_with_ret(hosts, TY_OPT_OPAQUE);
    let base = vm.heap_usage();
    let answer: Option<Opaque<i64>> = vm.call("main", ()).expect("the crossing");
    assert!(answer.is_none(), "the nil case is the flat nil");
    assert_eq!(vm.heap_usage(), base, "no cell minted for the nil");
}

#[test]
fn a_qi32_answer_mints_the_opt_box_and_reads_back_nil_flattened() {
    // ?i32 has a lane now — the shape IS the lane: the Some answer
    // mints the opt box under the DECLARED ?i32 row and reads back
    // nil-flattened
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::probe", () -> Option<i32>,
        move |_vm: &mut Vm| Ok(Some(5)),
    );
    let mut vm = vm_with_ret(hosts, TY_OPT_I32);
    let base = vm.heap_usage();
    let answer: Option<i32> = vm.call("main", ()).expect("the crossing");
    assert_eq!(answer, Some(5), "the Some crossed back under ?i32");
    assert_eq!(vm.heap_usage(), base, "box + payload released exactly once");
}

#[test]
fn a_qi32_miss_answers_the_flat_nil() {
    // the None answer is the flat nil — no box minted
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::probe", () -> Option<i32>,
        move |_vm: &mut Vm| Ok(None),
    );
    let mut vm = vm_with_ret(hosts, TY_OPT_I32);
    let base = vm.heap_usage();
    let answer: Option<i32> = vm.call("main", ()).expect("the crossing");
    assert_eq!(answer, None, "the miss is the flat nil");
    assert_eq!(vm.heap_usage(), base, "no cell minted for the miss");
}

#[test]
fn a_qstr_read_over_a_non_option_slot_names_the_mismatch() {
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::probe", () -> Vec<u8>,
        move |_vm: &mut Vm| Ok(vec![1u8]),
    );
    let mut vm = vm_with_ret(hosts, TY_BYTES);
    let err = vm
        .call::<_, Option<String>>("main", ())
        .expect_err("a bytes answer is not the ?str option");
    assert!(err.msg.contains("is not the option"), "{}", err.msg);

    // the nil-flattened read over a NULL slot binds only under a real
    // `?T` — a null word against a non-option declared type is the
    // reference-kind mismatch, never a silent None
    let mut vm = vm_with_null_bytes_ret();
    let err = vm
        .call::<_, Option<String>>("main", ())
        .expect_err("a null answer under a non-option declared type");
    assert!(err.msg.contains("is not the option"), "{}", err.msg);
}

#[test]
fn an_opaque_argument_crosses_as_a_typed_call_arg() {
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::take", (Opaque<i64>,) -> i64,
        |_vm: &mut Vm, b: Opaque<i64>| b.with(|v| *v),
    );
    let thunk = FuncCode {
        name: "t::take".into(),
        params: vec![TY_OPAQUE],
        ret: TY_I64,
        n_captures: 0,
        regs: vec![],
        argv: vec![],
        labels: vec![],
        code: vec![],
        spans: vec![],
        pos: vec![],
        host: Some("t::take".into()),
    };
    let main = FuncCode {
        name: "main".into(),
        params: vec![TY_OPAQUE],
        ret: TY_I64,
        n_captures: 0,
        regs: vec![TY_OPAQUE, TY_I64],
        argv: vec![0],
        labels: vec![],
        code: vec![
            Op::Call {
                func: 1,
                argv_off: 0,
                argc: 1,
                dst: 1,
            },
            Op::Ret { val: Some(1) },
        ],
        spans: vec![],
        pos: vec![],
        host: None,
    };
    let mut prog = Program {
        types: TypeTable::boot(),
        funcs: vec![main, thunk],
        ..Program::default()
    };
    prog.offers.push(("main".into(), 0));
    prog.finish();
    let mut vm = Vm::builder()
        .program(Rc::new(prog))
        .hosts(hosts)
        .build()
        .expect("test fixture boots");
    let base = vm.heap_usage();
    let b = Opaque::alloc(&mut vm, 7i64).expect("alloc");
    let answer: i64 = vm.call("main", (b,)).expect("the crossing");
    assert_eq!(answer, 7);
    assert_eq!(
        vm.heap_usage(),
        base,
        "the argument handle released with the call"
    );
}

// ---- the shaped contract's hand-built fixtures ------------------
//
// `Option<i32>` params, tuple params, and tuple answers — the shapes
// the boot join compares, driven against hand-interned rows (the
// anonymous family, one row per fixture table).

/// The bodyless host thunk the param fixtures call.
fn take_thunk(name: &str, params: Vec<TypeId>, ret: TypeId) -> FuncCode {
    FuncCode {
        name: name.into(),
        params,
        ret,
        n_captures: 0,
        regs: vec![],
        argv: vec![],
        labels: vec![],
        code: vec![],
        spans: vec![],
        pos: vec![],
        host: Some(name.into()),
    }
}

#[test]
fn an_option_param_reads_the_opt_box_and_the_null_slot() {
    // `main` mints `MakeOpt { ty: ?i32 }` over a raw 5 and calls the
    // thunk declared `(x: ?i32) -> i64`; the binding reads
    // `(Option<i32>,) -> i64` (`v.unwrap_or(0)`) — answering 5; the
    // null-slot variant answers 0 (the flat nil IS absence)
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::opt_take", (Option<i32>,) -> i64,
        |_vm: &mut Vm, v: Option<i32>| Ok(i64::from(v.unwrap_or(0))),
    );
    let (types, _names) = fixture_tables();
    let main = FuncCode {
        name: "main".into(),
        params: vec![],
        ret: TY_I64,
        n_captures: 0,
        regs: vec![TY_I64, TY_I32, TY_OPT_I32],
        argv: vec![2],
        labels: vec![],
        code: vec![
            Op::ConstRaw { dst: 1, bits: 5 },
            Op::MakeOpt {
                dst: 2,
                src: 1,
                ty: TY_OPT_I32,
            },
            Op::Call {
                func: 1,
                argv_off: 0,
                argc: 1,
                dst: 0,
            },
            Op::Ret { val: Some(0) },
        ],
        spans: vec![],
        pos: vec![],
        host: None,
    };
    let mut vm = boot_fixture(
        types,
        main,
        take_thunk("t::opt_take", vec![TY_OPT_I32], TY_I64),
        hosts,
    );
    let answer: i64 = vm.call("main", ()).expect("the crossing");
    assert_eq!(answer, 5, "the present param read nil-flattened");

    // the null slot: no box, `None`
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::opt_take", (Option<i32>,) -> i64,
        |_vm: &mut Vm, v: Option<i32>| Ok(i64::from(v.unwrap_or(0))),
    );
    let (types, _names) = fixture_tables();
    let main = FuncCode {
        name: "main".into(),
        params: vec![],
        ret: TY_I64,
        n_captures: 0,
        regs: vec![TY_I64, TY_OPT_I32],
        argv: vec![1],
        labels: vec![],
        code: vec![
            Op::ConstRaw { dst: 1, bits: 0 },
            Op::Call {
                func: 1,
                argv_off: 0,
                argc: 1,
                dst: 0,
            },
            Op::Ret { val: Some(0) },
        ],
        spans: vec![],
        pos: vec![],
        host: None,
    };
    let mut vm = boot_fixture(
        types,
        main,
        take_thunk("t::opt_take", vec![TY_OPT_I32], TY_I64),
        hosts,
    );
    let answer: i64 = vm.call("main", ()).expect("the crossing");
    assert_eq!(answer, 0, "the null slot is None (the flat nil)");
}

#[test]
fn a_pair_param_reads_a_hand_built_record() {
    // `(i32, i64)` param read from a hand-built record cell — the
    // fast lane, no kind re-check (the join verified the shape)
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::pair_take", ((i32, i64),) -> i64,
        |_vm: &mut Vm, p: (i32, i64)| Ok(i64::from(p.0) + p.1),
    );
    let (mut types, mut names) = fixture_tables();
    let pair = intern_pair_row(&mut types, &mut names);
    let main = FuncCode {
        name: "main".into(),
        params: vec![],
        ret: TY_I64,
        n_captures: 0,
        regs: vec![TY_I64, TY_I32, TY_I64, pair],
        argv: vec![1, 2, 3],
        labels: vec![],
        code: vec![
            Op::ConstRaw { dst: 1, bits: 7 },
            Op::ConstRaw { dst: 2, bits: 9 },
            Op::MakeRecord {
                dst: 3,
                ty: pair,
                argv_off: 0,
                argc: 2,
            },
            Op::Call {
                func: 1,
                argv_off: 2,
                argc: 1,
                dst: 0,
            },
            Op::Ret { val: Some(0) },
        ],
        spans: vec![],
        pos: vec![],
        host: None,
    };
    let mut vm = boot_fixture(
        types,
        main,
        take_thunk("t::pair_take", vec![pair], TY_I64),
        hosts,
    );
    let answer: i64 = vm.call("main", ()).expect("the crossing");
    assert_eq!(answer, 16, "both fields read home");
}

#[test]
fn a_pair_answer_reads_back_field_by_field() {
    // a `(i32, i64)` ANSWER under a hand-interned `(i32, i64)` row —
    // the record mints under the DECLARED row, each member encoded
    // under its field's own type
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::pair_give", () -> (i32, i64),
        |_vm: &mut Vm| Ok((7i32, 9i64)),
    );
    let (mut types, mut names) = fixture_tables();
    let pair = intern_pair_row(&mut types, &mut names);
    let main = FuncCode {
        name: "main".into(),
        params: vec![],
        ret: pair,
        n_captures: 0,
        regs: vec![pair],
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
    };
    let mut vm = boot_fixture(types, main, take_thunk("t::pair_give", vec![], pair), hosts);
    let base = vm.heap_usage();
    let answer: (i32, i64) = vm.call("main", ()).expect("the crossing");
    assert_eq!(answer, (7, 9), "both fields read home");
    assert_eq!(vm.heap_usage(), base, "the record released with the read");
}

#[test]
fn an_option_pair_answer_mints_the_box_over_the_hand_row() {
    // `Option<(i32, i64)>` answers under a hand-interned `?(i32, i64)`
    // row: the Some mints the opt box, the pair encodes under its own
    // hand-interned row, and the read flattens both layers
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::qpair_give", () -> Option<(i32, i64)>,
        |_vm: &mut Vm| Ok(Some((7i32, 9i64))),
    );
    let (mut types, mut names) = fixture_tables();
    let pair = intern_pair_row(&mut types, &mut names);
    let qpair = intern_qpair_row(&mut types, pair);
    let main = FuncCode {
        name: "main".into(),
        params: vec![],
        ret: qpair,
        n_captures: 0,
        regs: vec![qpair],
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
    };
    let mut vm = boot_fixture(
        types,
        main,
        take_thunk("t::qpair_give", vec![], qpair),
        hosts,
    );
    let base = vm.heap_usage();
    let answer: Option<(i32, i64)> = vm.call("main", ()).expect("the crossing");
    assert_eq!(answer, Some((7, 9)), "box + record flattened on the read");
    assert_eq!(vm.heap_usage(), base, "box + record released exactly once");
}

#[test]
fn a_call_argument_some_mints_the_opt_box_the_param_reads() {
    // `vm.call` with `(Some(7i32),)` into `main(v: ?i32) -> ?i32`
    // returning its param — the argument boxes under the declared
    // `?i32` row and reads back `Some(7)`; `(None::<i32>,)` reads None
    let (types, _names) = fixture_tables();
    let main = FuncCode {
        name: "main".into(),
        params: vec![TY_OPT_I32],
        ret: TY_OPT_I32,
        n_captures: 0,
        regs: vec![TY_OPT_I32],
        argv: vec![],
        labels: vec![],
        code: vec![Op::Ret { val: Some(0) }],
        spans: vec![],
        pos: vec![],
        host: None,
    };
    let mut vm = boot_fixture_funcs(types, vec![main], HostRegistry::new());
    let answer: Option<i32> = vm.call("main", (Some(7i32),)).expect("the crossing");
    assert_eq!(answer, Some(7), "the argument boxed and read home");
    let answer: Option<i32> = vm.call("main", (None::<i32>,)).expect("the crossing");
    assert_eq!(answer, None, "the flat nil read back as None");
}

#[test]
fn a_call_tuple_argument_reads_field_by_field() {
    // `vm.call` with `((1i32, 2i64),)` into `main(p: (i32, i64)) ->
    // i64` returning field 1 — the tuple argument encodes field by
    // field under the hand-interned record row
    let (mut types, mut names) = fixture_tables();
    let pair = intern_pair_row(&mut types, &mut names);
    let main = FuncCode {
        name: "main".into(),
        params: vec![pair],
        ret: TY_I64,
        n_captures: 0,
        regs: vec![pair, TY_I64],
        argv: vec![],
        labels: vec![],
        code: vec![
            Op::GetF {
                dst: 1,
                obj: 0,
                field: 1,
                repr: rut_ir::types::Repr::Prim(rut_ir::types::PrimTy::I64),
            },
            Op::Ret { val: Some(1) },
        ],
        spans: vec![],
        pos: vec![],
        host: None,
    };
    let mut vm = boot_fixture_funcs(types, vec![main], HostRegistry::new());
    let answer: i64 = vm.call("main", ((1i32, 2i64),)).expect("the crossing");
    assert_eq!(answer, 2, "field 1 rode home");
}
