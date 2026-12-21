//! The finish pass: the machine's four tables computed from the rest
//! of the record in one linear sweep. [`Program::finish`] is the one
//! door; `Linker::link` is its one production caller — the linked
//! program is the executable artifact.

use crate::id::ScopeId;
use crate::ops::tag_of;
use crate::types::{Block, TyKind, TypeId, HOST_BOX_TID};

use super::Program;

impl Program {
    /// Fill the machine's tables from the rest of the record: the baked
    /// representation of every type row, each function's reference-typed
    /// registers, each record type's reference-typed fields, and each
    /// function's dispatch tags. `Linker::link` is the one production
    /// caller — the linked program is the executable artifact. Checks
    /// nothing; idempotent.
    pub fn finish(&mut self) {
        let Self {
            types,
            funcs,
            type_repr,
            ref_regs,
            data_ref_fields,
            op_tags,
            ..
        } = self;
        *type_repr = types
            .blocks
            .iter()
            .enumerate()
            .map(|(s, b)| per_scope_rows(s as ScopeId, b, |id| types.repr_of(id)))
            .collect();
        *ref_regs = funcs
            .iter()
            .map(|f| {
                f.regs
                    .iter()
                    .enumerate()
                    .filter(|(_, &ty)| types.is_ref(ty))
                    .map(|(i, _)| i as u16)
                    .collect()
            })
            .collect();
        *data_ref_fields = types
            .blocks
            .iter()
            .enumerate()
            .map(|(s, b)| {
                per_scope_rows(s as ScopeId, b, |id| match types.kind(id) {
                    // record cells: a frame is a record cell — its ref
                    // fields release exactly like a struct's
                    TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => fields
                        .iter()
                        .enumerate()
                        .filter(|(_, fd)| types.repr_of(fd.ty).is_ref())
                        .map(|(i, _)| i as u16)
                        .collect(),
                    // `?T`: a one-slot nullable box retains its payload
                    TyKind::Opt { elem } if types.repr_of(*elem).is_ref() => vec![0],
                    _ => Vec::new(),
                })
            })
            .collect();
        *op_tags = funcs
            .iter()
            .map(|f| f.code.iter().map(tag_of).collect())
            .collect();
    }

    /// A type is reference-represented unless it is the untyped sentinel
    /// or its baked representation is scalar. Indexes the baked table —
    /// the compiler guarantees the id names a mounted row.
    pub fn is_ref(&self, ty: TypeId) -> bool {
        ty != HOST_BOX_TID
            && self.type_repr[ty.scope_id() as usize][ty.local_id() as usize].is_ref()
    }
}

/// One scope's block walked into per-row values, the hole spelling the
/// empty vec — the shape every per-scope machine table builds with
/// (the id law: the machine nests by scope, never a flat index).
fn per_scope_rows<R>(scope: ScopeId, block: &Option<Block>, row: impl Fn(TypeId) -> R) -> Vec<R> {
    let Some(b) = block else {
        return Vec::new();
    };
    (0..b.rows.len() as u32)
        .map(|l| row(TypeId::pack(scope, l)))
        .collect()
}
