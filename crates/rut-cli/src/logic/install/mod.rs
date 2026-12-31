//! The install domain: resolve the closure's url deps and fill the
//! GLOBAL dep store — depot-hit first, else GET → verify → unpack →
//! publish — and write `rut.lock`, the pin ledger the walk travels
//! with. The operation answers `Result<(), InstallError>`; every line
//! travels as an [`Event`] through the caller's [`Sink`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rut_driver::{LockFile, LockRow};

use super::deps::{pins, store};
use super::pack::PackError;
use super::{Event, Failure, Sink};

/// Why an install refused. Source diagnostics are the one runtime arm
/// (exit 1, raw block); every other arm is usage (exit 2). The inner
/// `String` arms are the shared helpers' own texts, prefixed here.
#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error("install: {dir} is not a module directory (give a package directory carrying a `rut.jsonc` manifest)")]
    NotDir { dir: String },
    #[error("install: {0}")]
    Inner(String),
    #[error("install: cannot write {path}: {source}")]
    Write {
        path: String,
        source: std::io::Error,
    },
    #[error("install: no rut.lock in {path} — run `rut install` first")]
    NoLock { path: String },
    #[error("install: {path}: {why}")]
    LockParse { path: String, why: String },
    #[error("{0}")]
    Refusal(String),
    #[error("{0}")]
    Source(String),
}

impl From<String> for InstallError {
    fn from(text: String) -> InstallError {
        InstallError::Inner(text)
    }
}

impl From<InstallError> for Failure {
    fn from(e: InstallError) -> Failure {
        if matches!(&e, InstallError::Source(_)) {
            Failure::runtime(e.to_string())
        } else {
            Failure::usage(e.to_string())
        }
    }
}

pub mod lock;
mod mirror;
mod resolve;

use resolve::{collect_rows, progress_loop, ClosureRow};

/// One install request: the project directory and the `--locked` mode.
pub struct Request<'a> {
    pub dir: &'a str,
    pub locked: bool,
}

/// Record the command line the install lock's holder line advertises —
/// the face supplies it (the `logic/` tier never reads argv).
pub fn record_command(command: String) {
    lock::record_command(command);
}

/// `rut install <dir> [--locked]` — resolve the closure's url deps and
/// pin them: warm the store cache-first (sequential), then either write
/// `<dir>/rut.lock` (plain) or verify the existing one (`--locked`).
/// Not a directory ⇒ usage: a package is a directory carrying its
/// manifest.
pub fn execute(req: &Request<'_>, events: &mut dyn Sink) -> Result<(), InstallError> {
    let dir = req.dir;
    let p = Path::new(dir);
    match std::fs::metadata(p) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            return Err(InstallError::NotDir {
                dir: dir.to_string(),
            });
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(InstallError::NotDir {
                dir: dir.to_string(),
            });
        }
        Err(e) => {
            return Err(InstallError::Inner(format!(
                "cannot read {}: {e}",
                p.display()
            )));
        }
    }
    // the per-project mutex, acquired ONCE at entry — every mode, before
    // any download or rut.lock write. The guard rides this scope (Drop
    // releases; process death releases too — the kernel owns the lock),
    // and nothing below ever re-acquires (flock is non-reentrant): a
    // concurrent install on this project waits, announced, then proceeds.
    let _install_lock = lock::acquire(p, events)?;
    if req.locked {
        install_locked(p, events)?;
    } else {
        install_plain(p, events)?;
    }
    mirror::write_builtin_mirror()?;
    Ok(())
}

/// The CLI-local pins-override host act: the real filesystem with the
/// rendered resolved `rut.lock` served at the project root — the ONE
/// override install's validate lane needs (the pins are computed, the
/// lock file is not written yet). Every other read delegates; the
/// write half delegates too and is never called (the packer reads).
struct ResolvedLockFs<'a> {
    inner: &'a rut_native::Disk,
    /// the project root's rooted key — the lock's read key is exactly
    /// `<root>/rut.lock` (the packer reads the lock beside the root
    /// manifest, through the same rooted keys)
    root: rut_driver::Key,
    lock: String,
}

