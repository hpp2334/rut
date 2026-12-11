//! The engine surface's native rows — the host half of the intrinsic
//! lowering table, registered under the `builtin` scope.
//!
//! The `builtin` package declares the surface as `intrinsic` items
//! (`rut/builtin/src/*.rut`); the bodies live HERE, in the VM:
//! [`HostRegistry::new`](crate::host::registry::HostRegistry::new) seeds the
//! rows, so an embedder never registers them, and `verify_against` treats the
//! `builtin` scope as pre-bound.
//!
//! The payloads are the opaque boxes the hidden slot carries:
//! [`TraceBox`](crate::engine::trace::TraceBox) (the raw frame walk),
//! [`WeakBox`](crate::heap::WeakBox) (a weak side cell), [`DisposeBox`]
//! (a drain token). The async lane's `FrameBox` (`Future`'s slot) and
//! `CtxBox` (`RunContext`'s slot) are the store's RUT-value boxes over
//! the frame slot: `Vm::mint_future` seals the frame under its type, the
//! cx rows recover it. `panic` and the codec family are intrinsic fns
//! lowered by the compiler, never rows here.

use rut_core::async_frame::{CANCELLED_FIELD, STATE_FIELD};

use crate::engine::disposal::DisposeBox;
use crate::engine::trace::{self, TraceBox};
use crate::engine::Vm;
use crate::heap::{OpaqueRef, Slot, Trap, TrapKind};
use crate::host::pkg::HostPkg;
use crate::host::Opaque;

/// The package's registration scope — the manifest name.
pub(crate) const SCOPE: &str = rut_core::sym::ENGINE_PKG;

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
pub(crate) fn weak_new_row(vm: &mut Vm, v: OpaqueRef) -> Result<OpaqueRef, Trap> {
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
pub(crate) fn weak_upgrade_row(vm: &mut Vm, w: OpaqueRef) -> Result<Option<OpaqueRef>, Trap> {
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
    crate::host::reflect::rows(&mut pkg);
    pkg.build()
}
