//! rut-compiler — the pure engine: loaded packages in, ONE IR program
//! out. The tree is the pipeline (the stage-tree law): `session/` is
//! the package table; `graph/` compiles the package graph (every
//! package over the ONE table and ONE sink the walk owns,
//! topologically; instantiations are asked of their owner and the body
//! compiles beside it, where it is met); `pkg/` compiles ONE package —
//! `pipeline` is the schedule, `bind`/`exports`/`bodies` its stages,
//! `mono` the instantiation-queue driver and the dispatch tables,
//! `declare/` and `resolve/` its declaration and resolution stages,
//! `state/` the checker's type tables, `body/` the per-function
//! compiler (the typed IR and its retained bodies); `vocab/` the
//! compiled-language vocabulary (row label, type table, ops, primitives,
//! linkage);
//! `wasm/` is the structured core-wasm backend; `mods/` is the mod-tree law;
//! `host.rs` the one host-row lowering.
//!
//! PROVABLY PURE, and the dependency line IS the proof: this crate's
//! `[dependencies]` are `rut-ast`, `rut-abi`, `rut-wasmcheck`
//! and the pinned `wasm-encoder` — no fs, no paths, no net, no env, no
//! engine, no host, no runtime (the grep gate). The staging half lives
//! one crate up: `rut-driver` reads the world (the source zip, the
//! packer, the builtin tree), adds the rows to a [`Compiler`] builder
//! through its `add_pkg` door, and calls [`Compiler::compile`] once;
//! [`Compilation::emit_wasm`] answers the guest core-wasm module plus
//! its metadata; the engines consume that artifact — they never name
//! this crate's internals. The row vocabulary the driver stages
//! ([`StagedPkg`], the manifest data in [`Manifest`]) is this crate's
//! public input face.

// the stage-tree law — the source tree IS the pipeline: `pkg/` compiles
// ONE package (every stage of that compile under one tree)
mod pkg;

// the compiler's private compiled-language vocabulary: compiled row
// label, type ids/tables, semantic ops, primitive tables, linkage
mod vocab;

// the filed-node law's wrapper — every stored node rides `InFile`
mod filed;

// the key algebra: a package's program-wide identity
mod keyed;

// the Linker: the only minter of program ids
mod link;

// the typed intermediate representation (K7)
mod typed;

// the graph compiler — the orchestration (one table, one sink,
// topological order, owner-anchored generics)
mod graph;

// the package table + its resolve laws; the staged row vocabulary
mod session;

// the mod-tree law and the host-row lowering (the one row-lowering
// every lane shares)
mod host;
mod mods;

// the module-tree class — the frozen tree's pure mod-path/visibility
// laws and the builder that is its only constructor
mod module_tree;

// the manifest data (the rows the driver stages carry it) and the
// identity string laws — the pure halves of the bundle format; the
// JSONC grammar and the hashing stay in rut-driver
mod identity;
mod manifest;

/// The identity string laws — the `name@fp16` shape, the typed package
/// key, and the `deps/` directory group name.
pub use identity::{identity, is_identity, parse_identity, BadSpec, Spec, DEPS_DIR};
/// The manifest data and its pure validators — the rows the driver's
/// bundle grammar reads and builds on.
pub use manifest::{
    url_origin, valid_pkg_name, valid_registry_origin, valid_version, valid_version_request,
    version_satisfies, Builtin, HostProviders, Manifest, ManifestError, ProviderDecl, ProviderKind,
};
/// The specifier law's staged record (the driver, the lsp, and the
/// wasm spell it here — one home) and the pure resolver.
pub use mods::{
    refusal_msg, MidMiss, ModuleEdges, ModuleSource, SpecEdge, SpecLookup, SpecRefused,
};
/// The module-tree class — the frozen [`ModuleTree`] value (its pure
/// module-path/visibility laws), the only constructor
/// [`ModuleTreeBuilder`], the doubled-spelling record, and the re-export
/// edge walk's result.
pub use module_tree::{
    DoubledSpelling, ModuleId, ModuleTree, ModuleTreeBuilder, ReexportEdge, ReexportTarget,
};
/// The staged row vocabulary and the compiler's one-shot face — the
/// public input face the driver's load lane constructs and adds.
pub use session::{
    host_rows, Compilation, Compiler, HostBindingId, HostBindings, HostKey, HostRow,
    LoadedPackages, PackageDiag, StagedPkg,
};
/// The guest core-wasm emission face.
pub use wasm::{EmitError, Emitted, HostDemandRow, OfferSig};
/// The typed-IR module (compiler-private).
mod wasm;
