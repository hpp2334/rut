//! The seed types — the owner side of consumer instantiation
//! requests, handed to the pre lane (`UnitCompiler`).

use crate::identity::Spec;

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
