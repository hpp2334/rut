//! The global dep store's CLI lanes: the store-backed reads run/pack
//! go through, install's verify-then-publish (through the driver's
//! depot), poisoned-entry eviction, and the run-key cache.
//!
//! The store lives at `$RUT_HOME/deps/<name>@<sha256[:16]>/` (the
//! home is rut-native's `rut_home()` — the env law's one door; the
//! address derivation is rut-driver's `FileDepot` — the layout's
//! private law, no second table) and holds three things per dep: the
//! pinned bytes as downloaded (`artifact.<ext>`), the verification
//! surface (`meta.json` — full sha256, url, artifact kind; readers
//! never re-hash), and the extracted tree (`unpack/`). Publishing is
//! ATOMIC: everything lands in a tmp sibling, then ONE rename — the
//! depot's own law. The project's own directory carries no cache at
//! all — a project is `rut.jsonc` + `rut.lock` + `src/`.
//!
//! The reads are THE DEPOT's: `FileDepot::entry` vouches the pin and
//! answers the body — the walk (the driver's moved walk, through the
//! interim doors) resolves every url row through it, cache-only (run/
//! pack never download; a miss is the loud `rut install` refusal).

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::task::{Context, Poll};

use sha2::{Digest, Sha256};

use rut_driver::{DepBody, Depot, FileDepot};

/// The GET door for the two lanes whose JOB is downloading: the wire
/// armed ([`HttpRemote::online`](rut_native::HttpRemote::online)'s
/// hard timeouts, redirects, size cap) and ROOTLESS — nothing writes
/// a flat cache on this handle's path: the store's publish is
/// verify-then-rename through the depot, never the remote's. Only
/// [`get_bytes`](rut_native::HttpRemote::get_bytes) is ever
/// called on this handle.
pub(crate) fn get_remote() -> rut_native::HttpRemote {
    rut_native::HttpRemote::online()
}

/// One project's url-dep closure for the run/pack pre-gate: the rows
/// (spec, url — the moved walk's enumeration door, collect order, the
/// lock's `pkg` law) plus the root lock's pins (url → sha256). A
/// malformed lock travels as [`Self::lock_error`] so the gate can
/// refuse with the walk's own message instead of a misleading
/// "not cached". INTERIM: the gate dies in Phase 4 when run/pack ride
/// `Packer::pack` (whose url miss IS the gate's refusal).
pub(crate) struct Closure {
    /// the closure's url rows in collect order — (spec, url)
    pub(crate) rows: Vec<(String, String)>,
    /// the root rut.lock's pins — url → sha256
    pub(crate) pins: BTreeMap<String, String>,
    /// the lock could not be parsed (its path-targeted message) —
    /// None when there is no lock or it parses
    pub(crate) lock_error: Option<String>,
}

impl Closure {
    fn of_project(project: &std::path::Path) -> Closure {
        // the rows: no manifest / bad manifest ⇒ empty — the walk
        // diagnoses with its own message
        let fs = rut_native::Disk::new();
        let rows = rut_driver::pack::url_rows(&fs, &project.to_string_lossy()).unwrap_or_default();
        // the pins: the ONE lock per walk root
        let lock_path = project.join("rut.lock");
        let (pins, lock_error) = match std::fs::read_to_string(&lock_path) {
            Err(_) => (BTreeMap::new(), None), // no lock ⇒ no pins
            Ok(text) => match rut_driver::parse_lock(&text) {
                Ok(lock) => (
                    lock.deps()
                        .iter()
                        .map(|r| (r.url.clone(), r.sha256.clone()))
                        .collect(),
                    None,
                ),
                Err(e) => (
                    BTreeMap::new(),
                    Some(format!("{}: {e}", lock_path.display())),
                ),
            },
        };
        Closure {
            rows,
            pins,
            lock_error,
        }
    }
}

/// The url-dep closure pre-gate's snapshot for one project — the
/// rows + pins + the lock's parse state.
pub(crate) fn closure_of(project: &std::path::Path) -> Closure {
    Closure::of_project(project)
}

/// The interim cache-only fetcher over the depot — run/pack's bytes
/// lane until Phase 4 deletes the bytes seam (the packer reads the
/// depot directly then). A hit answers from the depot's vouching read:
/// a compiled artifact's raw bytes (the wire rides them verbatim), a
/// source zip's tree re-sealed (the zip lane extracts the entries
/// right back — the container bytes themselves never ride). A miss is
/// the loud offline error — the gate ran first, so this is
/// belt-and-braces. The gate's snapshot supplies the (spec, pin)
/// addresses.
pub(crate) fn cache_fetcher(closure: &Closure) -> DepotFetch<'_> {
    DepotFetch { closure }
}

pub(crate) struct DepotFetch<'a> {
    closure: &'a Closure,
}

