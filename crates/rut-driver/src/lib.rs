//! Pipeline driver: Ast ─► resolve ─► typecheck (fused with
//! body compilation, M1) ─► LIR ─► binary emit. The embedder doors:
//! the run chain (`RutRun::new()..compile()`) and
//! `compile_module` (the single-source lane). PROVABLY PURE: no fs,
//! no net, no `Path`, no env anywhere in this crate (the grep gate) —
//! the project tree reads through the [`Fs`] seam, the deps through
//! the [`Depot`] seam, and the directory walk is the pack flow's own
//! discovery engine (`pack::walk`) over those two seams. The real
//! filesystem, the wire, and the env law live in `rut-native`.

pub(crate) mod session;

pub mod bundle;
pub mod compile;
pub mod decl;
pub(crate) mod depot;
pub(crate) mod fs;
pub(crate) mod graph;
pub mod loader;
pub mod lock;
pub mod mods;
pub mod pack;
mod program;
pub mod run;

pub use bundle::{parse_manifest, Manifest};
pub use compile::{
    compile_module, compile_program, compile_program_pre, compile_program_resolved, ir_dump_of,
    CompileOutput, ProgramOutput, SeedGroup, Seeds,
};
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
/// The pin law's arithmetic — public while the flat cache lives in
/// rut-native (its entries name themselves by it); the depot's hashing
/// door is [`EntryMeta::of`].
pub use loader::sha256_hex;
/// The pin ledger: `rut.lock` parses and renders through here —
/// one lock per walk root, beside the root `rut.jsonc`.
pub use lock::{parse_lock, render_lock, LockError, LockFile, LockRow};
pub use mods::{
    collect_module_set, mod_edges_of, mount_edges, mount_mod_children, Child, ChildLookup, Edge,
    ModSource, ModuleSet, ModuleUnit, Refusal,
};
pub use pack::{
    lower_rows_envelope, pack, pack_inline_pkg, rows_agree, Archive, PackError, PackOpts,
    PackWorld, PkgSource, FORMAT_VERSION,
};
/// THE PROGRAM VALUE — the frozen program closure: [`Bundle`]
/// (parse/builder + the reads), [`BundleBuilder`] (the compose lane),
/// [`Pkg`] (+ [`PkgBuilder`]) and [`MissingDep`] (the recorded-miss
/// record).
pub use program::{Bundle, BundleBuilder, MissWhy, MissingDep, Pkg, PkgBuilder};
pub use run::{
    declared_host_fns, host_pkg_ctx, Compiled, Mounted, MountedBody, Offer, RunError, RutRun,
    Session, SessionBuilder, Walk,
};
/// The parse mode the mount flavors speak (`Mode::Impl` for a lib
/// body tree, `Mode::Decl` for a host surface tree) — re-exported so
/// the FS/archive lanes can name the mount core's parameter.
pub use rut_ast::parser::Mode;
/// The file-module compile inputs (phase 3) — re-exported for the
/// tests and embedders that spell a unit's module layout directly.
pub use rut_lir::check::{ModInputs, ModScope};
pub use session::HostRow;
