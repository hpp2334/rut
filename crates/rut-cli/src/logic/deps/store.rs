//! The global dep store's CLI lanes: the one handle, install's
//! verify-then-publish (through the driver's depot), the poisoned-entry
//! eviction, and the install-first gate.
//!
//! The store lives at `$RUT_HOME/deps/<name>@<sha256[:16]>/` (the
//! home is rut-native's `rut_home()` — the env law's one door; the
//! address derivation is rut-driver's `FileDepot` — the layout's
//! private law, no second table) and holds three things per dep: the
//! pinned bytes as downloaded (`artifact.zip` — the source zip is the
//! only package artifact), the verification surface (`meta.json` —
//! name, url, the full sha256; readers never re-hash), and the
//! extracted tree (`unpack/`). Publishing is ATOMIC: everything lands
//! in a tmp sibling, then ONE rename — the depot's own law. The
//! project's own directory carries no cache at all — a project is
//! `rut.jsonc` + `rut.lock` + `src/`.
//!
//! The reads are THE DEPOT's: `FileDepot::entry` vouches the pin and
//! answers the staged tree — the driver's Packer resolves every url
//! row through it, cache-only (run/pack never download; a miss is the
//! loud `rut install` refusal). The pre-gate below only AGGREGATES
//! the misses first (one refusal naming the whole missing set, the
//! CLI's own UX); the packer's depot lane is the structural gate.

use std::path::Path;

use rut_driver::{Depot, EntryMeta, FileDepot};

use super::walk::UrlDepClosure;

/// The dep store's ONE handle: the depot over the native disk at
/// rut-native's resolved home key ([`rut_native::rut_home_key`]). The
/// only production spelling of `FileDepot::at` for the dep store.
pub fn depot(fs: &mut rut_native::Disk) -> Result<FileDepot<'_>, String> {
    let home =
        rut_native::rut_home_key().map_err(|e| format!("cannot resolve the rut home: {e}"))?;
    Ok(FileDepot::at(fs, &home))
}

/// The GET door for the two lanes whose JOB is downloading: the wire
/// armed ([`HttpRemote::online`](rut_native::HttpRemote::online)'s
/// hard timeouts, redirects, size cap) and ROOTLESS — nothing writes
/// on this handle's path: the store's publish is verify-then-rename
/// through the depot, never the wire's. Only
/// [`get_bytes`](rut_native::HttpRemote::get_bytes) is ever called on
/// this handle.
pub(crate) fn get_remote() -> rut_native::HttpRemote {
    rut_native::HttpRemote::online()
}

/// The extracted tree for an artifact's bytes: a source zip's entries
/// via rut-driver's pure reader (CRC, grammar, zip64 all enforced) —
/// laid verbatim under `unpack/`. install's one helper: the tree it
/// hands `depot.put`. The url rides only as the error prefix (the
/// walk's origin spelling).
pub(crate) fn unpack_entries(url: &str, bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    rut_driver::bundle::read_srczip(bytes).map_err(|e| format!("{url}: {e}"))
}

/// Publish one artifact into the store: the tree derived from its
/// bytes, then the depot's `put` (the sha derives inside; the returned
/// meta is the verify). The ONE publish lane — install and the test
/// fixtures both spell it through this door.
pub fn publish(
    depot: &mut FileDepot<'_>,
    spec: &str,
    url: &str,
    bytes: &[u8],
) -> Result<EntryMeta, String> {
    let tree = unpack_entries(url, bytes)?;
    depot
        .put(spec, url, bytes, &tree)
        .map_err(|e| e.to_string())
}

/// Why the install-first gate refused: the walk/lock/graph itself
/// refused, or the named url rows are not in the store yet.
pub enum EnsureError {
    Lock(String),
    Refusal(String),
    Missing(Vec<(String, String)>),
}

