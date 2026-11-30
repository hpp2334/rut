//! Pipeline driver: Ast ─► resolve ─► typecheck (fused with
//! body compilation, M1) ─► LIR ─► binary emit. The embedder door is
//! the RUN CHAIN — the only compile door: compose a frozen program
//! ([`Bundle::parse`] over packed bytes, or [`Bundle::builder`]), hand
//! it to `Session::builder()..bundle(..)..host(..)..build()`, and
//! `.compile()` it; read the answer through [`Compiled`] (the graph's
//! diagnostics and the dump via [`Compiled::ir_dump`]). PROVABLY PURE:
//! no fs, no paths, no net, no env anywhere in this crate (the grep
//! gate) — the project tree reads through the [`Fs`] seam, the deps
//! through the [`Depot`] seam, and a directory becomes a program
//! through the packer's one door:
//! `Packer::builder(&fs, &depot)..build()..pack(dir)` → the bytes →
//! [`Bundle::parse`]. The real filesystem, the wire, and the env law
//! live in `rut-native`.

pub(crate) mod session;

pub mod bundle;
mod compile;
pub mod decl;
pub(crate) mod depot;
pub(crate) mod fs;
pub(crate) mod graph;
pub mod loader;
mod lock;
pub mod mods;
pub mod pack;
mod program;
mod run;

pub use bundle::{parse_manifest, Manifest};
/// The wasm envelope's compile record — `ir_dump` rides
/// [`Compiled::ir_dump`] (the record's own door; no free fn on the
/// crate root).
pub use compile::CompileOutput;
/// The decl surface: the core prelude's canonical embed and its
/// store-mirror tail — the toolchain's core-mirror paths, DECL
/// vocabulary.
pub use decl::{lower_decl_module, CORE_DECL, CORE_MIRROR};
/// The dep depot contract — where deps are put and read back with
/// their metadata: [`FileDepot`] over an [`Fs`] seam (the layout's
/// one home, keys private), [`EntryMeta`] (the vouching record), and
/// the CRUD face every dep crossing spells.
pub use depot::{DepBody, DepEntry, Depot, DepotError, EntryMeta, FileDepot};
pub use fs::{Fs, FsError, Stat};
pub use graph::GraphOutput;
/// The pin law's arithmetic — public while the CLI's run-key law and
/// the tests' fixture pins hash by it; the depot's hashing door is
/// [`EntryMeta::of`].
pub use loader::sha256_hex;
/// The pin ledger: `rut.lock` parses and renders through here —
/// one lock per walk root, beside the root `rut.jsonc`.
pub use lock::{parse_lock, render_lock, LockError, LockFile, LockRow};
/// The mod-tree law's public face — exactly the children-map record
/// and the `rut.mods` grammar (the discovery machinery — the probe
/// family and the decl-row collector — is the walk's own, crate
/// internal).
pub use mods::{parse_rows, ModSource};
/// The pack lane's error currency — everything else in `pack` is the
/// packer's sealed assembly ([`Packer`] is the door).
pub use pack::PackError;
/// The packer — the directory's one door: [`Packer::builder`] takes
/// the two seams, the knobs (`mode`/`strip`) ride the builder, and
/// `pack(dir)` answers [`Packed`] (the bytes — parse them back with
/// [`Bundle::parse`]).
pub use pack::{PackMode, Packed, Packer, PackerBuilder};
/// THE PROGRAM VALUE — the frozen program closure: [`Bundle`]
/// (parse/builder + the reads), [`BundleBuilder`] (the compose lane),
/// [`Pkg`] (+ [`PkgBuilder`]) and [`MissingDep`] (the recorded-miss
/// record).
pub use program::{Bundle, BundleBuilder, MissWhy, MissingDep, Pkg, PkgBuilder};
/// The run chain's public face: [`Session`] (`Session::builder()` —
/// the compose door), [`Compiled`] — the yield, [`RunError`]. The rest
/// of the list is the interim coexistence the staged vocabulary's
/// live consumers still spell (the walk lanes' phase seals it): each
/// name here answers a consumer outside the crate.
pub use run::{
    declared_host_fns, host_pkg_ctx, Compiled, Mounted, MountedBody, Offer, RunError, RutRun,
    Session, SessionBuilder, Walk,
};
/// The parse mode the mount flavors speak (`Mode::Impl` for a lib
/// body tree, `Mode::Decl` for a host surface tree) — re-exported so
/// the FS/archive lanes can name the mount core's parameter.
pub use rut_ast::parser::Mode;
/// Structurally public: the payload type of the public
/// `MountedBody::Host` variant (a host pkg's declared rows).
pub use session::HostRow;
