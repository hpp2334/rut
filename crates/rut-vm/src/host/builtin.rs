//! The engine surface's native rows — the host half of the intrinsic
//! lowering table. The `builtin` package declares the surface as
//! `intrinsic` items (`crates/rut-driver/builtin/src/*.rut`); the bodies
//! live HERE, in the VM, and the driver installs them under the dense
//! `HostBindingId`s its host plan assigned (`HostRegistry::install_engine`).
//!
//! The payloads are the opaque boxes the hidden slot carries:
//! [`TraceBox`](crate::engine::trace::TraceBox) (the raw frame walk) and
//! [`WeakBox`](crate::heap::WeakBox) (a weak side cell). `panic` and the
//! codec family are intrinsic fns lowered by the compiler, never rows here.

use crate::engine::trace::{self, TraceBox};
use crate::engine::Vm;
use crate::heap::{OpaqueRef, Slot, Trap, TrapKind};
use crate::host::pkg::HostPkg;
use crate::host::Opaque;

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
pub fn weak_new_row(vm: &mut Vm, v: OpaqueRef) -> Result<OpaqueRef, Trap> {
    let (referent, val_ty) = vm.opaque_rut_value(Slot { r: v.ptr() }).ok_or_else(|| {
        Trap::new(
            TrapKind::Invalid,
            "weak_new: the box holds no rut value — `Weak::new` seals its argument",
        )
    })?;
    if unsafe { referent.r.is_null() } {
        return Err(Trap::new(TrapKind::NilDeref, "weak on nil"));
    }
    if !vm.program().types.repr_of(val_ty).is_ref() {
        return Err(Trap::new(TrapKind::Invalid, "weak needs a reference type"));
    }
    let boxed = vm.heap().alloc_weak_box(referent, val_ty)?;
    Ok(vm.heap().opaque_handle_take(unsafe { boxed.r }))
}

/// `weak_upgrade(w)` — the live referent sealed in a fresh `?opaque`
/// box, or the flat nil once the referent died (a true nil, never a box
/// containing nil). Repeat upgrades are stable.
pub fn weak_upgrade_row(vm: &mut Vm, w: OpaqueRef) -> Result<Option<OpaqueRef>, Trap> {
    let boxed = Slot { r: w.ptr() };
    let (referent, val_ty) = {
        let payload = vm.heap().weak_payload(boxed).ok_or_else(|| {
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

/// Build the engine's built-in host package: the flat `builtin` rows at
/// `index.rut`. `HostRegistry::install_engine` installs them under the
/// driver-assigned binding ids; no embedder registers them.
pub(crate) fn pkg() -> HostPkg {
    let mut pkg = HostPkg::new(rut_ir::sym::ENGINE_PKG);
    crate::pkg_fn!(pkg, ("index.rut", "capture_stacktrace"), () -> OpaqueRef, capture_row);
    crate::pkg_fn!(pkg, ("index.rut", "trace_len"), (Opaque<TraceBox>,) -> i32, trace_len_row);
    crate::pkg_fn!(
        pkg,
        ("index.rut", "trace_name"),
        (Opaque<TraceBox>, i32) -> String,
        trace_name_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "trace_line"),
        (Opaque<TraceBox>, i32) -> i32,
        trace_line_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "trace_col"),
        (Opaque<TraceBox>, i32) -> i32,
        trace_col_row
    );
    crate::pkg_fn!(
        pkg,
        ("index.rut", "trace_render"),
        (Opaque<TraceBox>,) -> String,
        trace_render_row
    );
    crate::pkg_fn!(pkg, ("index.rut", "weak_new"), (OpaqueRef,) -> OpaqueRef, weak_new_row);
    crate::pkg_fn!(
        pkg,
        ("index.rut", "weak_upgrade"),
        (OpaqueRef,) -> Option<OpaqueRef>,
        weak_upgrade_row
    );
    // the reflect rows: `builtin::reflect`'s doors over the linked
    // program's own tables (no second table — the rows read
    // types/type_name/type_impls/ifaces/vtables and the heap)
    crate::host::reflect::rows(&mut pkg);
    pkg.build()
}
