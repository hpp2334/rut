//! The pack lane's CLI-facing residue: the conventional output path.
//! The pack lanes themselves moved home — the packer is the driver's
//! ([`rut_driver::Packer`]: `builder(&fs, &depot)..build()..pack(dir)`,
//! the manifest gates, the closure walk, the dev tables, compile, and
//! emission all live there over the two seams). Writing the output
//! file stays with the caller (the CLI).

use std::path::{Path, PathBuf};

/// The conventional pack output: `<dirname>.zip` for a source pack,
/// `<dirname>.rutbundle` for a bin pack — a sibling of the directory
/// (`demo/mod` → `demo/mod.zip`). A relative spell that has no
/// basename (`.`) resolves first, so the artifact names the directory
/// (`todolist.zip`), never a dot-shape.
pub fn default_out_path(dir: &Path, mode: rut_driver::PackMode) -> PathBuf {
    let ext = match mode {
        rut_driver::PackMode::Source => "zip",
        rut_driver::PackMode::Bin => "rutbundle",
    };
    let named = |d: &Path| -> Option<PathBuf> {
        let stem = d.file_name()?.to_string_lossy();
        Some(d.with_file_name(format!("{stem}.{ext}")))
    };
    named(dir)
        .or_else(|| std::fs::canonicalize(dir).ok().and_then(|d| named(&d)))
        .unwrap_or_else(|| dir.with_file_name(format!("out.{ext}")))
}
