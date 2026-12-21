//! The package pipeline — the engine room: every package compiles
//! here, the seed types (`seeds`) stage the merged world's surfaces,
//! and the crate's `dump.rs` renders the linked program's IR pane —
//! and the package pipeline's primary type, [`PkgCompiler`], is
//! defined on this surface. The unit compiles as one schedule,
//! [`PkgCompiler::run`]: its stages are methods split by concern
//! across the pipeline's files (`imports` binds the deps, `exports`
//! lays the snapshot, `seeds` attaches, `bodies` compiles the bands,
//! `pipeline` spells the order). All of it sits behind the run chain
//! one crate up — [`crate::Compiler`] is the one compile door, and
//! [`crate::GraphOutput::ir_dump`] the one dump read; no free compile
//! door and no free dump fn are public.

mod bodies;
mod body;
mod declare;
mod exports;
mod imports;
mod mono;
mod pipeline;
mod resolve;
pub(crate) mod seeds;
pub(crate) mod state;
pub(crate) mod uses;

/// The engine-scope gate's message — a unit bearing the reserved name
/// but no marker lays no host row under it (the registration scope is
/// the engine's).
pub(crate) const ENGINE_SCOPE_MSG: &str =
    "`builtin` is the engine's registration scope — only the engine's own tree registers host rows under it";

pub(crate) use seeds::{BoundDep, DepDecls, LinkInputs, SeedGroup, Seeds};

use rut_ast::lexer::diag::Diag;
use rut_ir::Interner;

use crate::pkg::state::Ctx;
use crate::session::Pkg;

use pipeline::ProgramOutput;

/// The package pipeline's stage type: one package compiling under one
/// scope. Its fields are private to `pkg/` — every stage file is this
/// module's descendant and reads them; nothing outside can.
pub(crate) struct PkgCompiler<'a> {
    pkg: &'a Pkg,
    /// the unit's scope — the block its rows intern into and `Program::scope`
    scope: rut_ir::ScopeId,
    inputs: &'a LinkInputs,
    seeds: &'a Seeds<'a>,
    dep_decls: &'a [DepDecls<'a>],
    ctx: Ctx<'a>,
}

impl PkgCompiler<'_> {
    /// The pre lane's one entry: the caller hands the mounted package
    /// (`pkg` — the mount parsed its `ModuleFiles` map once; the map
    /// carries the tree AND each module file's own text, and which module
    /// file a decl belongs to is the map's own question) and the unit's
    /// link inputs as records: `inputs` carries the bound deps beside
    /// `own_uses`, the own-package use bindings the graph validation
    /// recorded — `(importing module, bound name, target module)`, the
    /// bare-name ladder resolves these through the target module's decls,
    /// per file — and `foreign_uses`, the cross-package re-export
    /// hand-offs. `dep_decls` carries the deps' per-module decl rows keyed
    /// by the spelled head (the validated-must-bind classification input:
    /// the visibility/kind row that spells the use-line fix) — a head with
    /// no entry (a compiled dep's binary) classifies generically. `Seeds`
    /// carries the owner side of consumer instantiation requests: the
    /// requesters' type descriptors (one sparse block per requester scope)
    /// and the instantiations to materialize before the compile roots.
    ///
    /// Compile one unit into its program output: the checker's
    /// construction runs here, the schedule is [`PkgCompiler::run`] —
    /// the only place the unit's stage order lives. ONE diagnostic
    /// list (`ctx.diags`): a program leaves only with the list empty.
    pub(crate) fn compile<'a>(
        pkg: &'a Pkg,
        scope: rut_ir::ScopeId,
        names: &'a mut Interner,
        inputs: &'a LinkInputs,
        seeds: &'a Seeds<'a>,
        dep_decls: &'a [DepDecls<'a>],
    ) -> ProgramOutput {
        let mut compiler = PkgCompiler {
            pkg,
            scope,
            inputs,
            seeds,
            dep_decls,
            ctx: Ctx::new(pkg, scope, names),
        };
        let built = compiler.run();
        let diags = std::mem::take(&mut compiler.ctx.diags);
        match (built, diags.is_empty()) {
            (Ok(program), true) => ProgramOutput {
                diags,
                program: Some(program),
                requests: std::mem::take(&mut compiler.ctx.inst_requests),
            },
            _ => ProgramOutput {
                diags,
                program: None,
                requests: Vec::new(),
            },
        }
    }
}

pub struct CompileOutput {
    pub diags: Vec<Diag>,
    /// the demo tree UI's structured AST (flattened tagged JSON)
    pub ast_json: String,
    pub ir_dump: String,
}
