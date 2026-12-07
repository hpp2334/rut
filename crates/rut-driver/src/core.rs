//! The toolchain's ONE embedded core tree: `core` (a lib) and
//! `core_host` (the engine's host surface). The compiler mounts both
//! into every session, `rut install` mirrors both to the store, and the
//! editor mounts the same bytes — a jump target and the compiled truth
//! can never disagree.
//!
//! Paths are store-relative to each package's own directory
//! (`rut.jsonc`, `src/mod.rut`, …): a consumer writes them under
//! `$RUT_HOME/<pkg>/` (the LSP under `.rut/<pkg>/`).

use std::collections::BTreeMap;

use crate::decl::lower_decl_module;
use crate::mods::ModSource;
use crate::session::{Mounted, MountedBody};
use rut_ast::Vis;

/// The package name of the language's own lib — the one home is
/// [`rut_core::sym::ENGINE_PKG`]; the public driver name stays until
/// Phase 5's rename.
pub use rut_core::sym::ENGINE_PKG as CORE_PKG;
/// The package name of the engine's stateful host surface.
pub const CORE_HOST_PKG: &str = "core_host";
/// The store-relative directory `core` mirrors under.
pub const CORE_MIRROR: &str = "core";
/// The store-relative directory `core_host` mirrors under.
pub const CORE_HOST_MIRROR: &str = "core_host";

const CORE_MANIFEST: &str = include_str!("../../../rut/core/rut.jsonc");
const CORE_MOD: &str = include_str!("../../../rut/core/src/mod.rut");
const CORE_PRIMITIVES: &str = include_str!("../../../rut/core/src/primitives.rut");
const CORE_STACKTRACE: &str = include_str!("../../../rut/core/src/stacktrace.rut");
const CORE_WEAK: &str = include_str!("../../../rut/core/src/weak.rut");
const CORE_FUTURE: &str = include_str!("../../../rut/core/src/future.rut");
const CORE_RUN_CONTEXT: &str = include_str!("../../../rut/core/src/run_context.rut");
const CORE_DISPOSAL: &str = include_str!("../../../rut/core/src/disposal.rut");
const CORE_CODEC: &str = include_str!("../../../rut/core/src/codec.rut");
const CORE_MATH: &str = include_str!("../../../rut/core/src/math.rut");
const CORE_TY: &str = include_str!("../../../rut/core/src/ty.rut");
const CORE_REFLECT: &str = include_str!("../../../rut/core/src/reflect.rut");

const CORE_HOST_MANIFEST: &str = include_str!("../../../rut/core_host/rut.jsonc");
const CORE_HOST_DECL: &str = include_str!("../../../rut/core_host/src/core.d.rut");

/// Every embedded file of the `core` package: `(store-relative path,
/// source)`, manifest first.
pub const CORE_FILES: &[(&str, &str)] = &[
    ("rut.jsonc", CORE_MANIFEST),
    ("src/mod.rut", CORE_MOD),
    ("src/primitives.rut", CORE_PRIMITIVES),
    ("src/stacktrace.rut", CORE_STACKTRACE),
    ("src/weak.rut", CORE_WEAK),
    ("src/future.rut", CORE_FUTURE),
    ("src/run_context.rut", CORE_RUN_CONTEXT),
    ("src/disposal.rut", CORE_DISPOSAL),
    ("src/codec.rut", CORE_CODEC),
    ("src/math.rut", CORE_MATH),
    ("src/ty.rut", CORE_TY),
    ("src/reflect.rut", CORE_REFLECT),
];

/// Every embedded file of the `core_host` package: `(store-relative
/// path, source)`, manifest first.
pub const CORE_HOST_FILES: &[(&str, &str)] = &[
    ("rut.jsonc", CORE_HOST_MANIFEST),
    ("src/core.d.rut", CORE_HOST_DECL),
];

/// The embedded tree's source fingerprint — the mount law's identity
/// key: the std cut and the store mirror carry the same bytes through
/// other doors, and the mount ADOPTS the engine marker for them; a
/// forged variant's fingerprint diverges and the variant never gains
/// the core-only exemptions. Computed over the src files (the root
/// body + every declared child), sorted.
pub(crate) fn source_fp(files: &[(&str, &str)]) -> String {
    crate::bundle::identity::fp16_of_tree(
        &files
            .iter()
            .map(|(p, t)| ((*p).to_string(), (*t).as_bytes().to_vec()))
            .collect::<Vec<_>>(),
    )
}

/// The mounted `core` lib: its root body, its declared child modules,
/// and its parsed manifest (the `core_host` dep).
pub(crate) fn core_pkg() -> Mounted {
    let manifest =
        crate::bundle::parse_manifest(CORE_MANIFEST).expect("the embedded core manifest parses");
    let mut mods = BTreeMap::new();
    for (path, text, vis) in [
        ("primitives", CORE_PRIMITIVES, Vis::Pub),
        ("stacktrace", CORE_STACKTRACE, Vis::Pub),
        ("weak", CORE_WEAK, Vis::Pub),
        ("future", CORE_FUTURE, Vis::Pub),
        ("run_context", CORE_RUN_CONTEXT, Vis::Pub),
        ("disposal", CORE_DISPOSAL, Vis::Pub),
        ("codec", CORE_CODEC, Vis::Pub),
        ("math", CORE_MATH, Vis::Pub),
        ("ty", CORE_TY, Vis::Pub),
        ("reflect", CORE_REFLECT, Vis::Pub),
    ] {
        mods.insert(
            path.to_string(),
            ModSource {
                path: path.to_string(),
                vis,
                text: text.to_string(),
                file: format!("{path}.rut"),
            },
        );
    }
    Mounted {
        spec: CORE_PKG.to_string(),
        entry: manifest.entry.clone(),
        body: MountedBody::Source {
            text: CORE_MOD.to_string(),
            is_decl: false,
        },
        mods,
        manifest,
        engine_core: true,
        ..Default::default()
    }
}

/// The mounted `core_host` host package: its decl lowered to host rows
/// (the engine binds the bodies; an embedder never registers them).
pub(crate) fn core_host_pkg() -> Mounted {
    let manifest = crate::bundle::parse_manifest(CORE_HOST_MANIFEST)
        .expect("the embedded core_host manifest parses");
    let mut m = lower_decl_module(CORE_HOST_DECL, &BTreeMap::new(), "core_host/src/core.d.rut")
        .expect("the embedded core_host surface lowers");
    m.spec = CORE_HOST_PKG.to_string();
    m.manifest = manifest;
    m.engine_core = true;
    m
}
