//! The engine surface's native rows — the host half of the intrinsic
//! lowering table, registered under the `builtin` scope.
//!
//! The `builtin` package declares the surface as `intrinsic` items
//! (`rut/builtin/src/*.rut`); the bodies live HERE, in the VM:
//! [`HostRegistry::new`](super::host::HostRegistry) seeds the rows, so an
//! embedder never registers them, and `verify_against` treats the `builtin`
//! scope as pre-bound.
//!
//! The payloads are the opaque boxes the hidden slot carries:
//! [`TraceBox`](super::native::trace::TraceBox) (the raw frame walk),
//! [`WeakBox`](crate::heap::WeakBox) (a weak side cell), [`DisposeBox`]
//! (a drain token). The async lane's `FrameBox` (`Future`'s slot) and
//! `CtxBox` (`RunContext`'s slot) are the store's RUT-value boxes over
//! the frame slot: `Vm::mint_future` seals the frame under its type, the
//! cx rows recover it. `panic` and the codec family are intrinsic fns
//! lowered by the compiler, never rows here.
use super::*;
use crate::heap::Opaque;
use crate::interp::native::trace::{self, TraceBox};
use rut_core::async_frame::{CANCELLED_FIELD, STATE_FIELD};

/// The package's registration scope — the manifest name.
pub(crate) const SCOPE: &str = rut_core::sym::ENGINE_PKG;

/// The disposal drain's opaque token: one per `[disposal]` call. The
/// struct carries no public members; the token exists so the context can
/// grow without touching the `[disposal]` member signature.
pub(crate) struct DisposeBox;

/// The `capture_stacktrace` row: one raw frame walk sealed in a
/// `TraceBox`.
fn capture_row(vm: &mut Vm) -> Result<OpaqueRef, Trap> {
    let frames = trace::capture(vm);
    let b = Opaque::alloc(vm, TraceBox { frames })?;
    Ok(b.handle().clone())
}

fn trace_len_row(_vm: &mut Vm, t: Opaque<TraceBox>) -> Result<i32, Trap> {
    t.with(trace::len)
}

fn trace_name_row(vm: &mut Vm, t: Opaque<TraceBox>, i: i32) -> Result<String, Trap> {
    t.with(|tb| trace::name(vm, tb, i))?
}

fn trace_line_row(vm: &mut Vm, t: Opaque<TraceBox>, i: i32) -> Result<i32, Trap> {
    t.with(|tb| trace::line(vm, tb, i))?
}

fn trace_col_row(vm: &mut Vm, t: Opaque<TraceBox>, i: i32) -> Result<i32, Trap> {
    t.with(|tb| trace::col(vm, tb, i))?
}

fn trace_render_row(vm: &mut Vm, t: Opaque<TraceBox>) -> Result<String, Trap> {
    t.with(|tb| trace::render(vm, tb))
}

/// `weak_new(v)` — mint the weak side cell over v's referent. `v` is the
/// erasure box the intrinsic lowering minted over the argument; a primitive referent
/// traps ("weak needs a reference type" — `Weak<i32>` compiles and dies
/// here, the no-bound contract), a nil referent traps ("weak on nil").
fn weak_new_row(vm: &mut Vm, v: OpaqueRef) -> Result<OpaqueRef, Trap> {
    let (referent, val_ty) = vm.opaque_rut_value(Slot { r: v.ptr() }).ok_or_else(|| {
        Trap::new(
            TrapKind::Invalid,
            "weak_new: the box holds no rut value — `Weak::new` seals its argument",
        )
    })?;
    if unsafe { referent.r.is_null() } {
        return Err(Trap::new(TrapKind::NilDeref, "weak on nil"));
    }
    if !vm.prog.types.repr_of(val_ty).is_ref() {
        return Err(Trap::new(TrapKind::Invalid, "weak needs a reference type"));
    }
    let boxed = vm.heap.alloc_weak_box(referent, val_ty)?;
    Ok(vm.heap.opaque_handle_take(unsafe { boxed.r }))
}

/// `weak_upgrade(w)` — the live referent sealed in a fresh `?opaque`
/// box, or the flat nil once the referent died (a true nil, never a box
/// containing nil). Repeat upgrades are stable.
fn weak_upgrade_row(vm: &mut Vm, w: OpaqueRef) -> Result<Option<OpaqueRef>, Trap> {
    let boxed = Slot { r: w.ptr() };
    let (referent, val_ty) = {
        let payload = vm.heap.weak_payload(boxed).ok_or_else(|| {
            Trap::new(
                TrapKind::Invalid,
                "weak_upgrade: the box is not a weak side cell",
            )
        })?;
        (payload.referent.get(), payload.val_ty)
    };
    if unsafe { referent.r.is_null() } {
        return Ok(None);
    }
    vm.retain(referent);
    Ok(Some(
        vm.seal_opaque(referent, val_ty)
            // the recover-box mint failed — give the retain back
            .inspect_err(|_| vm.release(referent))?,
    ))
}

/// The cx token's frame: the RunContext's hidden slot seals the async
/// frame under the frame type.
fn cx_frame(cx: &OpaqueRef, vm: &Vm) -> Result<Slot, Trap> {
    vm.opaque_rut_value(Slot { r: cx.ptr() })
        .map(|(frame, _ty)| frame)
        .ok_or_else(|| {
            Trap::new(
                TrapKind::Invalid,
                "RunContext: the cx box holds no frame token",
            )
        })
}

