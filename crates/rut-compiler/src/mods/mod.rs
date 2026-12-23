//! File modules — the `mod` resolution. Declarations are the graph: a
//! package's module set is the file tree its `mod` declarations name
//! (`NAME/mod.rut` — or the single-file `NAME.rut` — beside the
//! declaring file), never a directory listing. This module is the
//! PURE half of that law; its public face is [`ModuleEdges`]:
//!
//! - [`ModuleEdges::resolve`] — the resolver: depth-first in
//!   declaration order from a file's own `mod` declarations, every edge
//!   resolved through a caller-supplied child lookup, cycle-guarded by
//!   the canonical identity of each staged file (the dep walk's law
//!   mirrored: the visiting chain is the cycle guard, first row wins
//!   on a repeated path). `visit` sees each outcome and answers whether
//!   to keep walking — the editor's dep walk rides the same core with
//!   its budget lanes.
//! - [`ModuleEdges::children`] — the compile's recording door over the
//!   core: parses the root and collects the [`ModuleSource`] rows, and
//!   turns a lookup miss into a recorded [`MidMiss`] row (the walk's
//!   ledger carries it; the doors — the CLI's run/pack, the editor —
//!   apply the policy; only a cycle stays the loud error).
//!   The walk's FS lane and the source-zip staging (one crate
//!   up, the driver's) stage through it. One flavor: every package is
//!   source. Each child has TWO spellings: the directory form
//!   (`NAME/mod.rut`) first, else the single-file form (`NAME.rut`
//!   beside the declaring file); both present is the recorded
//!   ambiguity row.
//! - `check_modules` — the compile lane's module check: every loaded
//!   file parses to its own `ItemKind::Module` root (children are
//!   NEVER spliced into the parent's AST), and the declared/staged
//!   `mod` edges are checked against each other — the plumbing the
//!   graph's compile gates on.
//!
//! No fs, no net, no `Path` — the crate purity law. The FS probes
//! live in the pack flow's walk; the source-zip reads in the driver's
//! staging lane, one crate up.

mod collect;
mod edges;

use std::collections::BTreeMap;

use rut_ast::Vis;
use rut_ir::Interner;

/// One module file of a package: the root (`path: ""`) or a `mod`
/// child (its mod path).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleSource {
    /// mod path relative to the pkg root — bare `[a-zA-Z0-9_]+`
    /// segments joined with `/`; the root row spells `""`
    pub path: String,
    /// the declaring edge's visibility (`mod` vs `pub mod`) — carried
    /// faithfully; the crossing gate itself is phase 3
    pub vis: Vis,
    /// the file's text
    pub text: String,
    /// the file's ROOT-RELATIVE path — the record the lane lays down
    /// where it stages the file: the file lane from the found file's
    /// path relative to the root file's directory (`imp.rut`,
    /// `m/a/b.rut`, `imp/mod.rut`), the zip
    /// lane by stripping the source prefix; the source-zip/in-memory
    /// lanes keep the directory form (`<path>/mod.rut`). The display
    /// law ([`crate::ModuleTree::display_path`]) answers it verbatim.
    pub file: String,
}

impl ModuleSource {
    /// The root row — the one constructor spelling the root's
    /// conventions: `path: ""`, the declaring edge `Vis::Self_`, the
    /// record `mod.rut`.
    pub fn root(text: String) -> ModuleSource {
        ModuleSource {
            path: String::new(),
            vis: Vis::Self_,
            text,
            file: "mod.rut".to_string(),
        }
    }
}

/// The pure resolver: child-path probes, the depth-first resolving
/// walk, and the compile's recording door over it.
pub struct ModuleEdges;

impl ModuleEdges {
    /// The directory a `mod NAME;` declaration stages its child in — the
    /// parent FILE's directory, never a directory named after the parent's
    /// mod path.
    pub fn child_dir(parent_file: &str) -> &str {
        edges::child_dir(parent_file)
    }

    /// The two root-relative spellings a `mod NAME;` in `parent_file`
    /// probes: the directory form (`<dir>/NAME/<child_file>`) and the
    /// single-file form (`<dir>/NAME.rut`).
    pub fn child_probes(parent_file: &str, name: &str, child_file: &str) -> (String, String) {
        edges::child_probes(parent_file, name, child_file)
    }

    /// The resolver: depth-first in declaration order from the root
    /// file's own `mod` declarations, every edge resolved through `read`,
    /// cycle-guarded by canonical identity, first row wins on a
    /// repeated path.
    pub fn resolve(
        root_edges: Vec<(String, Vis)>,
        read: &mut dyn FnMut(&str, &str) -> Result<ChildLookup, String>,
        visit: &mut dyn FnMut(Edge<'_>) -> (Child, bool),
    ) -> Result<(), String> {
        edges::resolve_edges(root_edges, read, visit)
    }

    /// The compile's recording door: parse `root_text`, stage every
    /// `mod` declaration through `read` — a lookup miss is recorded
    /// through `miss` and stages childless; only a cycle stays the loud
    /// error. Answers the staged children keyed by mod path.
    pub fn children(
        root_text: &str,
        root_canon: &str,
        child_file: &str,
        names: &mut Interner,
        read: &mut dyn FnMut(&str, &str) -> Result<ChildLookup, String>,
        miss: &mut dyn FnMut(MidMiss),
    ) -> Result<BTreeMap<String, ModuleSource>, String> {
        edges::collect_children(root_text, root_canon, child_file, names, read, miss)
    }
}

pub use edges::{Child, ChildLookup, Edge, MidMiss, Refusal};

pub(crate) use collect::check_modules;
