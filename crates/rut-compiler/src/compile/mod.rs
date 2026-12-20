//! The compile pipeline — the engine room: every unit compiles here
//! (`program`'s [`UnitCompiler`]: parse → check → LIR, one unit per
//! mounted file), the seed types (`seeds`) stage the merged world's
//! surfaces, and `dump` renders the IR pane. All of it sits behind the
//! run chain one crate up — [`crate::Compiler`] is the one compile
//! door, and [`crate::GraphOutput::ir_dump`] the one dump read; no
//! free compile door and no free dump fn are public.

pub(crate) mod dump;
pub(crate) mod program;
pub(crate) mod seeds;

/// The manifest gate's one message, rendered from the row's capability
/// key — the use-line gate, the checker's qualified-head gate, and the
/// re-export gates (the leaf gates and the binding gates) all spell it.
pub(crate) fn gate_msg(key: &str) -> String {
    format!("`builtin::{key}` is not in scope — declare `builtin: {{ {key}: true }}` in rut.jsonc")
}

/// The engine-scope gate's message — a unit bearing the reserved name
/// but no marker lays no host row under it (the registration scope is
/// the engine's).
pub(crate) const ENGINE_SCOPE_MSG: &str =
    "`builtin` is the engine's registration scope — only the engine's own tree registers host rows under it";

pub(crate) use program::UnitCompiler;
pub(crate) use seeds::{BoundDep, DepDecls, LinkInputs, SeedGroup, Seeds};

/// The IR pane renderer — [`crate::GraphOutput::ir_dump`] spells it
/// over the linked program's funcs + interner.
pub(crate) use dump::ir_dump_of;

use rut_ast::lexer::diag::Diag;

pub struct CompileOutput {
    pub diags: Vec<Diag>,
    /// the demo tree UI's structured AST (flattened tagged JSON)
    pub ast_json: String,
    pub ir_dump: String,
}
