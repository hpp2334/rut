//! The ONE `rut.lock` reader: one parse into `url → Pin { pkg, sha256,
//! version }`.
//!
//! A missing lock (`ErrorKind::NotFound`, with no dangling entry at the
//! path) is `Ok(None)`/`Ok(empty)` — a project with no url deps needs no
//! lock. Every other read failure (permission, a directory, a dangling
//! symlink, non-UTF-8) is a loud `cannot read <lock-path>: <io>`; a
//! malformed lock or an older format version is the path-targeted
//! refusal through `parse_lock_named`. Callers keep their own policy
//! over the answer: `UrlDepClosure` captures the error, install
//! propagates it, and nothing else parses `rut.lock` for pins.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::Path;

use rut_driver::{LockFile, Version, VersionRequest};

/// One lock row's pin: the store address's two halves (the `pkg` column
/// and the sha256 the bytes must hash to), plus the exact registry
/// version a registry row pins (None for a direct url row).
#[derive(Clone, Debug)]
pub(crate) struct Pin {
    pub(crate) pkg: String,
    pub(crate) sha256: String,
    pub(crate) version: Option<String>,
}

/// The lock file as read: its parsed rows plus the exact bytes on disk
/// (the unchanged check compares rendered bytes against these).
pub(crate) struct LoadedLock {
    pub(crate) lock: LockFile,
    pub(crate) bytes: Vec<u8>,
}

/// Read a project's `rut.lock` once: `Ok(None)` only when the path is
/// genuinely absent; every present-but-unreadable/dir/dangling/non-UTF-8
/// case and every parse refusal is `Err` with the lock path.
pub(crate) fn read_file(dir: &Path) -> Result<Option<LoadedLock>, String> {
    let lock_path = dir.join("rut.lock");
    let shown = lock_path.display().to_string();
    let bytes = match std::fs::read(&lock_path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            // `read` follows symlinks: a dangling lock symlink answers
            // NotFound even though the path is present. Only a path with
            // no entry at all is absent.
            return match std::fs::symlink_metadata(&lock_path) {
                Ok(_) => Err(format!("cannot read {shown}: {e}")),
                Err(me) if me.kind() == ErrorKind::NotFound => Ok(None),
                Err(me) => Err(format!("cannot read {shown}: {me}")),
            };
        }
        Err(e) => return Err(format!("cannot read {shown}: {e}")),
    };
    let text = String::from_utf8(bytes.clone())
        .map_err(|_| format!("cannot read {shown}: stream did not contain valid UTF-8"))?;
    let lock = rut_driver::parse_lock_named(&shown, &text).map_err(|e| e.to_string())?;
    Ok(Some(LoadedLock { lock, bytes }))
}

/// The `url → Pin` map of a parsed lock.
pub(crate) fn map_of(lock: &LockFile) -> BTreeMap<String, Pin> {
    lock.deps()
        .iter()
        .map(|r| {
            (
                r.url.clone(),
                Pin {
                    pkg: r.pkg.clone(),
                    sha256: r.sha256.clone(),
                    version: r.version.clone(),
                },
            )
        })
        .collect()
}

/// Read a project's `rut.lock` — missing ⇒ empty, malformed/loud read
/// failure ⇒ the lock path's own refusal. Rows map `url → Pin`.
pub(crate) fn read(dir: &Path) -> Result<BTreeMap<String, Pin>, String> {
    Ok(match read_file(dir)? {
        Some(loaded) => map_of(&loaded.lock),
        None => BTreeMap::new(),
    })
}

/// The highest satisfying locked registry row for a manifest registry
/// descriptor: same package key, a pinned exact version satisfying the
/// requested alias, and a pinned URL whose origin equals the manifest's
/// declared registry. Answers `(url, pin)` — no alias network call.
pub(crate) fn find_registry(
    law: &BTreeMap<String, Pin>,
    spec: &str,
    registry: &str,
    request: &VersionRequest,
) -> Option<(String, Pin)> {
    law.iter()
        .filter(|(url, pin)| {
            pin.pkg == spec
                && pin
                    .version
                    .as_deref()
                    .and_then(|version| Version::parse(version).ok())
                    .is_some_and(|version| {
                        rut_driver::version_satisfies(request, &version)
                            && rut_driver::url_origin(url) == Some(registry)
                    })
        })
        .max_by_key(|(_, pin)| {
            pin.version
                .as_deref()
                .and_then(|version| Version::parse(version).ok())
        })
        .map(|(url, pin)| (url.clone(), pin.clone()))
}

/// A locked registry row matching the requested origin/version but
/// naming a DIFFERENT package key: the identity mismatch the locked
/// lane reports naming both names instead of a bare missing pin.
pub(crate) fn find_registry_pkg_mismatch(
    law: &BTreeMap<String, Pin>,
    spec: &str,
    registry: &str,
    request: &VersionRequest,
) -> Option<(String, Pin)> {
    law.iter()
        .filter(|(url, pin)| {
            pin.pkg != spec
                && pin
                    .version
                    .as_deref()
                    .and_then(|version| Version::parse(version).ok())
                    .is_some_and(|version| {
                        rut_driver::version_satisfies(request, &version)
                            && rut_driver::url_origin(url) == Some(registry)
                    })
        })
        .max_by_key(|(_, pin)| {
            pin.version
                .as_deref()
                .and_then(|version| Version::parse(version).ok())
        })
        .map(|(url, pin)| (url.clone(), pin.clone()))
}
