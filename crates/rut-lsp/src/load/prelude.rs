//! The engine's embedded core tree — `core`, the ambient package, and
//! `core_host`, its engine-bound host dependency. The engine auto-offers
//! the compiled core package to every compilation unit; the editor keeps
//! the same tree in the world so every name resolves to its real source
//! file (`core`'s `mod.rut` + children, `core_host`'s host surface).
//!
//! Both trees mirror to the store exactly as `rut install` writes them
//! (`$RUT_HOME/core/` and `$RUT_HOME/core_host/`, spelled `.rut/…` here
//! so every host anchors them at the real rut home). Each mounted file
//! carries its OWN store-path origin — the world keys files per origin —
//! while the bare package name rides the `module` stamp. The locate doors
//! VOUCH every embedded file against its store copy ([`mirror_ok`]): a
//! missing or drifted copy drops the jump, never a wrong jump.

use crate::env;
use crate::world::{File, Lane, Stamp};
use rut_driver::{
    CORE_FILES, CORE_HOST_FILES, CORE_HOST_MIRROR, CORE_HOST_PKG, CORE_MIRROR, CORE_PKG,
};

/// one embedded file's store-relative path — `.rut/` + the package
/// mirror dir + the file's own relative path
pub(crate) fn store_path(mirror: &str, rel: &str) -> String {
    format!(".rut/{mirror}/{rel}")
}

/// every embedded file's store-relative path (the two trees' rows)
fn mirror_paths() -> impl Iterator<Item = String> {
    let core = CORE_FILES
        .iter()
        .map(|(rel, _)| store_path(CORE_MIRROR, rel));
    let host = CORE_HOST_FILES
        .iter()
        .map(|(rel, _)| store_path(CORE_HOST_MIRROR, rel));
    core.chain(host)
}

/// does `uri` name one of the embedded trees' store copies? The locate
/// vouch keys on this set — a jump into any real core file rides the
/// same store guard.
pub(crate) fn is_mirror_path(uri: &str) -> bool {
    mirror_paths().any(|p| p == uri)
}

/// the store mirror's vouch — EVERY embedded file's copy must byte-equal
/// the tree's bytes, or the locate doors drop the core rows: a wrong jump
/// is worse than none (the dep store's own meta-vouch law). No env at
/// all: no copies to vouch, the rows drop.
pub(crate) fn mirror_ok(io: Option<&dyn env::Io>) -> bool {
    let Some(io) = io else {
        return false;
    };
    let copied = |mirror: &str, rel: &str, src: &str| {
        io.read(&store_path(mirror, rel))
            .is_some_and(|bytes| bytes == src.as_bytes())
    };
    CORE_FILES
        .iter()
        .all(|(rel, src)| copied(CORE_MIRROR, rel, src))
        && CORE_HOST_FILES
            .iter()
            .all(|(rel, src)| copied(CORE_HOST_MIRROR, rel, src))
}

/// the file-module path a source file sits at: `src/mod.rut` is the
/// package root (`""`), `src/NAME.rut` is the child module `NAME`. A
/// non-source row (the manifest) is not a package file.
fn mod_path_of(rel: &str) -> Option<String> {
    let name = rel.strip_prefix("src/")?.strip_suffix(".rut")?;
    Some(if name == "mod" {
        String::new()
    } else {
        name.to_string()
    })
}

/// one mounted tree file: its own store-path origin, the package name on
/// the `module` stamp, the real `src_path` (the definition URI), the
/// file's module path, and the parse mode the store path's filename
/// convention names.
fn tree_file(
    lane: Lane,
    pkg: &str,
    mirror: &str,
    rel: &str,
    src: &str,
    mod_path: Option<String>,
) -> File {
    let path = store_path(mirror, rel);
    File::from_src(
        Stamp {
            lane,
            origin: path.clone(),
            src_path: Some(path.clone()),
            module: Some(pkg.to_string()),
            mod_path,
            mode: crate::doc::mode_of(&path),
        },
        src.to_string(),
    )
}

/// the prelude's world files — the core tree's source files (root first,
/// so `files[0]` stays the package root) followed by `core_host`'s host
/// surface on the dep lane. The manifest rows are store files, not world
/// files, and stay out of the index.
pub fn index() -> Vec<File> {
    let mut core: Vec<File> = CORE_FILES
        .iter()
        .filter(|(rel, _)| rel.ends_with(".rut"))
        .map(|(rel, src)| {
            tree_file(
                Lane::Prelude,
                CORE_PKG,
                CORE_MIRROR,
                rel,
                src,
                mod_path_of(rel),
            )
        })
        .collect();
    // the root module leads (`files[0]` is the package root by law)
    if let Some(root) = core
        .iter()
        .position(|f| f.stamp.mod_path.as_deref() == Some(""))
    {
        let file = core.remove(root);
        core.insert(0, file);
    }
    core.extend(
        CORE_HOST_FILES
            .iter()
            .filter(|(rel, _)| rel.ends_with(".rut"))
            .map(|(rel, src)| {
                tree_file(Lane::Dep, CORE_HOST_PKG, CORE_HOST_MIRROR, rel, src, None)
            }),
    );
    core
}
