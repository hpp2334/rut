//! Ring 1: the executable image. It turns a `Program` into the
//! precomputed tables the engine runs on — and it owns the load gate.
//!
//! [`Image::build`] verifies the program first ([`verify`]), so no image
//! and therefore no [`Vm`](crate::engine::Vm) ever exists over an
//! unverified `Program`; the precompute below is the same mechanical
//! translation the engine used to do at boot. Ring 1 names the program
//! and the type table, never the machine.

use rut_core::binary::Program;
use rut_core::types::{Repr, TyKind, TypeId};

mod verify;

pub(crate) use verify::spelling_same;

/// Why an [`Image`] was refused: the load gate rejected the program
/// (a structural defect — `Verify`), or the program's shape cannot back
/// the engine's baked layout (`Shape`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ImageError {
    Verify(String),
    Shape(String),
}

/// The precomputed executable image: type representations, the per-function
/// and per-type reference scans, the threaded dispatch tags, the async
/// lane's scans, and the engine-minted `RunContext` type.
pub(crate) struct Image {
    /// `type_repr[t]` — the baked representation of type `t`
    pub(crate) type_repr: Vec<Repr>,
    /// per-function indices of reference-typed registers — `do_ret` only
    /// needs to release these, so it skips the type-table lookup per slot
    pub(crate) ref_regs: Vec<Vec<u16>>,
    /// per-type indices of reference-typed fields, for fused construction
    pub(crate) data_ref_fields: Vec<Vec<u16>>,
    /// per-function dispatch tags for `rut-vm-threaded` (one per op)
    pub(crate) op_tags: Vec<Vec<u8>>,
    /// every `Future<T>` instantiation's `yield` slot — `drive` tries
    /// them in order off the receiver's vtable row
    pub(crate) future_yield_slots: Vec<u32>,
    /// the host future lane: the minted `#hframe@` frame types (the boot
    /// scan finds them by their reserved prefix)
    pub(crate) host_frames: Vec<u32>,
    /// the engine-minted cx record type (found by name; None when the
    /// program never mentions async)
    pub(crate) cx_ty: Option<TypeId>,
}

impl Image {
    /// The load door: verify, then precompute. A refusal is the gate's
    /// verdict (`ImageError::Verify`) or an unbackable shape
    /// (`ImageError::Shape`).
    pub(crate) fn build(prog: &Program) -> Result<Image, ImageError> {
        verify::verify(prog).map_err(ImageError::Verify)?;
        let type_repr: Vec<Repr> = prog
            .types
            .types
            .iter()
            .map(|t| match &t.kind {
                TyKind::Prim(p) => Repr::Prim(*p),
                TyKind::Nil | TyKind::Fn { .. } => Repr::Any,
                _ => Repr::Ref,
            })
            .collect();
        let ref_regs: Vec<Vec<u16>> = prog
            .funcs
            .iter()
            .map(|f| {
                f.regs
                    .iter()
                    .enumerate()
                    .filter(|(_, &ty)| prog.types.is_ref(ty))
                    .map(|(i, _)| i as u16)
                    .collect()
            })
            .collect();
        let data_ref_fields: Vec<Vec<u16>> = prog
            .types
            .types
            .iter()
            .map(|t| match &t.kind {
                TyKind::Data { fields } => fields
                    .iter()
                    .enumerate()
                    .filter(|(_, fd)| prog.types.repr_of(fd.ty).is_ref())
                    .map(|(i, _)| i as u16)
                    .collect(),
                // `?T`: a one-slot nullable box retains its payload
                TyKind::Opt { elem } => {
                    if prog.types.repr_of(*elem).is_ref() {
                        vec![0]
                    } else {
                        Vec::new()
                    }
                }
                _ => Vec::new(),
            })
            .collect();
        // precompute the threaded dispatch tags (one per op)
        let op_tags: Vec<Vec<u8>> = prog
            .funcs
            .iter()
            .map(|f| f.code.iter().map(rut_vm_threaded::tag_of).collect())
            .collect();
        // the async driving loop's boot scan: every trait
        // named `Future<..>` contributes its `yield` slot, and the cx
        // record is the `RunContext`-named Data type — both minted by
        // the compiler; programs without async scan to empty
        let mut future_yield_slots: Vec<u32> = Vec::new();
        for (tid, t) in prog.ifaces.iter().enumerate() {
            if prog.interner.name(t.name).starts_with("Future<") {
                if let Some(slot) = prog
                    .iface_slots
                    .iter()
                    .position(|&(tr, m)| tr == tid as u32 && m == 0)
                {
                    future_yield_slots.push(slot as u32);
                }
            }
        }
        // `Future<T>` is the intrinsic core struct now, not an iface row:
        // the weave still fills a designated vtable slot on each FRAME type
        // (`#frame@…`, `#hframe@…`, the engine mints). Collect every
        // filled slot on a frame-named row — a frame's vtable carries
        // exactly its `yield` fill.
        for (tid, t) in prog.types.types.iter().enumerate() {
            let name = prog.interner.name(t.name);
            let frame = name.starts_with(rut_core::async_frame::FRAME_PREFIX)
                || name.starts_with(rut_core::async_frame::HOST_FRAME_PREFIX);
            if !frame {
                continue;
            }
            if let Some(row) = prog.vtables.get(tid) {
                for (slot, ent) in row.iter().enumerate() {
                    if ent.is_some() && !future_yield_slots.contains(&(slot as u32)) {
                        future_yield_slots.push(slot as u32);
                    }
                }
            }
        }
        // the cx struct is core's intrinsic `RunContext`; the compiled
        // type name may carry its module path
        let cx_ty: Option<TypeId> = prog
            .types
            .types
            .iter()
            .enumerate()
            .find(|(_, t)| {
                matches!(t.kind, TyKind::Data { .. }) && {
                    let n = prog.interner.name(t.name);
                    n == rut_core::async_frame::RUN_CONTEXT_TYPE
                        || n.rsplit("::").next() == Some(rut_core::async_frame::RUN_CONTEXT_TYPE)
                }
            })
            .map(|(i, _)| i as TypeId);
        // the struct layout is engine law: `RunContext` carries its `h`
        // frame token in field 0 (a struct user code cannot construct)
        if let Some(ct) = cx_ty {
            if !matches!(prog.types.kind(ct), TyKind::Data { fields } if !fields.is_empty()) {
                return Err(ImageError::Shape(
                    "the core `RunContext` struct must carry its `h` opaque field".to_string(),
                ));
            }
        }
        // the host future lane (phase 4): the minted `#hframe@` frame
        // types — reserved prefix, so the name IS the marker (no
        // program-side wire field; VERSION untouched)
        let host_frames: Vec<u32> = prog
            .types
            .types
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                prog.interner
                    .name(t.name)
                    .starts_with(rut_core::async_frame::HOST_FRAME_PREFIX)
            })
            .map(|(i, _)| i as u32)
            .collect();
        Ok(Image {
            type_repr,
            ref_regs,
            data_ref_fields,
            op_tags,
            future_yield_slots,
            host_frames,
            cx_ty,
        })
    }

    /// A type is reference-represented unless it is the untyped sentinel
    /// or its baked repr is scalar.
    pub(crate) fn is_ref(&self, ty: TypeId) -> bool {
        ty != u32::MAX && self.type_repr[ty as usize].is_ref()
    }
}
