//! Ring 1: the executable image. It turns a `Program` into the
//! precomputed tables the engine runs on — and it owns the load gate.
//!
//! [`Image::build`] verifies the program first ([`verify`]), so no image
//! and therefore no [`Vm`](crate::engine::Vm) ever exists over an
//! unverified `Program`; the precompute below is the same mechanical
//! translation the engine used to do at boot. Ring 1 names the program
//! and the type table, never the machine.

use rut_ir::id::ScopeId;
use rut_ir::program::Program;
use rut_ir::types::{Repr, RutType, TyKind, TypeId, HOST_BOX_TID};

pub(crate) mod verify;

pub(crate) use verify::spelling_same;

/// Why an [`Image`] was refused: the load gate rejected the program
/// (a structural defect — `Verify`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageError {
    Verify(String),
}

/// The precomputed executable image: type representations, the per-function
/// and per-type reference scans, the threaded dispatch tags, and the async
/// lane's yield-slot table.
pub struct Image {
    /// `type_repr[scope][local]` — the baked representation of the type
    /// `TypeId::pack(scope, local)` names (the id law: the machine nests
    /// by scope). A scope the program never mounted carries an empty
    /// vec — the load gate refuses any id into a hole, so a clean run
    /// never indexes one.
    type_repr: Vec<Vec<Repr>>,
    /// per-function indices of reference-typed registers — `do_ret` only
    /// needs to release these, so it skips the type-table lookup per slot
    ref_regs: Vec<Vec<u16>>,
    /// per-type indices of reference-typed fields, for fused construction —
    /// nested like `type_repr`: scope → local → field indices
    data_ref_fields: Vec<Vec<Vec<u16>>>,
    /// per-function dispatch tags for `rut-vm-threaded` (one per op)
    op_tags: Vec<Vec<u8>>,
    /// `yield_slot[scope][local]` — the frame type's `Future::yield`
    /// slot (the compiler's `frame_yield_slots` rows, precomputed);
    /// `None` when the type is not a drivable frame
    yield_slot: Vec<Vec<Option<u32>>>,
}

impl Image {
    /// The load door: verify, then precompute. A refusal is the gate's
    /// verdict (`ImageError::Verify`).
    pub fn build(prog: &Program) -> Result<Image, ImageError> {
        verify::verify(prog).map_err(ImageError::Verify)?;
        // the table is scope blocks (the id law) — the machine's
        // per-scope tables iterate the very blocks, holes empty (the
        // gate above refused every id into one)
        let type_repr: Vec<Vec<Repr>> = prog
            .types
            .blocks
            .iter()
            .enumerate()
            .map(|(s, b)| per_scope_rows(s as ScopeId, b, |id| prog.types.repr_of(id)))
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
        let data_ref_fields: Vec<Vec<Vec<u16>>> = prog
            .types
            .blocks
            .iter()
            .enumerate()
            .map(|(s, b)| {
                per_scope_rows(s as ScopeId, b, |id| match prog.types.kind(id) {
                    // record cells: a frame is a record cell — its ref
                    // fields release exactly like a struct's
                    TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => fields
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
            })
            .collect();
        // precompute the threaded dispatch tags (one per op)
        let op_tags: Vec<Vec<u8>> = prog
            .funcs
            .iter()
            .map(|f| f.code.iter().map(rut_vm_threaded::tag_of).collect())
            .collect();
        // the driving loop's yield slots: the compiler's
        // `frame_yield_slots` rows (the registry law — one per frame
        // type), laid per scope like `type_repr` and read O(1) by
        // `drive`; `None` where the type is not a drivable frame. The
        // template window's inert placeholder rows record harmlessly —
        // their vtable rows are empty post-link, and nothing drives
        // them.
        let mut yield_slot: Vec<Vec<Option<u32>>> = prog
            .types
            .blocks
            .iter()
            .enumerate()
            .map(|(s, b)| per_scope_rows(s as ScopeId, b, |_| None))
            .collect();
        for &(ty, slot) in &prog.frame_yield_slots {
            if let Some(row) = yield_slot
                .get_mut(ty.scope_id() as usize)
                .and_then(|rows| rows.get_mut(ty.local_id() as usize))
            {
                *row = Some(slot);
            }
        }
        // the host-poll lane needs no scan: a frame's `host` flag rides
        // its `TyKind::AsyncFrame` row, and `drive` reads the kind
        // directly (the kind law — the name never classified).
        Ok(Image {
            type_repr,
            ref_regs,
            data_ref_fields,
            op_tags,
            yield_slot,
        })
    }

    /// A type is reference-represented unless it is the untyped sentinel
    /// or its baked repr is scalar.
    pub(crate) fn is_ref(&self, ty: TypeId) -> bool {
        ty != HOST_BOX_TID
            && self.type_repr[ty.scope_id() as usize][ty.local_id() as usize].is_ref()
    }

    /// The missing-row-safe `is_ref` predicate for the host join: a
    /// degenerate program (ret id missing from the table) reads Any,
    /// never a panic.
    pub(crate) fn ret_is_ref(&self, ty: TypeId) -> bool {
        ty != HOST_BOX_TID
            && self
                .type_repr
                .get(ty.scope_id() as usize)
                .and_then(|b| b.get(ty.local_id() as usize))
                .copied()
                .unwrap_or(Repr::Any)
                .is_ref()
    }

    pub(crate) fn ref_regs(&self, func: u32) -> &[u16] {
        &self.ref_regs[func as usize]
    }

    pub(crate) fn data_ref_fields(&self, ty: TypeId) -> &[u16] {
        &self.data_ref_fields[ty.scope_id() as usize][ty.local_id() as usize]
    }

    pub(crate) fn op_tags(&self, func: u32) -> &[u8] {
        &self.op_tags[func as usize]
    }

    pub(crate) fn yield_slot(&self, ty: TypeId) -> Option<u32> {
        self.yield_slot
            .get(ty.scope_id() as usize)
            .and_then(|rows| rows.get(ty.local_id() as usize))
            .copied()
            .flatten()
    }
}

/// One scope's block walked into per-row values, the hole spelling the
/// empty vec — the shape every per-scope machine table builds with
/// (the id law: the machine nests by scope, never a flat index).
fn per_scope_rows<R>(
    scope: ScopeId,
    block: &Option<rut_ir::types::Block>,
    row: impl Fn(TypeId) -> R,
) -> Vec<R> {
    let Some(b) = block else {
        return Vec::new();
    };
    (0..b.rows.len() as u32)
        .map(|l| row(TypeId::pack(scope, l)))
        .collect()
}

/// The first mounted row matching `pred` — scope order, then local
/// order (the boot block first) — spelled as the packed id. The row
/// finds the machine mints from spellings (the core class rows —
/// `DisposalContext`, `Value` — and the reflect pair) without a flat
/// view.
pub(crate) fn find_row(
    types: &rut_ir::types::TypeTable,
    pred: impl Fn(&RutType) -> bool,
) -> Option<TypeId> {
    for (s, b) in types.blocks.iter().enumerate() {
        let Some(b) = b else { continue };
        if let Some(l) = b.rows.iter().position(&pred) {
            return Some(TypeId::pack(s as ScopeId, l as u32));
        }
    }
    None
}
