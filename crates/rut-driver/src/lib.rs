//! Pipeline driver: the run-chain door over the pure engine. The
//! embedder door is the RUN CHAIN — the only compile door: compose a
//! frozen program ([`Bundle::parse`] over packed bytes, or
//! [`Bundle::builder`]), hand it to
//! `Session::builder()..bundle(..)..build()`, and `.compile()` it; read
//! the answer through [`CompiledRun`] (the diagnostics via
//! [`CompiledRun::diags`]/[`CompiledRun::render_diags`], the wasm summary via
//! [`CompiledRun::dump`], and the engine-neutral input via
//! [`CompiledRun::into_engine_input`]). The engine itself — the typed-IR
//! compiler, Linker and structured core-wasm backend — lives in
//! `rut-compiler` (its dependency line is exactly `rut-ast`, `rut-abi` and
//! `wasm-encoder`); this crate stages the
//! world: the package contract (`package` — manifest, lock, identity,
//! file names, provider files), the source-zip transport ([`bundle`] —
//! `entry`/`zip`/`srczip` plus the crate-internal entries-to-parsed-rows
//! `load`), the packer ([`Packer`] — `pack`'s `tree`/`walk`/`dir`/`check`),
//! the embedded builtin tree ([`BUILTIN_FILES`]), the frozen program
//! value (`program` — `Bundle`/`Pkg`/`Builder` and `Bundle::parse`), the
//! package door ([`Package`]), and the run chain (`run` — `Session`,
//! `CompiledRun`, `Diag`, `RunError`, the compile act). PROVABLY PURE: no fs, no
//! paths, no net, no env anywhere
//! in this crate (the grep gate) — the project tree reads through the
//! [`Fs`] seam, the deps through the [`Depot`] seam, and a directory
//! becomes a source zip through the packer's one door:
//! `Packer::builder(&fs, &depot)..build()..pack(&root)` → the bytes →
//! [`Bundle::parse`]. Every filesystem key is a canonical rooted
//! [`Key`] — hosts resolve an OS path once at the boundary
//! (`rut_native::resolve_cwd`) and pass `&Key`; relative steps are
//! [`Key::resolve`], never string joins or normalization. The code is
//! source-only: a dep rides as a source tree, never as an IR artifact.
//! The real filesystem, the wire, and the env law live in `rut-native`.

// the walls — WALL 1a (the rooted key), WALL 1 (the filesystem) and
// WALL 2 (the dep depot)
pub(crate) mod depot;
pub(crate) mod fs;
mod key;

// the shared JSONC front stage — the one located grammar behind the
// manifest, the lock, and the publication rewrites
pub(crate) mod jsonc;

// the package contract — manifest, lock, identity, file names, provider
// files
mod package;
// the frozen program value — Bundle/Pkg/Builder + the Bundle::parse wire
// entry
mod program;
mod provider;

// the flow — the packer (the directory's one door: reads, walk, dir
// staging, pre-pack checks)
pub mod pack;

// the door — the run chain (the only compile door): Session composes,
// CompiledRun carries the yield
mod run;

// the embedded builtin tree
pub mod builtin;
// the source-zip transport — entry/zip/srczip plus the entries-to-staged-rows
// load
pub mod bundle;

/// The toolchain's ONE embedded builtin tree — `builtin`, the language's
/// engine surface: every file, the package name, and its store-relative
/// mirror directory. The compiler mounts it, `rut install` mirrors it,
/// the editor mounts the same bytes.
pub use builtin::{BUILTIN_FILES, BUILTIN_MIRROR, BUILTIN_PKG};
/// The dep depot contract — where deps are put and read back with
/// their metadata: [`FileDepot`] over an [`Fs`] seam (the layout's
/// one home, keys private), [`EntryMeta`] (the vouching record), and
/// the CRUD face every dep crossing spells. One body: the source tree.
pub use depot::{DepEntry, Depot, DepotError, EntryMeta, FileDepot};
pub use fs::{Fs, FsError, Stat};
/// The rooted filesystem key — a canonical rooted logical absolute
/// path (`Key::root()`, `Key::resolve`, `Key::as_str`). The only key
/// type the [`Fs`] seam and the packer speak.
pub use key::Key;
/// The pack lane's error currency — everything else in `pack` is the
/// packer's sealed assembly ([`Packer`] is the door).
pub use pack::PackError;
/// The packer — the directory's one door: [`Packer::builder`] takes
/// the two seams and `pack(&root)` (a rooted [`Key`]) answers
/// [`Packed`] (the source-zip bytes — parse them back with
/// [`Bundle::parse`]).
pub use pack::{Packed, Packer, PackerBuilder};
pub use package::files::{MANIFEST_NAME, ROOT_MODULE};
/// Package/archive identity: the `name@<fp16>` string format and parser,
/// the package-name law, the `deps/` group name, the content fingerprint,
/// and the module path's string half (`parse_spec` → `Spec`).
pub use package::identity::{
    fp16_of_tree, identity, is_identity, parse_identity, parse_spec, pkg_fp, pkg_fp_with_providers,
    valid_pkg_name, BadSpec, DEPS_DIR,
};
/// The pin ledger: `rut.lock` parses and renders through here —
/// one lock per walk root, beside the root `rut.jsonc`.
pub use package::lock::{parse_lock, parse_lock_named, render_lock, LockError, LockFile, LockRow};
/// The manifest grammar and data: one located JSONC parse into the parsed
/// manifest (`Manifest`, parsed `Version`/`VersionRequest`, provider
/// declarations), the value laws, and the canonical renderer.
pub use package::manifest::{
    check_pkg_name, parse_manifest, parse_manifest_engine, parse_manifest_named, render_manifest,
    url_origin, valid_registry_origin, valid_version, valid_version_request, version_satisfies,
    Builtin, DepDescriptor, HostProviders, Manifest, ManifestError, ProviderDecl, ProviderKind,
    Version, VersionRequest,
};
/// One package-relative provider artifact file (path + bytes) supplied for
/// a hand-built package or read from a source tree/zip.
pub use package::provider_files::ProviderFileRecord;
/// THE PACKAGE — a source package as a library member folded with
/// `SessionBuilder::package`.
pub use package::Package;
/// THE PROGRAM VALUE — the frozen program closure: [`Bundle`]
/// (parse/builder + the reads), [`BundleBuilder`] (the compose lane),
/// [`Pkg`] (+ [`PkgBuilder`]) and [`MissingDep`] (the recorded-miss
/// record).
pub use program::{Bundle, BundleBuilder, MissWhy, MissingDep, Pkg, PkgBuilder};
/// Driver-side provider targets keyed by exact package `Spec`, plus the
/// rust host provider target record.
pub use provider::{ProviderTarget, RustProviderTarget};
/// The run chain's public face: [`Session`] (`Session::builder()` —
/// the compose door), [`CompiledRun`] — the yield, [`RunError`]. The
/// package model implements `rut_compiler::PackageInput` for the
/// compiler's static-dispatch compile entry; every program composes
/// through the frozen [`Bundle`] door.
pub use run::{CompiledRun, Diag, RunError, Session, SessionBuilder};
pub use rut_compiler::Spec;
pub use rut_compiler::{Emitted, HostDemandRow, OfferSig};
