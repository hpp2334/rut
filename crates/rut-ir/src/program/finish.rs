//! The finish pass: the machine's four tables computed from the rest
//! of the record in one linear sweep. [`Program::finish`] is the one
//! door; the walk's finish is its one production caller — the walk's
//! answer is the executable artifact.

use crate::ops::tag_of;
use crate::types::{TyKind, TypeId};

use super::{Func, Program};

impl Program {
    /// Fill the machine's tables from the rest of the record: the baked
    /// representation of every type row, each function's reference-typed
    /// registers, each record type's reference-typed fields, and each
    /// function's dispatch tags. The Linker's `Program::finish`
    /// is the one production caller — its answer is the executable
    /// artifact. Checks nothing; idempotent.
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
        *type_repr = (0..types.rows.len() as u32)
            .map(|i| types.repr_of(TypeId::from_bits(i)))
            .collect();
        *ref_regs = funcs
            .iter()
            .map(|f| match f {
                Func::Rut(f) => f
                    .regs
                    .iter()
                    .enumerate()
                    .filter(|(_, &ty)| types.is_ref(ty))
                    .map(|(i, _)| i as u16)
                    .collect(),
                Func::Host(_) => Vec::new(),
            })
            .collect();
        *data_ref_fields = (0..types.rows.len() as u32)
            .map(|i| {
                let id = TypeId::from_bits(i);
                match types.kind(id) {
                    // record cells
                    TyKind::Struct { fields } => fields
                        .iter()
                        .enumerate()
                        .filter(|(_, fd)| types.repr_of(fd.ty).is_ref())
                        .map(|(i, _)| i as u16)
                        .collect(),
                    // `?T`: a one-slot nullable box retains its payload
                    TyKind::Opt { elem } if types.repr_of(*elem).is_ref() => vec![0],
                    _ => Vec::new(),
                }
            })
            .collect();
        *op_tags = funcs
            .iter()
            .map(|f| match f {
                Func::Rut(f) => f.code.iter().map(tag_of).collect(),
                Func::Host(_) => Vec::new(),
            })
            .collect();
    }

    /// A type is reference-represented unless its baked representation
    /// is scalar. Indexes the baked table — the compiler guarantees the
    /// id names a row.
    pub fn is_ref(&self, ty: TypeId) -> bool {
        self.type_repr[ty.as_bits() as usize].is_ref()
    }
}
