//! Program-graph compilation — the graph compiler.
//!
//! Every package compiles once, in topological order, into the ONE
//! table and the ONE sink the walk owns; its exports bind into each
//! using package. An instantiation a consumer meets is asked of its
//! owner and the body compiles beside its owner, where it is met —
//! the walk's `finish` lays the program and finishes it.

// crate-internal (never public — the graph stages are sealed)
mod emit;
mod imports;
mod inputs;
mod program;
mod walk;

pub(crate) use emit::{Emitter, Instantiation};
pub(crate) use imports::{DepDecl, ImportIndex, ImportTarget};
pub(crate) use inputs::{BoundDep, CompileInputs};
pub(crate) use program::{Head, ProgramGraph};
pub(crate) use walk::diag_file;

use rut_ast::lexer::diag::Diag;
use rut_ir::program::Program;
use rut_ir::Interner;

use crate::identity::Spec;
use crate::session::PackageTable;

/// A compiled module graph.
pub struct GraphOutput {
    pub diags: Vec<Diag>,
    /// the program — one table, ids final at their mint — ready for
    /// `encode` and the VM
    pub program: Option<Program>,
}

impl GraphOutput {
    /// The IR dump — the program's rendered IR pane. Empty when the
    /// compile produced no program (the diags say why).
    pub fn ir_dump(&self) -> String {
        self.program
            .as_ref()
            .map(|p| crate::dump::ir_dump_of(&p.funcs))
            .unwrap_or_default()
    }
}

/// Compile the program's packages — the packer's view of
/// [`crate::Compiler::compile`]. The stages borrow the session's name
/// table (`names`): the loaded module-file maps' ids are its ids, so
/// nothing bridges two tables by text.
pub(crate) fn compile_pkgs(table: &PackageTable, root: &Spec, names: &mut Interner) -> GraphOutput {
    walk::GraphWalk::run(table, root, names)
}
