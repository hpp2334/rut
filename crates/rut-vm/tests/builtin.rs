//! The engine-owned builtin rows' tests: the future-frame lifetime and
//! the pre-bound `builtin` scope. Weak laws are pinned at the public
//! language door in `crates/rut-driver/tests/weak.rs` and
//! `core_package.rs`.

use std::rc::Rc;

use rut_ir::program::Program;
use rut_ir::sym::Interner;
use rut_ir::types::{
    FieldInfo, FieldVis, RutType, TyKind, TypeId, TypeTable, TY_BOOL, TY_NIL, TY_OPAQUE, TY_U32,
};
use rut_ir::Name;

use rut_vm::interp::{ExpectedHostFns, HostRegistry, Vm};
use rut_vm::Slot;

/// A program carrying one engine frame type and the builtin
/// `Future<i32>` struct row — the two shapes the mint/unbox lane
/// trades in.
fn future_vm() -> (Vm, TypeId, TypeId) {
    let mut interner = Interner::new();
    // the fixture's rows append after the boot rows — the id is final
    // at its mint (`TypeTable::boot()` is the one constructor; a
    // hand-built fixture pushes its own rows on top of it)
    let mut types = TypeTable::boot();
    let mut name = |s: &str| Name::new(interner.intern(s), s);
    let frame_ty = types.intern(RutType {
        name: name(rut_ir::async_frame::FRAME_PREFIX),
        inst: None,
        kind: TyKind::AsyncFrame {
            host: false,
            fields: vec![
                FieldInfo {
                    name: name("state"),
                    ty: TY_U32,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
                FieldInfo {
                    name: name("cancelled"),
                    ty: TY_BOOL,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
                FieldInfo {
                    name: name("awaiter"),
                    ty: TY_OPAQUE,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
                FieldInfo {
                    name: name("pending"),
                    ty: TY_OPAQUE,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
                FieldInfo {
                    name: name("answer"),
                    ty: TY_NIL,
                    vis: FieldVis::Pub,
                    is_const: false,
                },
            ],
        },
    });
    let future_ty = types.intern(RutType {
        name: name("Future<i32>"),
        inst: None,
        kind: TyKind::Struct {
            fields: vec![FieldInfo {
                name: name("h"),
                ty: TY_OPAQUE,
                vis: FieldVis::Pub,
                is_const: false,
            }],
        },
    });
    let mut prog = Program {
        types,
        ..Program::default()
    };
    prog.finish();
    let vm = Vm::builder()
        .program(Rc::new(prog))
        .hosts(HostRegistry::new())
        .build()
        .expect("test fixture boots");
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
    let recovered = vm.future_frame(inst);
    assert!(Slot::same_ref(recovered, frame));
    assert_eq!(
        unsafe { vm.record_field(recovered, 0).i },
        7,
        "the frame's state is intact"
    );

    drop(sealed);
    assert_eq!(
        vm.heap_usage(),
        base,
        "the frame died WITH the struct cell (no leaked frame reference)"
    );
}

/// The `builtin` scope is seeded by the VM and pre-bound: an embedder's
/// empty surface does not make it a "surface lie".
#[test]
fn the_builtin_scope_is_pre_bound() {
    let hosts = HostRegistry::new();
    hosts.verify_against(&ExpectedHostFns::new());
}
