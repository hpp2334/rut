//! Pipeline driver: the run-chain door over the pure engine. The
//! embedder door is the RUN CHAIN — the only compile door: compose a
//! frozen program ([`Bundle::parse`] over packed bytes, or
//! [`Bundle::builder`]), hand it to
//! `Session::builder()..bundle(..)..build()`, and `.compile()` it; read
//! the answer through [`Compiled`] (the diagnostics via
//! [`Compiled::diags`]/[`Compiled::render_diags`], the wasm summary via
//! [`Compiled::dump`], and the engine-neutral input via
//! [`Compiled::into_engine_input`]). The engine itself — the typed-IR
//! compiler, Linker and structured core-wasm backend — lives in
//! `rut-compiler` (its dependency line is exactly `rut-ast`, `rut-ir`,
//! `rut-abi`, `rut-wasmcheck` and `wasm-encoder`); this crate stages the
//! world: the source-zip format
//! ([`bundle`]), the packer ([`Packer`]), the embedded builtin tree
//! ([`BUILTIN_FILES`]), the package door ([`Package`]), and the mount
//! act that turns staged rows into a compile. PROVABLY PURE: no fs, no
//! paths, no net, no env anywhere
//! in this crate (the grep gate) — the project tree reads through the
//! [`Fs`] seam, the deps through the [`Depot`] seam, and a directory
//! becomes a source zip through the packer's one door:
//! `Packer::builder(&fs, &depot)..build()..pack(dir)` → the bytes →
//! [`Bundle::parse`]. The code is source-only: a dep rides as a source
//! tree, never as an IR artifact. The real filesystem, the wire, and
//! the env law live in `rut-native`.

// the seams — WALL 1 (the filesystem) and WALL 2 (the dep depot)
pub(crate) mod depot;
pub(crate) mod fs;

// the value
mod package;
mod program;
mod provider;

// the flow — the packer (the directory's one door)
pub mod pack;

// the door — the run chain (the only compile door); its mount act
// stages source-zip bytes into the engine's row vocabulary
mod run;

// the vocabulary — the bundle format, the embedded builtin tree, the
// lock grammar
pub mod builtin;
pub mod bundle;
mod lock;

/// The toolchain's ONE embedded builtin tree — `builtin`, the language's
/// engine surface: every file, the package name, and its store-relative
/// mirror directory. The compiler mounts it, `rut install` mirrors it,
/// the editor mounts the same bytes.
pub use builtin::{BUILTIN_FILES, BUILTIN_MIRROR, BUILTIN_PKG};
pub use bundle::{
    check_pkg_name, parse_manifest, parse_manifest_named, Builtin, HostProviders, Manifest,
    ProviderDecl, ProviderKind,
};
/// The dep depot contract — where deps are put and read back with
/// their metadata: [`FileDepot`] over an [`Fs`] seam (the layout's
/// one home, keys private), [`EntryMeta`] (the vouching record), and
/// the CRUD face every dep crossing spells. One body: the source tree.
pub use depot::{DepEntry, Depot, DepotError, EntryMeta, FileDepot};
pub use fs::{Fs, FsError, Stat};
/// The pin ledger: `rut.lock` parses and renders through here —
/// one lock per walk root, beside the root `rut.jsonc`.
pub use lock::{parse_lock, parse_lock_named, render_lock, LockError, LockFile, LockRow};
/// The pack lane's error currency — everything else in `pack` is the
/// packer's sealed assembly ([`Packer`] is the door).
pub use pack::PackError;
/// The packer — the directory's one door: [`Packer::builder`] takes
/// the two seams and `pack(dir)` answers [`Packed`] (the source-zip
/// bytes — parse them back with [`Bundle::parse`]).
pub use pack::{Packed, Packer, PackerBuilder};
/// THE PACKAGE — a source package as a library member folded with
/// `SessionBuilder::package`.
pub use package::Package;
/// THE PROGRAM VALUE — the frozen program closure: [`Bundle`]
/// (parse/builder + the reads), [`BundleBuilder`] (the compose lane),
/// [`Pkg`] (+ [`PkgBuilder`]) and [`MissingDep`] (the recorded-miss
/// record).
pub use program::{Bundle, BundleBuilder, MissWhy, MissingDep, Pkg, PkgBuilder};
/// Driver-side provider artifact records keyed by exact package `Spec`,
/// plus the rust host provider target record.
pub use provider::{ProviderFileRecord, ProviderTarget, RustProviderTarget};
/// The run chain's public face: [`Session`] (`Session::builder()` —
/// the compose door), [`Compiled`] — the yield, [`RunError`]. The
/// staged vocabulary ([`rut_compiler::StagedPkg`], the walk's rows) and
/// the engine's faces (the graph, the link pass) answer at
/// `rut_compiler`'s root — every program composes through the frozen
/// [`Bundle`] door.
pub use run::{Compiled, Diag, RunError, Session, SessionBuilder};
pub use rut_compiler::{Emitted, HostDemandRow, OfferSig};
