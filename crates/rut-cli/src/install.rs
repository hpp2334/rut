//! the `install` subcommand: resolve the closure's url deps and fill
//! the GLOBAL dep store — depot-hit first, else GET → verify → unpack
//! → publish (one atomic rename) — and write `rut.lock`, the pin
//! ledger the walk travels with.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rut_driver::{Depot, EntryMeta, LockFile, LockRow};

use crate::cache;
use crate::install_lock;

/// the `install` arg surface.
#[derive(clap::Args)]
pub(crate) struct InstallArgs {
    /// the module directory whose url deps to resolve and pin
    /// — omitted, the working directory (`.`)
    #[arg(default_value = ".")]
    dir: String,
    /// verify the closure against the existing rut.lock — any drift
    /// refuses (exit 2) and nothing is written
    #[arg(long)]
    locked: bool,
}

/// One pass of the progress loop: the closure's url rows plus the
/// payloads and counters the validation and the summaries report.
pub(crate) struct Progress {
    /// the closure's (spec, url) rows — deduped by url, the FIRST spec
    /// in collect order names it (the lock's `pkg` column, the store
    /// address's left half, the same identity law as the rows)
    rows: Vec<(String, String)>,
    /// url → the pins the bytes verify to (the depot's vouch on a hit,
    /// the computed hash on a miss) — the lock install is about to
    /// write, or the law `--locked` verifies against
    pins: BTreeMap<String, String>,
    downloaded: usize,
    hits: usize,
    bytes: usize,
    /// `--locked`'s drift rows (`+` unpinned, `~` pin mismatch) — the
    /// plain lane never drifts (it IS the repair lane)
    drift: Vec<String>,
}

/// The project's law pins: the root `rut.lock` as url → sha256. A
/// missing or malformed lock is an empty map — the plain lane repairs
/// by rewriting (the diff sees no old rows), and `--locked` never
/// reaches here with a bad lock (it parses and refuses first).
fn law_pins(dir: &Path) -> BTreeMap<String, String> {
    std::fs::read_to_string(dir.join("rut.lock"))
        .ok()
        .and_then(|t| rut_driver::parse_lock(&t).ok())
        .map(|l| {
            l.deps()
                .iter()
                .map(|r| (r.url.clone(), r.sha256.clone()))
                .collect()
        })
        .unwrap_or_default()
}

/// The progress loop `install` runs — the resolve lane OWNS the
/// enumeration: it reads each manifest as it resolves (the retired
/// collector re-walked the same bytes for the same rows; the resolve
/// walk below is the one read). The CLI owns the chatter and the
/// store: per-dep lines on stderr (`{cmd}: {spec} — downloading {url}`
/// / `— downloaded (N bytes)` for a miss, one `— cache hit (N bytes)`
/// line when the depot answers), sizes in plain bytes (`pack`'s
/// style, no KiB machinery). Fetches are SEQUENTIAL (the existing
/// law) so the line-per-dep output stays sane.
///
/// The closure walk: the root manifest's tables (`[deps]`, then the
/// dev table for pins — a url there is refused at parse, so the rows
/// are `[deps]`'), each `path` row recursed depth-first (cycle-guarded
/// by canonical dirs), each url row resolved on FIRST sight (the dedup
/// law: the url is the identity, the first spec in collect order names
/// it).
///
/// The protocol per url row: the depot's dir present under the law
/// pin's address with a meta that vouches it (full sha256 == pin) ⇒
/// HIT — the body rides, no wire, no re-hash (install-time
/// verification is the only hash pass). Else MISS: GET through the
/// remote's bare door, hash the bytes (`EntryMeta::of` — the depot's
/// one hashing door; no caller hashes), and — `locked` mode — verify
/// against the law pin: a mismatch is a `~` drift row and publishes
/// NOTHING (drift never enters the store); a url the lock has no row
/// for is a `+` drift row whose bytes publish under their own hash
/// (the address is content-derived, so the entry stays internally
/// truthful — it is simply never what the lock pins). Everything else
/// publishes into the store through the depot's `put` (tmp sibling →
/// one atomic rename — the depot's own law).
///
/// Note on the rows: in practice they carry only `[deps]` url rows —
/// `[dev-deps]` descriptors are path-only by grammar (a url there is
/// refused at parse; the design text mentioning dev-deps url rows
/// is aspirational; do not fight it).
pub(crate) fn progress_loop(
    cmd: &str,
    dir: &Path,
    remote: &rut_native::HttpRemote,
    locked: bool,
) -> Result<Progress, String> {
    let law = law_pins(dir);
    let mut out = Progress {
        rows: Vec::new(),
        pins: BTreeMap::new(),
        downloaded: 0,
        hits: 0,
        bytes: 0,
        drift: Vec::new(),
    };
    let mut fs = rut_native::Disk::new();
    let mut depot = rut_driver::FileDepot::at(&mut fs, &rut_native::rut_home());
    let mut seen_urls: BTreeMap<String, String> = BTreeMap::new();
    let mut seen_dirs: BTreeSet<PathBuf> = BTreeSet::new();
    resolve_closure(
        cmd,
        dir,
        remote,
        locked,
        &law,
        &mut depot,
        &mut out,
        &mut seen_urls,
        &mut seen_dirs,
    )?;
    Ok(out)
}

