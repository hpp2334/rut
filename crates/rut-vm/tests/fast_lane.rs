//! The fast-lane's own tests (the crossing-fastpath plan): the adapters'
//! `read` drops the static re-verification, so these pin what REMAINS — nil
//! ref traps, the borrows' cell-kind match, the owned copies, the prim
//! bit-fidelity — and the fast/checked split itself.

use rut_ir::program::{FuncCode, Program};
use rut_ir::types::{TypeId, TypeTable, TY_I64, TY_NIL, TY_OPAQUE};

use rut_vm::interp::{HostRegistry, Vm};
use rut_vm::testing::{bare_vm, boot, vm_call_host_entry, vm_heap, HostParam};
use rut_vm::{Opaque, OpaqueRef, Slot, Trap, TrapKind};

/// A VM whose `funcs[1]`/`funcs[2]` are host thunks (`t::f`/`t::g`),
/// each taking one `param` and answering `i64`; `funcs[0]` is a trivial
/// returning caller frame. The bodies are joined from `hosts`.
fn vm_with_pair(param: TypeId, hosts: HostRegistry) -> Vm {
    let mut prog = Program {
        types: TypeTable::boot(),
        ..Program::default()
    };
    let main = FuncCode {
        name: "main".into(),
        params: Vec::new(),
        ret: TY_NIL,
        n_captures: 0,
        regs: Vec::new(),
        argv: Vec::new(),
        labels: Vec::new(),
        code: vec![rut_ir::ops::Op::Ret { val: None }],
        spans: Vec::new(),
        pos: Vec::new(),
        host: None,
    };
    prog.funcs.push(main);
    for name in ["t::f", "t::g"] {
        prog.funcs.push(FuncCode {
            name: name.into(),
            params: vec![param],
            ret: TY_I64,
            n_captures: 0,
            regs: Vec::new(),
            argv: Vec::new(),
            labels: Vec::new(),
            code: Vec::new(),
            spans: Vec::new(),
            pos: Vec::new(),
            host: Some(name.into()),
        });
    }
    boot(prog, hosts)
}

#[test]
fn prim_params_round_trip_their_bits_through_the_fast_lane() {
    let vm = bare_vm();
    // every int width, at its extremes — `as` reinterpret, no narrow
    unsafe {
        assert_eq!(
            <i8 as HostParam>::read(&vm, Slot::int(i8::MIN as i64)).unwrap(),
            i8::MIN
        );
        assert_eq!(<u8 as HostParam>::read(&vm, Slot::int(255)).unwrap(), 255u8);
        assert_eq!(
            <u32 as HostParam>::read(&vm, Slot::int(u32::MAX as i64)).unwrap(),
            u32::MAX
        );
        // u64: the raw-bit read — 2^63..2^64-1 keep their bits
        for bits in [1i64 << 63, (1i64 << 63) + 12345, -2, -1] {
            assert_eq!(
                <u64 as HostParam>::read(&vm, Slot::int(bits)).unwrap(),
                bits as u64
            );
        }
        assert_eq!(
            <u64 as HostParam>::read(&vm, Slot::int(-1)).unwrap(),
            u64::MAX
        );
        // floats/bool: the raw union reads
        assert_eq!(
            <f64 as HostParam>::read(&vm, Slot::float(-0.5)).unwrap(),
            -0.5
        );
        assert!(<bool as HostParam>::read(&vm, Slot::bool(true)).unwrap());
    }
}

#[test]
fn the_checked_twin_still_range_checks_where_the_fast_lane_reinterprets() {
    let vm = bare_vm();
    // 300 does not fit i8: the fast lane reinterprets (the join +
    // checker make that sound on the hot path), the checked twin
    // traps — the split, demonstrated on one slot
    let s = Slot::int(300);
    unsafe {
        assert_eq!(<i8 as HostParam>::read(&vm, s).unwrap(), 44i8);
        let err = <i8 as HostParam>::read_checked(&vm, s).unwrap_err();
        assert!(err.msg.contains("does not fit"), "{}", err.msg);
        // the checked twin preserves the historical semantics where
        // they differed from nothing: u64 never narrows
        assert_eq!(
            <u64 as HostParam>::read_checked(&vm, Slot::int(-1)).unwrap(),
            u64::MAX
        );
    }
}

/// `unwrap_err` for `Repr`s without `Debug` (the handle/box shapes)
fn err_of<T>(r: Result<T, Trap>) -> Trap {
    match r {
        Ok(_) => panic!("expected a trap, got Ok"),
        Err(t) => t,
    }
}

#[test]
fn a_nil_ref_param_still_traps() {
    let vm = bare_vm();
    unsafe {
        let err = err_of(<OpaqueRef as HostParam>::read(&vm, Slot::null()));
        assert_eq!(err.kind, TrapKind::NilDeref, "{}", err.msg);
        assert!(
            err.msg.contains("nil does not bind `OpaqueRef`"),
            "{}",
            err.msg
        );
        let err = err_of(<Opaque<u64> as HostParam>::read(&vm, Slot::null()));
        assert_eq!(err.kind, TrapKind::NilDeref, "{}", err.msg);
    }
}

