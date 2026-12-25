//! What the graph hands a package compile: the bound dependencies (the
//! dep-door's typed answers beside their export tables) and the import
//! index — read-only records, owned by the package compile. Nothing
//! that leaves the graph may borrow the package table (the compile
//! door reads the table again after the stages return).

use rut_ir::program::ModuleExports;

use crate::identity::Spec;
use crate::session::DepKind;

use super::imports::ImportIndex;

/// One bound dependency: the exports that bind into the unit, and the
/// dep-door's answer for THIS unit — how the consumer may reference it
/// (`kind`; the prelude is the reserved name's virtual dep, every other
/// name a declared row). The dep is named by its NODE index in the
/// collected graph — the binding key the import leaves match (one leaf,
/// one dep, no second spelling).
#[derive(Clone)]
pub(crate) struct BoundDep {
    pub(crate) exports: ModuleExports,
    /// the exporter's package key — the owner anchor
    pub(crate) origin: Spec,
    /// the dep's node index in the collected graph — the binding key
    /// the import leaves match
    pub(crate) node: usize,
    /// the dep's module records, keyed by the module key text — the
    /// namespace rows' `{file}` for the S9 refusal (one home: the dep's
    /// own ModuleTree, read off the loaded package)
    pub(crate) records: std::collections::BTreeMap<Box<str>, Box<str>>,
    /// the dep-door's answer for THIS unit — how the consumer may
    /// reference it (no lane re-resolves it)
    pub(crate) kind: DepKind,
}

/// A package compile's inputs that the SESSION cannot answer —
/// collected by the walk and handed to `pkg::compile` by value.
/// Everything else the compile needs — the text, the module tree, the
/// manifest's gate keys, the engine marker — is read off the loaded
/// package again (the parsed-once law: one home).
#[derive(Clone)]
pub(crate) struct CompileInputs {
    /// the dependencies bound into the unit: one per `CollectedPkg.deps`
    /// (the package's direct graph edges)
    pub(crate) deps: Vec<BoundDep>,
    /// the transitive graph nodes the unit's resolved leaves and
    /// namespace rows reach (a cross-package namespace re-export's
    /// origin) — binding reads them beside `deps`; they are NOT the
    /// unit's declared dependencies (so declared-dep hints stay the
    /// direct set)
    pub(crate) origins: Vec<BoundDep>,
    /// the unit's import leaves, resolved — the ONE classification
    pub(crate) imports: ImportIndex,
}
