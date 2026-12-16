//! The install domain: resolve the closure's url deps and fill the
//! GLOBAL dep store — depot-hit first, else GET → verify → unpack →
//! publish — and write `rut.lock`, the pin ledger the walk travels
//! with. The operation answers `Result<(), InstallError>`; every line
//! travels as an [`Event`] through the caller's [`Sink`].

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rut_driver::{LockFile, LockRow};

use super::deps::store;
use super::{Event, Failure, Sink};

/// Why an install refused. Every arm is usage (exit 2); the inner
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
}

impl From<String> for InstallError {
    fn from(text: String) -> InstallError {
        InstallError::Inner(text)
    }
}

impl From<InstallError> for Failure {
    fn from(e: InstallError) -> Failure {
        Failure::usage(e.to_string())
    }
}

pub mod lock;
mod mirror;
mod resolve;

use resolve::{collect_rows, progress_loop};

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
    if !p.is_dir() {
        return Err(InstallError::NotDir {
            dir: dir.to_string(),
        });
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
    cleanup_legacy_unpack(p, events);
    mirror::write_builtin_mirror()?;
    Ok(())
}

/// The legacy unpack area's cleanup, after a successful install pass:
/// the loader now mounts url deps from the store's own `unpack/` trees,
/// so a `<project>/.rut/unpacked/` left by an older toolchain is pure
/// duplication — remove it; a `.rut` holding NOTHING else goes too
/// (the project is `rut.jsonc` + `rut.lock` + `src/`). Any OTHER
/// content under `.rut` is not ours: everything stays, one line names
/// what was left. `run`/`pack` never delete anything — this is the one
/// lane that cleans, and only what that exact shape names.
fn cleanup_legacy_unpack(p: &Path, events: &mut dyn Sink) {
    let rut_dir = p.join(".rut");
    let legacy = rut_dir.join("unpacked");
    if !legacy.is_dir() {
        return;
    }
    if let Err(e) = std::fs::remove_dir_all(&legacy) {
        events.event(Event::Warning {
            text: format!(
                "install: cannot remove the legacy unpack area {}: {e}",
                legacy.display()
            ),
        });
        return;
    }
    let left: Vec<String> = match std::fs::read_dir(&rut_dir) {
        Ok(entries) => entries
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect(),
        Err(_) => return, // `.rut` vanished under us — done either way
    };
    if left.is_empty() {
        let _ = std::fs::remove_dir(&rut_dir);
        events.event(Event::CleanupRemoved {
            path: p.join(".rut").join("unpacked").display().to_string(),
        });
    } else {
        events.event(Event::CleanupLeft {
            dir: rut_dir.display().to_string(),
            entries: left.join(", "),
        });
    }
}

/// The CLI-local pins-override host act: the real filesystem with the
/// rendered resolved `rut.lock` served at the project root — the ONE
/// override install's validate lane needs (the pins are computed, the
/// lock file is not written yet). Every other read delegates; the
/// write half delegates too and is never called (the packer reads).
struct ResolvedLockFs<'a> {
    inner: &'a rut_native::Disk,
    /// the project root's dir key — the lock's read key is exactly
    /// `<root>/rut.lock` (the packer reads the lock beside the root
    /// manifest, through the same string keys)
    root: String,
    lock: String,
}

impl rut_driver::Fs for ResolvedLockFs<'_> {
    fn read(&self, key: &str) -> Result<Vec<u8>, rut_driver::FsError> {
        if key == format!("{}/rut.lock", self.root) {
            return Ok(self.lock.clone().into_bytes());
        }
        self.inner.read(key)
    }

    fn list(&self, dir: &str) -> Result<Vec<rut_driver::Stat>, rut_driver::FsError> {
        self.inner.list(dir)
    }

    /// The write half is refused — the validate lane is read-only (the
    /// read-only host's refusal, the seam's law).
    fn write(&mut self, key: &str, _bytes: &[u8]) -> Result<(), rut_driver::FsError> {
        Err(rut_driver::FsError::Other(format!(
            "{key}: the install validate lane never writes"
        )))
    }

    fn rename(&mut self, from: &str, _to: &str) -> Result<(), rut_driver::FsError> {
        Err(rut_driver::FsError::Other(format!(
            "{from}: the install validate lane never writes"
        )))
    }

    fn remove_file(&mut self, key: &str) -> Result<(), rut_driver::FsError> {
        Err(rut_driver::FsError::Other(format!(
            "{key}: the install validate lane never writes"
        )))
    }

    fn remove_dir(&mut self, key: &str) -> Result<(), rut_driver::FsError> {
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
    let remote = store::get_remote();
    let got = progress_loop(p, &remote, false, events)?;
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
        let fs = rut_native::Disk::new();
        let key = p.to_string_lossy().into_owned();
        let mut depot_fs = rut_native::Disk::new();
        let depot = store::depot(&mut depot_fs);
        let vfs = ResolvedLockFs {
            inner: &fs,
            root: key.clone(),
            lock: rut_driver::render_lock(&lock),
        };
        let packed = rut_driver::Packer::builder(&vfs, &depot).build().pack(&key);
        if let Err(e) = packed {
            // the validate pack is the one install failure the poisoned
            // entry is named for — it evicts, exactly like run/pack's
            // pack refusals (the face prints the folded line)
            return Err(pack_failure(p, &e.to_string()));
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
    // the row diff vs the existing lock (a missing or malformed lock
    // is no old rows — plain install is the repair tool)
    let old: Vec<LockRow> = std::fs::read_to_string(&lock_path)
        .ok()
        .and_then(|t| rut_driver::parse_lock(&t).ok())
        .map(|l| l.deps().to_vec())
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
    if !old.is_empty() && added + changed + dropped == 0 {
        events.event(Event::LockUnchanged { rows: rows.len() });
        return Ok(());
    }
    let text = rut_driver::render_lock(&LockFile::from_rows(rows));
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
        rows: got.rows.len(),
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
fn pack_failure(project: &Path, err: &str) -> InstallError {
    let mut text = format!("install: {err}");
    if let Some(url) = store::evict_poisoned(project, err) {
        text.push_str(&format!(
            "\nevicted the poisoned cache entry for {url} — it re-fetches on the next install"
        ));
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
    let lock_path = p.join("rut.lock");
    let lock_text = match std::fs::read_to_string(&lock_path) {
        Ok(t) => t,
        Err(_) if rows.is_empty() => {
            // nothing to verify passes — a no-dep project needs no lock
            events.event(Event::Lockless);
            return Ok(());
        }
        Err(_) => {
            return Err(InstallError::NoLock {
                path: p.display().to_string(),
            });
        }
    };
    let lock = rut_driver::parse_lock(&lock_text).map_err(|e| InstallError::LockParse {
        path: lock_path.display().to_string(),
        why: e.to_string(),
    })?;
    let remote = store::get_remote();
    let got = progress_loop(p, &remote, true, events)?;
    let closure_urls: BTreeSet<&str> = got.rows.iter().map(|row| row.url.as_str()).collect();
    let mut drift = got.drift;
    for row in lock.deps() {
        if !closure_urls.contains(row.url.as_str()) {
            drift.push(format!("  - {} (no dep names this url anymore)", row.url));
        }
    }
    if !drift.is_empty() {
        let mut text = String::from("install: --locked found drift, rut.lock untouched:\n");
        for line in &drift {
            text.push_str(line);
            text.push('\n');
        }
        return Err(InstallError::Refusal(text));
    }
    events.event(Event::Verified {
        rows: got.rows.len(),
        downloaded: got.downloaded,
        hits: got.hits,
    });
    Ok(())
}
