//! The instantiation queue's records — the keys and instantiations the
//! driver and the lanes mint (the emit sinks they fill live in
//! `pkg::build::Build`).

use super::*;
use crate::filed::InPkg;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum FnKey {
    /// one free fn's declaration, FILED UNDER ITS PACKAGE (L7) —
    /// the key names the declaration, never its spelling
    Free(InPkg<Handle<FnNode>>),
    /// one method's declaration, filed under its package
    Method(InPkg<Handle<MethodDeclNode>>),
    /// one lambda AST node (its enclosing fn is non-generic in this build,
    /// so one instantiation per node), FILED under its package — the
    /// key names the declaration
    Lambda(InPkg<Handle<LambdaNode>>),
    /// one `async { }` block AST node (v20): the block plan (the
    /// answer type, the infer flag) rides the build's block tables;
    /// unit-local like a lambda — no ledger row. FILED, like the
    /// lambda.
    AsyncBlock(InPkg<Handle<AsyncBlockNode>>),
    /// An engine-backed thunk: a bodyless FuncCode whose
    /// `host` names the embedder's registered body — a host async
    /// fn's `__start`/`__yield`/`__take`/`__cancel` family. The VM
    /// joins it like any host fn. Keyed by its registration string:
    /// unique program-wide.
    HostThunk(rut_ir::Name),
}

/// A monomorphization instantiation: fn key + generic substitution.
/// `iface_origins` specializes trait-typed parameters per concrete
/// argument (a trait parameter IS an implicit generic bound):
/// one clone of the function per distinct origin list, each body statically
/// binding calls on those parameters.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Inst {
    pub(crate) key: FnKey,
    /// generic param → concrete type
    pub(crate) subst: Vec<(rut_ir::Name, TypeId)>,
    /// concrete origins for the function's trait-obj parameters, in order
    pub(crate) iface_origins: Vec<TypeId>,
}

impl Inst {
    /// The plain instantiation: no substitution, no trait origins —
    /// the shape an eager root or a table lookup keys.
    pub(crate) fn plain(key: FnKey) -> Inst {
        Inst {
            key,
            subst: vec![],
            iface_origins: vec![],
        }
    }
}

/// One body per `(declaration, arguments, origins)` program-wide (L4:
/// the claim is at the mint — `ProgramBuild::bodies` is the index).
/// `decl` names the declaration's node, filed under its package; a
/// lambda, an async block and a host thunk write no row (they are
/// never referenced across packages — their keys name this package's
/// AST nodes or the registration string).
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct InstKey {
    pub(crate) decl: InPkg<AnyHandle>,
    pub(crate) args: Vec<TypeId>,
    pub(crate) origins: Vec<TypeId>,
}

impl FnKey {
    /// The declaration slot this body key names, as a body-index key —
    /// `None` for the package-local and registration-keyed kinds
    /// (`Lambda`, `AsyncBlock`, `HostThunk`): no row.
    pub(crate) fn inst_decl(&self) -> Option<InPkg<AnyHandle>> {
        match self {
            FnKey::Free(at) => Some(at.clone().map(|h| h.any())),
            FnKey::Method(at) => Some(at.clone().map(|h| h.any())),
            FnKey::Lambda(_) | FnKey::AsyncBlock(_) | FnKey::HostThunk(_) => None,
        }
    }
}
