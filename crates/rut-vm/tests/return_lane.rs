//! The answer-lane tests (the legal-host-returns phase): the three boot
//! `?T` rows plus plain `bytes` cross back. `call_host_entry` is driven
//! DIRECTLY (the fast-lane tests' shape): `funcs[0]` is a plain caller
//! frame, `funcs[1]` is the joined host thunk with the lane's own ret —
//! the mint, the flat-nil miss, the rc transfer, and the trap texts are the
//! subject.

use std::rc::Rc;

use rut_ir::types::{
    TypeId, HOST_BOX_TID, TY_BYTES, TY_I32, TY_NIL, TY_OPT_BYTES, TY_OPT_OPAQUE, TY_OPT_STR, TY_STR,
};

use rut_vm::interp::{HostRegistry, Ret, Vm};
use rut_vm::testing::{boot, cell_of, vm_call_host_entry, vm_heap};
use rut_vm::{Opaque, OpaqueRef, Slot, Trap};

/// `unwrap_err` for the trap channel (the fast-lane tests' helper)
fn err_of<T>(r: Result<T, Trap>) -> Trap {
    match r {
        Ok(_) => panic!("expected a trap, got Ok"),
        Err(t) => t,
    }
}

/// A VM with a plain caller frame (`funcs[0]`, the regs table the test
/// types) and the `t::probe` host thunk (`funcs[1]`, the ret the test
/// names) joined to the registered body. The boot table already carries the
/// `?str`/`?bytes`/`?opaque` rows — a ret names its CONST directly.
fn vm_with_ret(registry: HostRegistry, caller_regs: Vec<TypeId>, ret: TypeId) -> Vm {
    let mut prog = rut_ir::program::Program {
        types: rut_ir::types::TypeTable::boot(),
        ..rut_ir::program::Program::default()
    };
    let host_key = prog.interner.intern("t::probe");
    let mut mk = |name: &str, regs: Vec<TypeId>, host: Option<rut_ir::sym::IdentId>| {
        rut_ir::program::FuncCode {
            name: prog.interner.intern(name),
            params: vec![],
            ret: TY_NIL,
            n_captures: 0,
            regs,
            argv: vec![0],
            labels: vec![],
            code: vec![],
            spans: vec![],
            pos: vec![],
            host_id: host,
        }
    };
    prog.funcs.push(mk("main", caller_regs, None));
    let mut thunk = mk("probe", vec![], Some(host_key));
    thunk.ret = ret;
    thunk.argv = vec![];
    prog.funcs.push(thunk);
    boot(prog, registry)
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
}

#[test]
fn a_qstr_answer_mints_the_opt_box_and_reads_back_nil_flattened() {
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::probe", () -> Option<String>,
        move |_vm: &mut Vm| Ok(Some("ada".to_string())),
    );
    let mut vm = vm_with_ret(hosts, vec![TY_I32, TY_OPT_STR], TY_OPT_STR);
    let base = vm.heap_usage();
    let (reg, ret_is_ref) = vm_call_host_entry(&mut vm, 1, &[]).expect("the crossing");
    assert!(ret_is_ref);
    assert!(!unsafe { reg.r.is_null() }, "a Some answer mints the box");
    // the mint is a one-slot ?str box whose payload is the answer
    assert_eq!(
        vm.prog.types.type_at(TY_OPT_STR).kind,
        rut_ir::types::TyKind::Opt { elem: TY_STR },
    );
    // the read direction closes the circle: nil-flattened decode
    let back = <Option<String> as Ret>::from_slot(&vm, reg, TY_OPT_STR).expect("decode");
    assert_eq!(back, Some("ada".to_string()), "the owned copy crossed back");
    // balance: the answer slot owns the box (field 0 owns the str cell)
    vm_heap(&mut vm).release(reg);
    assert_eq!(vm.heap_usage(), base, "the mint released exactly once");
}

