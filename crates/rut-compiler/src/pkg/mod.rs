//! The package pipeline — the engine room: every package compiles
//! here, and the crate's `dump.rs` renders the program's IR
//! pane. The package compiles as one schedule — [`pipeline::compile`],
//! the only place the package's stage order lives: its stages are free
//! functions split by concern across the pipeline's files (`bind`
//! binds the deps, `exports` lays the snapshot, `roots` admits the
//! compilation roots, `bodies` compiles the bands, `templates`
//! checks the exported generic bodies, `build` is the compile's emit
//! handle and `sink` the program's code it lays into, `mono` drives
//! the instantiation queue, `pipeline` spells the order); `scope` is
//! the package's name world and `state` its type rows. All of it sits
//! behind the run chain one crate up — [`crate::Compiler::compile`] is
//! the one compile entry, and [`crate::GraphOutput::ir_dump`] the one dump
//! read; no free compile door and no free dump fn are public.

mod bind;
pub(crate) mod bodies;
pub(crate) mod body;
pub(crate) mod build;
pub(crate) mod data;
mod declare;
mod exports;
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

/// The engine-scope gate's message — a package bearing the reserved name
/// but no marker lays no host row under it (the registration scope is
/// the engine's).
pub(crate) const ENGINE_SCOPE_MSG: &str =
    "`builtin` is the engine's registration scope — only the engine's own tree registers host rows under it";

// the records a package compile reads — born with their producer, in
// the graph: the import index the walk's `resolve_imports` answered
// and the bound dependencies beside it

pub(crate) use pipeline::compile;

pub struct CompileOutput {
    pub diags: Vec<rut_ast::lexer::diag::Diag>,
    /// the demo tree UI's structured AST (flattened tagged JSON)
    pub ast_json: String,
    pub ir_dump: String,
}
