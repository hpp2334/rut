//! The kind law's poll-lane pins: a parked future joins the host poll
//! set by its `TyKind::AsyncFrame { host: true }` ROW, never by its
//! name. The inverse pin parks a `Struct` row NAMED `#hframe@decoy` —
//! the reserved prefix no longer classifies; the positive pin parks an
//! `AsyncFrame { host: true }` row named `plain` — no `#` at all, and
//! the kind still classifies. (The host frame layout is the
//! `ensure_host_async` mint spelled by hand; the wrapper is a bare
//! `Ret` — a drive step leaves the state armed, so the frame parks.)
use crate::engine::{Idle, Wait};
use crate::heap::Slot;
use crate::host::registry::HostRegistry;
use crate::testing::boot;
use rut_ir::async_frame as af;
use rut_ir::ops::Op;
use rut_ir::program::{FuncCode, IfaceDesc, IfaceMethod, Program};
use rut_ir::types::{FieldInfo, FieldVis, RutType, TyKind, TypeId, TY_BOOL, TY_I64, TY_OPAQUE};

/// The host frame's five fixed fields (state, cancelled, awaiter,
/// pending, answer) — the `ensure_host_async` layout, spelled through
/// the machine's own interner.
fn frame_fields(interner: &mut rut_ir::Interner) -> Vec<FieldInfo> {
    ["state", "cancelled", "awaiter", "pending", "answer"]
        .iter()
        .map(|n| FieldInfo {
            name: interner.intern(n),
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
    name: &str,
    kind: impl FnOnce(&mut rut_ir::Interner) -> TyKind,
) -> (crate::engine::Vm, Slot, TypeId) {
    let mut interner = rut_ir::Interner::default();
    let s_future = interner.intern("Future<i64>");
    let s_yield = interner.intern("yield");
    let s_frame = interner.intern(name);
    let s_wrap = interner.intern("kind_pin__yield.wrap");
    let kind = kind(&mut interner);

    // the own block is scope 1 (the id law: a hand-built unit interns
    // into ITS block, never into the boot block)
    let mut types = rut_ir::types::TypeTable::new_module(1);
    let frame_ty = types.intern(RutType {
        name: s_frame,
        kind,
    });
    let n_types = types.blocks.len();

    let wrap = FuncCode {
        name: s_wrap,
        regs: vec![frame_ty],
        params: vec![frame_ty],
        ret: rut_ir::types::TY_NIL,
        n_captures: 0,
        argv: vec![],
        labels: vec![],
        code: vec![Op::Ret { val: None }],
        spans: vec![],
        pos: vec![],
        host_id: None,
    };
    let prog = Program {
        name: "kind_pin".into(),
        scope: 0,
        interner,
        exports: Default::default(),
        types,
        ifaces: vec![IfaceDesc {
            name: s_future,
            methods: vec![IfaceMethod {
                name: s_yield,
                params: vec![frame_ty],
                ret: rut_ir::types::TY_NIL,
                is_async: false,
            }],
        }],
        iface_slots: vec![(0, 0)],
        type_impls: Vec::new(),
        // the vtable, per scope (the id law): scope 1's row spells the
        // `Future::yield` slot for the frame's type
        vtables: {
            let mut v: Vec<Vec<Vec<Option<u32>>>> = vec![Vec::new(); n_types];
            let l = frame_ty.local_id() as usize;
            let rows = &mut v[1];
            rows.resize(l + 1, Vec::new());
            rows[l] = vec![Some(0)];
            v
        },
        disposal_impls: Vec::new(),
        async_rows: Vec::new(),
        // the registry rows the drive lane reads (the registry law):
        // the one minted row's `Future::yield` slot — `iface_slots`
        // spells ONE slot (the `Future<i64>` iface's `yield`), and the
        // vtable row carries its fill at it. BOTH pins' frames drive
        // through this entry — the poll-set pin is the KIND law
        // (`note_host_park` reads `TyKind::AsyncFrame { host }`), so
        // the decoy's Struct row still never joins the poll set.
        frame_yield_slots: vec![(frame_ty, 0)],
        consts: vec![],
        funcs: vec![wrap],
        entry_points: vec![],
        inst_types: vec![],
        inst_fns: vec![],
        templates: vec![],
        template_stubs: vec![],
        template_first_fid: 0,
        template_end_fid: 0,
    };
    let vm = boot(prog, HostRegistry::new());
    let frame = vm
        .alloc_zeroed_record(frame_ty, 5)
        .expect("the frame record");
    // the armed state box: the drive's park probe reads field 0
    let state = vm
        .heap
        .alloc_opaque(Slot::int(0), TY_OPAQUE)
        .expect("the state box");
    vm.set_record_field(frame, af::STATE_FIELD as usize, state);
    vm.release(state);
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
    assert!(
        vm.first_host_pending().is_none(),
        "the name does not classify: a Struct row named `#hframe@…` never joins the poll set"
    );
    let st = vm
        .record_field(frame, af::STATE_FIELD as usize)
        .expect("the state lane");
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
    let pending = vm.first_host_pending();
    assert!(
        pending.is_some(),
        "the kind classifies regardless of name: `plain` sits in the poll set"
    );
    assert!(
        pending.is_some_and(|s| Slot::same_ref(s, frame)),
        "the parked frame itself is the poll-set entry"
    );
}
