//! The engine's embedded builtin tree — `builtin`, the ambient package. The
//! engine auto-offers the compiled builtin package to every compilation
//! unit; the editor keeps the same tree in the world so every name
//! resolves to its real source file (`builtin`'s `mod.rut` + children).
//!
//! The tree mirrors to the store exactly as `rut install` writes it
//! (`$RUT_HOME/builtin/`, spelled `.rut/…` here so every host anchors them
//! at the real rut home). Each mounted file carries its OWN store-path
//! origin — the world keys files per origin — while the bare package
//! name rides the `module` stamp. The locate doors VOUCH every embedded
//! file against its store copy ([`mirror_ok`]): a missing or drifted
//! copy drops the jump, never a wrong jump.

use rut_ir::Interner;

use crate::env;
use crate::world::{File, Lane, Stamp};
use rut_driver::{BUILTIN_FILES, BUILTIN_MIRROR, BUILTIN_PKG};

/// one embedded file's store-relative path — `.rut/` + the package
/// mirror dir + the file's own relative path
pub(crate) fn store_path(mirror: &str, rel: &str) -> String {
    format!(".rut/{mirror}/{rel}")
}

/// every embedded file's store-relative path (the tree's rows)
fn mirror_paths() -> impl Iterator<Item = String> {
    BUILTIN_FILES
        .iter()
        .map(|(rel, _)| store_path(BUILTIN_MIRROR, rel))
}

/// does `uri` name one of the embedded tree's store copies? The locate
/// vouch keys on this set — a jump into any real builtin file rides the
/// same store guard.
pub(crate) fn is_mirror_path(uri: &str) -> bool {
    mirror_paths().any(|p| p == uri)
}

/// the store mirror's vouch — EVERY embedded file's copy must byte-equal
/// the tree's bytes, or the locate doors drop the builtin rows: a wrong jump
/// is worse than none (the dep store's own meta-vouch law). No env at
/// all: no copies to vouch, the rows drop.
pub(crate) fn mirror_ok(io: Option<&dyn env::Io>) -> bool {
    let Some(io) = io else {
        return false;
    };
    let copied = |rel: &str, src: &str| {
        io.read(&store_path(BUILTIN_MIRROR, rel))
            .is_some_and(|bytes| bytes == src.as_bytes())
    };
    BUILTIN_FILES.iter().all(|(rel, src)| copied(rel, src))
}

/// the file-module path a source file sits at: `src/mod.rut` is the
/// package root (`""`), `src/NAME.rut` is the child module `NAME`. A
/// non-source row (the manifest) is not a package file.
fn prelude_mod_path(rel: &str) -> Option<String> {
    let name = rel.strip_prefix("src/")?.strip_suffix(".rut")?;
    Some(if name == "mod" {
        String::new()
    } else {
        name.to_string()
    })
}

/// one mounted tree file: its own store-path origin, the package name on
/// the `module` stamp, the real `src_path` (the definition URI), and
/// the file's module path.
fn tree_file(
    names: &mut Interner,
    lane: Lane,
    pkg: &str,
    rel: &str,
    src: &str,
    mod_path: Option<String>,
) -> File {
    let path = store_path(BUILTIN_MIRROR, rel);
    File::from_src(
        names,
        Stamp {
            lane,
            origin: path.clone(),
            src_path: Some(path.clone()),
            module: Some(pkg.to_string()),
            mod_path,
        },
        src.to_string(),
    )
}

/// the prelude's world files — the builtin tree's source files (root first,
/// so `files[0]` stays the package root). The manifest rows are store
/// files, not world files, and stay out of the index.
pub fn index(names: &mut Interner) -> Vec<File> {
    let mut core: Vec<File> = BUILTIN_FILES
        .iter()
        .filter(|(rel, _)| rel.ends_with(".rut"))
        .map(|(rel, src)| {
            tree_file(
                names,
                Lane::Prelude,
                BUILTIN_PKG,
                rel,
                src,
                prelude_mod_path(rel),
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
    core
}
