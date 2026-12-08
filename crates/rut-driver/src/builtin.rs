//! The toolchain's ONE embedded builtin tree: `builtin`, the language's
//! engine surface (a lib whose `intrinsic` declarations the compiler
//! lowers). The compiler mounts it into every session, `rut install`
//! mirrors it to the store, and the editor mounts the same bytes — a
//! jump target and the compiled truth can never disagree.
//!
//! Paths are store-relative to the package's own directory
//! (`rut.jsonc`, `src/mod.rut`, …): a consumer writes them under
//! `$RUT_HOME/<pkg>/` (the LSP under `.rut/<pkg>/`).

use std::collections::BTreeMap;

use crate::bundle::Manifest;
use crate::mods::ModSource;
use crate::session::{Mounted, MountedBody};
use rut_ast::Vis;

/// The package name of the language's own lib — the one home is
/// [`rut_core::sym::ENGINE_PKG`].
pub use rut_core::sym::ENGINE_PKG as BUILTIN_PKG;
/// The store-relative directory `builtin` mirrors under.
pub const BUILTIN_MIRROR: &str = "builtin";

const BUILTIN_MANIFEST: &str = include_str!("../../../rut/builtin/rut.jsonc");
const BUILTIN_MOD: &str = include_str!("../../../rut/builtin/src/mod.rut");
const BUILTIN_PRIMITIVES: &str = include_str!("../../../rut/builtin/src/primitives.rut");
const BUILTIN_STACKTRACE: &str = include_str!("../../../rut/builtin/src/stacktrace.rut");
const BUILTIN_WEAK: &str = include_str!("../../../rut/builtin/src/weak.rut");
const BUILTIN_FUTURE: &str = include_str!("../../../rut/builtin/src/future.rut");
const BUILTIN_RUN_CONTEXT: &str = include_str!("../../../rut/builtin/src/run_context.rut");
const BUILTIN_DISPOSAL: &str = include_str!("../../../rut/builtin/src/disposal.rut");
const BUILTIN_CODEC: &str = include_str!("../../../rut/builtin/src/codec.rut");
const BUILTIN_MATH: &str = include_str!("../../../rut/builtin/src/math.rut");
const BUILTIN_TY: &str = include_str!("../../../rut/builtin/src/ty.rut");
const BUILTIN_REFLECT: &str = include_str!("../../../rut/builtin/src/reflect.rut");

/// Every embedded file of the `builtin` package: `(store-relative path,
/// source)`, manifest first.
pub const BUILTIN_FILES: &[(&str, &str)] = &[
    ("rut.jsonc", BUILTIN_MANIFEST),
    ("src/mod.rut", BUILTIN_MOD),
    ("src/primitives.rut", BUILTIN_PRIMITIVES),
    ("src/stacktrace.rut", BUILTIN_STACKTRACE),
    ("src/weak.rut", BUILTIN_WEAK),
    ("src/future.rut", BUILTIN_FUTURE),
    ("src/run_context.rut", BUILTIN_RUN_CONTEXT),
    ("src/disposal.rut", BUILTIN_DISPOSAL),
    ("src/codec.rut", BUILTIN_CODEC),
    ("src/math.rut", BUILTIN_MATH),
    ("src/ty.rut", BUILTIN_TY),
    ("src/reflect.rut", BUILTIN_REFLECT),
];

/// The embedded tree's source fingerprint — the mount law's identity
/// key: the std cut and the store mirror carry the same bytes through
/// other doors, and the mount ADOPTS the engine marker for them; a
/// forged variant's fingerprint diverges and the variant never gains
/// the engine-only exemptions. Computed over the src files (the root
/// body + every declared child), sorted.
pub(crate) fn source_fp(files: &[(&str, &str)]) -> String {
    crate::bundle::identity::fp16_of_tree(
        &files
            .iter()
            .map(|(p, t)| ((*p).to_string(), (*t).as_bytes().to_vec()))
            .collect::<Vec<_>>(),
    )
}

/// The mounted `builtin` lib: its root body, its declared child modules,
/// and its manifest.
pub(crate) fn builtin_pkg() -> Mounted {
    // The embedded manifest is the ENGINE's own — the user-manifest
    // reservation (`parse_manifest` refuses the package name for user
    // manifests) never applies to it, so the record is built directly.
    let manifest = Manifest {
        name: Some(BUILTIN_PKG.to_string()),
        ..Default::default()
    };
    let mut mods = BTreeMap::new();
    for (path, text, vis) in [
        ("primitives", BUILTIN_PRIMITIVES, Vis::Pub),
        ("stacktrace", BUILTIN_STACKTRACE, Vis::Pub),
        ("weak", BUILTIN_WEAK, Vis::Pub),
        ("future", BUILTIN_FUTURE, Vis::Pub),
        ("run_context", BUILTIN_RUN_CONTEXT, Vis::Pub),
        ("disposal", BUILTIN_DISPOSAL, Vis::Pub),
        ("codec", BUILTIN_CODEC, Vis::Pub),
        ("math", BUILTIN_MATH, Vis::Pub),
        ("ty", BUILTIN_TY, Vis::Pub),
        ("reflect", BUILTIN_REFLECT, Vis::Pub),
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
        spec: BUILTIN_PKG.to_string(),
        entry: manifest.entry.clone(),
        body: MountedBody::Source {
            text: BUILTIN_MOD.to_string(),
            is_decl: false,
        },
        mods,
        manifest,
        engine_core: true,
        ..Default::default()
    }
}
