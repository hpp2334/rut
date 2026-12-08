//! The compile pipeline — the engine room: every unit compiles here
//! ([`program`]'s pre lane: parse → check → LIR, one unit per mounted
//! file), the seed types ([`seeds`]) stage the merged world's
//! surfaces, and [`dump`] renders the IR pane. All of it sits behind
//! the run chain — `Session::builder()..build()..compile()` is the
//! one compile door, and [`Compiled::ir_dump`] the one dump read; no
//! free compile door and no free dump fn are public.

pub(crate) mod dump;
pub(crate) mod material;
pub(crate) mod program;
pub(crate) mod seeds;

/// The manifest gate's one message — the use-line gate, the checker's
/// qualified-head gate, and the re-export origin gates (the leaf gates
/// and the binding gates) all spell it.
pub(crate) const REFLECT_GATE_MSG: &str =
    "`core::reflect` is not in scope — declare `builtin: { reflect: true }` in rut.jsonc";

/// The core_host reflect family's namespace message — the raw engine
/// rows spell only inside core/core_host (the checker's claim gate and
/// the driver's use-line + binding gates all spell it).
pub(crate) const CORE_HOST_ROWS_MSG: &str =
    "`core_host::reflect_*` is engine plumbing — only core and core_host may spell it";

pub(crate) use program::compile_program_pre;
pub(crate) use seeds::{SeedGroup, Seeds};

use rut_lexer::diag::Diag;

pub struct CompileOutput {
    pub diags: Vec<Diag>,
    pub ast_dump: String,
    /// the demo tree UI's structured AST (flattened tagged JSON)
    pub ast_json: String,
    pub ir_dump: String,
    pub binary: Option<Vec<u8>>,
}