/// One manifest's tables, depth-first — the resolve lane's enumeration.
/// `dir` is the manifest's directory; `spec` the row that pulled it in
/// (unused at the root). The manifest read is the CLI's own host-side
/// lane ([`cache::read_manifest`] — the one grammar door, the
/// retired-name refusal riding it).
#[allow(clippy::too_many_arguments)] // the resolve walk threads exactly this state
fn resolve_closure(
    cmd: &str,
    dir: &Path,
    remote: &rut_native::HttpRemote,
    locked: bool,
    law: &BTreeMap<String, String>,
    depot: &mut rut_driver::FileDepot<'_>,
    out: &mut Progress,
    seen_urls: &mut BTreeMap<String, String>,
    seen_dirs: &mut BTreeSet<PathBuf>,
) -> Result<(), String> {
    let canonical = dir
        .canonicalize()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    if !seen_dirs.insert(canonical) {
        return Ok(()); // a dep cycle: the closure already resolved this dir
    }
    let dm = cache::read_manifest(dir)?;
    for table in [&dm.deps, &dm.dev_deps] {
        for (spec, desc) in table {
            if let Some(url) = desc.get("url") {
                // first sight wins (the dedup law — the url is the
                // identity); a second spec's row is display-inert
                if seen_urls.contains_key(url) {
                    continue;
                }
                seen_urls.insert(url.clone(), spec.clone());
                resolve_row(cmd, spec, url, remote, locked, law, depot, out)?;
            } else if let Some(rel) = desc.get("path") {
                let dep_dir = dir.join(rel);
                resolve_closure(
                    cmd, &dep_dir, remote, locked, law, depot, out, seen_urls, seen_dirs,
                )?;
            }
        }
    }
    Ok(())
}

