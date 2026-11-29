//! The compile pipeline: the program compiler ([`program`]), the seed
//! types ([`seeds`]), and the IR dump renderer ([`dump`]). The engine's
//! own packages are no constructors: `core` auto-rides in `.compile()`
//! (the §0.14 law made literal), and every other package — `calc`
//! included — is an ordinary walked tree package (rut-native's
//! `tree_pkg`).

pub mod dump;
pub mod material;
pub mod program;
pub mod seeds;

pub use dump::ir_dump_of;
pub use program::{compile_program, compile_program_pre, compile_program_resolved, ProgramOutput};
pub use seeds::{SeedGroup, Seeds};

use rut_lexer::diag::Diag;

pub struct CompileOutput {
    pub diags: Vec<Diag>,
    pub ast_dump: String,
    /// the demo tree UI's structured AST (flattened tagged JSON)
    pub ast_json: String,
    pub ir_dump: String,
    pub binary: Option<Vec<u8>>,
}