/// `run_checkpoint(cx)` — the frame's resume state as the protocol's
/// opaque u32 (the engine's `checkpoint` token, as the inline lowering
/// spelled it).
fn run_checkpoint_row(vm: &mut Vm, cx: OpaqueRef) -> Result<u32, Trap> {
    let frame = cx_frame(&cx, vm)?;
    let state = vm
        .record_field(frame, STATE_FIELD as usize)
        .ok_or_else(|| {
            Trap::new(
                TrapKind::Invalid,
                "RunContext: the frame token is not a frame record",
            )
        })?;
    Ok(unsafe { state.i } as u32)
}

/// `run_cancelled(cx)` — the task's abort flag, read off the frame.
fn run_cancelled_row(vm: &mut Vm, cx: OpaqueRef) -> Result<bool, Trap> {
    let frame = cx_frame(&cx, vm)?;
    let flag = vm
        .record_field(frame, CANCELLED_FIELD as usize)
        .ok_or_else(|| {
            Trap::new(
                TrapKind::Invalid,
                "RunContext: the frame token is not a frame record",
            )
        })?;
    Ok(flag.as_bool())
}

/// `disposal_context()` — one drain token.
fn disposal_context_row(vm: &mut Vm) -> Result<OpaqueRef, Trap> {
    let b = Opaque::alloc(vm, DisposeBox)?;
    Ok(b.handle().clone())
}

/// Build the engine's built-in host package. [`HostRegistry::new`] seeds
/// it; no embedder installs it.
pub(crate) fn pkg() -> HostPkg {
    let mut pkg = HostPkg::new(SCOPE);
    crate::pkg_fn!(pkg, "capture_stacktrace", () -> OpaqueRef, capture_row);
    crate::pkg_fn!(pkg, "trace_len", (Opaque<TraceBox>,) -> i32, trace_len_row);
    crate::pkg_fn!(
        pkg,
        "trace_name",
        (Opaque<TraceBox>, i32) -> String,
        trace_name_row
    );
    crate::pkg_fn!(
        pkg,
        "trace_line",
        (Opaque<TraceBox>, i32) -> i32,
        trace_line_row
    );
    crate::pkg_fn!(
        pkg,
        "trace_col",
        (Opaque<TraceBox>, i32) -> i32,
        trace_col_row
    );
    crate::pkg_fn!(
        pkg,
        "trace_render",
        (Opaque<TraceBox>,) -> String,
        trace_render_row
    );
    crate::pkg_fn!(pkg, "weak_new", (OpaqueRef,) -> OpaqueRef, weak_new_row);
    crate::pkg_fn!(
        pkg,
        "weak_upgrade",
        (OpaqueRef,) -> Option<OpaqueRef>,
        weak_upgrade_row
    );
    crate::pkg_fn!(
        pkg,
        "run_checkpoint",
        (OpaqueRef,) -> u32,
        run_checkpoint_row
    );
    crate::pkg_fn!(
        pkg,
        "run_cancelled",
        (OpaqueRef,) -> bool,
        run_cancelled_row
    );
    crate::pkg_fn!(
        pkg,
        "disposal_context",
        () -> OpaqueRef,
        disposal_context_row
    );
    // the reflect rows: `core::reflect`'s doors over the linked
    // program's own tables (no second table — the rows read
    // types/interner/type_name/type_impls/ifaces/vtables and the heap)
    super::reflect::rows(&mut pkg);
    pkg.build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interp::{ExpectedHostFns, HostRegistry, Limits, Vm};
    use rut_core::binary::Program;
    use rut_core::sym::Interner;
    use rut_core::types::{
        FieldInfo, FieldVis, RutType, TyKind, TypeTable, TY_BOOL, TY_NIL, TY_OPAQUE, TY_STR, TY_U32,
    };
    use std::rc::Rc;

    /// A program carrying one engine frame type and the builtin
    /// `Future<i32>` struct row — the two shapes the mint/unbox lane
    /// trades in.
    fn future_vm() -> (Vm, u32, u32) {
        let mut interner = Interner::new();
        let mut types = TypeTable::boot();
        let state = interner.intern("state");
        let cancelled = interner.intern("cancelled");
        let awaiter = interner.intern("awaiter");
        let pending = interner.intern("pending");
        let answer = interner.intern("answer");
        let h = interner.intern("h");
        let frame_name = interner.intern(rut_core::async_frame::FRAME_PREFIX);
        let frame_ty = types.intern(RutType {
            name: frame_name,
            kind: TyKind::Data {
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
            kind: TyKind::Data {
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
        let vm = Vm::new(Rc::new(prog), &Limits::default(), HostRegistry::new()).unwrap();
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
        assert_eq!(vm.heap.arena_store().live(), 0, "no box survives");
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
        let s = vm.heap.alloc_str("node".into()).unwrap();
        let boxed = vm.heap.alloc_opaque(s, TY_STR).unwrap();
        let v = vm.heap.opaque_handle_take(unsafe { boxed.r });
        let w = weak_new_row(&mut vm, v).expect("a reference referent is legal");
        // the temporary seal dies with the call: the only reference the
        // weak observed was that box's, so the referent is dead already
        assert!(weak_upgrade_row(&mut vm, w).unwrap().is_none());
    }

    /// `Weak<i32>` compiles and traps at runtime — the no-bound contract.
    #[test]
    fn a_weak_over_a_primitive_traps() {
        let (mut vm, _, _) = future_vm();
        let boxed = vm
            .heap
            .alloc_opaque(Slot::int(3), rut_core::types::TY_I32)
            .unwrap();
        let v = vm.heap.opaque_handle_take(unsafe { boxed.r });
        let err = weak_new_row(&mut vm, v).unwrap_err();
        assert_eq!(err.msg, "weak needs a reference type");
    }
}