/// Resolve ONE url row: the depot hit (the law pin vouches) or the
/// wire, then — `locked` — the drift law, then the publish.
#[allow(clippy::too_many_arguments)] // the resolve walk threads exactly this state
fn resolve_row(
    cmd: &str,
    spec: &str,
    url: &str,
    remote: &rut_native::HttpRemote,
    locked: bool,
    law: &BTreeMap<String, String>,
    depot: &mut rut_driver::FileDepot<'_>,
    out: &mut Progress,
) -> Result<(), String> {
    let law_pin = law.get(url);
    // the depot hit: the entry present, the meta vouching the pin
    if let Some(pin) = law_pin {
        if let Some(entry) = depot.entry(spec, pin, url) {
            // the hit reports the ARTIFACT's bytes — the unit the
            // download line speaks (the wire moved these bytes; the
            // staged tree is its unpacked derivative, never the count)
            let count = entry.artifact_bytes();
            eprintln!("{cmd}: {spec} — cache hit ({count} bytes)");
            out.hits += 1;
            out.bytes += count;
            out.pins.insert(url.to_string(), pin.clone());
            out.rows.push((spec.to_string(), url.to_string()));
            return Ok(());
        }
    }
    // the miss: the GET through the bare door, the hash, the law
    eprintln!("{cmd}: {spec} — downloading {url}");
    let bytes = remote.get_bytes(url).map_err(|e| e.to_string())?;
    eprintln!("{cmd}: {spec} — downloaded ({} bytes)", bytes.len());
    out.downloaded += 1;
    out.bytes += bytes.len();
    let hashed = EntryMeta::of(spec, url, &bytes).sha256().to_string();
    let mut publish = true;
    if locked {
        match law_pin {
            None => out
                .drift
                .push(format!("  + {url} (dep `{spec}` has no rut.lock row)")),
            Some(pin) if *pin != hashed => {
                out.drift.push(format!(
                    "  ~ {url} (dep `{spec}` pins {pin}, the fetched bytes hash to {hashed})"
                ));
                publish = false; // drift publishes nothing
            }
            Some(_) => {}
        }
    }
    if publish {
        let tree = cache::unpack_entries(url, &bytes)?;
        depot
            .put(spec, url, &bytes, &tree)
            .map_err(|e| e.to_string())?;
    }
    out.pins.insert(url.to_string(), hashed);
    out.rows.push((spec.to_string(), url.to_string()));
    Ok(())
}

/// `rut install <dir> [--locked]` — resolve the closure's url deps and
/// pin them: warm the store cache-first (sequential), then either
/// write `<dir>/rut.lock` (plain) or verify the existing one
/// (`--locked`). Not a directory ⇒ exit 2: a package is a directory
/// carrying its manifest.
pub(crate) fn install(args: &InstallArgs) {
    let dir = args.dir.as_str();
    let p = Path::new(dir);
    if !p.is_dir() {
        eprintln!(
            "install: {dir} is not a module directory (give a package directory carrying a \
             `rut.jsonc` manifest)"
        );
        std::process::exit(2);
    }
    // the per-project mutex, acquired ONCE at entry — every mode, before
    // any download or rut.lock write. The guard rides this scope (Drop
    // releases; process death releases too — the kernel owns the lock),
    // and nothing below ever re-acquires (flock is non-reentrant): a
    // concurrent install on this project waits, announced, then proceeds.
    let _install_lock = match install_lock::acquire(p) {
        Ok(guard) => guard,
        Err(e) => {
            eprintln!("install: {e}");
            std::process::exit(2);
        }
    };
    if args.locked {
        install_locked(p);
    } else {
        install_plain(p);
    }
    cleanup_legacy_unpack(p);
    write_core_mirror();
}

/// The core store mirror — `$RUT_HOME/core/` and `$RUT_HOME/core_host/`,
/// written from rut-driver's ONE canonical embed
/// ([`rut_driver::CORE_FILES`] / [`rut_driver::CORE_HOST_FILES`]) on
/// EVERY install (`--locked` included), the store-relative dirs
/// ([`rut_driver::CORE_MIRROR`] / [`rut_driver::CORE_HOST_MIRROR`])
/// joined under the rut home. These are the copies the editor's locate
/// doors jump into the stdlib through — spelled `.rut/core/…` /
/// `.rut/core_host/…` so every host anchors them at the real home —
/// and they serve it only while every copy byte-equals the embed, so a
/// version-skewed store heals HERE, on the next install. Atomic
/// tmp+rename per file (the lock-write style): a mirror file lands
/// whole or not at all.
fn write_core_mirror() {
    write_tree(rut_driver::CORE_MIRROR, rut_driver::CORE_FILES);
    write_tree(rut_driver::CORE_HOST_MIRROR, rut_driver::CORE_HOST_FILES);
}

