//! The instantiation queue's records — the keys and instantiations the
//! driver and the lanes mint (the emit sinks they fill live in
//! `pkg::build::Build`).

use super::*;

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum FnKey {
    Free(rut_ir::Name),
    Method {
        data: rut_ir::Name,
        name: rut_ir::Name,
    },
    /// one lambda AST node (its enclosing fn is non-generic in this build,
    /// so one instantiation per node), FILED — the key carries the file
    /// (two files mint the same arena index)
    Lambda(InFile<Handle<LambdaNode>>),
    /// one `async { }` block AST node (v20): the mint plan (captures +
    /// answer type) rides `Types::mint_registry().async_block_sigs`; unit-local like a
    /// lambda — no ledger row. FILED, like the lambda.
    AsyncBlock(InFile<Handle<AsyncBlockNode>>),
    /// An engine-backed thunk: a bodyless FuncCode whose
    /// `host` names the embedder's registered body — the sleep
    /// future's `Future::yield`. The VM joins it like any host fn.
    HostThunk(rut_ir::Name),
}

/// A monomorphization instantiation: fn key + generic substitution.
/// `iface_origins` specializes trait-typed parameters per concrete
/// argument (a trait parameter IS an implicit generic bound):
/// one clone of the fn per distinct origin list, each body statically
/// binding calls on those parameters.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Inst {
    pub(crate) key: FnKey,
    /// generic param → concrete type
    pub(crate) subst: Vec<(rut_ir::Name, TypeId)>,
    /// concrete origins for the fn's trait-obj parameters, in order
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
