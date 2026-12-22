//! rut-compiler — the pure engine: mounted packages in, ONE linked IR
//! program out. The tree is the pipeline (the stage-tree law):
//! `session/` is the mount table; `graph/` compiles the package graph
//! (every package under its own scope, post-order, then the owner-side
//! instantiation); `pkg/` compiles ONE package — `pipeline` is the
//! schedule, `imports`/`exports`/`seeds`/`bodies` its stages, `uses` the
//! use index, `mono` the instantiation-queue driver and the dispatch
//! tables, `declare/` and `resolve/` its declaration and resolution
//! stages, `state/` the checker's tables, `body/` the per-function
//! compiler (fused typecheck + emission — the M1 design); `link.rs`
//! merges; `dump.rs` renders the linked program's IR pane; `mods/` is
//! the mod-tree law; `host.rs` the one host-row lowering.
//!
//! PROVABLY PURE, and the dependency line IS the proof: this crate's
//! `[dependencies]` are exactly `rut-ast` + `rut-ir` — no fs, no
//! paths, no net, no env, no VM, no driver (the grep gate). The
//! staging half lives one crate up: `rut-driver` reads the world (the
//! source zip, the packer, the builtin tree), mounts the rows through
//! [`Compiler`]'s public mount door, and calls [`Compiler::compile`];
//! the VM consumes the linked program — it never names this crate. The
//! row vocabulary the driver stages ([`Mounted`], the manifest data in
//! [`Manifest`]) is this crate's public input face.

// the stage-tree law — the source tree IS the pipeline: `pkg/` compiles
// ONE package (every stage of that compile under one tree) and `dump.rs`
// renders the linked program's IR pane
mod dump;
mod pkg;

// the filed-node law's wrapper — every stored node rides `InFile`
mod filed;

// the graph compiler — the orchestration (per-pkg scopes, post-order
// link order, owner-anchored generics)
mod graph;

// the mount table + its resolve laws; the staged row vocabulary
mod session;

// the mod-tree law and the host-row lowering (the one row-lowering
// every lane shares)
mod host;
mod mods;

// the module-tree class — the frozen tree's pure mod-path/visibility
// laws and the builder that is its only constructor
mod module_tree;

// the mechanical link pass (relocation and merge, arithmetic only)
mod link;

// the manifest data (the rows the driver stages carry it) and the
// identity string laws — the pure halves of the bundle format; the
// JSONC grammar and the hashing stay in rut-driver
mod identity;
mod manifest;

/// A linked module graph.
pub use graph::GraphOutput;
/// The identity string laws — the `name@fp16` shape, the typed mount
/// key, and the `deps/` directory group name.
pub use identity::{identity, is_identity, parse_identity, BadSpec, Spec, DEPS_DIR};
/// The link pass's public face — [`Linker`] (merge module binaries
/// into one program) and [`LinkError`].
pub use link::{LinkError, Linker};
/// The manifest data and its pure validators — the rows the driver's
/// bundle grammar reads and builds on.
pub use manifest::{
    url_origin, valid_pkg_name, valid_registry_origin, valid_version, valid_version_request,
    version_satisfies, Builtin, Manifest, ManifestError,
};
/// The mod-tree law's mounted child record (the driver, the lsp, and
/// the wasm spell it here — one home) and the pure mount core.
pub use mods::{Child, ChildLookup, Edge, MidMiss, ModuleMount, ModuleSource, Refusal};
/// The module-tree class — the frozen [`ModuleTree`] value (its pure
/// mod-path/visibility laws), the only constructor [`ModuleTreeBuilder`],
/// and the re-export edge walk's result.
pub use module_tree::{ModuleId, ModuleTree, ModuleTreeBuilder, PubMiss, ReexportEdge};
/// The wasm envelope's compile record — `ir_dump` rides
/// [`CompileOutput::ir_dump`]-shaped reads on the driver's `Compiled`.
pub use pkg::CompileOutput;
/// The staged row vocabulary and the compiler's capability class — the
/// public input face the driver's load lane constructs and mounts.
pub use session::{ClosureError, Compiler, HostRow, Mounted};

/// A module file of a package — the row of its `ModuleFiles` map; row
/// `0` the root module file. [`crate::ModuleTreeBuilder::bind_file`]
/// and [`crate::ModuleTree::at_file`] speak it.
pub use session::files::ModuleFileId;
