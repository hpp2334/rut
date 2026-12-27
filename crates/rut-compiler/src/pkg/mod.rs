//! The package pipeline — the engine room: every package compiles
//! here, and the crate's `dump.rs` renders the program's IR
//! pane. A package compiles as one actor, [`Compile`], whose schedule —
//! [`Compile::compile`]/[`Compile::run`] — is the only place the
//! package's stage order lives: the package owns its import resolution
//! (`imports`) and its compile inputs (`inputs`) before the actor
//! exists, and every stage is a method on the actor, split by concern
//! across the pipeline's files (`bind` binds the deps, `exports` lays the
//! snapshot, `roots` admits the compilation roots, `bodies` compiles the
//! bands, `templates` checks the exported generic bodies, `build` is the
//! compile's emit handle, `mono` drives the dispatch-table fills,
//! `pipeline` spells the order); `scope` is the package's name world and
//! `state` its type rows. All of it sits behind the run chain one crate
//! up — [`crate::Compiler::compile`] is the one compile entry, and
//! [`crate::GraphOutput::ir_dump`] the one dump read; no free compile
//! door and no free dump fn are public.

use rut_ir::Interner;

use crate::host::HostRows;
use crate::identity::Spec;
use crate::keyed::{BodyKey, ModuleSurface};
use crate::module_tree::ModuleId;
use crate::pkg::bind::Bound;
use crate::pkg::build::Build;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::Types;

mod bind;
pub(crate) mod bodies;
pub(crate) mod body;
pub(crate) mod build;
pub(crate) mod data;
mod declare;
mod exports;
mod imports;
mod inputs;
pub(crate) mod label;
pub(crate) mod lower;
pub(crate) mod mono;
mod pipeline;
mod resolve;
mod roots;
pub(crate) mod scope;
pub(crate) mod state;
pub(crate) mod templates;
pub(crate) mod typecheck;

pub(crate) use imports::{
    ImportHeads, ImportIndex, ImportLeaf, ImportResolver, ImportTarget, LeafKind,
};
pub(crate) use inputs::{CompileInputs, DeclFacts, Reached};

/// The engine-scope gate's message — a package bearing the reserved name
/// but no marker lays no host row under it (the registration scope is
/// the engine's).
pub(crate) const ENGINE_SCOPE_MSG: &str =
    "`builtin` is the engine's registration scope — only the engine's own tree registers host rows under it";

/// One package's compile — the actor every stage is a method on (the
/// stage-actor law). It OWNS the compile's tables for its whole run: the
/// graph's inputs, the package's name world, type rows and host rows,
/// the compile's name table (a copy of its package's — N2), the emit
/// handle, the position the walk reads from, and the answers later stages
/// read. An OPEN actor: a stage or a compiler capsule splits it into
/// disjoint borrows; the capsules it holds stay sealed.
pub(crate) struct Compile<'a> {
    pub(crate) inputs: CompileInputs,
    pub(crate) scope: PkgScope<'a>,
    pub(crate) types: Types,
    pub(crate) names: Interner,
    pub(crate) hosts: HostRows,
    pub(crate) build: Build<'a>,
    /// the position the walk reads from: whose visibility is asked
    /// (`owner`, `owner_module`) and the body being lowered
    pub(crate) owner: Spec,
    pub(crate) owner_module: ModuleId,
    pub(crate) body: Option<BodyKey>,
    /// the bind stage's answer: the export edges and the bound-leaf ledger
    pub(crate) bound: Bound,
    /// the export seam's write half: each module's export rows
    pub(crate) surfaces: Vec<ModuleSurface>,
}

impl Compile<'_> {
    /// The package this compile names.
    pub(crate) fn own(&self) -> &Spec {
        self.scope.own_spec()
    }

    /// Run `f` with the walk reading from `owner`'s `module` while
    /// lowering `body`; the caller's position is restored on return.
    pub(crate) fn in_owner<R>(
        &mut self,
        owner: Spec,
        module: ModuleId,
        body: Option<BodyKey>,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let saved = (
            std::mem::replace(&mut self.owner, owner),
            std::mem::replace(&mut self.owner_module, module),
            std::mem::replace(&mut self.body, body),
        );
        let out = f(self);
        (self.owner, self.owner_module, self.body) = saved;
        out
    }
}

pub struct CompileOutput {
    pub diags: Vec<rut_ast::lexer::diag::Diag>,
    /// the demo tree UI's structured AST (flattened tagged JSON)
    pub ast_json: String,
    pub ir_dump: String,
}
