//! What the graph hands the pre lane (`UnitCompiler`): the link
//! inputs a unit compiles and replays under, and the seed types —
//! the owner side of consumer instantiation requests.

use crate::identity::Spec;
use crate::module_tree::{ModId, ModuleTree};

/// The owner side of consumer requests, seeded into a recompiled unit.
/// One group per requester: the requester's reachable type descriptors
/// (registered as a sparse block under the requester's scope — the
/// locals match the requester's own layout, which is what makes the
/// instantiation keys agree), and the instantiations to materialize.
#[derive(Clone, Default)]
pub(crate) struct Seeds<'a> {
    pub(crate) groups: &'a [SeedGroup],
}

/// One requester's seed block: the descriptor closure as
/// `(scope, local) → row` pairs. The rows carry their ids verbatim —
/// one session interner interned the requester and the owner, so the
/// ids resolve on the owner's side unchanged (nothing bridges by
/// text). The attach side merges EVERY group's rows into one run per
/// scope — two requesters' rows share a scope (the structs of a common
/// dependency), and a second base registration would strand the first
/// group's ids.
#[derive(Clone)]
pub(crate) struct SeedGroup {
    pub(crate) rows: Vec<((rut_ir::ScopeId, u32), rut_ir::types::RutType)>,
    /// the requesting unit's spec — the carried rows' home (the
    /// carried-member law's mirror owner anchor)
    pub(crate) requester: Spec,
    /// `(decl id, args in the registered blocks' id space, the method
    /// ids whose bodies this request needs — empty for a plain type
    /// instantiation)`
    pub(crate) insts: Vec<(
        rut_ir::IdentId,
        Vec<rut_ir::types::TypeId>,
        Vec<rut_ir::IdentId>,
    )>,

    /// `(fn id, type arguments)` — the generic fn bodies whose
    /// mirrors this requester calls
    pub(crate) fns: Vec<(rut_ir::IdentId, Vec<rut_ir::types::TypeId>)>,
    /// the requester's declared-conformance rows as `(type canonical
    /// key, interface base id, interface canonical args)` — the
    /// carried-row proof crosses with the seed block so the owner's
    /// mirror body can read it structurally
    pub(crate) impls: Vec<(
        rut_ir::program::Canon,
        rut_ir::IdentId,
        Vec<rut_ir::program::Canon>,
    )>,
}
impl<'a> Seeds<'a> {
    pub(crate) fn none() -> Seeds<'a> {
        Seeds { groups: &[] }
    }
}

/// One bound dependency: the exporter's scope beside the exports that
/// bind into the unit, and THE USE-DOOR's answer for THIS unit — how
/// the consumer may reference the head (`kind`; the prelude is the
/// reserved head's virtual dep, every other head a declared row). Each
/// bound record rides BOTH names: `origin` the exporter's mount key
/// (the owner-anchor spelling — a bundle group's content identity),
/// `head` the head text the consumer's `use` spelled (the per-file
/// binding key — the use row that binds a row of these exports).
#[derive(Clone)]
pub(crate) struct BoundDep {
    pub(crate) scope: rut_ir::ScopeId,
    pub(crate) exports: rut_ir::program::ModuleExports,
    /// the exporter's mount key — the owner anchor
    pub(crate) origin: Spec,
    /// the head text the consumer's `use` spelled — the per-file binding key
    pub(crate) head: String,
    /// the use-door's answer for THIS unit — how the consumer may
    /// reference the head (no lane re-resolves it)
    pub(crate) kind: crate::session::DepKind,
}

/// A linked unit's compile inputs that the MOUNT cannot answer —
/// recorded by the walk's cold compile (`compile_package`); the
/// owner-side replay (`Instantiate::recompile_owner`) runs them
/// verbatim, seeds aside. Everything else the replay needs — the text,
/// the layout, the manifest's gate keys, the engine marker — is read
/// off the mounted package again (the mounted-doc law: one home).
#[derive(Clone)]
pub(crate) struct LinkInputs {
    /// the dependencies bound into the unit
    pub(crate) deps: Vec<BoundDep>,
    /// the own-package use bindings the unit validated with — the
    /// replay re-binds the same bare names to their target modules
    pub(crate) own_uses: Vec<(ModId, String, ModId)>,
    /// the cross-package re-export hand-offs (`(file, leaf, row path)`)
    /// — the replay binds the same dependency export rows
    pub(crate) foreign_uses: Vec<(ModId, String, Vec<String>)>,
}

/// one dep's per-module decl rows, keyed by the head the `use` spelled
#[derive(Clone)]
pub(crate) struct DepDecls<'a> {
    pub(crate) head: String,
    /// the dep's mounted scope tree — the qualified-use walk rides it
    pub(crate) tree: &'a ModuleTree,
    pub(crate) rows: std::collections::BTreeMap<ModId, Vec<crate::mods::DeclRow>>,
}