impl rut_native::DepRemote for DepotFetch<'_> {
    fn fetch(
        &self,
        url: &str,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<Vec<u8>, rut_native::RemoteError>> + '_>>
    {
        let r = (|| {
            let spec = self
                .closure
                .rows
                .iter()
                .find(|(_, u)| u == url)
                .map(|(s, _)| s.as_str())
                .unwrap_or(url);
            let Some(pin) = self.closure.pins.get(url) else {
                return Err(rut_native::RemoteError::new(format!(
                    "{url} is not pinned — rut.lock has no row for it: run `rut install` first"
                )));
            };
            let mut fs = rut_native::Disk::new();
            let depot = FileDepot::at(&mut fs, &rut_native::rut_home());
            let Some(entry) = depot.entry(spec, pin, url) else {
                return Err(rut_native::RemoteError::new(format!(
                    "{url} is not in the dep depot and this lane is cache-only — \
                     run `rut install` first"
                )));
            };
            match entry.body() {
                DepBody::Compiled(bytes) => Ok(bytes.clone()),
                DepBody::Source(tree) => {
                    // the tree re-sealed in the pack emission's own
                    // order (rut.jsonc first, then sorted — the law
                    // `pack_dir_zip` writes by): for every store zip a
                    // pack produced, the re-seal is the ORIGINAL bytes
                    // (the fixed-epoch writer is deterministic), so
                    // the bytes still hash to the pin; the zip lane
                    // extracts the entries right back. INTERIM: dies
                    // with the bytes seam in Phase 4.
                    let mut sorted = tree.clone();
                    sorted.sort_by(|a, b| {
                        let a_root = a.0 == "rut.jsonc";
                        let b_root = b.0 == "rut.jsonc";
                        b_root.cmp(&a_root).then_with(|| a.0.cmp(&b.0))
                    });
                    rut_driver::bundle::write_srczip(&sorted)
                        .map_err(|e| rut_native::RemoteError::new(format!("{url}: {e}")))
                }
            }
        })();
        Box::pin(std::future::ready(r))
    }
}

/// The extracted tree for an artifact's bytes: a source zip's entries
/// via rut-driver's pure reader (CRC, grammar, zip64 all enforced), a
/// bundle's entries via `Bundle::parse` — laid verbatim under
/// `unpack/`. install's one helper: the tree it hands `depot.put`.
pub(crate) fn unpack_entries(url: &str, bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    match rut_native::cache_ext(url) {
        ".zip" => rut_driver::bundle::read_srczip(bytes).map_err(|e| format!("{url}: {e}")),
        _ => {
            let bundle =
                rut_driver::bundle::Bundle::parse(bytes).map_err(|e| format!("{url}: {e}"))?;
            Ok(bundle.entries().to_vec())
        }
    }
}

/// The eviction law: a driver pin error names dep + url, and a dep
/// whose BYTES fail their mount gate names the url (the walk's
/// `origin` is the url) — the lock row that pins the url names the
/// entry — the poisoning entry is always lock-referenced (stale
/// unreferenced entries were never eviction's business) — and the
/// depot evicts it entry-precise (`remove(row.pkg, row.sha256,
/// url)`); the next install re-fetches. Idempotent: any other error
/// evicts nothing.
pub(crate) fn evict_poisoned_cache(project: &std::path::Path, err: &str) {
    let Ok(text) = std::fs::read_to_string(project.join("rut.lock")) else {
        return;
    };
    let Ok(lock) = rut_driver::parse_lock(&text) else {
        return;
    };
    // the pin phrase names the url mid-sentence; the mount gate's
    // refusal OPENS with the url (`{url}: {message}` — the walk's
    // origin is the url it vouched). Either way, the lock row that
    // pins the url names the entry.
    let hit = lock.deps().iter().find(|r| {
        err.contains(&format!("sha256 pin mismatch for {}", r.url))
            || err.starts_with(&format!("{}: ", r.url))
    });
    let Some(row) = hit else {
        return;
    };
    let url = row.url.as_str();
    let mut fs = rut_native::Disk::new();
    let mut depot = FileDepot::at(&mut fs, &rut_native::rut_home());
    if matches!(depot.remove(&row.pkg, &row.sha256, url), Ok(true)) {
        eprintln!("evicted the poisoned cache entry for {url} — it re-fetches on the next install");
    }
}

// ── the install-first gate ───────────────────────────────────────────

/// The install-first gate: every url dep of the closure must already
/// sit in the store — run/pack never download. `Ok(())` when the
/// closure is fully cached (or has no url deps, or carries no
/// manifest — that one is the walk's diagnostic, not ours). A missing
/// set is ONE aggregated refusal naming the fix, not a first-miss
/// mid-walk. The per-row hit check rides the depot's vouching read
/// (`entry(spec, pin, url)` — the meta vouches, the full sha256).
pub(crate) fn ensure_deps_cached(cmd: &str, closure: &Closure) -> Result<(), String> {
    // a malformed lock refuses with the walk's own message — the
    // "not cached" complaint would misname the problem
    if let Some(e) = &closure.lock_error {
        return Err(e.clone());
    }
    let mut fs = rut_native::Disk::new();
    let depot = FileDepot::at(&mut fs, &rut_native::rut_home());
    let missing: Vec<&(String, String)> = closure
        .rows
        .iter()
        .filter(|(spec, url)| match closure.pins.get(url) {
            Some(pin) => depot.entry(spec, pin, url).is_none(),
            None => true, // no pin ⇒ no derivable address ⇒ not cached
        })
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let mut msg = format!(
        "{cmd}: {} url dep{} not in the global dep store — run `rut install` first:",
        missing.len(),
        if missing.len() == 1 { "" } else { "s" },
    );
    for (spec, url) in &missing {
        msg.push_str(&format!("\n  - {spec} — {url}"));
    }
    Err(msg)
}

