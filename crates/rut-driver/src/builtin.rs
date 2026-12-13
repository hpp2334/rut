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

use crate::bundle::{parse_manifest_engine, Builtin};
use rut_ast::Vis;
use rut_compiler::mods::ModSource;
use rut_compiler::{Mounted, MountedBody};

/// The package name of the language's own lib — the one home is
/// [`rut_ir::sym::ENGINE_PKG`].
pub use rut_ir::sym::ENGINE_PKG as BUILTIN_PKG;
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

/// A mounted pkg's source-tree fingerprint — the mount law's identity
/// key: for a lib, the root body (`src/mod.rut`) plus every
/// declared child's file; for a host pkg, its root surface. Files
/// are length-framed and sorted by the identity hasher's
/// `fp16_of_tree`. The manifest is not part of the identity (its
/// parsed form is what rides; the gate's own flag reads it).
/// `None` when the body carries no source (a compiled group mounts
/// under its identity, never a reserved bare name). (Was a method on
/// the staged row; it hashes bytes, so it lives beside the embedded
/// tree — the pure compiler cannot spell sha256.)
fn source_fingerprint(pkg: &Mounted, root: &str) -> Option<String> {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    match &pkg.body {
        MountedBody::Source {
            text,
            is_decl: false,
        } => {
            files.push((root.to_string(), text.clone().into_bytes()));
        }
        MountedBody::Host { root_surface, .. } => {
            files.push((root.to_string(), root_surface.clone()?.into_bytes()));
        }
        _ => return None,
    }
    for m in pkg.mods.values() {
        files.push((format!("src/{}", m.file), m.text.clone().into_bytes()));
    }
    Some(crate::bundle::identity::fp16_of_tree(&files))
}

/// Is this pkg byte-identical to the engine's embedded tree of its
/// own name? (the mount law's adoption key — a walk/pack/store
/// door carrying the REAL bytes gains the marker; a forged
/// variant's fingerprint diverges)
fn is_engine_tree(pkg: &Mounted) -> bool {
    let (files, root): (&[(&str, &str)], &str) = match pkg.spec.as_str() {
        s if s == BUILTIN_PKG => (&BUILTIN_FILES[1..], "src/mod.rut"),
        _ => return false,
    };
    let Some(fp) = source_fingerprint(pkg, root) else {
        return false;
    };
    fp == source_fp(files)
}

/// The core-only exemptions' identity law, at the mount lane: a pkg
/// claiming `builtin` gains the engine marker only by carrying the
/// ENGINE tree's own bytes (the std cut and the store mirror do; a
/// forged variant's fingerprint diverges and the variant mounts
/// non-exempt — the gates treat it as what it is). The claim itself is
/// never refused: the lanes are legitimate (the cut, the CDN artifact,
/// a path dep), the forgery just never gains the raw rows. The run
/// chain calls this on every pkg just before it mounts into the
/// engine's table (the marker is SET data there — the compiler cannot
/// see the embedded bytes).
pub(crate) fn adopt_engine_marker(pkg: &mut Mounted) {
    if !pkg.engine_core && (pkg.spec == BUILTIN_PKG) && is_engine_tree(pkg) {
        pkg.engine_core = true;
    }
}

/// The mounted `builtin` lib: its root body, its declared child modules,
/// and its manifest.
pub(crate) fn builtin_pkg() -> Mounted {
    // The provider's truth is the FILE, once: the engine parses its own
    // `rut/builtin/rut.jsonc` bytes — the capability surface is
    // reviewable as a manifest diff on BOTH ends (a code-built record
    // would be the second truth). The engine door lifts the
    // user-manifest reservation: the record IS the reserved name.
    let manifest =
        parse_manifest_engine(BUILTIN_MANIFEST).expect("the embedded builtin manifest parses");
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
    // The triangle's construction-time assertions — loud failures, both
    // directions: every engine-declared key names a module of this
    // table (rename drift), and every grammar key is declared true by
    // the engine's own manifest (the forgotten-line drift — without it
    // a dropped line silently ungates the surface: fail-open).
    for key in manifest.builtin.declared_keys() {
        assert!(
            mods.contains_key(key),
            "the builtin manifest declares `{key}` but the embedded tree has no such module",
        );
    }
    for key in Builtin::ALL_KEYS {
        assert!(
            manifest.builtin.declares(key),
            "the grammar key `{key}` is not declared by the builtin manifest — the gated surface would fail open",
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
