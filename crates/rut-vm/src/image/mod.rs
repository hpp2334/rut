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
    /// `type_repr[scope][local]` — the baked representation of the type
    /// `TypeId::pack(scope, local)` names (the id law: the machine nests
    /// by scope). A scope the program never mounted carries an empty
    /// vec — the load gate refuses any id into a hole, so a clean run
    /// never indexes one.
    pub(crate) type_repr: Vec<Vec<Repr>>,
    /// per-function indices of reference-typed registers — `do_ret` only
    /// needs to release these, so it skips the type-table lookup per slot
    pub(crate) ref_regs: Vec<Vec<u16>>,
    /// per-type indices of reference-typed fields, for fused construction —
    /// nested like `type_repr`: scope → local → field indices
    pub(crate) data_ref_fields: Vec<Vec<Vec<u16>>>,
    /// per-function dispatch tags for `rut-vm-threaded` (one per op)
    pub(crate) op_tags: Vec<Vec<u8>>,
    /// every `Future<T>` instantiation's `yield` slot — `drive` tries
    /// them in order off the receiver's vtable row
    pub(crate) future_yield_slots: Vec<u32>,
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
        // the cx struct is core's intrinsic `RunContext`; the compiled
        // type name may carry its module path
        let cx_ty: Option<TypeId> = find_row(&prog.types, |t| {
            matches!(t.kind, TyKind::Struct { .. }) && {
                let n = prog.interner.name(t.name);
                n == rut_ir::async_frame::RUN_CONTEXT_TYPE
                    || n.rsplit("::").next() == Some(rut_ir::async_frame::RUN_CONTEXT_TYPE)
            }
        });
        // the struct layout is engine law: `RunContext` carries its `h`
        // frame token in field 0 (a struct user code cannot construct)
        if let Some(ct) = cx_ty {
            if !matches!(prog.types.kind(ct), TyKind::Struct { fields } if !fields.is_empty()) {
                return Err(ImageError::Shape(
                    "the core `RunContext` struct must carry its `h` opaque field".to_string(),
                ));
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
            future_yield_slots,
            cx_ty,
        })
    }

    /// A type is reference-represented unless it is the untyped sentinel
    /// or its baked repr is scalar.
    pub(crate) fn is_ref(&self, ty: TypeId) -> bool {
        ty != HOST_BOX_TID
            && self.type_repr[ty.scope_id() as usize][ty.local_id() as usize].is_ref()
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
/// finds the machine mints from spellings (the `RunContext` cx, the
/// reflect pair) without a flat view.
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
