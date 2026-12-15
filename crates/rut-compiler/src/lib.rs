//! rut-compiler — the pure engine: multi ASTs in, ONE linked IR
//! program out. The fused middle-end (`check/` — resolve + typecheck —
//! and `lir/` — body compilation producing `rut-ir`'s `FuncCode`
//! bytecode), the graph compiler (`graph/` — every mounted package
//! compiles under its own scope, post-order), the pipeline front
//! (`compile/` — parse → check → LIR per unit, the seed types, the IR
//! dump), the compile-time mount table (`session/`), the mod-tree law
//! (`mods/`), the host-row lowering (`host.rs` — the one row-lowering
//! every lane shares), and the mechanical link pass (`link.rs` —
//! relocation and merge). The fusion of `check/` and `lir/` is the M1
//! design, not an accident: the typechecker's monomorphization queue
//! (`check/inst.rs`) drives the body compiler (`lir::FnCompiler`) and
//! the body compiler reports back through `check::Ctx`.
//!
//! PROVABLY PURE, and the dependency line IS the proof: this crate's
//! `[dependencies]` are exactly `rut-ast` + `rut-ir` — no fs, no
//! paths, no net, no env, no VM, no driver (the grep gate). The
//! staging half lives one crate up: `rut-driver` reads the world (the
//! source zip, the packer, the builtin tree), mounts the rows through
//! [`session::Session`]'s public mount door, and calls
//! [`graph::compile_graph`]; the VM consumes the linked program — it
//! never names this crate. The row vocabulary the driver stages
//! ([`Mounted`], the manifest data in [`manifest`]) is this crate's
//! public input face.

// the fused middle-end — resolve + typecheck with body compilation
pub mod check;
pub mod lir;

// the graph compiler — the orchestration (per-pkg scopes, post-order
// link order, owner-anchored generics)
pub mod graph;

// the pipeline — the engine room: per-unit pre lane, the seed types,
// the IR dump
pub mod compile;

// the mount table + its resolve laws; the staged row vocabulary
pub mod session;

// the mod-tree law and the host-row lowering (the one row-lowering
// every lane shares)
pub mod host;
pub mod mods;

// the mechanical link pass (relocation and merge, arithmetic only)
pub mod link;

// the manifest data (the rows the driver stages carry it) and the
// identity string laws — the pure halves of the bundle format; the
// JSONC grammar and the hashing stay in rut-driver
pub mod identity;
pub mod manifest;

/// The wasm envelope's compile record — `ir_dump` rides
/// [`compile::CompileOutput::ir_dump`]-shaped reads on the driver's
/// `Compiled`.
pub use compile::CompileOutput;
/// A linked module graph.
pub use graph::GraphOutput;
/// The link pass's public face — [`link`](mod@link) (merge module
/// binaries into one program) and [`LinkError`].
pub use link::{link, LinkError};
/// The mod-tree law's mounted child record (the driver, the lsp, and
/// the wasm spell it here — one home).
pub use mods::ModSource;
/// The staged row vocabulary — the public input face the driver's
/// load lane constructs and mounts.
pub use session::{HostRow, Mounted};

// the test facade (`src/testing.rs`) — the ONE sanctioned
// test-adjacent src file: wrappers, re-exports, and feature doors for
// the integration suites in `tests/`. The self dev-dependency enables
// the feature for this crate's own test targets only, so a normal
// build never compiles the module and no public path to a wrapped
// door exists.
#[cfg(feature = "test-internal")]
pub mod testing;
