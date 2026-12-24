//! The kind law's poll-lane pins: a parked future joins the host poll
//! set by its `TyKind::AsyncFrame { host: true }` ROW, never by its
//! name. The inverse pin parks a `Struct` row NAMED `#hframe@decoy` —
//! the reserved prefix no longer classifies; the positive pin parks an
//! `AsyncFrame { host: true }` row named `plain` — no `#` at all, and
//! the kind still classifies. (The host frame layout is the
//! `ensure_host_async` mint spelled by hand; the wrapper is a bare
//! `Ret` — a drive step leaves the state armed, so the frame parks.)
use std::rc::Rc;

use rut_ir::async_frame as af;
use rut_ir::ops::Op;
use rut_ir::program::{FuncCode, IfaceDesc, IfaceMethod, Program};
use rut_ir::types::{FieldInfo, FieldVis, RutType, TyKind, TypeId, TY_BOOL, TY_I64, TY_OPAQUE};
use rut_vm::interp::{HostRegistry, Idle, Vm, Wait};
use rut_vm::Slot;

/// The host frame's five fixed fields (state, cancelled, awaiter,
/// pending, answer) — the `ensure_host_async` layout, spelled through
/// the machine's own interner.
fn frame_fields(interner: &mut rut_ir::Interner) -> Vec<FieldInfo> {
    ["state", "cancelled", "awaiter", "pending", "answer"]
        .iter()
        .map(|n| FieldInfo {
            name: rut_ir::Name::new(interner.intern(n), *n),
            ty: if *n == "cancelled" {
                TY_BOOL
            } else if *n == "answer" {
                TY_I64
            } else {
                TY_OPAQUE
            },
            vis: FieldVis::Pub,
            is_const: false,
        })
        .collect()
}

/// A machine whose ONE frame row is `name` spelled `kind` (the closure
/// spells the row over the machine's interner): the row, its yield
/// wrapper (`Ret` — every drive parks), and the `Future<i64>` iface
/// slot. Returns the booted VM, the parked frame, and the row's
/// id.
fn parked_machine(
    frame_name: &str,
    kind: impl FnOnce(&mut rut_ir::Interner) -> TyKind,
) -> (Vm, Slot, TypeId) {
    let mut interner = rut_ir::Interner::default();
    let mut name = |s: &str| rut_ir::Name::new(interner.intern(s), s);
    let s_future = name("Future<i64>");
    let s_yield = name("yield");
    let s_frame = name(frame_name);
    let kind = kind(&mut interner);

    // the fixture's rows append after the boot rows — the id is
    // final at its mint (`TypeTable::boot()` is the one constructor;
    // a hand-built fixture pushes its own rows on top of it)
    let mut types = rut_ir::types::TypeTable::boot();
    let frame_ty = types.intern(RutType {
        name: s_frame,
        inst: None,
        kind,
    });
    let n_types = types.rows.len();

    let wrap = FuncCode {
        name: "kind_pin__yield.wrap".into(),
        regs: vec![frame_ty],
        params: vec![frame_ty],
        ret: rut_ir::types::TY_NIL,
        n_captures: 0,
        argv: vec![],
        labels: vec![],
        code: vec![Op::Ret { val: None }],
        spans: vec![],
        pos: vec![],
        host: None,
    };
    let mut prog = Program {
        name: "kind_pin".into(),
        types,
        ifaces: vec![IfaceDesc {
            name: s_future,
            base: rut_ir::sym::FUTURE,
            args: vec![TY_I64],
            generics: 0,
            methods: vec![IfaceMethod {
                name: s_yield,
                params: vec![frame_ty],
                ret: rut_ir::types::TY_NIL,
                is_async: false,
            }],
        }],
        iface_slots: vec![(0, 0)],
        type_impls: Vec::new(),
        // the vtable, flat — one row per type id: the frame type's row
        // spells the `Future::yield` slot
        vtables: {
            let mut v: Vec<Vec<Option<u32>>> = vec![Vec::new(); n_types];
            v[frame_ty.as_bits() as usize] = vec![Some(0)];
            v
        },
        disposal_impls: vec![None; n_types],
        async_rows: Vec::new(),
        // the frame-yield table the drive lane reads: the one minted
        // row's `Future::yield` slot — `iface_slots`
        // spells ONE slot (the `Future<i64>` iface's `yield`), and the
        // vtable row carries its fill at it. BOTH pins' frames drive
        // through this entry — the poll-set pin is the KIND law
        // (`note_host_park` reads `TyKind::AsyncFrame { host }`), so
        // the decoy's Struct row still never joins the poll set.
        yield_slot: {
            let mut y: Vec<Option<u32>> = vec![None; n_types];
            y[frame_ty.as_bits() as usize] = Some(0);
            y
        },
        // a program is executable only finished — the walk's finish
        // (`Emitter::finish`) finishes the compiled program; this
        // fixture finishes itself
        type_repr: vec![],
        ref_regs: vec![],
        data_ref_fields: vec![],
        op_tags: vec![],
        consts: vec![],
        funcs: vec![wrap],
        offers: vec![],
    };
    prog.finish();
    let mut vm = Vm::builder()
        .program(Rc::new(prog))
        .hosts(HostRegistry::new())
        .build()
        .expect("test fixture boots");
    let frame = vm
        .alloc_zeroed_record(frame_ty, 5)
        .expect("the frame record");
    // the armed state box: the drive's park probe reads field 0
    let state = vm.alloc_opaque_str("state".into()).expect("the state box");
    vm.set_record_field(frame, af::STATE_FIELD as usize, Slot { r: state.ptr() });
    drop(state);
    (vm, frame, frame_ty)
}

/// THE INVERSE PIN: a `Struct` row NAMED `#hframe@decoy` is never
/// host-polled. It drives and parks like any future, but the poll set
/// never learns of it — the reserved prefix is identity vocabulary, not
/// a classifier (the pre-kind-law scan admitted exactly this row).
#[test]
fn a_struct_row_named_hframe_decoy_is_never_host_polled() {
    let (mut vm, frame, _) = parked_machine("#hframe@decoy", |i| TyKind::Struct {
        fields: frame_fields(i),
    });
    vm.launch(frame);
    assert_eq!(
        vm.run_until_idle(Wait::NonBlock).expect("clean run"),
        Idle::Drained,
        "the parked decoy is not host work — nothing pending"
    );
    assert_eq!(vm.pending_tasks(), 0, "the decoy is not host work");
    let st = vm.record_field(frame, af::STATE_FIELD as usize);
    assert!(
        !unsafe { st.r.is_null() },
        "the decoy parked (its drive step ran), but outside the poll set"
    );
}

/// THE POSITIVE PIN: an `AsyncFrame { host: true }` row named `plain`
/// joins the poll set — no `#` anywhere in the name, the KIND is the
/// classifier.
#[test]
fn an_async_frame_row_named_plain_joins_the_poll_set() {
    let (mut vm, frame, _) = parked_machine("plain", |i| TyKind::AsyncFrame {
        host: true,
        fields: frame_fields(i),
    });
    vm.launch(frame);
    assert_eq!(
        vm.run_until_idle(Wait::NonBlock).expect("clean run"),
        Idle::WouldBlock,
        "the plain-named frame parked and counts as host work"
    );
    assert_eq!(vm.pending_tasks(), 1, "the frame is the one pending lot");
}