/// The block_on seam for the `_with` lanes: the fetch futures come
/// back READY (the remote's wire runs on its own worker thread), so a
/// noop-waker poll loop settles them — no runtime dep of our own.
pub(crate) fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = std::pin::pin!(fut);
    let mut cx = Context::from_waker(std::task::Waker::noop());
    loop {
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(v) => return v,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

/// The fetched load lane for `run`: a module dir or a
/// `.rutbundle`, with url deps served by the DEPOT (the global store
/// reads through `FileDepot::entry` — cache-only: every dep is
/// already in the store — run never downloads; the gate ran, or an
/// install just primed; a miss is the walk's loud install-first
/// refusal). The walk rides the driver's moved walk through the
/// interim doors (the Packer replaces them in Phase 4).
pub(crate) fn load_offline(path: &std::path::Path) -> Result<rut_driver::Walk, String> {
    if path.is_dir() {
        let fs = rut_native::Disk::new();
        let key = path.to_string_lossy().into_owned();
        let lock = rut_driver::pack::read_lock(&fs, &key).map_err(|e| e.to_string())?;
        let mut depot_fs = rut_native::Disk::new();
        let depot = FileDepot::at(&mut depot_fs, &rut_native::rut_home());
        let mut world = rut_driver::pack::World::new(&depot);
        let root =
            rut_driver::pack::walk_dir(&mut world, &fs, &key, &lock).map_err(|e| e.to_string())?;
        Ok(world.into_loaded(root))
    } else if path.extension().is_some_and(|e| e == "rutbundle") {
        // bundles are closed — the depot never enters the picture
        let bytes =
            std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        rut_driver::Bundle::parse(&bytes)
            .and_then(|b| b.walk())
            .map_err(|e| e.to_string())
    } else {
        Err(format!(
            "{} is neither a module directory (no `rut.jsonc`) nor a `.rutbundle`",
            path.display()
        ))
    }
}

// ── the run cache: cache-first `rut run <dir>` ────────────────────────
//
// The whole-program compile is the deterministic reference (L-ref):
// the same declared closure compiles byte-identically everywhere, so
// the miss path may emit its archive into the run cache and every
// later run of the SAME closure can mount the cached bundle instead
// of recompiling. The key is what makes a hit trustworthy: sha256 over
// the closure's sources, manifests, `rut.lock` pins, and the RUNNING
// TOOL's identity (its version plus the current executable's
// `(size, mtime)`) — same key ⇒ same closure ⇒ byte-identical bundle
// ⇒ the key cannot lie.
//
// Entries land at `$RUT_HOME/run/<key>.rutbundle` (the home is
// rut-native's `rut_home()` — the env law's one door; the derivation
// is THIS lane's own: the runner's archive cache, not a dep) —
// shared across projects, one global cache, no per-project state.
//
// Key inputs, in order (the closure's content, plus the tool's own
// identity — never a project file's timestamp):
// - a domain-separation tag + the toolchain version (rut-cli's crate
//   version — the workspace's crates version in lockstep, and the
//   compiler's behavior IS the version's) + the running executable's
//   `(size, mtime)`: a from-source rebuild moves the key even at an
//   unchanged version string, so a warm store never serves the
//   previous binary's entry (F14);
// - per package directory, walked depth-first from the root through
//   the manifests' `path` deps (cycle-guarded): the dir label, the
//   manifest bytes, `rut.lock` bytes when present (url deps' content
//   is pinned there — a pin row IS the url bundle's hash), then every
//   file under the directory, sorted by relative path (label + bytes).
//   Over-inclusive by design: any file change ⇒ new key. A key that
//   misses extra files only recompiles; it never serves stale bytes.
//
// `--no-cache` (alias `--repack`) is the debug door: it forces the
// miss path (a fresh whole-program compile) but still refreshes the
// cache entry — one consistent rule: the entry always mirrors what the
// reference engine just produced.
//
// Host-rooted directories (`type = "host"`) never reach the cache:
// they refuse at the run door before anything packs (a host root is a
// declaration leaf — nothing to run).

/// The content key of a run closure, or `Err` when the closure cannot
/// be keyed (no manifest — the walk will refuse with its own message;
/// the run proceeds uncached).
///
/// Framing: every field rides length-prefixed into one buffer, hashed
/// once through THIS crate's own sha2 dep (the run key is the
/// runner's own law — the driver's hashing door is the depot's).
fn run_cache_key(dir: &std::path::Path, resolved: &mut bool) -> Result<String, String> {
    let digest = Sha256::digest(&run_cache_key_buffer(dir, resolved)?);
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// `<rut_home>/run/<key>.rutbundle` — the runner's archive cache, NOT
/// a dep: the path law lives at its one consumer (this lane;
/// rut-native's [`rut_native::rut_home`] resolves the home).
fn run_entry_path(key: &str) -> std::path::PathBuf {
    PathBuf::from(format!(
        "{}/{RUN_DIR}/{key}.rutbundle",
        rut_native::rut_home()
    ))
}

/// The runner's archive cache root under the rut home.
const RUN_DIR: &str = "run";

/// The framed key buffer behind [`run_cache_key`] — the pin holds it,
/// and the hash is the only step above it.
fn run_cache_key_buffer(dir: &std::path::Path, resolved: &mut bool) -> Result<Vec<u8>, String> {
    let mut buf: Vec<u8> = Vec::new();
    // the toolchain version: the compiler's behavior is part of the key
    field(&mut buf, b"rut-run-cache-v1");
    field(&mut buf, env!("CARGO_PKG_VERSION").as_bytes());
    // and the RUNNING TOOL's own identity: a rebuilt binary at the same
    // version string is a different compiler — its key must differ
    field(&mut buf, &tool_identity());
    // the store's address law travels with the key: a url dep's
    // resolved ENTRY keys the run — a re-pinned dep (new pin ⇒ new
    // store address) moves the key, so the walk (and its pin door)
    // always sees the truth. The depot owns the reads.
    let pins = lock_pins(dir)?;
    let mut fs = rut_native::Disk::new();
    let depot = FileDepot::at(&mut fs, &rut_native::rut_home());
    let mut seen = std::collections::BTreeSet::new();
    hash_closure(dir, &pins, &depot, &mut buf, &mut seen, resolved)?;
    Ok(buf)
}

/// The running tool's own identity, framed as key fields: the current
/// executable's `(size, mtime)`. The direction is the cache-miss law's:
/// a rebuilt binary MOVES the key (never serves the previous compiler's
/// entry), a merely touched binary MISSES (safe — a miss re-runs), and
/// a copied binary (the `~/.cargo/bin/rut` shape) misses once and
/// re-runs. Unknown identity is a stable sentinel: the key can only
/// over-miss, never let two different tools agree.
fn tool_identity() -> Vec<u8> {
    let mut buf: Vec<u8> = Vec::new();
    match std::env::current_exe().and_then(std::fs::metadata) {
        Ok(meta) => {
            field(&mut buf, b"exe-size");
            field(&mut buf, &meta.len().to_le_bytes());
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            field(&mut buf, b"exe-mtime");
            match mtime {
                Some(d) => field(&mut buf, &d.as_nanos().to_le_bytes()),
                None => field(&mut buf, b"<unknown>"),
            }
        }
        Err(_) => field(&mut buf, b"exe-unknown"),
    }
    buf
}

/// The root lock's rows (url → `(pkg, sha256)`) — the store
/// addresses, both halves (the pkg the lock's own column spells, the
/// sha the pin). A missing lock is an empty map (a project with no
/// url deps needs no lock); a malformed lock is the loud
/// keyed-refusal (the walk's own message shape), not a silent
/// fallback.
fn lock_pins(dir: &std::path::Path) -> Result<BTreeMap<String, (String, String)>, String> {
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
        .map(|r| (r.url.clone(), (r.pkg.clone(), r.sha256.clone())))
        .collect())
}

/// One length-prefixed field — canonical framing, no ambiguity.
fn field(buf: &mut Vec<u8>, bytes: &[u8]) {
    buf.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
    buf.extend_from_slice(bytes);
}

/// Walk one package directory into the key: manifest, lock, the dir's
/// files, then the path deps' directories, depth-first, cycle-guarded.
/// A url dep whose resolved entry is not in the store yet clears
/// `resolved` — the key is honest (it cannot pretend to know the
/// bytes) but no entry may ride it (see `run_cache_path`). The store
/// addresses ride the LOCK's own rows (the pkg column + the pin —
/// exactly what the walk's depot ask names).
#[allow(clippy::too_many_arguments)] // the closure key threads exactly this state
fn hash_closure(
    dir: &std::path::Path,
    pins: &BTreeMap<String, (String, String)>,
    depot: &FileDepot<'_>,
    buf: &mut Vec<u8>,
    seen: &mut std::collections::BTreeSet<PathBuf>,
    resolved: &mut bool,
) -> Result<(), String> {
    let canonical = dir
        .canonicalize()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    if !seen.insert(canonical.clone()) {
        return Ok(()); // a dep cycle: the closure already keyed this dir
    }
    let label = canonical.to_string_lossy();
    // the manifest — the closure's grammar and the dep table's source
    let manifest_path = canonical.join("rut.jsonc");
    let manifest_bytes =
        std::fs::read(&manifest_path).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    field(buf, b"dir");
    field(buf, label.as_bytes());
    field(buf, b"manifest");
    field(buf, &manifest_bytes);
    // the pin ledger — url deps ride by their sha256 pins
    let lock_path = canonical.join("rut.lock");
    if let Ok(lock_bytes) = std::fs::read(&lock_path) {
        field(buf, b"lock");
        field(buf, &lock_bytes);
    }
    // every file under the directory, sorted by relative path — over-
    // inclusive on purpose (dot entries skipped: editor droppings are
    // not closure; the loader's retired `.rut/unpacked` plant never
    // returns — the walk mounts the depot's trees now)
    let mut files: Vec<PathBuf> = Vec::new();
    collect_files(&canonical, &mut files)?;
    files.sort();
    for file in files {
        let rel = file
            .strip_prefix(&canonical)
            .unwrap_or(&file)
            .to_string_lossy()
            .into_owned();
        if rel == "rut.jsonc" || rel == "rut.lock" {
            continue; // keyed above, exactly once
        }
        let bytes = std::fs::read(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        field(buf, b"file");
        field(buf, rel.as_bytes());
        field(buf, &bytes);
    }
    // the path deps: parse the manifest (the one grammar) and follow
    // each `path` row, depth-first
    let text = String::from_utf8_lossy(&manifest_bytes).into_owned();
    let manifest = rut_driver::bundle::parse_manifest(&text)
        .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    for (name, dep) in &manifest.deps {
        if let Some(rel) = dep.get("path") {
            let dep_dir = canonical.join(rel);
            field(buf, b"dep");
            field(buf, name.as_bytes());
            hash_closure(&dep_dir, pins, depot, buf, seen, resolved)?;
        }
        if let Some(url) = dep.get("url") {
            field(buf, b"url");
            field(buf, name.as_bytes());
            field(buf, url.as_bytes());
            // the resolved ENTRY: the depot's vouching read answers,
            // and the CONTENT keys the run (a compiled artifact's
            // bytes; a source zip's sorted tree — the tree derives
            // from the artifact, so a re-published dep or a tampered
            // one moves the key), addressed by the lock's own row
            // (the store address, both halves). Absent = uncached —
            // the key differs until the install lands, and no entry
            // may ride it.
            let entry = pins
                .get(url)
                .and_then(|(pkg, pin)| depot.entry(pkg, pin, url));
            match entry {
                Some(e) => match e.body() {
                    DepBody::Compiled(bytes) => field(buf, bytes),
                    DepBody::Source(tree) => {
                        // sorted, length-framed: the same tree content
                        // keys the same, whatever the listing order
                        let mut sorted = tree.clone();
                        sorted.sort_by(|a, b| a.0.cmp(&b.0));
                        for (rel, bytes) in &sorted {
                            field(buf, rel.as_bytes());
                            field(buf, bytes);
                        }
                    }
                },
                None => {
                    *resolved = false;
                    field(buf, b"<uncached>");
                }
            }
        }
    }
    Ok(())
}

/// Every file under `dir`, recursively; dot entries (`.git`, editor
/// droppings — and the loader's RETIRED `.rut` unpack area, which
/// install removes; the walk mounts the store's trees now) are
/// tooling's own — not the closure.
fn collect_files(dir: &std::path::Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            collect_files(&path, out)?;
        } else if path.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

/// The cache-first run lane for a directory: the entry path for this
/// closure's key — `Ok(None)` when the closure cannot be cached
/// honestly. Two shapes refuse: no manifest (unkeyable — the walk
/// diagnoses with its own message) and a url dep whose resolved bytes
/// are not in the store yet — a `<uncached>` key is dead by
/// construction (the install lands during the run and moves the key),
/// so no entry is ever written under one. Reads tolerate the absence:
/// the hit lane mounts only a fully-keyed entry, and the temp+rename
/// write means a reader never sees a partial one.
pub(crate) fn run_cache_path(dir: &std::path::Path) -> Result<Option<std::path::PathBuf>, String> {
    let mut resolved = true;
    let key = run_cache_key(dir, &mut resolved)?;
    if !resolved {
        return Ok(None);
    }
    Ok(Some(run_entry_path(&key)))
}

/// Write a fresh cache entry (temp file + rename, best-effort).
pub(crate) fn store_run_cache(entry: &std::path::Path, bytes: &[u8]) {
    let Some(parent) = entry.parent() else { return };
    if std::fs::create_dir_all(parent).is_err() {
        return;
    }
    let tmp = parent.join(format!(
        ".{}.tmp",
        entry
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("entry")
    ));
    if std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, entry).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rut_driver::EntryMeta;

    fn scratch(tag: &str) -> rut_testkit::Scratch {
        rut_testkit::Scratch::new(&format!("cli-cache-{tag}"))
    }

    /// A temp `$RUT_HOME` for the test's lifetime — the store lanes
    /// never touch the real `~/.rut`. Mutating the process env here is
    /// safe under nextest's one-process-per-test model (the suite's
    /// runner), which is the only runner this repo uses.
    #[allow(dead_code)] // the FIELD is never read — holding it is the point
    struct Home(rut_testkit::Scratch);
    impl Home {
        fn new(tag: &str) -> Home {
            let d = scratch(tag);
            std::env::set_var("RUT_HOME", &*d);
            Home(d)
        }
    }
    impl Drop for Home {
        fn drop(&mut self) {
            std::env::remove_var("RUT_HOME");
        }
    }

    fn write(dir: &std::path::Path, rel: &str, text: &str) {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(p, text).unwrap();
    }

    // ---- the layout twins (observation only) ----
    //
    // The address law is `FileDepot`'s private layout; the prod lanes
    // never spell it (the depot owns the reads). These fixtures spell
    // it only to OBSERVE what the depot laid — the same twins the
    // url-deps suite keeps.

    /// `<name>@<sha256[:16]>` — the pin IS the address, lowercase.
    fn store_dir(name: &str, pin: &str) -> String {
        let pin = pin.to_ascii_lowercase();
        format!("{name}@{}", &pin[..pin.len().min(16)])
    }

    /// The store dir for one pinned row, keyed by what determines the
    /// bytes: a COMPILED artifact's address carries the module-binary
    /// wire VERSION.
    fn store_dir_keyed(name: &str, pin: &str, url: &str) -> String {
        let dir = store_dir(name, pin);
        if rut_native::cache_ext(url).trim_start_matches('.') == "rutbundle" {
            format!("{dir}.v{}", rut_core::binary::VERSION)
        } else {
            dir
        }
    }

    /// `<rut_home>/deps` — the store root.
    fn store_root() -> PathBuf {
        PathBuf::from(rut_native::rut_home()).join("deps")
    }

    /// The store dir for one pinned row: `<deps>/<spec>@<pin16>[.vN]/`.
    fn store_dep_dir(spec: &str, url: &str, pin: &str) -> PathBuf {
        store_root().join(store_dir_keyed(spec, pin, url))
    }

    /// `artifact.<ext>` — the pinned bytes as downloaded.
    fn artifact_name(url: &str) -> String {
        format!("artifact{}", rut_native::cache_ext(url))
    }

    /// A dep dir's meta, parsed — `None` on any absence or parse
    /// refusal.
    fn store_meta_of(dir: &std::path::Path) -> Option<EntryMeta> {
        let text = std::fs::read_to_string(dir.join("meta.json")).ok()?;
        EntryMeta::parse(&text).ok()
    }

    /// The depot's vouching read over the real home — the compiled
    /// body's bytes (the read lane's twin of the old store hit: the
    /// meta vouches, the reader never re-hashes).
    fn store_hit(spec: &str, url: &str, pin: &str) -> Option<Vec<u8>> {
        let mut fs = rut_native::Disk::new();
        let depot = FileDepot::at(&mut fs, &rut_native::rut_home());
        depot.entry(spec, pin, url).and_then(|e| match e.body() {
            DepBody::Compiled(bytes) => Some(bytes.clone()),
            DepBody::Source(_) => None,
        })
    }

    fn hello_world(tag: &str) -> rut_testkit::Scratch {
        let dir = scratch(tag);
        write(
            &dir,
            "rut.jsonc",
            r#"{"format": "rutbundle", "format_version": 13, "name": "hello"}"#,
        );
        write(&dir, "src/mod.rut", "entry fn main() -> nil { return; }\n");
        dir
    }

    /// A project whose lock pins `rows` — the eviction law's input
    /// (the poisoning entry is always lock-referenced).
    fn locked_project(tag: &str, rows: &[(&str, &str, &str)]) -> rut_testkit::Scratch {
        let dir = scratch(tag);
        write(&dir, "rut.jsonc", r#"{"name": "app"}"#);
        write(&dir, "src/mod.rut", "entry fn main() -> nil { return; }\n");
        let lock = rut_driver::LockFile::from_rows(
            rows.iter()
                .map(|(pkg, url, sha)| rut_driver::LockRow {
                    pkg: (*pkg).into(),
                    url: (*url).into(),
                    sha256: (*sha).into(),
                })
                .collect(),
        );
        write(&dir, "rut.lock", &rut_driver::render_lock(&lock));
        dir
    }

    /// The publish lane as install spells it: the tree derived from
    /// the artifact bytes, then the depot's `put` (the sha derives
    /// inside; the returned meta is the verify).
    fn publish(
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

    // ---- the run-key cache round trip ----

    #[test]
    fn run_cache_round_trips_through_the_run_dir() {
        let _home = Home::new("roundtrip");
        let dir = hello_world("roundtrip");

        // the key is deterministic: the same closure keys the same
        // entry, and the path rides $RUT_HOME/run/<key>.rutbundle
        let a = run_cache_path(&dir)
            .unwrap()
            .expect("a dep-free closure keys");
        let b = run_cache_path(&dir).unwrap().expect("deterministic");
        assert_eq!(a, b);
        let run_dir = PathBuf::from(rut_native::rut_home()).join(RUN_DIR);
        assert!(
            a.starts_with(&run_dir),
            "{} rides $RUT_HOME/run",
            a.display()
        );
        assert_eq!(a.extension().and_then(|e| e.to_str()), Some("rutbundle"));
        assert!(!a.is_file(), "nothing written until a run lands");

        // write → read: the entry round-trips byte-for-byte
        store_run_cache(&a, b"the-archive-bytes");
        assert_eq!(std::fs::read(&a).unwrap(), b"the-archive-bytes");
        // a second write replaces atomically (no partial reads)
        store_run_cache(&a, b"fresh");
        assert_eq!(std::fs::read(&a).unwrap(), b"fresh");
    }

    // ---- the run key's tool identity (F14) ----

    /// The key must name the RUNNING TOOL, not just its version: a
    /// from-source rebuild at an unchanged `CARGO_PKG_VERSION` must not
    /// serve the previous binary's cache entry (F14's recorded repro:
    /// warm store + rebuilt binary → a re-run). The pin holds both
    /// halves: the composed key buffer contains the exe's `(size,
    /// mtime)` bytes, and the same binary answers them stably.
    #[test]
    fn the_run_key_carries_the_tools_own_identity() {
        let _home = Home::new("identity");
        let dir = hello_world("identity");

        // stability: the same binary answers the same identity
        let identity = tool_identity();
        assert!(!identity.is_empty(), "the running tool has an identity");
        assert_eq!(
            tool_identity(),
            identity,
            "the same binary answers the same identity"
        );

        // the composed key buffer carries those exact bytes — a rebuild
        // moves them, and the key moves with them
        let mut resolved = true;
        let buf = run_cache_key_buffer(&dir, &mut resolved).expect("the closure keys");
        assert!(resolved, "a dep-free closure resolves");
        assert!(
            buf.windows(identity.len())
                .any(|w| w == identity.as_slice()),
            "the key buffer carries the tool's own (size, mtime) identity"
        );

        // and the key itself is stable across calls
        let mut a = true;
        let mut b = true;
        assert_eq!(
            run_cache_key(&dir, &mut a).expect("keyed"),
            run_cache_key(&dir, &mut b).expect("keyed"),
            "the same binary and closure answer the same key"
        );
    }

    #[test]
    fn an_uncached_url_dep_keys_honestly() {
        let _home = Home::new("uncached");
        let root = scratch("uncached-proj");
        let dir = root.join("app");
        write(
            &dir,
            "rut.jsonc",
            r#"{"format": "rutbundle", "format_version": 13, "name": "app", "deps": {"util": {"url": "https://x/util.rutbundle"}}}"#,
        );
        write(&dir, "src/mod.rut", "entry fn main() -> nil { return; }\n");

        // no lock ⇒ no pin ⇒ no derivable address ⇒ the key refuses
        // to pretend (`<uncached>`): no entry path at all, and nothing
        // lands under the run dir
        let p = run_cache_path(&dir).unwrap();
        assert_eq!(p, None);
        let run_dir = PathBuf::from(rut_native::rut_home()).join(RUN_DIR);
        assert!(!run_dir.exists(), "nothing written under an unresolved key");

        // WITH the lock pinning the url, the key resolves through the
        // store address — still a miss (nothing installed), still no
        // path, but for the honest reason
        let lock = rut_driver::LockFile::from_rows(vec![rut_driver::LockRow {
            pkg: "util".into(),
            url: "https://x/util.rutbundle".into(),
            sha256: "4197b14904bd9a5d8b0995d86b7d1b1e50d80e9cb1a1c1e6e2a5e8e9c0d1b2a3".into(),
        }]);
        write(&dir, "rut.lock", &rut_driver::render_lock(&lock));
        assert_eq!(run_cache_path(&dir).unwrap(), None);
    }

    #[test]
    fn a_resolved_store_entry_keys_the_run() {
        let _home = Home::new("resolved");
        let root = scratch("resolved-proj");
        let dir = root.join("app");
        let url = "https://x/util.rutbundle";
        write(
            &dir,
            "rut.jsonc",
            &format!(
                r#"{{"format": "rutbundle", "format_version": 13, "name": "app", "deps": {{"util": {{"url": "{url}"}}}}}}"#
            ),
        );
        write(&dir, "src/mod.rut", "entry fn main() -> nil { return; }\n");
        assert_eq!(
            run_cache_path(&dir).unwrap(),
            None,
            "cold store ⇒ unresolved"
        );

        // install's publish: the artifact lands — the key resolves.
        // The depot derives the sha (the entry stays internally
        // truthful by construction), so the lock pins the bytes' REAL
        // hash
        let bytes = rut_driver::bundle::write_bundle(&[(
            "mod.rutc".to_string(),
            b"the-compiled-ir".to_vec(),
        )])
        .expect("pack the bundle");
        let pin = rut_driver::sha256_hex(&bytes);
        let lock = rut_driver::LockFile::from_rows(vec![rut_driver::LockRow {
            pkg: "util".into(),
            url: url.into(),
            sha256: pin.clone(),
        }]);
        write(&dir, "rut.lock", &rut_driver::render_lock(&lock));
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = FileDepot::at(&mut fs, &rut_native::rut_home());
            publish(&mut depot, "util", url, &bytes).expect("publish");
        }
        let entry = run_cache_path(&dir).unwrap().expect("resolved now");
        let run_dir = PathBuf::from(rut_native::rut_home()).join(RUN_DIR);
        assert!(
            entry.starts_with(&run_dir),
            "{} rides $RUT_HOME/run",
            entry.display()
        );
        // and the artifact the key rode is the store's own bytes
        let artifact = store_dep_dir("util", url, &pin).join(artifact_name(url));
        assert_eq!(std::fs::read(&artifact).unwrap(), bytes);
    }

    // ---- the store publish / hit laws ----

    #[test]
    fn store_publish_lays_out_the_dir_and_hit_answers() {
        let _home = Home::new("publish");
        let url = "https://x/util.rutbundle";
        let bytes = rut_driver::bundle::write_bundle(&[(
            "mod.rutc".to_string(),
            b"the-compiled-ir".to_vec(),
        )])
        .expect("pack the bundle");
        // the pin IS the bytes' hash — the depot derives it (the entry
        // stays internally truthful by construction)
        let pin = rut_driver::sha256_hex(&bytes);
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = FileDepot::at(&mut fs, &rut_native::rut_home());
            let meta = publish(&mut depot, "util", url, &bytes).expect("publish");
            // the sha derives in the put — and the caller's verify is
            // the returned meta against the resolved pin
            assert_eq!(meta.sha256(), pin, "the pin IS the bytes' hash");
        }

        // the layout: artifact + meta + the extracted tree
        let dir = store_dep_dir("util", url, &pin);
        let artifact = dir.join(artifact_name(url));
        assert_eq!(artifact.file_name().unwrap(), "artifact.rutbundle");
        assert_eq!(std::fs::read(&artifact).unwrap(), bytes);
        let meta = store_meta_of(&dir).expect("the meta parses");
        assert_eq!(meta.name(), "util");
        assert_eq!(meta.url(), url);
        assert_eq!(meta.sha256(), pin);
        assert_eq!(meta.format(), "rutbundle");
        assert_eq!(meta.format_version(), 1);
        assert!(dir.join("unpack").is_dir());
        // the bundle's entries ride the unpack tree verbatim
        assert_eq!(
            std::fs::read(dir.join("unpack").join("mod.rutc")).unwrap(),
            b"the-compiled-ir"
        );

        // the hit: the meta vouches the pin ⇒ the bytes, no re-hash
        assert_eq!(
            store_hit("util", url, &pin).as_deref(),
            Some(bytes.as_slice())
        );
        // a different pin's address is simply a miss
        assert_eq!(
            store_hit("util", url, &pin[..63]),
            None,
            "a different pin is a different address"
        );
        let deps = store_root();
        let leftovers = || {
            std::fs::read_dir(&deps)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|n| n.starts_with('.'))
                .collect::<Vec<_>>()
        };
        // garbage bytes publish NOTHING (the unpack reader refuses
        // before any tmp dir survives) — and no tmp siblings survive
        // the rename either
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = FileDepot::at(&mut fs, &rut_native::rut_home());
            let bad = publish(&mut depot, "bad", url, b"definitely not a bundle");
            assert!(bad.is_err(), "{bad:?}");
        }
        assert!(leftovers().is_empty(), "{:?}", leftovers());
    }

    #[test]
    fn store_publish_is_idempotent_and_repairs_corruption() {
        let _home = Home::new("idempotent");
        let url = "https://x/util.rutbundle";
        let bytes = rut_driver::bundle::write_bundle(&[(
            "mod.rutc".to_string(),
            b"the-compiled-ir".to_vec(),
        )])
        .expect("pack the bundle");
        let pin = rut_driver::sha256_hex(&bytes);
        let project = locked_project("idempotent-lock", &[("util", url, &pin)]);
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = FileDepot::at(&mut fs, &rut_native::rut_home());
            publish(&mut depot, "util", url, &bytes).expect("first publish");
        }
        let artifact = store_dep_dir("util", url, &pin).join(artifact_name(url));
        let stamp = std::fs::metadata(&artifact).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));

        // the second publish of the same pin: the meta vouches ⇒ skip,
        // the artifact untouched
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = FileDepot::at(&mut fs, &rut_native::rut_home());
            publish(&mut depot, "util", url, &bytes).expect("idempotent");
        }
        assert_eq!(
            std::fs::metadata(&artifact).unwrap().modified().unwrap(),
            stamp,
            "a vouched dir is never rewritten"
        );

        // a corrupted ARTIFACT under a vouching meta is not publish's
        // problem (the meta is the verification surface; publish never
        // re-hashes) — the mount door refuses it and EVICTION heals:
        std::fs::write(&artifact, b"garbage").unwrap();
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = FileDepot::at(&mut fs, &rut_native::rut_home());
            publish(&mut depot, "util", url, &bytes).expect("the vouch still skips");
        }
        assert_eq!(std::fs::read(&artifact).unwrap(), b"garbage");
        let err = format!(
            "dep `util` — sha256 pin mismatch for {url}: rut.lock pins {pin}, the fetched bytes hash to deadbeef"
        );
        evict_poisoned_cache(&project, &err);
        assert!(!store_dep_dir("util", url, &pin).exists(), "evicted");
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = FileDepot::at(&mut fs, &rut_native::rut_home());
            publish(&mut depot, "util", url, &bytes).expect("re-publish after eviction");
        }
        assert_eq!(std::fs::read(&artifact).unwrap(), bytes, "healed");

        // a corrupt META, by contrast, vouches nothing — the publish
        // repairs the whole dir in place
        let meta_path = store_dep_dir("util", url, &pin).join("meta.json");
        std::fs::write(&meta_path, b"not json at all").unwrap();
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = FileDepot::at(&mut fs, &rut_native::rut_home());
            publish(&mut depot, "util", url, &bytes).expect("republish over the corrupt meta");
        }
        assert_eq!(std::fs::read(&artifact).unwrap(), bytes);
        assert!(
            store_meta_of(&store_dep_dir("util", url, &pin)).is_some(),
            "the meta is whole again"
        );
    }

    #[test]
    fn zip_publish_unpacks_the_tree_verbatim() {
        let _home = Home::new("zip");
        let url = "https://x/ink.zip";
        let entries = vec![
            (
                "rut.jsonc".to_string(),
                br#"{"format": "rutbundle", "format_version": 13, "name": "ink"}"#.to_vec(),
            ),
            ("src/mod.rut".to_string(), b"pub fn dot()\n".to_vec()),
            (
                "deps/pouch@2f6e6a20c3d4e5f6/rut.jsonc".to_string(),
                br#"{"name": "pouch"}"#.to_vec(),
            ),
        ];
        let zip = rut_driver::bundle::write_srczip(&entries).expect("pack the zip");
        let pin = rut_driver::sha256_hex(&zip);
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = FileDepot::at(&mut fs, &rut_native::rut_home());
            publish(&mut depot, "ink", url, &zip).expect("publish");
        }

        let dir = store_dep_dir("ink", url, &pin);
        // the artifact is the zip, named by the url's kind
        assert_eq!(
            std::fs::read(dir.join("artifact.zip")).unwrap(),
            zip,
            "the pinned bytes as downloaded"
        );
        // the meta names the SOURCE transport
        let meta = store_meta_of(&dir).expect("the meta parses");
        assert_eq!(meta.format(), "zip");
        // the tree rides unpack/, verbatim, dep groups included
        let unpack = dir.join("unpack");
        assert_eq!(
            std::fs::read_to_string(unpack.join("rut.jsonc")).unwrap(),
            r#"{"format": "rutbundle", "format_version": 13, "name": "ink"}"#
        );
        assert_eq!(
            std::fs::read_to_string(unpack.join("src/mod.rut")).unwrap(),
            "pub fn dot()\n"
        );
        assert!(
            unpack
                .join("deps/pouch@2f6e6a20c3d4e5f6/rut.jsonc")
                .is_file(),
            "the embedded dep group rides"
        );
        // and the depot answers the entry — the SOURCE body (the
        // staged tree; a zip's raw bytes ride the artifact file above)
        let mut fs = rut_native::Disk::new();
        let depot = FileDepot::at(&mut fs, &rut_native::rut_home());
        let entry = depot.entry("ink", &pin, url).expect("the depot vouches");
        assert!(
            matches!(entry.body(), DepBody::Source(_)),
            "a zip url's body is the staged tree"
        );
    }

    #[test]
    fn eviction_removes_only_the_poisoned_url() {
        let _home = Home::new("evict");
        let url = "https://x/util.rutbundle";
        let other_url = "https://x/pouch.rutbundle";
        let bundle = |b: &[u8]| {
            rut_driver::bundle::write_bundle(&[("mod.rutc".to_string(), b.to_vec())]).unwrap()
        };
        // the pins are the bytes' real hashes — the lock rows name the
        // entries the depot laid
        let pin = rut_driver::sha256_hex(&bundle(b"u"));
        let other = rut_driver::sha256_hex(&bundle(b"p"));
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = FileDepot::at(&mut fs, &rut_native::rut_home());
            publish(&mut depot, "util", url, &bundle(b"u")).unwrap();
            publish(&mut depot, "pouch", other_url, &bundle(b"p")).unwrap();
        }
        // the lock references both — eviction rides the lock row
        let project = locked_project(
            "evict-lock",
            &[("util", url, &pin), ("pouch", other_url, &other)],
        );

        // a non-pin error evicts nothing
        evict_poisoned_cache(&project, "some unrelated failure");
        assert!(store_dep_dir("util", url, &pin).is_dir());

        // the pin error's phrase (the mount door's exact law) names the
        // url — the lock row names the entry, and the depot evicts it
        // entry-precise: the poisoned dir goes, the innocent neighbor
        // stays
        let err = format!(
            "dep `util` — sha256 pin mismatch for {url}: rut.lock pins {pin}, the fetched bytes hash to deadbeef"
        );
        evict_poisoned_cache(&project, &err);
        assert!(
            !store_dep_dir("util", url, &pin).exists(),
            "the poisoned dir is gone"
        );
        assert!(
            store_dep_dir("pouch", other_url, &other).is_dir(),
            "the neighbor stays"
        );
    }
}