/// write one embedded package tree under the rut home, one atomic
/// tmp+rename per file
fn write_tree(mirror: &str, files: &[(&str, &str)]) {
    for (rel, src) in files {
        let path = PathBuf::from(rut_native::rut_home()).join(mirror).join(rel);
        let Some(dir) = path.parent() else {
            continue;
        };
        if let Err(e) = std::fs::create_dir_all(dir) {
            eprintln!("install: cannot create {}: {e}", dir.display());
            std::process::exit(2);
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("source");
        let tmp = path.with_file_name(format!(".{name}.tmp.{}", std::process::id()));
        if let Err(e) = std::fs::write(&tmp, src) {
            eprintln!("install: cannot write {}: {e}", tmp.display());
            std::process::exit(2);
        }
        if let Err(e) = std::fs::rename(&tmp, &path) {
            let _ = std::fs::remove_file(&tmp);
            eprintln!("install: cannot write {}: {e}", path.display());
            std::process::exit(2);
        }
    }
}

/// The legacy unpack area's cleanup, after a successful install pass:
/// the loader now mounts url deps from the store's own `unpack/` trees,
/// so a `<project>/.rut/unpacked/` left by an older toolchain is pure
/// duplication — remove it; a `.rut` holding NOTHING else goes too
/// (the project is `rut.jsonc` + `rut.lock` + `src/`). Any OTHER
/// content under `.rut` is not ours: everything stays, one line names
/// what was left. `run`/`pack` never delete anything — this is the one
/// lane that cleans, and only what that exact shape names.
fn cleanup_legacy_unpack(p: &Path) {
    let rut_dir = p.join(".rut");
    let legacy = rut_dir.join("unpacked");
    if !legacy.is_dir() {
        return;
    }
    if let Err(e) = std::fs::remove_dir_all(&legacy) {
        eprintln!(
            "install: cannot remove the legacy unpack area {}: {e}",
            legacy.display()
        );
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
        println!(
            "install: removed the legacy unpack area {} (deps mount from the global store now)",
            p.join(".rut").join("unpacked").display()
        );
    } else {
        eprintln!(
            "install: {} holds other content ({}) — left untouched",
            rut_dir.display(),
            left.join(", ")
        );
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
fn install_plain(p: &Path) {
    let remote = cache::get_remote();
    let got = match progress_loop("install", p, &remote, false) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("install: {e}");
            std::process::exit(2);
        }
    };
    println!(
        "install: {} url deps resolved — {} downloaded, {} cache hits ({} bytes total)",
        got.rows.len(),
        got.downloaded,
        got.hits,
        got.bytes,
    );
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
        let lock = rut_driver::LockFile::from_rows(
            got.rows
                .iter()
                .filter_map(|(spec, url)| {
                    got.pins.get(url).map(|sha| rut_driver::LockRow {
                        pkg: spec.clone(),
                        url: url.clone(),
                        sha256: sha.clone(),
                    })
                })
                .collect(),
        );
        let fs = rut_native::Disk::new();
        let key = p.to_string_lossy().into_owned();
        let mut depot_fs = rut_native::Disk::new();
        let depot = rut_driver::FileDepot::at(&mut depot_fs, &rut_native::rut_home());
        let vfs = ResolvedLockFs {
            inner: &fs,
            root: key.clone(),
            lock: rut_driver::render_lock(&lock),
        };
        let packed = rut_driver::Packer::builder(&vfs, &depot).build().pack(&key);
        if let Err(e) = packed {
            eprintln!("install: {e}");
            cache::evict_poisoned_cache(p, &e.to_string());
            std::process::exit(2);
        }
    }
    let lock_path = p.join("rut.lock");
    let rows: Vec<LockRow> = got
        .rows
        .iter()
        .map(|(spec, url)| LockRow {
            pkg: spec.clone(),
            url: url.clone(),
            sha256: got.pins[url].clone(),
        })
        .collect();
    // the row diff vs the existing lock (a missing or malformed lock
    // is no old rows — plain install is the repair tool)
    let old: Vec<LockRow> = std::fs::read_to_string(&lock_path)
        .ok()
        .and_then(|t| rut_driver::parse_lock(&t).ok())
        .map(|l| l.deps().to_vec())
        .unwrap_or_default();
    let old_shas: BTreeMap<&str, &str> = old
        .iter()
        .map(|r| (r.url.as_str(), r.sha256.as_str()))
        .collect();
    let new_urls: BTreeSet<&str> = rows.iter().map(|r| r.url.as_str()).collect();
    let added = rows
        .iter()
        .filter(|r| !old_shas.contains_key(r.url.as_str()))
        .count();
    let changed = rows
        .iter()
        .filter(|r| {
            old_shas
                .get(r.url.as_str())
                .is_some_and(|sha| *sha != r.sha256)
        })
        .count();
    let dropped = old
        .iter()
        .filter(|r| !new_urls.contains(r.url.as_str()))
        .count();
    if !old.is_empty() && added + changed + dropped == 0 {
        println!("rut.lock unchanged ({} rows, no drift)", rows.len());
        return;
    }
    let text = rut_driver::render_lock(&LockFile::from_rows(rows));
    // atomic: the lock lands whole or not at all (the store entry law).
    // The tmp name carries the pid — unique per writer, so even a
    // future caller bypassing the per-project mutex cannot interleave
    // write/rename on one tmp path and tear the file
    let tmp = lock_path.with_file_name(format!(".rut.lock.tmp.{}", std::process::id()));
    if let Err(e) = std::fs::write(&tmp, &text) {
        eprintln!("install: cannot write {}: {e}", tmp.display());
        std::process::exit(2);
    }
    if let Err(e) = std::fs::rename(&tmp, &lock_path) {
        let _ = std::fs::remove_file(&tmp);
        eprintln!("install: cannot write {}: {e}", lock_path.display());
        std::process::exit(2);
    }
    println!(
        "rut.lock written: {} rows ({} added, {} changed, {} dropped)",
        got.rows.len(),
        added,
        changed,
        dropped,
    );
}

