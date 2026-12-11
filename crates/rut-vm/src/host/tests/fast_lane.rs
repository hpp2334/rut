//! The fast-lane's own tests (the crossing-fastpath plan): the adapters'
//! `read` drops the static re-verification, so these pin what REMAINS — nil
//! ref traps, the borrows' cell-kind match, the owned copies, the prim
//! bit-fidelity — and the fast/checked split itself.

use crate::heap::OpaqueRef;
use crate::heap::{Slot, Trap, TrapKind};
use crate::host::handler::{Fallible, HostHandler, HostParam, Infallible};
use crate::host::Opaque;
use crate::interp::host_abi::Ctx;
use crate::interp::Vm;
use crate::testing::bare_vm;

/// Drive the adapter itself (the HostSlot code pointer shape): box
/// the body, call its `entry` with the given snapshot. `F` solves
/// the fallibility marker, so both adapter families get exercised.
fn entry_of<F, P, R, K>(vm: &mut Vm, f: F, slots: &[Slot]) -> Slot
where
    F: HostHandler<(P,), R, K>,
{
    let boxed = Box::new(f);
    let ctx = &*boxed as *const F as Ctx;
    std::mem::forget(boxed); // test-scoped leak: ctx must stay live
    F::entry(vm, slots, ctx)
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
    // the full entry shape: fallible AND infallible bodies, one nil
    // snapshot slot — the macro plumbing reports the fast read's Err
    fn fallible_body(_vm: &mut Vm, _b: OpaqueRef) -> Result<i64, Trap> {
        Ok(1)
    }
    fn infallible_body(_vm: &mut Vm, _b: OpaqueRef) -> i64 {
        1
    }
    let mut vm = bare_vm();
    let out = entry_of::<_, OpaqueRef, i64, Fallible>(&mut vm, fallible_body, &[Slot::null()]);
    let t = vm
        .take_host_trap()
        .expect("fallible adapter reports the nil");
    assert_eq!(t.kind, TrapKind::NilDeref, "{}", t.msg);
    let _ = out;
    let out = entry_of::<_, OpaqueRef, i64, Infallible>(&mut vm, infallible_body, &[Slot::null()]);
    let t = vm
        .take_host_trap()
        .expect("infallible adapter reports the nil");
    assert_eq!(t.kind, TrapKind::NilDeref, "{}", t.msg);
    let _ = out;
}

#[test]
fn the_adapters_cross_a_prim_through_the_fast_lane() {
    fn fallible_id(_vm: &mut Vm, x: i64) -> Result<i64, Trap> {
        Ok(x)
    }
    fn infallible_id(_vm: &mut Vm, x: i64) -> i64 {
        x
    }
    let mut vm = bare_vm();
    let out = entry_of::<_, i64, i64, Fallible>(&mut vm, fallible_id, &[Slot::int(-404)]);
    assert!(vm.take_host_trap().is_none());
    assert_eq!(unsafe { out.i }, -404);
    let out = entry_of::<_, i64, i64, Infallible>(&mut vm, infallible_id, &[Slot::int(i64::MIN)]);
    assert!(vm.take_host_trap().is_none());
    assert_eq!(unsafe { out.i }, i64::MIN);
}

#[test]
fn borrow_reads_keep_their_cell_kind_match() {
    let vm = bare_vm();
    // &[u8] over a str cell: `bytes_view`'s Str branch — the octets,
    // not UB, not a reinterpret
    let s = vm.heap.alloc_str("hello".into()).unwrap();
    unsafe {
        let b = <&[u8] as HostParam>::read(&vm, s).unwrap();
        assert_eq!(b, b"hello");
    }
    // &str over a bytes cell: `as_str` degrades to the empty view —
    // the kind match IS the guard, exactly the pre-phase-1 behavior
    let bytes = vm.heap.alloc_bytes(vec![9u8, 8, 7]).unwrap();
    unsafe {
        let v = <&str as HostParam>::read(&vm, bytes).unwrap();
        assert_eq!(v, "");
        let b = <&[u8] as HostParam>::read(&vm, bytes).unwrap();
        assert_eq!(b, &[9u8, 8, 7]);
    }
}

#[test]
fn owned_params_keep_their_copies() {
    let vm = bare_vm();
    let s = vm.heap.alloc_str("ada".into()).unwrap();
    let bytes = vm.heap.alloc_bytes(vec![9u8, 8, 7]).unwrap();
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
    let boxed = crate::host::Opaque::alloc(&mut vm, 7i64).expect("alloc");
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