/// The eviction law: a dep whose BYTES fail their mount gate names the
/// url — the walk's `origin` is the url, and the pack failure carries
/// the walk's refusal (`pack: {url}: {message}`) — the lock row that
/// pins the url names the entry — the poisoning entry is always
/// lock-referenced (stale unreferenced entries were never eviction's
/// business) — and the depot evicts it entry-precise
/// (`remove(row.pkg, row.sha256, url)`); the next install re-fetches.
/// Answers the evicted url when one was removed (the caller prints the
/// line — this lane prints nothing), `Ok(None)` for any other error,
/// and a loud `Err` when the lock itself cannot be read or parsed.
pub fn evict_poisoned(project: &Path, err: &str) -> Result<Option<String>, String> {
    // a zip/loose-file input is not a project directory and carries no
    // lock; a project dir's lock read is the one strict lock door.
    if !project.is_dir() {
        return Ok(None);
    }
    let Some(loaded) = crate::logic::deps::pins::read_file(project)? else {
        return Ok(None);
    };
    // the mount gate's refusal opens with the url (`{url}: {message}`
    // — the walk's origin is the url it vouched; the pack prefix rides
    // in front). The lock row that pins the url names the entry.
    let Some(row) = loaded
        .lock
        .deps()
        .iter()
        .find(|r| err.contains(&format!("{}: ", r.url)))
    else {
        return Ok(None);
    };
    let url = row.url.clone();
    let mut fs = rut_native::Disk::new();
    let mut depot = depot(&mut fs)?;
    Ok(
        if matches!(depot.remove(&row.pkg, &row.sha256, &url), Ok(true)) {
            Some(url)
        } else {
            None
        },
    )
}

/// The install-first gate: every url dep of the closure must already
/// sit in the store — run/pack never download. `Ok(())` when the
/// closure is fully cached. A walk refusal, a malformed/unreadable
/// lock, or a lock `pkg` that disagrees with the manifest dep key is
/// the loud closure refusal (never the misleading "not cached"); a
/// missing set is ONE aggregated refusal naming the fix. The per-row hit
/// check rides the depot's vouching read (`entry(spec, pin, url)` — the
/// meta vouches, the full sha256).
pub(crate) fn ensure_cached(closure: &UrlDepClosure) -> Result<(), EnsureError> {
    if let Some(e) = &closure.walk_error {
        return Err(EnsureError::Refusal(e.clone()));
    }
    if let Some(e) = &closure.lock_error {
        return Err(EnsureError::Lock(e.clone()));
    }
    // the lock identity law: the manifest dep key equals the lock's
    // `pkg`; a mismatch refuses naming the url and both names
    for (spec, url) in &closure.rows {
        if let Some(pin) = closure.pins.get(url) {
            if pin.pkg != *spec {
                return Err(EnsureError::Refusal(format!(
                    "rut.lock: row for {url} names package `{}` but the manifest declares `{spec}`",
                    pin.pkg
                )));
            }
        }
    }
    let mut fs = rut_native::Disk::new();
    let depot = depot(&mut fs).map_err(EnsureError::Refusal)?;
    let missing: Vec<(String, String)> = closure
        .rows
        .iter()
        .filter(|(spec, url)| match closure.pins.get(url) {
            Some(pin) => depot.entry(spec, &pin.sha256, url).is_none(),
            None => true, // no pin ⇒ no derivable address ⇒ not cached
        })
        .cloned()
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    Err(EnsureError::Missing(missing))
}

/// The gate's refusal text (unprefixed — the command face adds its one
/// `<cmd>: ` prefix): the walk/lock error unchanged, or the ONE
/// aggregated "not in the global dep store" block naming the fix.
pub(crate) fn ensure_refusal(err: &EnsureError) -> String {
    match err {
        EnsureError::Lock(text) | EnsureError::Refusal(text) => text.clone(),
        EnsureError::Missing(rows) => {
            let mut msg = format!(
                "{} url dep{} not in the global dep store — run `rut install` first:",
                rows.len(),
                if rows.len() == 1 { "" } else { "s" },
            );
            for (spec, url) in rows {
                msg.push_str(&format!("\n  - {spec} — {url}"));
            }
            msg
        }
    }
}
