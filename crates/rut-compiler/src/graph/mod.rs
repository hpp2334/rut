//! Program-graph compilation — the graph compiler.
//!
//! Every package compiles under its own scope, once; its exports bind
//! into each using package. An instantiation a consumer meets is emitted
//! beside its owner, where it is met, into a unit that follows its owner
//! in link order. Nothing links until [`crate::Linker::link`] runs once,
//! last.

// crate-internal (never public — the graph stages are sealed)
mod emit;
mod inputs;
mod program;
mod uses;
mod walk;

pub(crate) use emit::{Emitted, Emitter, Instantiation};
pub(crate) use inputs::{BoundDep, CompileInputs};
pub(crate) use program::{Head, ProgramGraph};
pub(crate) use uses::{DepDecl, UseIndex, UseTarget};
pub(crate) use walk::diag_file;

use rut_ast::lexer::diag::Diag;
use rut_ir::program::{InstKey, Program};
use rut_ir::Interner;

use crate::identity::Spec;
use crate::session::PackageTable;

/// A linked module graph.
pub struct GraphOutput {
    pub diags: Vec<Diag>,
    /// the linked program — every unit's ids ARE its ids (the pair law:
    /// no relocation pass) — ready for `encode` and the VM
    pub program: Option<Program>,
}

impl GraphOutput {
    /// The IR dump — the linked program's rendered IR pane. Empty when
    /// the compile produced no linked program (the diags say why).
    pub fn ir_dump(&self) -> String {
        self.program
            .as_ref()
            .map(|p| crate::dump::ir_dump_of(&p.funcs))
            .unwrap_or_default()
    }
}

/// The walk's answer, when the last package is compiled and the parked
/// scopes die with it: the programs, and a unit per owner beside each.
pub(crate) struct Graph {
    pub(crate) pkgs: Vec<(Spec, Program)>,
    pub(crate) emitted: Vec<Emitted>,
    pub(crate) diags: Vec<Diag>,
}

impl Graph {
    /// Is the package `spec` among the compiled programs?
    pub(crate) fn has(&self, spec: &Spec) -> bool {
        self.pkgs.iter().any(|(s, _)| s == spec)
    }

    /// The programs and their emitted units, in link order — each
    /// owner's program followed by the units emitted beside it.
    pub(crate) fn into_programs(mut self) -> Vec<Program> {
        let mut out = Vec::new();
        for (spec, program) in std::mem::take(&mut self.pkgs) {
            out.push(program);
            let mut i = 0;
            while i < self.emitted.len() {
                if self.emitted[i].owner == spec {
                    let unit = self.emitted.remove(i);
                    let _ = unit.scope_id;
                    out.push(unit.program);
                } else {
                    i += 1;
                }
            }
        }
        for unit in self.emitted {
            let _ = unit.scope_id;
            out.push(unit.program);
        }
        out
    }
}

/// The canonical instantiation key: the owner package, declaration,
/// argument canon through the consumer's table, wanted methods and the
/// fn-vs-type flag.
pub(crate) fn inst_key_canon(
    consumer: &crate::pkg::state::Types<'_>,
    inst: &Instantiation,
) -> InstKey {
    InstKey {
        owner: inst.owner.to_string().into(),
        decl: inst.decl,
        args: inst
            .args
            .iter()
            .map(|&a| rut_ir::program::canon(consumer.table(), a))
            .collect(),
        methods: inst.methods.clone(),
        is_fn: inst.is_fn,
    }
}

/// Compile the program's packages — the packer's view of
/// [`crate::Compiler::compile`]. The stages borrow the session's name
/// table (`names`): the loaded module-file maps' ids are its ids, so
/// nothing bridges two tables by text.
pub(crate) fn compile_pkgs(table: &PackageTable, root: &Spec, names: &mut Interner) -> Graph {
    walk::GraphWalk::run(table, root, names)
}
