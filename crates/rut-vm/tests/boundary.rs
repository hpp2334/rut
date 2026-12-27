//! The host-parameter boundary's reachable pins: a nil ref parameter traps
//! `NilDeref` through both the fallible and infallible adapters, and an
//! opaque box's payload type token still traps on a wrong `T`. The whole
//! crossing rides the public builder and typed `Vm::call` over a
//! hand-built program with registered rows.

use std::rc::Rc;

use rut_ir::ops::{Op, NOREG};
use rut_ir::program::{Func, FuncCode, HostBindingId, HostFuncCode, Program};
use rut_ir::types::{TypeId, TypeTable, TY_I64, TY_NIL, TY_OPAQUE};

use rut_vm::interp::{HostRegistry, Vm};
use rut_vm::{Opaque, OpaqueRef, Trap, TrapKind};

fn bid(name: &str) -> HostBindingId {
    let mut h = 2166136261u32;
    for b in name.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    HostBindingId::from_bits(h)
}

fn host_func(name: &str, params: Vec<TypeId>, ret: TypeId) -> Func {
    Func::Host(HostFuncCode {
        binding: bid(name),
        label: name.into(),
        params,
        ret,
    })
}

/// A program whose `main` holds one null-initialized register of `param`
/// and calls the single host thunk `t::f` with it.
fn vm_with_host_call(param: TypeId, registry: HostRegistry) -> Vm {
    let thunk = host_func("t::f", vec![param], TY_I64);
    let main = Func::Rut(FuncCode {
        name: "main".into(),
        params: vec![],
        ret: TY_NIL,
        n_captures: 0,
        regs: vec![param],
        argv: vec![0],
        labels: vec![],
        code: vec![
            Op::Call {
                func: 1,
                argv_off: 0,
                argc: 1,
                dst: NOREG,
            },
            Op::Ret { val: None },
        ],
        spans: vec![],
        pos: vec![],
    });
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

#[test]
fn the_nil_ref_trap_fires_through_both_adapters() {
    // fallible body
    let mut hosts = HostRegistry::new();
    rut_vm::register!(
        hosts,
        bid("t::f"),
        (OpaqueRef,) -> i64,
        |_vm: &mut Vm, _b: OpaqueRef| -> Result<i64, Trap> { Ok(1) }
    );
    let err = vm_with_host_call(TY_OPAQUE, hosts)
        .call::<_, ()>("main", ())
        .unwrap_err();
    assert_eq!(err.kind, TrapKind::NilDeref, "{}", err.msg);
    assert!(
        err.msg.contains("nil does not bind `OpaqueRef`"),
        "{}",
        err.msg
    );

    // infallible body
    let mut hosts = HostRegistry::new();
    rut_vm::register!(
        hosts,
        bid("t::f"),
        (OpaqueRef,) -> i64,
        |_vm: &mut Vm, _b: OpaqueRef| 1i64
    );
    let err = vm_with_host_call(TY_OPAQUE, hosts)
        .call::<_, ()>("main", ())
        .unwrap_err();
    assert_eq!(err.kind, TrapKind::NilDeref, "{}", err.msg);

    // the typed payload view's nil guard
    let mut hosts = HostRegistry::new();
    rut_vm::register!(
        hosts,
        bid("t::f"),
        (Opaque<u64>,) -> i64,
        |_vm: &mut Vm, _b: Opaque<u64>| 1i64
    );
    let err = vm_with_host_call(TY_OPAQUE, hosts)
        .call::<_, ()>("main", ())
        .unwrap_err();
    assert_eq!(err.kind, TrapKind::NilDeref, "{}", err.msg);
    assert!(
        err.msg.contains("nil does not bind `Opaque`"),
        "{}",
        err.msg
    );
}

/// A program whose `main` mints an opaque through `t::make` and feeds it
/// to `t::take`, returning the row's answer.
fn vm_with_payload_call(registry: HostRegistry) -> Vm {
    let make = host_func("t::make", vec![], TY_OPAQUE);
    let take = host_func("t::take", vec![TY_OPAQUE], TY_I64);
    let main = Func::Rut(FuncCode {
        name: "main".into(),
        params: vec![],
        ret: TY_I64,
        n_captures: 0,
        regs: vec![TY_OPAQUE, TY_I64],
        argv: vec![0],
        labels: vec![],
        code: vec![
            Op::Call {
                func: 1,
                argv_off: 0,
                argc: 0,
                dst: 0,
            },
            Op::Call {
                func: 2,
                argv_off: 0,
                argc: 1,
                dst: 1,
            },
            Op::Ret { val: Some(1) },
        ],
        spans: vec![],
        pos: vec![],
    });
    let mut prog = Program {
        types: TypeTable::boot(),
        funcs: vec![main, make, take],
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

#[test]
fn the_box_payload_token_still_traps_on_a_wrong_t() {
    let mut hosts = HostRegistry::new();
    rut_vm::register!(
        hosts,
        bid("t::make"),
        () -> OpaqueRef,
        |vm: &mut Vm| -> Result<OpaqueRef, Trap> {
            let b = Opaque::alloc(vm, 7i64)?;
            Ok(b.handle().clone())
        }
    );
    rut_vm::register!(
        hosts,
        bid("t::take"),
        (Opaque<u64>,) -> i64,
        |_vm: &mut Vm, b: Opaque<u64>| b.with(|v| *v as i64)
    );
    let err = vm_with_payload_call(hosts)
        .call::<_, i64>("main", ())
        .unwrap_err();
    assert!(err.msg.contains("not `u64`"), "{}", err.msg);
}

#[test]
fn the_box_payload_token_accepts_the_matching_t() {
    let mut hosts = HostRegistry::new();
    rut_vm::register!(
        hosts,
        bid("t::make"),
        () -> OpaqueRef,
        |vm: &mut Vm| -> Result<OpaqueRef, Trap> {
            let b = Opaque::alloc(vm, 7i64)?;
            Ok(b.handle().clone())
        }
    );
    rut_vm::register!(
        hosts,
        bid("t::take"),
        (Opaque<i64>,) -> i64,
        |_vm: &mut Vm, b: Opaque<i64>| b.with(|v| *v)
    );
    let mut vm = vm_with_payload_call(hosts);
    let answer: i64 = vm.call("main", ()).expect("the matching payload crosses");
    assert_eq!(answer, 7);
}

#[test]
fn a_host_row_label_names_the_unbound_row_in_the_boot_error() {
    let mut prog = Program {
        types: TypeTable::boot(),
        funcs: vec![host_func("myhost:net/tls:handshake", vec![], TY_I64)],
        ..Program::default()
    };
    prog.finish();
    let err = match Vm::builder()
        .program(Rc::new(prog))
        .hosts(HostRegistry::new())
        .build()
    {
        Ok(_) => panic!("an unbound host row must fail the boot join"),
        Err(t) => t,
    };
    assert!(
        err.msg.contains("myhost:net/tls:handshake"),
        "the boot error names the row's display label: {}",
        err.msg
    );
}
