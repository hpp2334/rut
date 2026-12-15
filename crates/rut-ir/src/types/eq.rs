//! The `==` law — how equality is defined for a type, one home. The
//! compiler asks [`TypeTable::eq_law_of`] for a bare compare and, for
//! every optional layer, for the optional compare; `OptCmp` bakes the
//! answer for one optional's payload ([`OptLaw`]).

use super::kind::TyKind;
use super::prim::PrimTy;
use super::table::TypeTable;
use crate::id::TypeId;

/// How `==` is defined for a type. Every type has a law.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EqLaw {
    /// value, at the primitive's width (IEEE 754 for floats)
    Prim(PrimTy),
    /// content — codepoints
    Str,
    /// content — octets
    Bytes,
    /// by reference — cell identity: two values are equal exactly when
    /// they name the same cell. `nil`, arrays, `map`, enums, closures,
    /// interface objects, `opaque`, records and tuples.
    Ref,
    /// `?U` — nil equals only nil; two present values compare by `U`'s law
    Opt,
}

/// The payload law `OptCmp` bakes: the flat answers of [`EqLaw`]. A `?U`
/// whose own law is `Opt` is never baked — the compiler composes a chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptLaw {
    Prim(PrimTy),
    Str,
    Bytes,
    Ref,
}

impl std::fmt::Display for OptLaw {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OptLaw::Prim(p) => f.write_str(p.name()),
            OptLaw::Str => f.write_str("str"),
            OptLaw::Bytes => f.write_str("bytes"),
            OptLaw::Ref => f.write_str("ref"),
        }
    }
}

impl TypeTable {
    /// The `==` law of the type at `id`.
    pub fn eq_law_of(&self, id: TypeId) -> EqLaw {
        match self.kind(id) {
            TyKind::Prim(p) => EqLaw::Prim(*p),
            TyKind::Str => EqLaw::Str,
            TyKind::Bytes => EqLaw::Bytes,
            TyKind::Opt { .. } => EqLaw::Opt,
            // everything else is a cell compared by reference — records
            // and tuples included — plus nil and the poison row (its own
            // site is already diagnosed; it never reaches codegen)
            _ => EqLaw::Ref,
        }
    }
}