/// The `--locked` lane: verify the closure against the existing lock —
/// drift refuses (exit 2), the lock is never written, nothing is ever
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
fn install_locked(p: &Path) {
    // the pre-check's enumeration is the CLI's own (the resolve lane's
    // law — see `resolve_closure`; the driver's collector was a second
    // walk over the same bytes and died with the packer's homecoming)
    let rows = match cache::collect_url_rows(p) {
        Ok(rows) => rows,
        Err(e) => {
            eprintln!("install: {e}");
            std::process::exit(2);
        }
    };
    let lock_path = p.join("rut.lock");
    let lock_text = match std::fs::read_to_string(&lock_path) {
        Ok(t) => t,
        Err(_) if rows.is_empty() => {
            // nothing to verify passes — a no-dep project needs no lock
            println!("install: 0 url deps resolved — nothing to verify (no rut.lock needed)");
            return;
        }
        Err(_) => {
            eprintln!(
                "install: no rut.lock in {} — run `rut install` first",
                p.display()
            );
            std::process::exit(2);
        }
    };
    let lock = match rut_driver::parse_lock(&lock_text) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("install: {}: {e}", lock_path.display());
            std::process::exit(2);
        }
    };
    let remote = cache::get_remote();
    let got = match progress_loop("install", p, &remote, true) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("install: {e}");
            std::process::exit(2);
        }
    };
    let closure_urls: BTreeSet<&str> = got.rows.iter().map(|(_, u)| u.as_str()).collect();
    let mut drift = got.drift;
    for row in lock.deps() {
        if !closure_urls.contains(row.url.as_str()) {
            drift.push(format!("  - {} (no dep names this url anymore)", row.url));
        }
    }
    if !drift.is_empty() {
        eprintln!("install: --locked found drift, rut.lock untouched:");
        for line in &drift {
            eprintln!("{line}");
        }
        std::process::exit(2);
    }
    println!(
        "install: {} url deps verified against rut.lock — {} downloaded, {} cache hits, 0 drift",
        got.rows.len(),
        got.downloaded,
        got.hits,
    );
}
