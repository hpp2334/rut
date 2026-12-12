//! Pipeline driver: Ast ─► resolve ─► typecheck (fused with
//! body compilation, M1) ─► LIR. The embedder door is
//! the RUN CHAIN — the only compile door: compose a frozen program
//! ([`Bundle::parse`] over packed bytes, or [`Bundle::builder`]), hand
//! it to `Session::builder()..bundle(..)..host(..)..build()`, and
//! `.compile()` it; read the answer through [`Compiled`] (the graph's
//! diagnostics and the dump via [`Compiled::ir_dump`]). PROVABLY PURE:
//! no fs, no paths, no net, no env anywhere in this crate (the grep
//! gate) — the project tree reads through the [`Fs`] seam, the deps
//! through the [`Depot`] seam, and a directory becomes a source zip
//! through the packer's one door:
//! `Packer::builder(&fs, &depot)..build()..pack(dir)` → the bytes →
//! [`Bundle::parse`]. The code is source-only: a dep rides as a source
//! tree, never as an IR artifact. The real filesystem, the wire, and
//! the env law live in `rut-native`.

// the seams — WALL 1 (the filesystem) and WALL 2 (the dep depot)
pub(crate) mod depot;
pub(crate) mod fs;

// the value
mod program;

// the flow — the packer (the directory's one door)
pub mod pack;

// the door — the run chain (the only compile door)
mod run;

// the engine room — the mount store, the graph compiler, the
// pipeline (all sealed)
mod compile;
pub(crate) mod graph;
pub(crate) mod session;

// the compile/link half — the mechanical link pass (relocation and
// merge, arithmetic only); instantiate's semantic work is the graph
// lane above
pub mod link;

// the vocabulary — the bundle format, the mod-tree law, the decl
// surface, the lock grammar
pub mod builtin;
pub mod bundle;
pub mod decl;
mod lock;
pub mod mods;

/// The toolchain's ONE embedded builtin tree — `builtin`, the language's
/// engine surface: every file, the package name, and its store-relative
/// mirror directory. The compiler mounts it, `rut install` mirrors it,
/// the editor mounts the same bytes.
pub use builtin::{BUILTIN_FILES, BUILTIN_MIRROR, BUILTIN_PKG};
pub use bundle::{parse_manifest, Builtin, Manifest};
/// The wasm envelope's compile record — `ir_dump` rides
/// [`Compiled::ir_dump`] (the record's own door; no free fn on the
/// crate root).
pub use compile::CompileOutput;
/// The dep depot contract — where deps are put and read back with
/// their metadata: [`FileDepot`] over an [`Fs`] seam (the layout's
/// one home, keys private), [`EntryMeta`] (the vouching record), and
/// the CRUD face every dep crossing spells. One body: the source tree.
pub use depot::{DepEntry, Depot, DepotError, EntryMeta, FileDepot};
pub use fs::{Fs, FsError, Stat};
pub use graph::GraphOutput;
/// The link pass's public face — [`link`](mod@link) (merge module
/// binaries into one program) and [`LinkError`];
/// [`link::flatten`] is the single-module form.
pub use link::{link, LinkError};
/// The pin ledger: `rut.lock` parses and renders through here —
/// one lock per walk root, beside the root `rut.jsonc`.
pub use lock::{parse_lock, render_lock, LockError, LockFile, LockRow};
/// The mod-tree law's public face — the mounted child record. The
/// discovery machinery (the probe family, the decl-row collector, the
/// mount core) is the walk's own, crate internal.
pub use mods::ModSource;
/// The pack lane's error currency — everything else in `pack` is the
/// packer's sealed assembly ([`Packer`] is the door).
pub use pack::PackError;
/// The packer — the directory's one door: [`Packer::builder`] takes
/// the two seams and `pack(dir)` answers [`Packed`] (the source-zip
/// bytes — parse them back with [`Bundle::parse`]).
pub use pack::{Packed, Packer, PackerBuilder};
/// THE PROGRAM VALUE — the frozen program closure: [`Bundle`]
/// (parse/builder + the reads), [`BundleBuilder`] (the compose lane),
/// [`Pkg`] (+ [`PkgBuilder`]) and [`MissingDep`] (the recorded-miss
/// record).
pub use program::{Bundle, BundleBuilder, MissWhy, MissingDep, Pkg, PkgBuilder};
/// The run chain's public face: [`Session`] (`Session::builder()` —
/// the compose door), [`Compiled`] — the yield, [`RunError`]. The
/// staged vocabulary (the walk's `Mounted`s, the fluent chain) is
/// crate-internal: every program composes through the frozen
/// [`Bundle`] door.
pub use run::{Compiled, RunError, Session, SessionBuilder};
/// The parse mode the mount flavors speak (`Mode::Impl` for a lib
/// body tree, `Mode::Decl` for a host surface tree) — re-exported so
/// the FS/archive lanes can name the mount core's parameter.
pub use rut_ast::parser::Mode;
