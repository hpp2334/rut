//! The builtin store mirror — `$RUT_HOME/builtin/`, written from
//! rut-driver's ONE canonical embed ([`rut_driver::BUILTIN_FILES`]) on
//! EVERY install (`--locked` included), the store-relative dir
//! ([`rut_driver::BUILTIN_MIRROR`]) joined under the rut home. These
//! are the copies the editor's locate doors jump into the stdlib
//! through — spelled `.rut/builtin/…` so every host anchors them at the
//! real home — and they serve it only while every copy byte-equals the
//! embed, so a version-skewed store heals HERE, on the next install.
//! Atomic tmp+rename per file (the lock-write style): a mirror file
//! lands whole or not at all.

use std::path::PathBuf;

/// Write the embedded builtin tree under the rut home.
pub(crate) fn write_builtin_mirror() -> Result<(), String> {
    write_tree(rut_driver::BUILTIN_MIRROR, rut_driver::BUILTIN_FILES)
}

/// write one embedded package tree under the rut home, one atomic
/// tmp+rename per file
fn write_tree(mirror: &str, files: &[(&str, &str)]) -> Result<(), String> {
    for (rel, src) in files {
        let path = PathBuf::from(rut_native::rut_home()).join(mirror).join(rel);
        let Some(dir) = path.parent() else {
            continue;
        };
        if let Err(e) = std::fs::create_dir_all(dir) {
            return Err(format!("cannot create {}: {e}", dir.display()));
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("source");
        let tmp = path.with_file_name(format!(".{name}.tmp.{}", std::process::id()));
        if let Err(e) = std::fs::write(&tmp, src) {
            return Err(format!("cannot write {}: {e}", tmp.display()));
        }
        if let Err(e) = std::fs::rename(&tmp, &path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("cannot write {}: {e}", path.display()));
        }
    }
    Ok(())
}
