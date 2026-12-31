//! The toolchain's ONE embedded builtin tree: `builtin`, the language's
//! engine surface (a lib whose `intrinsic` declarations the compiler
//! lowers). The compiler loads it into every session, `rut install`
//! mirrors it to the store, and the editor mounts the same bytes — a
//! jump target and the compiled truth can never disagree.
//!
//! Paths are store-relative to the package's own directory
//! (`rut.jsonc`, `src/index.rut`, …): a consumer writes them under
//! `$RUT_HOME/<pkg>/` (the LSP under `.rut/<pkg>/`).

use std::collections::BTreeMap;

use crate::bundle::{parse_manifest_engine, pkg_fp, Builtin};
use rut_compiler::ModuleSource;
use rut_compiler::Spec;
use rut_compiler::StagedPkg;

/// The package name of the language's own lib — the one home is
/// [`rut_ast::sym::ENGINE_PKG`].
pub use rut_ast::sym::ENGINE_PKG as BUILTIN_PKG;
/// The store-relative directory `builtin` mirrors under.
pub const BUILTIN_MIRROR: &str = "builtin";

const BUILTIN_MANIFEST: &str = include_str!("../builtin/rut.jsonc");
const BUILTIN_MOD: &str = include_str!("../builtin/src/index.rut");
const BUILTIN_PRIMITIVES: &str = include_str!("../builtin/src/primitives.rut");
const BUILTIN_STACKTRACE: &str = include_str!("../builtin/src/stacktrace.rut");
const BUILTIN_WEAK: &str = include_str!("../builtin/src/weak.rut");
const BUILTIN_FUTURE: &str = include_str!("../builtin/src/future.rut");
const BUILTIN_DISPOSAL: &str = include_str!("../builtin/src/disposal.rut");
const BUILTIN_CODEC: &str = include_str!("../builtin/src/codec.rut");
const BUILTIN_MATH: &str = include_str!("../builtin/src/math.rut");
const BUILTIN_TY: &str = include_str!("../builtin/src/ty.rut");
const BUILTIN_REFLECT: &str = include_str!("../builtin/src/reflect.rut");
const BUILTIN_LAUNCHER: &str = include_str!("../builtin/src/launcher.rut");
const BUILTIN_ASYNC: &str = include_str!("../builtin/src/async.rut");

/// Every embedded file of the `builtin` package: `(store-relative path,
/// source)`, manifest first.
pub const BUILTIN_FILES: &[(&str, &str)] = &[
    ("rut.jsonc", BUILTIN_MANIFEST),
    ("src/index.rut", BUILTIN_MOD),
    ("src/primitives.rut", BUILTIN_PRIMITIVES),
    ("src/stacktrace.rut", BUILTIN_STACKTRACE),
    ("src/weak.rut", BUILTIN_WEAK),
    ("src/future.rut", BUILTIN_FUTURE),
    ("src/disposal.rut", BUILTIN_DISPOSAL),
    ("src/codec.rut", BUILTIN_CODEC),
    ("src/math.rut", BUILTIN_MATH),
    ("src/ty.rut", BUILTIN_TY),
    ("src/reflect.rut", BUILTIN_REFLECT),
    ("src/launcher.rut", BUILTIN_LAUNCHER),
    ("src/async.rut", BUILTIN_ASYNC),
];

/// The embedded tree's source fingerprint — the load law's identity
/// key: the engine's own cut and the store mirror carry the same bytes
/// through other doors, and the compose door ADOPTS the engine marker
/// for them; a
/// forged variant's fingerprint diverges and the variant never gains
/// the engine-only exemptions. Computed over the src files (the root
/// body + every declared child), sorted.
pub(crate) fn source_fp(files: &[(&str, &str)]) -> u64 {
    crate::bundle::identity::tree_fp(files.iter().copied())
}

