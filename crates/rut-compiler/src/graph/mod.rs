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
//! ([`link`](mod@crate::link) — scope resolution, relocation, merge;
//! arithmetic only), and **verify** (the load gate, run by the VM's
//! builder — `Vm::builder()…build()` — not an embedder call, after
//! link).

// crate-internal (never public — `GraphCompiler` is sealed): the wide
// marker exists so the test facade can re-export `compiler`'s
// `alloc_scope_probe` feature door (door kind (c))
pub(crate) mod compiler;
mod instantiate;
mod seeds;

pub use compiler::{dep_use_heads, mod_inputs_of};

use compiler::GraphCompiler;
use seeds::build_seed_groups;

use std::collections::{HashMap, HashSet};

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::span::Span;
use rut_ir::program::Program;
use rut_ir::Interner;

use crate::session::Session;

/// A linked module graph.
pub struct GraphOutput {
    pub diags: Vec<Diag>,
    /// the linked program — every unit's ids ARE its ids (the pair law:
    /// no relocation pass) — ready for `encode` and the VM
    pub program: Option<Program>,
}

/// Compile `root_spec` and its transitive uses from `session`.
pub fn compile_graph(session: &Session, root_spec: &str) -> GraphOutput {
    let units = compile_units(session, root_spec);
    if !units.ok {
        return GraphOutput {
            diags: units.diags,
            program: None,
        };
    }
    match crate::link::link(units.programs) {
        Ok(mut p) => {
            // the rendered trace label is the USER's program (the entry
            // package), never the first post-order dependency (which is
            // the engine's `builtin` pkg in every world)
            p.name = root_spec.to_string();
            GraphOutput {
                diags: units.diags,
                program: Some(p),
            }
        }
        Err(e) => {
            let mut diags = units.diags;
            diags.push(Diag::new(Span::new(0, 0), format!("link: {e}")));
            GraphOutput {
                diags,
                program: None,
            }
        }
    }
}

/// Per-package compile results — [`compile_graph`]'s walk.
pub(crate) struct Units {
    pub diags: Vec<Diag>,
    /// every pushed program, post-order (compile_graph links these)
    pub programs: Vec<Program>,
    /// `true` when the root produced a program (the walk succeeded)
    pub ok: bool,
}

/// Compile (or mount) every module in `root_spec`'s use closure — the
/// packer's view of [`compile_graph`].
pub(crate) fn compile_units(session: &Session, root_spec: &str) -> Units {
    let mut c = GraphCompiler {
        session,
        next_scope: 1,
        names: Interner::new(),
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
        root: root_spec.to_string(),
    };
    let ok = c.ensure(root_spec).is_some();
    // instantiate: resolve every consumer request against its owner —
    // the source owner's reseed — before the programs reach the link
    // merge
    c.resolve_requests();
    let (diags, programs) = c.finish();
    Units {
        diags,
        programs,
        ok,
    }
}
