//! The ONE `rut.lock` reader: one parse into `url → Pin { pkg, sha256,
//! version }`.
//!
//! A missing lock is `Ok(empty)` — a project with no url deps needs no
//! lock. A malformed lock or an older format version is the
//! path-targeted refusal. Callers keep their own policy over the answer:
//! `UrlDepClosure` captures the error, install propagates it, and nothing
//! else parses `rut.lock` for pins.

use std::collections::BTreeMap;
use std::path::Path;

/// One lock row's pin: the store address's two halves (the `pkg` column
/// and the sha256 the bytes must hash to), plus the exact registry
/// version a registry row pins (None for a direct url row).
#[derive(Clone, Debug)]
pub(crate) struct Pin {
    pub(crate) pkg: String,
    pub(crate) sha256: String,
    pub(crate) version: Option<String>,
}

/// Read a project's `rut.lock` — missing ⇒ empty, malformed ⇒ the
/// lock path's own refusal. Rows map `url → Pin`.
pub(crate) fn read(dir: &Path) -> Result<BTreeMap<String, Pin>, String> {
    let lock_path = dir.join("rut.lock");
    let text = match std::fs::read_to_string(&lock_path) {
        Ok(t) => t,
        Err(_) => return Ok(BTreeMap::new()),
    };
    let lock =
        rut_driver::parse_lock(&text).map_err(|e| format!("{}: {e}", lock_path.display()))?;
    Ok(lock
        .deps()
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
        .collect())
}

/// The highest satisfying locked registry row for a manifest registry
/// descriptor: same package key, a pinned exact version satisfying the
/// requested alias, and a pinned URL whose origin equals the manifest's
/// declared registry. Answers `(url, pin)` — no alias network call.
pub(crate) fn find_registry(
    law: &BTreeMap<String, Pin>,
    spec: &str,
    registry: &str,
    request: &str,
) -> Option<(String, Pin)> {
    law.iter()
        .filter(|(url, pin)| {
            pin.pkg == spec
                && pin.version.as_deref().is_some_and(|version| {
                    rut_driver::bundle::version_satisfies(request, version)
                        && rut_driver::bundle::url_origin(url) == Some(registry)
                })
        })
        .max_by_key(|(_, pin)| pin.version.as_deref().map(version_key).unwrap_or((0, 0, 0)))
        .map(|(url, pin)| (url.clone(), pin.clone()))
}

fn version_key(version: &str) -> (u64, u64, u64) {
    let mut parts = version.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}
