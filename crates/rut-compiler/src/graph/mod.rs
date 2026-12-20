//! Mounted-graph compilation — the graph compiler.
//!
//! Every module compiles under its own scope and LINKS: its
//! `ModuleExports` binds into each using module, struct methods cross
//! on the exports' inherent rows (the linkable-structs phase), and a
//! generic export's instantiations are requested from the declaring
//! package (owner-anchored generics). No source crosses a boundary —
//! there is no splice, no second compilation model. One body shape:
//! every package is source (`src/mod.rut`), host rows included — the
//! rows ride the unit's own compile.
//!
//! Programs are pushed in post-order, so the link order registers every
//! scope before a dependent references it.
//!
//! The post-compile chain is three stages: **instantiate**
//! (`instantiate` — `Instantiate` compiles every requested
//! instantiation in the package that DECLARED it, cascading until
//! nothing is left; its owner-side recompile is `recompile_owner`),
//! **link**
//! ([`crate::Linker`] — scope resolution, relocation, merge;
//! arithmetic only), and **verify** (the load gate, run by the VM's
//! builder — `Vm::builder()…build()` — not an embedder call, after
//! link).

// crate-internal (never public — the graph stages are sealed)
mod instantiate;
mod seeds;
mod walk;

pub(crate) use walk::{diag_file, used_dep_heads};

use std::collections::HashMap;

use rut_ast::lexer::diag::Diag;
use rut_ir::program::Program;
use rut_ir::Interner;

use crate::compile::LinkInputs;
use crate::identity::Spec;
use crate::session::MountTable;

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
            .map(|p| crate::compile::ir_dump_of(&p.funcs))
            .unwrap_or_default()
    }
}

/// The module graph as the stages build it — the ONE record that crosses
/// from the walk to instantiate and out to `Compiler::compile`.
pub(crate) struct Graph {
    /// post-order: dependencies precede their users
    pub(crate) programs: Vec<Program>,
    /// every compiled package and its claim ticket into `programs`
    pub(crate) units: HashMap<Spec, Unit>,
    /// each unit's link inputs — what every recompile of the unit replays
    pub(crate) inputs: HashMap<Spec, LinkInputs>,
    /// instantiations consumers asked for that no owner has compiled yet
    pub(crate) requests: Vec<Request>,
    pub(crate) diags: Vec<Diag>,
    /// whether the root produced a program
    pub(crate) ok: bool,
}

/// one instantiation a consumer needs from the package that declared it
#[derive(Clone)]
pub(crate) struct Request {
    pub(crate) requester: Spec,
    pub(crate) instantiation: crate::check::InstRequest,
}

/// A resolved module: the claim ticket into the graph's tables — the
/// pushed program's index and the unit's scope. One compilation model:
/// every module links.
#[derive(Clone)]
pub(crate) struct Unit {
    pub(crate) idx: usize,
    pub(crate) scope: rut_ir::ScopeId,
}

/// Compile (or mount) every module in `root`'s use closure — the
/// packer's view of [`crate::Compiler::compile`]. The stages BORROW the
/// session's name table (`names`): the mounted module-file maps' ids are
/// its ids, so nothing bridges two tables by text.
pub(crate) fn compile_units(table: &MountTable, root: &Spec, names: &mut Interner) -> Graph {
    let graph = walk::GraphWalk::new(table, root, names).run();
    instantiate::Instantiate::new(table, names, graph).run()
}