#[test]
fn a_qstr_miss_answers_the_flat_nil_and_mints_nothing() {
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::probe", () -> Option<String>,
        move |_vm: &mut Vm| Ok(None),
    );
    let mut vm = vm_with_ret(hosts, vec![TY_I32, TY_OPT_STR], TY_OPT_STR);
    let base = vm.heap_usage();
    let (reg, _) = vm_call_host_entry(&mut vm, 1, &[]).expect("the crossing");
    assert_eq!(unsafe { reg.i }, 0, "the miss is the flat nil");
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
    let mut vm = vm_with_ret(hosts, vec![TY_I32, TY_BYTES], TY_BYTES);
    let base = vm.heap_usage();
    let (reg, ret_is_ref) = vm_call_host_entry(&mut vm, 1, &[]).expect("the crossing");
    assert!(ret_is_ref);
    let back = <Vec<u8> as Ret>::from_slot(&vm, reg, TY_BYTES).expect("decode");
    assert_eq!(back, vec![1u8, 2, 3], "the octets crossed");
    vm_heap(&mut vm).release(reg);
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
    let mut vm = vm_with_ret(hosts, vec![TY_I32, TY_OPT_BYTES], TY_OPT_BYTES);
    let base = vm.heap_usage();
    let (reg, _) = vm_call_host_entry(&mut vm, 1, &[]).expect("the crossing");
    assert!(!unsafe { reg.r.is_null() }, "a Some answer mints the box");
    let back = <Option<Vec<u8>> as Ret>::from_slot(&vm, reg, TY_OPT_BYTES).expect("decode");
    assert_eq!(back, Some(vec![9u8, 8]));
    vm_heap(&mut vm).release(reg);
    assert_eq!(vm.heap_usage(), base, "box + payload released exactly once");
}

#[test]
fn a_qopaque_answer_wraps_the_handle_and_the_nil_case_is_flat() {
    // the Some case: the handle's reference transfers into the box's
    // field 0 — identity preserved, the balance closes exactly
    let ptr: Rc<std::cell::Cell<usize>> = Rc::new(std::cell::Cell::new(0));
    let p2 = ptr.clone();
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::probe", () -> Option<Opaque<i64>>,
        move |vm: &mut Vm| {
            let b = Opaque::alloc(vm, 7i64)?;
            p2.set(b.handle().ptr() as usize);
            Ok(Some(b))
        },
    );
    let mut vm = vm_with_ret(hosts, vec![TY_I32, TY_OPT_OPAQUE], TY_OPT_OPAQUE);
    let base = vm.heap_usage();
    let (reg, _) = vm_call_host_entry(&mut vm, 1, &[]).expect("the crossing");
    if let rut_vm::heap::CellData::Record { fields } = &cell_of(reg).data {
        let f0 = fields.borrow().get(0).unwrap_or(Slot::null());
        assert_eq!(
            unsafe { f0.r } as usize,
            ptr.get(),
            "the box field IS the minted handle's word (transferred, not copied)"
        );
    } else {
        panic!("the ?opaque value is a one-slot box");
    }
    vm_heap(&mut vm).release(reg);
    assert_eq!(vm.heap_usage(), base, "box + entry released exactly once");

    // the nil case (the phase's law): None answers the flat nil —
    // the caller's `== nil` test reads the zero word
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::probe", () -> Option<Opaque<i64>>,
        move |_vm: &mut Vm| Ok(None),
    );
    let mut vm = vm_with_ret(hosts, vec![TY_I32, TY_OPT_OPAQUE], TY_OPT_OPAQUE);
    let base = vm.heap_usage();
    let (reg, _) = vm_call_host_entry(&mut vm, 1, &[]).expect("the crossing");
    assert_eq!(unsafe { reg.i }, 0, "the nil case is the flat nil");
    assert_eq!(vm.heap_usage(), base, "no cell minted for the nil");
}

#[test]
fn an_answer_without_a_lane_traps_and_names_the_law() {
    // ?i32 has no answer lane: the trap fires before any answer exists
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::probe", () -> Option<i32>,
        move |_vm: &mut Vm| Ok(Some(5)),
    );
    let mut vm = vm_with_ret(hosts, vec![TY_I32, TY_I32], TY_I32);
    let err = vm_call_host_entry(&mut vm, 1, &[]).expect_err("a laneless answer traps");
    assert!(
        err.msg.contains("does not cross as a host-fn answer"),
        "{}",
        err.msg
    );
    assert!(err.msg.contains("?str"), "{}", err.msg);
}

#[test]
fn a_qstr_read_over_a_non_option_slot_names_the_mismatch() {
    let mut vm = {
        let mut hosts = HostRegistry::new();
        rut_vm::register!(hosts, "t::probe", () -> i64, move |_vm: &mut Vm| Ok(0));
        vm_with_ret(hosts, vec![TY_I32], TY_I32)
    };
    let bytes = vm_heap(&mut vm).alloc_bytes(vec![1u8]).unwrap();
    let err = err_of(<Option<String> as Ret>::from_slot(&vm, bytes, TY_BYTES));
    assert!(err.msg.contains("is not the option"), "{}", err.msg);
    // the nil-flattened read over a NULL slot binds only under a real
    // `?T` — a null word against a non-option declared type is the
    // reference-kind mismatch, never a silent None
    let err = err_of(<Option<String> as Ret>::from_slot(
        &vm,
        Slot::null(),
        TY_BYTES,
    ));
    assert!(err.msg.contains("is not the option"), "{}", err.msg);
}
