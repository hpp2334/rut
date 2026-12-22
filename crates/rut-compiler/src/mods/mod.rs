//! File modules — the `mod` mount. Declarations are the graph: a
//! package's module set is the file tree its `mod` declarations name
//! (`NAME/mod.rut` — or the single-file `NAME.rut` — beside the
//! declaring file), never a directory listing. This module is the
//! PURE half of that law; its public face is [`ModuleMount`]:
//!
//! - [`ModuleMount::edges`] — the mounting core: depth-first in
//!   declaration order from a file's own `mod` declarations, every edge
//!   resolved through a caller-supplied child lookup, cycle-guarded by
//!   the canonical identity of each mounted file (the dep walk's law
//!   mirrored: the visiting chain is the cycle guard, first mount wins
//!   on a repeated path). `visit` sees each outcome and answers whether
//!   to keep walking — the editor's dep walk rides the same core with
//!   its budget lanes.
//! - [`ModuleMount::children`] — the compile's recording door over the
//!   core: parses the root and collects the [`ModuleSource`] rows, and
//!   turns a lookup miss into a recorded [`MidMiss`] row (the walk's
//!   ledger carries it; the doors — the CLI's run/pack, the editor —
//!   apply the policy; only a cycle stays the loud error).
//!   The walk's FS lane and the source-zip mount staging (one crate
//!   up, the driver's) mount through it. One flavor: every package is
//!   source. Each child has TWO spellings: the directory form
//!   (`NAME/mod.rut`) first, else the single-file form (`NAME.rut`
//!   beside the declaring file); both present is the recorded
//!   ambiguity row.
//! - `collect_module_set` — the compile lane's collection: every
//!   mounted file parses to its own `ItemKind::Module` root (children
//!   are NEVER spliced into the parent's AST) and its declarations are
//!   collected with the mod path attached — the plumbing phase 3
//!   (resolution/visibility) gates on.
//!
//! No fs, no net, no `Path` — the crate purity law. The FS probes
//! live in the pack flow's walk; the source-zip reads in the driver's
//! staging lane, one crate up.

mod collect;
mod edges;

use std::collections::BTreeMap;

use rut_ast::Vis;
use rut_ir::Interner;

/// One mounted file module (a `mod` child). The root file never rides
/// here — it is the pkg's body text; this map holds the tree's
/// children keyed by mod path (`"layout"`, `"layout/grid"`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleSource {
    /// mod path relative to the pkg root — bare `[a-zA-Z0-9_]+`
    /// segments joined with `/`, never empty (the root is the body)
    pub path: String,
    /// the declaring edge's visibility (`mod` vs `pub mod`) — carried
    /// faithfully; the crossing gate itself is phase 3
    pub vis: Vis,
    /// the file's text
    pub text: String,
    /// the file's ROOT-RELATIVE path — the record the lane lays down
    /// where it mounts the file: the file lane from the found file's
    /// path relative to the root file's directory (`imp.rut`,
    /// `m/a/b.rut`, `imp/mod.rut`), the zip
    /// lane by stripping the source prefix; the source-zip/in-memory
    /// lanes keep the directory form (`<path>/mod.rut`). The display
    /// law ([`crate::ModuleTree::display_path`]) answers it verbatim.
    pub file: String,
}

/// The pure mount core: child-path probes, the depth-first mounting
/// walk, and the compile's recording door over it.
pub struct ModuleMount;

impl ModuleMount {
    /// The directory a `mod NAME;` declaration mounts its child in — the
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

    /// The mount core: depth-first in declaration order from the root
    /// file's own `mod` declarations, every edge resolved through `read`,
    /// cycle-guarded by canonical identity, first mount wins on a
    /// repeated path.
    pub fn edges(
        root_edges: Vec<(String, Vis)>,
        read: &mut dyn FnMut(&str, &str) -> Result<ChildLookup, String>,
        visit: &mut dyn FnMut(Edge<'_>) -> (Child, bool),
    ) -> Result<(), String> {
        edges::mount_edges(root_edges, read, visit)
    }

    /// The compile's recording door: parse `root_text`, mount every
    /// `mod` declaration through `read` — a lookup miss is recorded
    /// through `miss` and mounts childless; only a cycle stays the loud
    /// error. Answers the mounted children keyed by mod path.
    pub fn children(
        root_text: &str,
        root_canon: &str,
        child_file: &str,
        names: &mut Interner,
        read: &mut dyn FnMut(&str, &str) -> Result<ChildLookup, String>,
        miss: &mut dyn FnMut(MidMiss),
    ) -> Result<BTreeMap<String, ModuleSource>, String> {
        edges::mount_mod_children(root_text, root_canon, child_file, names, read, miss)
    }
}

pub use edges::{Child, ChildLookup, Edge, MidMiss, Refusal};

pub(crate) use collect::{collect_module_set, use_rows, DeclKind, DeclRow};
