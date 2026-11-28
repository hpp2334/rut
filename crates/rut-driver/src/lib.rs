//! Pipeline driver: Ast ─► resolve ─► typecheck (fused with
//! body compilation, M1) ─► LIR ─► binary emit. The embedder doors:
//! the run chain (`RutRun::new()..compile()`) and
//! `compile_module` (the single-source lane). PROVABLY PURE: no fs,
//! no net, no walk, no `Path` anywhere in this crate (the grep gate)
//! — the directory walk, the `Source`/`DepRemote` traits, the
//! remotes, and the pack lanes live in `rut-native`.

pub(crate) mod session;

pub mod bundle;
pub mod compile;
pub mod decl;
pub(crate) mod graph;
pub mod loader;
pub mod lock;
pub mod mods;
pub mod pack;
pub mod run;
pub mod store;

pub use bundle::{parse_manifest, Manifest};
pub use compile::{
    compile_module, compile_program, compile_program_pre, compile_program_resolved, ir_dump_of,
    CompileOutput, ProgramOutput, SeedGroup, Seeds,
};
pub use decl::lower_decl_module;
pub use graph::GraphOutput;
pub use loader::{bundle_entry_pkg, sha256_hex};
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
pub use run::{
    declared_host_fns, host_pkg_ctx, Bundle, Compiled, Mounted, MountedBody, Offer, RunError,
    RutRun, Walk,
};
/// The parse mode the mount flavors speak (`Mode::Impl` for a lib
/// body tree, `Mode::Decl` for a host surface tree) — re-exported so
/// the FS/archive lanes can name the mount core's parameter.
pub use rut_ast::parser::Mode;
/// The file-module compile inputs (phase 3) — re-exported for the
/// tests and embedders that spell a unit's module layout directly.
pub use rut_lir::check::{ModInputs, ModScope};
pub use session::HostRow;
/// The global dep store's derivation core — addresses, file names,
/// the meta shape (`$RUT_HOME` resolution included): one helper set,
/// shared by the CLI's writer and every reader.
pub use store::{
    deps_dir, install_lock_path, parse_store_meta, run_cache_path, rut_home, store_artifact_name,
    store_dir, store_dir_keyed, store_format, store_meta_json, StoreMeta, StoreMetaError,
    ARTIFACT_STEM, CORE_DECL, CORE_MIRROR, DEPS_DIR, LOCKS_DIR, META_NAME, RUN_DIR,
    STORE_META_FORMAT_VERSION, UNPACK_DIR,
};
