//! What the graph hands a package compile: the bound dependencies (the
//! use-door's typed answers beside their export tables) and the use
//! index — read-only records, owned by the package compile. Nothing
//! that leaves the graph may borrow the package table (the compile
//! door reads the table again after the stages return).

use rut_ir::program::ModuleExports;
use rut_ir::{IdentId, ScopeId};

use crate::identity::Spec;
use crate::session::DepKind;

use super::uses::UseIndex;

/// One bound dependency: the exporter's scope beside the exports that
/// bind into the unit, and THE USE-DOOR's answer for THIS unit — how
/// the consumer may reference the head (`kind`; the prelude is the
/// reserved head's virtual dep, every other head a declared row). Each
/// bound record rides BOTH names: `origin` the exporter's package key
/// (the owner-anchor spelling — a bundle group's content identity),
/// `head` the head the consumer's `use` spelled (the per-file binding
/// key — the use leaf that binds a row of these exports).
#[derive(Clone)]
pub(crate) struct BoundDep {
    /// the exporter's scope number — its ids are `(scope, local)`
    pub(crate) scope_id: ScopeId,
    pub(crate) exports: ModuleExports,
    /// the exporter's package key — the owner anchor
    pub(crate) origin: Spec,
    /// the head the consumer's `use` spelled — the per-file binding key
    pub(crate) head: IdentId,
    /// the use-door's answer for THIS unit — how the consumer may
    /// reference the head (no lane re-resolves it)
    pub(crate) kind: DepKind,
}

/// A package compile's inputs that the SESSION cannot answer —
/// collected by the walk and handed to `pkg::compile` by value.
/// Everything else the compile needs — the text, the module tree, the
/// manifest's gate keys, the engine marker — is read off the loaded
/// package again (the parsed-once law: one home).
#[derive(Clone)]
pub(crate) struct CompileInputs {
    /// the dependencies bound into the unit
    pub(crate) deps: Vec<BoundDep>,
    /// the unit's `use` leaves, resolved — the ONE classification
    pub(crate) uses: UseIndex,
}
