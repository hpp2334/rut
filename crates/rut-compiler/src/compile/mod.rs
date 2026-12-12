//! The compile pipeline — the engine room: every unit compiles here
//! (`program`'s pre lane: parse → check → LIR, one unit per mounted
//! file), the seed types (`seeds`) stage the merged world's
//! surfaces, and `dump` renders the IR pane. All of it sits behind
//! the run chain one crate up — `Session::builder()..build()..compile()`
//! (the driver's) is the one compile door, and the driver's
//! `Compiled::ir_dump` the one dump read; no
//! free compile door and no free dump fn are public.

pub(crate) mod dump;
pub(crate) mod program;
pub(crate) mod seeds;

/// The manifest gate's one message — the use-line gate, the checker's
/// qualified-head gate, and the re-export origin gates (the leaf gates
/// and the binding gates) all spell it.
pub(crate) const REFLECT_GATE_MSG: &str =
    "`builtin::reflect` is not in scope — declare `builtin: { reflect: true }` in rut.jsonc";

pub(crate) use program::compile_program_pre;
pub(crate) use seeds::{SeedGroup, Seeds};

/// The IR pane renderer — the driver's `Compiled::ir_dump` spells it
/// over the linked program's funcs + interner.
pub use dump::ir_dump_of;

use rut_ast::lexer::diag::Diag;

pub struct CompileOutput {
    pub diags: Vec<Diag>,
    pub ast_dump: String,
    /// the demo tree UI's structured AST (flattened tagged JSON)
    pub ast_json: String,
    pub ir_dump: String,
    pub binary: Option<Vec<u8>>,
}