#[test]
fn the_nil_trap_fires_through_both_adapters() {
    // the full crossing: fallible AND infallible bodies, one nil argument
    // snapshot — `call_host_entry` reports the fast read's trap
    fn fallible_body(_vm: &mut Vm, _b: OpaqueRef) -> Result<i64, Trap> {
        Ok(1)
    }
    fn infallible_body(_vm: &mut Vm, _b: OpaqueRef) -> i64 {
        1
    }
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::f", (OpaqueRef,) -> i64, fallible_body);
    rut_vm::register!(hosts, "t::g", (OpaqueRef,) -> i64, infallible_body);
    let mut vm = vm_with_pair(TY_OPAQUE, hosts);
    let t = err_of(vm_call_host_entry(&mut vm, 1, &[Slot::null()]));
    assert_eq!(t.kind, TrapKind::NilDeref, "{}", t.msg);
    let t = err_of(vm_call_host_entry(&mut vm, 2, &[Slot::null()]));
    assert_eq!(t.kind, TrapKind::NilDeref, "{}", t.msg);
}

#[test]
fn the_adapters_cross_a_prim_through_the_fast_lane() {
    fn fallible_id(_vm: &mut Vm, x: i64) -> Result<i64, Trap> {
        Ok(x)
    }
    fn infallible_id(_vm: &mut Vm, x: i64) -> i64 {
        x
    }
    let mut hosts = HostRegistry::new();
    rut_vm::register!(hosts, "t::f", (i64,) -> i64, fallible_id);
    rut_vm::register!(hosts, "t::g", (i64,) -> i64, infallible_id);
    let mut vm = vm_with_pair(TY_I64, hosts);
    let (out, _) =
        vm_call_host_entry(&mut vm, 1, &[Slot::int(-404)]).expect("the fallible adapter crosses");
    assert_eq!(unsafe { out.i }, -404);
    let (out, _) = vm_call_host_entry(&mut vm, 2, &[Slot::int(i64::MIN)])
        .expect("the infallible adapter crosses");
    assert_eq!(unsafe { out.i }, i64::MIN);
}

#[test]
fn borrow_reads_keep_their_cell_kind_match() {
    let mut vm = bare_vm();
    // &[u8] over a str cell: `bytes_view`'s Str branch — the octets,
    // not UB, not a reinterpret
    let s = vm_heap(&mut vm).alloc_str("hello".into()).unwrap();
    unsafe {
        let b = <&[u8] as HostParam>::read(&vm, s).unwrap();
        assert_eq!(b, b"hello");
    }
    // &[u8] over a bytes cell: the owned octets
    let bytes = vm_heap(&mut vm).alloc_bytes(vec![9u8, 8, 7]).unwrap();
    unsafe {
        let b = <&[u8] as HostParam>::read(&vm, bytes).unwrap();
        assert_eq!(b, &[9u8, 8, 7]);
    }
}

#[test]
#[should_panic(expected = "not a str cell")]
fn a_str_read_over_a_non_str_cell_panics_the_violated_fact() {
    let mut vm = bare_vm();
    // &str over a bytes cell: the declared type is the gate fact, so a
    // wrong-shaped cell is a violated fact — the door panics (the
    // gate-or-nothing law), it never degrades to the empty view
    let bytes = vm_heap(&mut vm).alloc_bytes(vec![9u8, 8, 7]).unwrap();
    unsafe {
        let _ = <&str as HostParam>::read(&vm, bytes);
    }
}

#[test]
fn owned_params_keep_their_copies() {
    let mut vm = bare_vm();
    let s = vm_heap(&mut vm).alloc_str("ada".into()).unwrap();
    let bytes = vm_heap(&mut vm).alloc_bytes(vec![9u8, 8, 7]).unwrap();
    unsafe {
        // the copy IS the read: str → String, bytes → Vec<u8>
        assert_eq!(<String as HostParam>::read(&vm, s).unwrap(), "ada");
        assert_eq!(
            <Vec<u8> as HostParam>::read(&vm, bytes).unwrap(),
            vec![9u8, 8, 7]
        );
    }
}

#[test]
fn the_box_payload_token_still_traps_on_a_wrong_t() {
    let mut vm = bare_vm();
    let boxed = Opaque::alloc(&mut vm, 7i64).expect("alloc");
    let slot = Slot {
        r: boxed.handle().ptr(),
    };
    // the fast read keeps `from_handle`'s type-token check — a wrong
    // `T` is a trap, never a reinterpret
    unsafe {
        let err = err_of(<Opaque<u64> as HostParam>::read(&vm, slot));
        assert!(err.msg.contains("not `u64`"), "{}", err.msg);
        let ok = <Opaque<i64> as HostParam>::read(&vm, slot).unwrap();
        assert_eq!(ok.with(|v| *v).unwrap(), 7i64);
    }
}
