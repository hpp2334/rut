//! The engine-owned builtin rows' tests: the future-frame lifetime, the
//! pre-bound `builtin` scope, and the weak side cell's two laws.

use rut_ir::program::Program;
use rut_ir::sym::Interner;
use rut_ir::types::{
    FieldInfo, FieldVis, RutType, TyKind, TypeId, TypeTable, TY_BOOL, TY_NIL, TY_OPAQUE, TY_STR,
    TY_U32,
};

use rut_vm::interp::{ExpectedHostFns, HostRegistry, Vm};
use rut_vm::testing::{boot, opaque_live_of, vm_heap, weak_new_row, weak_upgrade_row};
use rut_vm::Slot;

/// A program carrying one engine frame type and the builtin
/// `Future<i32>` struct row — the two shapes the mint/unbox lane
/// trades in.
fn future_vm() -> (Vm, TypeId, TypeId) {
    let mut interner = Interner::new();
    // the own block is scope 1 (the id law: a hand-built unit interns
    // into ITS block, never into the boot block)
    let mut types = TypeTable::new_module(1);
    let state = interner.intern("state");
    let cancelled = interner.intern("cancelled");
    let awaiter = interner.intern("awaiter");
    let pending = interner.intern("pending");
    let answer = interner.intern("answer");
    let h = interner.intern("h");
    let frame_name = interner.intern(rut_ir::async_frame::FRAME_PREFIX);
    let frame_ty = types.intern(RutType {
        name: frame_name,
        kind: TyKind::AsyncFrame {
            host: false,
            fields: vec![
                FieldInfo {
                    name: state,
                    ty: TY_U32,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
                FieldInfo {
                    name: cancelled,
                    ty: TY_BOOL,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
                FieldInfo {
                    name: awaiter,
                    ty: TY_OPAQUE,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
                FieldInfo {
                    name: pending,
                    ty: TY_OPAQUE,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
                FieldInfo {
                    name: answer,
                    ty: TY_NIL,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
            ],
        },
    });
    let future_name = interner.intern("Future<i32>");
    let future_ty = types.intern(RutType {
        name: future_name,
        kind: TyKind::Struct {
            fields: vec![FieldInfo {
                name: h,
                ty: TY_OPAQUE,
                vis: FieldVis::Pub,
                is_const: false,
            }],
        },
    });
    let prog = Program {
        interner,
        types,
        ..Program::default()
    };
    let vm = boot(prog, HostRegistry::new());
    (vm, frame_ty, future_ty)
}

/// The falsifier: a `Future` frame lives exactly as long as its
/// struct cell and dies with it. If the mint leaked a frame reference
/// (or the struct's `h` box did not own the frame), the heap would not
/// return to the pre-mint mark.
#[test]
fn a_future_frame_dies_with_its_struct_cell() {
    let (vm, frame_ty, future_ty) = future_vm();
    let base = vm.heap_usage();
    let frame = vm.alloc_zeroed_record(frame_ty, 5).unwrap();
    vm.set_record_field(frame, 0, Slot::int(7));
    let sealed = vm.mint_future(frame, frame_ty, future_ty).unwrap();
    assert!(vm.heap_usage() > base, "the struct + frame are live");

    // the struct cell is the sealed payload; its hidden slot
    // recovers the very frame the mint took
    let (inst, inst_ty) = vm
        .opaque_rut_value(Slot { r: sealed.ptr() })
        .expect("the mint seals the struct cell");
    assert_eq!(inst_ty, future_ty);
    let recovered = vm.future_frame(inst).expect("h holds the frame box");
    assert!(Slot::same_ref(recovered, frame));
    assert_eq!(
        vm.record_field(recovered, 0).map(|s| unsafe { s.i }),
        Some(7),
        "the frame's state is intact"
    );

    drop(sealed);
    assert_eq!(
        vm.heap_usage(),
        base,
        "the frame died WITH the struct cell (no leaked frame reference)"
    );
    assert_eq!(opaque_live_of(&vm), 0, "no box survives");
}

/// The `builtin` scope is seeded by the VM and pre-bound: an embedder's
/// empty surface does not make it a "surface lie".
#[test]
fn the_builtin_scope_is_pre_bound() {
    let hosts = HostRegistry::new();
    hosts.verify_against(&ExpectedHostFns::new());
}

/// `Weak::new` over a reference referent builds the side cell; the
/// referent's death nulls it and `upgrade` answers nil — determinism
/// through the store-entry weak list.
#[test]
fn a_weak_dies_when_its_referent_dies() {
    let (mut vm, _, _) = future_vm();
    let s = vm_heap(&mut vm).alloc_str("node".into()).unwrap();
    let boxed = vm_heap(&mut vm).alloc_opaque(s, TY_STR).unwrap();
    let v = vm_heap(&mut vm).opaque_handle_take(unsafe { boxed.r });
    let w = weak_new_row(&mut vm, v).expect("a reference referent is legal");
    // the temporary seal dies with the call: the only reference the
    // weak observed was that box's, so the referent is dead already
    assert!(weak_upgrade_row(&mut vm, w).unwrap().is_none());
}

/// `Weak<i32>` compiles and traps at runtime — the no-bound contract.
#[test]
fn a_weak_over_a_primitive_traps() {
    let (mut vm, _, _) = future_vm();
    let boxed = vm_heap(&mut vm)
        .alloc_opaque(Slot::int(3), rut_ir::types::TY_I32)
        .unwrap();
    let v = vm_heap(&mut vm).opaque_handle_take(unsafe { boxed.r });
    let err = weak_new_row(&mut vm, v).unwrap_err();
    assert_eq!(err.msg, "weak needs a reference type");
}