/// A staged pkg's source-tree fingerprint — the load law's identity
/// key: the root body (`src/index.rut`) plus every declared child's
/// file. Files are length-framed and sorted by the identity hasher's
/// arithmetic, over the SAME store-relative paths the embedded list
/// carries. The manifest is not part of the identity (its parsed form
/// is what rides; the gate's own flag reads it). The texts are
/// BORROWED into the hash — a staged pkg's bytes are read here, never
/// copied. (Was a method on the staged row; it hashes bytes, so it
/// lives beside the embedded tree — the pure compiler cannot spell
/// sha256.)
fn source_fingerprint(pkg: &StagedPkg, root: &str) -> u64 {
    // the store-relative spelling: the root is `src/index.rut`, every
    // child `src/<module_path>` — exactly the embedded list's paths.
    // The one list's root row carries the module path `index.rut`,
    // every child its own.
    let mut files: Vec<(String, &[u8])> = Vec::new();
    for m in &pkg.files {
        let path = if m.module_path == "index.rut" {
            root.to_string()
        } else {
            format!("src/{}", m.module_path)
        };
        files.push((path, m.text.as_bytes()));
    }
    crate::bundle::identity::tree_fp(files)
}

/// Is this pkg byte-identical to the engine's embedded tree of its
/// own name? (the load law's adoption key — a walk/pack/store
/// door carrying the REAL bytes gains the marker; a forged
/// variant's fingerprint diverges)
fn is_engine_tree(pkg: &StagedPkg) -> bool {
    if pkg.spec.pkg() != BUILTIN_PKG {
        return false;
    }
    source_fingerprint(pkg, "src/index.rut") == source_fp(&BUILTIN_FILES[1..])
}

/// The reserved name's door at the compose lane. A pkg named `builtin`
/// is admitted only as the engine's own bytes: it ADOPTS the marker
/// when its fingerprint is the embedded tree's, and is REFUSED
/// otherwise — the name is the engine's, so a tree of that name that
/// is not the engine is never a prelude. Every other pkg passes
/// through untouched. (The byte-identity check lives here: the pure
/// compiler cannot see the embedded bytes.)
pub(crate) fn admit(pkg: &mut StagedPkg) -> Result<(), String> {
    if pkg.engine_builtin || pkg.spec.pkg() != BUILTIN_PKG {
        return Ok(());
    }
    if is_engine_tree(pkg) {
        pkg.engine_builtin = true;
        return Ok(());
    }
    Err(format!(
        "`{BUILTIN_PKG}` is the engine's reserved name — the offered tree is not the engine's own bytes; offer it under another name"
    ))
}

/// The staged `builtin` lib: its root body, its declared child modules,
/// and its manifest.
pub(crate) fn builtin_pkg() -> StagedPkg {
    // The provider's truth is the FILE, once: the engine parses its own
    // `crates/rut-driver/builtin/rut.jsonc` bytes — the capability surface is
    // reviewable as a manifest diff on BOTH ends (a code-built record
    // would be the second truth). The engine door lifts the
    // user-manifest reservation: the record IS the reserved name.
    let manifest =
        parse_manifest_engine(BUILTIN_MANIFEST).expect("the embedded builtin manifest parses");
    // the map keys by the module's NAME (the manifest's capability
    // keys are stems — the triangle's first arm compares names); each
    // row carries its module path
    let mut mods = BTreeMap::new();
    for (stem, text) in [
        ("primitives", BUILTIN_PRIMITIVES),
        ("stacktrace", BUILTIN_STACKTRACE),
        ("weak", BUILTIN_WEAK),
        ("future", BUILTIN_FUTURE),
        ("disposal", BUILTIN_DISPOSAL),
        ("codec", BUILTIN_CODEC),
        ("math", BUILTIN_MATH),
        ("ty", BUILTIN_TY),
        ("reflect", BUILTIN_REFLECT),
        ("launcher", BUILTIN_LAUNCHER),
        ("async", BUILTIN_ASYNC),
    ] {
        mods.insert(
            stem.to_string(),
            ModuleSource {
                text: text.to_string(),
                module_path: format!("{stem}.rut"),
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
    let rows: Vec<(String, Vec<u8>)> = BUILTIN_FILES[1..]
        .iter()
        .map(|(path, text)| (path.to_string(), text.as_bytes().to_vec()))
        .collect();
    let spec = Spec::of(BUILTIN_PKG, pkg_fp(BUILTIN_MANIFEST.as_bytes(), &rows))
        .expect("the embedded builtin package name is a package name");
    let mut files = Vec::with_capacity(1 + mods.len());
    files.push(ModuleSource::root(BUILTIN_MOD.to_string()));
    files.extend(mods.into_values());
    StagedPkg {
        spec,
        files,
        manifest,
        declared_by: None,
        engine_builtin: true,
    }
}