impl rut_driver::Fs for ResolvedLockFs<'_> {
    fn read(&self, key: &rut_driver::Key) -> Result<Vec<u8>, rut_driver::FsError> {
        if key == &self.root.resolve("rut.lock") {
            return Ok(self.lock.clone().into_bytes());
        }
        self.inner.read(key)
    }

    fn list(&self, dir: &rut_driver::Key) -> Result<Vec<rut_driver::Stat>, rut_driver::FsError> {
        self.inner.list(dir)
    }

    /// The write half is refused — the validate lane is read-only (the
    /// read-only host's refusal, the seam's law).
    fn write(&mut self, key: &rut_driver::Key, _bytes: &[u8]) -> Result<(), rut_driver::FsError> {
        Err(rut_driver::FsError::Other(format!(
            "{key}: the install validate lane never writes"
        )))
    }

    fn rename(
        &mut self,
        from: &rut_driver::Key,
        _to: &rut_driver::Key,
    ) -> Result<(), rut_driver::FsError> {
        Err(rut_driver::FsError::Other(format!(
            "{from}: the install validate lane never writes"
        )))
    }

    fn remove_file(&mut self, key: &rut_driver::Key) -> Result<(), rut_driver::FsError> {
        Err(rut_driver::FsError::Other(format!(
            "{key}: the install validate lane never writes"
        )))
    }

    fn remove_dir(&mut self, key: &rut_driver::Key) -> Result<(), rut_driver::FsError> {
        Err(rut_driver::FsError::Other(format!(
            "{key}: the install validate lane never writes"
        )))
    }
}

