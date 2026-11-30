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
//!   ledger carries it; the doors — the CLI's run/bin pack, the
//!   editor — apply the policy; only a cycle stays the loud error).
//!   The walk's FS lane, the archive mount in `session::mount`, and
//!   the rows staging in `pack::staging` mount through it. The flavor
//!   rides the caller: a lib body tree speaks Impl and mounts
//!   `NAME/mod.rut`; a Decl surface tree (a `type = "host"` pkg's
//!   `.d.rut` set) speaks Decl and mounts `NAME/mod.d.rut`. Each
//!   child has TWO spellings: the directory form (`NAME/<child
//!   file>`) first, else the single-file form (`NAME.rut` beside the
//!   declaring file); both present is the recorded ambiguity row.
//! - `collect_module_set` — the driver-side collection: every
//!   mounted file parses to its own `ItemKind::Module` root (children
//!   are NEVER spliced into the parent's AST) and its declarations are
//!   collected with the mod path attached — the plumbing phase 3
//!   (resolution/visibility) gates on.
//! - the `rut.mods` rows codec — the bundle envelope's additive
//!   section: a package's module set as path-keyed source rows
//!   (`""` = root, `"layout"` = child). The writer's shape law: a pkg
//!   with no mod children writes no `rut.mods` entry (byte-identical
//!   pack, the freshness gate proves it).
//!
//! No fs, no net, no `Path` — the crate purity law. The FS probes
//! live in the pack flow's walk; the archive reads in the session's
//! mount staging.

mod collect;
mod edges;
mod rows;

pub use edges::{child_dir, mount_edges, Child, ChildLookup, Edge, MidMiss, Refusal};
pub use rows::{parse_rows, ModSource};

pub(crate) use collect::{collect_module_set, DeclKind, DeclRow};
pub(crate) use edges::{child_probes, mount_mod_children};
pub(crate) use rows::{mount_rows, parse_rows_text, rows_json, ROWS_NAME};
