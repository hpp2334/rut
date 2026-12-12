//! File modules — the `mod` mount. Declarations are the graph: a
//! package's module set is the file tree its `mod` declarations name
//! (`NAME/mod.rut` beside the declaring file — or `NAME/mod.d.rut`
//! for a host surface tree), never a directory listing. This module is
//! the PURE half of that law:
//!
//! - [`mount_edges`] — the mounting core: depth-first in declaration
//!   order from a file's own `mod` declarations, every edge resolved
//!   through a caller-supplied child lookup, cycle-guarded by the
//!   canonical identity of each mounted file (the dep walk's law
//!   mirrored: the visiting chain is the cycle guard, first mount
//!   wins on a repeated path). `visit` sees each outcome and answers
//!   whether to keep walking — the editor's dep walk rides the same
//!   core with its budget lanes.
//! - `mount_mod_children` — the compile's recording door over the
//!   core: parses the root and collects the [`ModSource`] rows, and
//!   turns a lookup miss into a recorded [`MidMiss`] row (the walk's
//!   ledger carries it; the doors — the CLI's run/pack, the
//!   editor — apply the policy; only a cycle stays the loud error).
//!   The walk's FS lane and the source-zip mount staging (one crate
//!   up, the driver's) mount through it. The flavor
//!   rides the caller: a lib body tree speaks Impl and mounts
//!   `NAME/mod.rut`; a Decl surface tree (a `type = "host"` pkg's
//!   `.d.rut` set) speaks Decl and mounts `NAME/mod.d.rut`. Each
//!   child has TWO spellings: the directory form (`NAME/<child
//!   file>`) first, else the single-file form (`NAME.rut` beside the
//!   declaring file); both present is the recorded ambiguity row.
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

use rut_ast::Vis;

/// One mounted file module (a `mod` child). The root file never rides
/// here — it is the pkg's body text; this map holds the tree's
/// children keyed by mod path (`"layout"`, `"layout/grid"`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModSource {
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
    /// law ([`crate::check::display`]) answers it verbatim.
    pub file: String,
}

pub use edges::{
    child_dir, mount_edges, mount_mod_children, Child, ChildLookup, Edge, MidMiss, Refusal,
};

pub(crate) use collect::{collect_module_set, DeclKind, DeclRow};
pub use edges::child_probes;