/// The plain lane: warm the store with progress, validate the closure
/// against the COMPUTED pins (install never writes a lock over garbage
/// bytes — a 200 HTML error page dies at the same doors every load dies
/// at; the source pack is the validation), then atomically write
/// `rut.lock` and report the row diff vs the existing lock. The
/// validation pass requires NO existing lock — the computed pins travel
/// injected (the chicken-and-egg lane). An empty closure still writes
/// an empty-deps lock: the record that the closure resolved to nothing.
fn install_plain(p: &Path, events: &mut dyn Sink) -> Result<(), InstallError> {
    // the one lock read: every read/parse refusal is loud; only a
    // genuinely absent lock is empty
    let existing = pins::read_file(p).map_err(InstallError::Inner)?;
    let law = existing
        .as_ref()
        .map(|loaded| pins::map_of(&loaded.lock))
        .unwrap_or_default();
    let remote = store::get_remote();
    let got = progress_loop(p, &remote, false, &law, events)?;
    events.event(Event::Resolved {
        rows: got.rows.len(),
        downloaded: got.downloaded,
        hits: got.hits,
        bytes: got.bytes,
    });
    // the validate-before-publish lane: the driver's packer walks the
    // closure against the COMPUTED pins and emits its source zip — the
    // pack validates the manifest, the closure walk, the pin door, and
    // the source-zip grammar (a 200 HTML error page dies here, at the
    // same doors every load dies at). Codegen is the first run's job,
    // so a package that parses but fails compilation installs (the run
    // reports the diagnostic). The store IS the depot here — every
    // resolved row was published (or hit) above, so `FileDepot::entry`
    // answers each one; a miss is the validation's refusal. The
    // computed pins ride a CLI-local [`ResolvedLockFs`] — the rendered
    // resolved `rut.lock` served around the real fs, the pins-override
    // host act.
    {
        // the resolved pins as the lock the packer travels with: the
        // rows' specs ARE the store addresses' left half (the lock
        // install is about to write spells the same columns)
        let lock = LockFile::from_rows(
            got.rows
                .iter()
                .filter_map(|row| {
                    got.pins.get(&row.url).map(|sha| LockRow {
                        pkg: row.spec.clone(),
                        version: row.version.clone(),
                        url: row.url.clone(),
                        sha256: sha.clone(),
                    })
                })
                .collect(),
        );
        let root = rut_native::resolve_cwd(p)
            .map_err(|e| InstallError::Inner(format!("cannot resolve {}: {e}", p.display())))?;
        let fs = rut_native::Disk::new();
        let mut depot_fs = rut_native::Disk::new();
        let depot = store::depot(&mut depot_fs)?;
        let vfs = ResolvedLockFs {
            inner: &fs,
            root: root.clone(),
            lock: rut_driver::render_lock(&lock),
        };
        let packed = rut_driver::Packer::builder(&vfs, &depot)
            .build()
            .pack(&root);
        if let Err(e) = packed {
            // the validate pack is the one install failure the poisoned
            // entry is named for — it evicts, exactly like run/pack's
            // pack refusals (the face prints the folded line)
            return Err(pack_failure(p, super::pack::from_driver(e)));
        }
    }
    let lock_path = p.join("rut.lock");
    let rows: Vec<LockRow> = got
        .rows
        .iter()
        .map(|row| LockRow {
            pkg: row.spec.clone(),
            version: row.version.clone(),
            url: row.url.clone(),
            sha256: got.pins[&row.url].clone(),
        })
        .collect();
    let text = rut_driver::render_lock(&LockFile::from_rows(rows.clone()));
    // the row diff vs the existing lock: a missing lock has no old
    // rows; a present lock already parsed at entry (an old
    // format_version is refused, never rewritten)
    let old: Vec<LockRow> = existing
        .as_ref()
        .map(|loaded| loaded.lock.deps().to_vec())
        .unwrap_or_default();
    let old_rows: BTreeMap<&str, &LockRow> = old.iter().map(|r| (r.url.as_str(), r)).collect();
    let new_urls: BTreeSet<&str> = rows.iter().map(|r| r.url.as_str()).collect();
    let added = rows
        .iter()
        .filter(|r| !old_rows.contains_key(r.url.as_str()))
        .count();
    let changed = rows
        .iter()
        .filter(|r| {
            old_rows.get(r.url.as_str()).is_some_and(|old| {
                old.sha256 != r.sha256 || old.version != r.version || old.pkg != r.pkg
            })
        })
        .count();
    let dropped = old
        .iter()
        .filter(|r| !new_urls.contains(r.url.as_str()))
        .count();
    // the unchanged law is byte identity of the rendered lock: an
    // empty-deps lock already canonical prints unchanged too, and no
    // write happens when the bytes already match
    if existing
        .as_ref()
        .is_some_and(|loaded| loaded.bytes == text.as_bytes())
    {
        events.event(Event::LockUnchanged { rows: rows.len() });
        return Ok(());
    }
    // atomic: the lock lands whole or not at all (the store entry law).
    // The tmp name carries the pid — unique per writer, so even a
    // future caller bypassing the per-project mutex cannot interleave
    // write/rename on one tmp path and tear the file
    let tmp = lock_path.with_file_name(format!(".rut.lock.tmp.{}", std::process::id()));
    if let Err(e) = std::fs::write(&tmp, &text) {
        return Err(InstallError::Write {
            path: tmp.display().to_string(),
            source: e,
        });
    }
    if let Err(e) = std::fs::rename(&tmp, &lock_path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(InstallError::Write {
            path: lock_path.display().to_string(),
            source: e,
        });
    }
    events.event(Event::LockWritten {
        rows: rows.len(),
        added,
        changed,
        dropped,
    });
    Ok(())
}

/// The validate pack's refusal, folding the poisoned-entry eviction
/// line into the block the face prints: master evicts here and nowhere
/// else on install (a failed GET is not a poisoned entry), so the
/// recovery door would over-evict if it owned this lane.
fn pack_failure(project: &Path, err: PackError) -> InstallError {
    if err.is_source() {
        return InstallError::Source(err.to_string());
    }
    let err_text = err.to_string();
    let mut text = format!("install: {err_text}");
    match store::evict_poisoned(project, &err_text) {
        Ok(Some(url)) => {
            text.push_str(&format!(
                "\nevicted the poisoned cache entry for {url} — it re-fetches on the next install"
            ));
        }
        Ok(None) => {}
        Err(lock_err) => {
            if !text.contains(&lock_err) {
                text.push('\n');
                if lock_err.starts_with("install: ") {
                    text.push_str(&lock_err);
                } else {
                    text.push_str("install: ");
                    text.push_str(&lock_err);
                }
            }
        }
    }
    InstallError::Refusal(text)
}

