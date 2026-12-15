//! The ONE `rut.lock` reader: one parse into `url → Pin { pkg, sha256 }`.
//!
//! A missing lock is `Ok(empty)` — a project with no url deps needs no
//! lock. A malformed lock is the path-targeted refusal. Callers keep
//! their own policy over the answer: `UrlDepClosure` captures the error,
//! install's law pins treat it as empty, and nothing else parses
//! `rut.lock` for pins.

use std::collections::BTreeMap;
use std::path::Path;

/// One lock row's pin: the store address's two halves (the `pkg` column
/// and the sha256 the bytes must hash to).
pub(crate) struct Pin {
    #[allow(dead_code)] // the lock's pkg column rides the row; the address read uses the sha
    pub(crate) pkg: String,
    pub(crate) sha256: String,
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
                },
            )
        })
        .collect())
}
