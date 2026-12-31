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
//! `[dependencies]` are `rut-ast`, `rut-abi` and the pinned
//! `wasm-encoder` — no fs, no paths, no net, no env, no engine, no host,
//! no runtime (the grep gate). The package model lives one crate up:
//! `rut-driver` owns the manifest, version/identity parsing, the parsed
//! module documents and the package name tables, and implements
//! [`PackageInput`]; the compiler consumes `&[P]` through
//! [`Compiler::compile`] with static dispatch. [`Compilation::diags`]
//! answers structured diagnostics and [`Compilation::emit_wasm`] answers
//! the guest core-wasm module plus its metadata; the engines validate and
//! consume that artifact — they never name this crate's internals.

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

// the package table + its resolve laws and the minimal package input seam
mod input;
mod session;

// the mod-tree law and the host-row lowering (the one row-lowering
// every lane shares)
mod host;
mod mods;

// the module-tree class — the frozen tree's pure mod-path/visibility
// laws and the builder that is its only constructor
mod module_tree;

// the minimal package key — name + content fingerprint; the package
// model owns identity parsing/validation
mod key;

/// The minimal package key and the package input contract.
pub use input::PackageInput;
pub use key::Spec;
/// The pure specifier law — the module path → name law, the specifier
/// resolver and the refusal vocabulary. Loader parsing/staging lives in the
/// package model.
pub use mods::{refusal_msg, ModuleEdges, SpecRefused};
/// The module-tree class — the frozen [`ModuleTree`] value (its pure
/// module-path/visibility laws), the only constructor
/// [`ModuleTreeBuilder`], the doubled-spelling record, and the re-export
/// edge walk's result.
pub use module_tree::{
    DoubledSpelling, ModuleId, ModuleTree, ModuleTreeBuilder, ReexportEdge, ReexportTarget,
};
/// The compiler's one-shot face (host-row identity stays compiler-internal;
/// the emitted `HostDemandRow` records are the public data face).
pub use session::{Compilation, Compiler, PackageDiag};
/// The guest core-wasm emission face.
pub use wasm::{EmitError, Emitted, HostDemandRow, OfferSig};
/// The typed-IR module (compiler-private).
mod wasm;