/// The `--locked` drift refusal block: exit 2, lock untouched.
fn drift_refusal(drift: Vec<String>) -> InstallError {
    let mut text = String::from("install: --locked found drift, rut.lock untouched:\n");
    for line in &drift {
        text.push_str(line);
        text.push('\n');
    }
    InstallError::Refusal(text)
}

/// The `--locked` lane: verify the closure against the existing lock —
/// drift refuses (usage), the lock is never written, nothing is ever
/// evicted. The checks: no lock (with a non-empty closure) is the
/// install recipe; a closure url absent from the lock is a `+` row; a
/// fetched hash that disagrees with the lock's pin is a `~` row naming
/// BOTH hashes (catches an unpinned-in-manifest url whose server
/// re-served different bytes, and stale locks after any pin change —
/// and it publishes nothing: drifted bytes never enter the store); a
/// lock row no closure url names anymore is a `-` row.
/// Non-drifted bytes DO warm the store (the same side effect the old
/// online remote had) — CI's verify pass primes the offline runs; a
/// `+` row's bytes publish under their own content hash (the address
/// is content-derived, so the entry stays truthful — it is simply
/// never what the lock pins).
fn install_locked(p: &Path, events: &mut dyn Sink) -> Result<(), InstallError> {
    // the pre-check's rows ride the ONE closure walk (the same walk the
    // resolve pass drives — no second traversal)
    let rows = collect_rows(p)?;
    // the lock is read once through the one strict door: absent is
    // None; present-but-unreadable/dir/dangling/parse errors are loud
    // even when the closure is empty (never `Lockless`)
    let loaded = pins::read_file(p).map_err(InstallError::Inner)?;
    let Some(loaded) = loaded else {
        if rows.is_empty() {
            // nothing to verify passes — a no-dep project needs no lock
            events.event(Event::Lockless);
            return Ok(());
        }
        return Err(InstallError::NoLock {
            path: p.display().to_string(),
        });
    };
    let law = pins::map_of(&loaded.lock);
    let lock_by_url: BTreeMap<&str, &LockRow> = loaded
        .lock
        .deps()
        .iter()
        .map(|row| (row.url.as_str(), row))
        .collect();
    // the pre-wire pin check: every direct-url row has a lock row whose
    // pkg equals the manifest dep key; every registry row has a
    // satisfying pinned row. Any miss is drift with no depot/wire touch.
    let mut pre_drift = Vec::new();
    for row in &rows {
        match row {
            ClosureRow::Url { spec, url } => match lock_by_url.get(url.as_str()) {
                None => pre_drift.push(format!(
                    "  + {url} (dep `{spec}` has no rut.lock row)"
                )),
                Some(lock_row) if lock_row.pkg != *spec => pre_drift.push(format!(
                    "  ~ {url} (rut.lock: row for {url} names package `{}` but the manifest declares `{spec}`)",
                    lock_row.pkg
                )),
                Some(_) => {}
            },
            ClosureRow::Registry {
                spec,
                registry,
                request,
            } => {
                if pins::find_registry(&law, spec, registry, request).is_none() {
                    if let Some((url, pin)) =
                        pins::find_registry_pkg_mismatch(&law, spec, registry, request)
                    {
                        pre_drift.push(format!(
                            "  ~ {url} (rut.lock: row for {url} names package `{}` but the manifest declares `{spec}`)",
                            pin.pkg
                        ));
                    } else {
                        pre_drift.push(format!(
                            "  + dep `{spec}` requests {registry} version `{request}` — rut.lock has no satisfying pinned row"
                        ));
                    }
                }
            }
        }
    }
    if !pre_drift.is_empty() {
        return Err(drift_refusal(pre_drift));
    }
    let remote = store::get_remote();
    let got = progress_loop(p, &remote, true, &law, events)?;
    let closure_urls: BTreeSet<&str> = got.rows.iter().map(|row| row.url.as_str()).collect();
    let mut drift = got.drift;
    for row in loaded.lock.deps() {
        if !closure_urls.contains(row.url.as_str()) {
            drift.push(format!("  - {} (no dep names this url anymore)", row.url));
        }
    }
    if !drift.is_empty() {
        return Err(drift_refusal(drift));
    }
    events.event(Event::Verified {
        rows: got.rows.len(),
        downloaded: got.downloaded,
        hits: got.hits,
    });
    Ok(())
}
