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
//! (`instantiate` — the consumer-side codegen: the source owner's
//! reseed with the requesters' descriptors), **link**
//! ([`crate::Linker`] — scope resolution, relocation, merge;
//! arithmetic only), and **verify** (the load gate, run by the VM's
//! builder — `Vm::builder()…build()` — not an embedder call, after
//! link).

// crate-internal (never public — `GraphCompiler` is sealed)
pub(crate) mod compiler;
mod instantiate;
mod seeds;

pub(crate) use compiler::{dep_use_heads, diag_file};

use compiler::GraphCompiler;
use seeds::build_seed_groups;

use std::collections::{HashMap, HashSet};

use rut_ast::lexer::diag::Diag;
use rut_ir::program::Program;
use rut_ir::Interner;

use crate::identity::Spec;
use crate::session::Compiler;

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

/// Per-package compile results — the graph walk's output.
pub(crate) struct Units {
    pub(crate) diags: Vec<Diag>,
    /// every pushed program, post-order (the compile links these)
    pub(crate) programs: Vec<Program>,
    /// `true` when the root produced a program (the walk succeeded)
    pub(crate) ok: bool,
    /// the session's name table, handed back: every mount interned
    /// into it and the walk borrowed it for its duration
    pub(crate) names: Interner,
}

/// Compile (or mount) every module in `root`'s use closure — the
/// packer's view of [`crate::Compiler::compile`]. The walk BORROWS the
/// session's name table (`names` moves in and rides back out on the
/// [`Units`]): the mounted module-file maps' ids are its ids, so nothing
/// bridges two tables by text.
pub(crate) fn compile_units(session: &Compiler, root: &Spec, names: Interner) -> Units {
    let mut c = GraphCompiler {
        session,
        next_scope: 1,
        names,
        programs: Vec::new(),
        done: HashMap::new(),
        visiting: HashSet::new(),
        diags: Vec::new(),
        unit_src: HashMap::new(),
        requests: Vec::new(),
        seed_pool: HashMap::new(),
        seeded_keys: HashSet::new(),
        fresh_owners: HashSet::new(),
        dep_decls: HashMap::new(),
        dep_problems: HashMap::new(),
        root: root.clone(),
    };
    let ok = c.compile(root).is_some();
    // instantiate: resolve every consumer request against its owner —
    // the source owner's reseed — before the programs reach the link
    // merge
    c.resolve_requests();
    let (diags, programs, names) = c.finish();
    Units {
        diags,
        programs,
        ok,
        names,
    }
}
