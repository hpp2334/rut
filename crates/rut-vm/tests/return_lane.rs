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
    TypeId, TypeTable, HOST_BOX_TID, TY_BYTES, TY_I32, TY_I64, TY_OPAQUE, TY_OPT_BYTES,
    TY_OPT_OPAQUE, TY_OPT_STR,
};

use rut_vm::interp::{CallArg, HostRegistry, Ret, Vm};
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

#[test]
fn the_answer_lanes_bind_by_identity() {
    // the boot join compares ids: the registry's Option SIG and
    // the decl row's boot CONST must be the SAME word per lane
    assert_eq!(<Option<String> as Ret>::TY, TY_OPT_STR);
    assert_eq!(<Option<Vec<u8>> as Ret>::TY, TY_OPT_BYTES);
    assert_eq!(<Option<OpaqueRef> as Ret>::TY, TY_OPT_OPAQUE);
    assert_eq!(<Option<Opaque<i64>> as Ret>::TY, TY_OPT_OPAQUE);
    // no lane, no binding: ?i32 cannot cross back (the sentinel scope's
    // spelling — `HOST_BOX_TID`, never a mounted row)
    assert_eq!(<Option<i32> as Ret>::TY, HOST_BOX_TID);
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
fn an_answer_without_a_lane_traps_and_names_the_law() {
    // ?i32 has no answer lane: the trap fires before any answer exists
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::probe", () -> Option<i32>,
        move |_vm: &mut Vm| Ok(Some(5)),
    );
    let mut vm = vm_with_ret(hosts, TY_I32);
    let err = vm
        .call::<_, i32>("main", ())
        .expect_err("a laneless answer traps");
    assert!(
        err.msg.contains("does not cross as a host-fn answer"),
        "{}",
        err.msg
    );
    assert!(err.msg.contains("?str"), "{}", err.msg);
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
