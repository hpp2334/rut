//! The global dep store's CLI lanes: the store-backed reads run/pack
//! go through, install's verify-then-publish (through the driver's
//! depot), poisoned-entry eviction, and the install-first gate.
//! Nothing cache-first lives here: a run always compiles its sources.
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

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use rut_driver::{Depot, FileDepot};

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

/// One project's url-dep closure for the run/pack pre-gate: the rows
/// (spec, url — collect order, the lock's `pkg` law) plus the root
/// lock's pins (url → sha256). A malformed lock travels as
/// [`Self::lock_error`] so the gate can refuse with the walk's own
/// message instead of a misleading "not cached". The enumeration is
/// the CLI's own (the resolve lane's law — it reads each manifest as
/// it resolves; the driver's collector was a second walk over the
/// same bytes and died with the packer's homecoming).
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
    fn of_project(project: &Path) -> Closure {
        // the rows: no manifest / bad manifest ⇒ empty — the packer
        // diagnoses with its own message
        let rows = collect_url_rows(project).unwrap_or_default();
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
pub(crate) fn closure_of(project: &Path) -> Closure {
    Closure::of_project(project)
}

/// The closure's url-dep rows — `(spec, url)` — the CLI's own
/// enumeration (the resolve lane's law): the root manifest + every
/// path-dep manifest's `[deps]`/`[dev-deps]` url rows, url deps are
/// leaves, the recursion depth-first and cycle-guarded by canonical
/// dirs (the CLI is host-side; its keys are real paths). Deduped by
/// url (the identity): the FIRST spec in collect order wins (the
/// lock's `pkg` column — display only). The manifest read rides the
/// ONE grammar door ([`rut_driver::bundle::parse_manifest`]); the
/// retired-name refusal spells the walk's own text.
pub(crate) fn collect_url_rows(project: &Path) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut visiting = Vec::new();
    collect_url_rows_walk(project, &mut visiting, &mut seen, &mut out)?;
    Ok(out)
}

fn collect_url_rows_walk(
    dir: &Path,
    visiting: &mut Vec<PathBuf>,
    seen: &mut std::collections::BTreeSet<String>,
    out: &mut Vec<(String, String)>,
) -> Result<(), String> {
    let canonical = dir
        .canonicalize()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    if visiting.contains(&canonical) {
        return Err(format!(
            "cyclic use: `{}` is already being scanned for url deps",
            dir.display()
        ));
    }
    visiting.push(canonical);
    let manifest = read_manifest(dir)?;
    for table in [&manifest.deps, &manifest.dev_deps] {
        for (spec, desc) in table {
            if let Some(url) = desc.get("url") {
                if seen.insert(url.clone()) {
                    out.push((spec.clone(), url.clone()));
                }
            } else if let Some(rel) = desc.get("path") {
                let dep_dir = dir.join(rel);
                collect_url_rows_walk(&dep_dir, visiting, seen, out)?;
            }
        }
    }
    visiting.pop();
    Ok(())
}

/// Read a directory's `rut.jsonc` — the one grammar, the retired-name
/// refusal riding the read (the walk's own texts, spelled host-side:
/// the CLI's keys are real paths).
pub(crate) fn read_manifest(dir: &Path) -> Result<rut_driver::bundle::Manifest, String> {
    let key = dir.join(rut_driver::bundle::MANIFEST_NAME);
    let bytes = match std::fs::read(&key) {
        Ok(bytes) => bytes,
        Err(missing) => {
            let retired = dir.join("rut.json");
            if retired.is_file() {
                return Err(format!(
                    "{} found — the manifest is `{}` (JSONC: comments and \
                     trailing commas legal) since wire 9; re-name the file or re-pack the directory",
                    retired.display(),
                    rut_driver::bundle::MANIFEST_NAME,
                ));
            }
            return Err(format!("cannot read {}: {missing}", key.display()));
        }
    };
    let text = String::from_utf8(bytes).map_err(|_| {
        format!(
            "cannot read {}: stream did not contain valid UTF-8",
            key.display()
        )
    })?;
    rut_driver::bundle::parse_manifest(&text).map_err(|e| e.to_string())
}

/// The extracted tree for an artifact's bytes: a source zip's entries
/// via rut-driver's pure reader (CRC, grammar, zip64 all enforced) —
/// laid verbatim under `unpack/`. install's one helper: the tree it
/// hands `depot.put`. The url rides only as the error prefix (the
/// walk's origin spelling).
pub(crate) fn unpack_entries(url: &str, bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    rut_driver::bundle::read_srczip(bytes).map_err(|e| format!("{url}: {e}"))
}

/// The eviction law: a dep whose BYTES fail their mount gate names the
/// url — the walk's `origin` is the url, and the pack failure carries
/// the walk's refusal (`pack: {url}: {message}`) — the lock row that
/// pins the url names the entry — the poisoning entry is always
/// lock-referenced (stale unreferenced entries were never eviction's
/// business) — and the depot evicts it entry-precise
/// (`remove(row.pkg, row.sha256, url)`); the next install re-fetches.
/// Idempotent: any other error evicts nothing.
pub(crate) fn evict_poisoned_cache(project: &std::path::Path, err: &str) {
    let Ok(text) = std::fs::read_to_string(project.join("rut.lock")) else {
        return;
    };
    let Ok(lock) = rut_driver::parse_lock(&text) else {
        return;
    };
    // the mount gate's refusal opens with the url (`{url}: {message}`
    // — the walk's origin is the url it vouched; the pack prefix rides
    // in front). The lock row that pins the url names the entry.
    let hit = lock
        .deps()
        .iter()
        .find(|r| err.contains(&format!("{}: ", r.url)));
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

    /// `<rut_home>/deps` — the store root.
    fn store_root() -> PathBuf {
        PathBuf::from(rut_native::rut_home()).join("deps")
    }

    /// The store dir for one pinned row: `<deps>/<spec>@<pin16>/`.
    fn store_dep_dir(spec: &str, pin: &str) -> PathBuf {
        store_root().join(store_dir(spec, pin))
    }

    /// A dep dir's meta, parsed — `None` on any absence or parse
    /// refusal.
    fn store_meta_of(dir: &std::path::Path) -> Option<EntryMeta> {
        let text = std::fs::read_to_string(dir.join("meta.json")).ok()?;
        EntryMeta::parse(&text).ok()
    }

    /// The depot's vouching read over the real home — the staged tree
    /// (the read lane's twin of the store hit: the meta vouches, the
    /// reader never re-hashes).
    fn store_hit(spec: &str, url: &str, pin: &str) -> Option<Vec<(String, Vec<u8>)>> {
        let mut fs = rut_native::Disk::new();
        let depot = FileDepot::at(&mut fs, &rut_native::rut_home());
        depot.entry(spec, pin, url).map(|e| e.tree().to_vec())
    }

    /// A leaf package packed through the one packer — the served
    /// source zip.
    fn leaf_zip(tag: &str, name: &str, body: &str) -> Vec<u8> {
        let dir = scratch(tag);
        write(&dir, "rut.jsonc", &format!(r#"{{"name": "{name}"}}"#));
        write(&dir, "src/mod.rut", body);
        let fs = rut_native::Disk::new();
        let depot = rut_native::MemDepot::new();
        rut_driver::Packer::builder(&fs, &depot)
            .build()
            .pack(&dir.to_string_lossy())
            .expect("pack the leaf")
            .bytes()
            .to_vec()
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

    // ---- the store publish / hit laws ----

    #[test]
    fn store_publish_lays_out_the_dir_and_hit_answers() {
        let _home = Home::new("publish");
        let url = "https://x/util.zip";
        let body = "pub fn twice(v: i64) -> i64 {\n    return v * 2;\n}\n";
        let bytes = leaf_zip("publish leaf", "util", body);
        // the pin IS the bytes' hash — the door derives it (the entry
        // stays internally truthful by construction)
        let pin = EntryMeta::of("util", url, &bytes).sha256().to_string();
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = FileDepot::at(&mut fs, &rut_native::rut_home());
            let meta = publish(&mut depot, "util", url, &bytes).expect("publish");
            // the sha derives in the put — and the caller's verify is
            // the returned meta against the resolved pin
            assert_eq!(meta.sha256(), pin, "the pin IS the bytes' hash");
        }

        // the layout: artifact + meta + the extracted tree
        let dir = store_dep_dir("util", &pin);
        let artifact = dir.join("artifact.zip");
        assert_eq!(artifact.file_name().unwrap(), "artifact.zip");
        assert_eq!(std::fs::read(&artifact).unwrap(), bytes);
        let meta = store_meta_of(&dir).expect("the meta parses");
        assert_eq!(meta.name(), "util");
        assert_eq!(meta.url(), url);
        assert_eq!(meta.sha256(), pin);
        assert_eq!(meta.format_version(), 2);
        assert!(dir.join("unpack").is_dir());
        // the zip's entries ride the unpack tree verbatim
        assert_eq!(
            std::fs::read_to_string(dir.join("unpack").join("src/mod.rut")).unwrap(),
            body
        );

        // the hit: the meta vouches the pin ⇒ the staged tree, no
        // re-hash
        let tree = store_hit("util", url, &pin).expect("the depot vouches");
        assert!(
            tree.iter()
                .any(|(path, src)| path == "src/mod.rut" && src == body.as_bytes()),
            "the staged tree answers the source"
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
        // garbage bytes publish NOTHING (the zip reader refuses before
        // any tmp dir survives) — and no tmp siblings survive the
        // rename either
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = FileDepot::at(&mut fs, &rut_native::rut_home());
            let bad = publish(&mut depot, "bad", url, b"definitely not a source zip");
            assert!(bad.is_err(), "{bad:?}");
        }
        assert!(leftovers().is_empty(), "{:?}", leftovers());
    }

    #[test]
    fn store_publish_is_idempotent_and_repairs_corruption() {
        let _home = Home::new("idempotent");
        let url = "https://x/util.zip";
        let bytes = leaf_zip(
            "idempotent leaf",
            "util",
            "pub fn twice(v: i64) -> i64 {\n    return v * 2;\n}\n",
        );
        let pin = EntryMeta::of("util", url, &bytes).sha256().to_string();
        let project = locked_project("idempotent-lock", &[("util", url, &pin)]);
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = FileDepot::at(&mut fs, &rut_native::rut_home());
            publish(&mut depot, "util", url, &bytes).expect("first publish");
        }
        let artifact = store_dep_dir("util", &pin).join("artifact.zip");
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

        // a gutted ARTIFACT under a vouching meta is not publish's
        // problem (the meta is the verification surface; publish never
        // re-hashes) — eviction heals a poisoned entry when a load
        // names it:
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
        assert!(!store_dep_dir("util", &pin).exists(), "evicted");
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = FileDepot::at(&mut fs, &rut_native::rut_home());
            publish(&mut depot, "util", url, &bytes).expect("re-publish after eviction");
        }
        assert_eq!(std::fs::read(&artifact).unwrap(), bytes, "healed");

        // a corrupt META, by contrast, vouches nothing — the publish
        // repairs the whole dir in place
        let meta_path = store_dep_dir("util", &pin).join("meta.json");
        std::fs::write(&meta_path, b"not json at all").unwrap();
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = FileDepot::at(&mut fs, &rut_native::rut_home());
            publish(&mut depot, "util", url, &bytes).expect("republish over the corrupt meta");
        }
        assert_eq!(std::fs::read(&artifact).unwrap(), bytes);
        assert!(
            store_meta_of(&store_dep_dir("util", &pin)).is_some(),
            "the meta is whole again"
        );
    }

    #[test]
    fn zip_publish_unpacks_the_tree_verbatim() {
        let _home = Home::new("zip");
        let url = "https://x/ink.zip";
        let entries = vec![
            ("rut.jsonc".to_string(), br#"{"name": "ink"}"#.to_vec()),
            ("src/mod.rut".to_string(), b"pub fn dot()\n".to_vec()),
            (
                "deps/gen@2f6e6a20c3d4e5f6/rut.jsonc".to_string(),
                br#"{"name": "gen"}"#.to_vec(),
            ),
        ];
        let zip = rut_driver::bundle::write_srczip(&entries).expect("pack the zip");
        let pin = EntryMeta::of("ink", url, &zip).sha256().to_string();
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = FileDepot::at(&mut fs, &rut_native::rut_home());
            publish(&mut depot, "ink", url, &zip).expect("publish");
        }

        let dir = store_dep_dir("ink", &pin);
        // the artifact is the zip
        assert_eq!(
            std::fs::read(dir.join("artifact.zip")).unwrap(),
            zip,
            "the pinned bytes as downloaded"
        );
        // the meta is grammar v2 — no artifact-kind column
        let meta = store_meta_of(&dir).expect("the meta parses");
        assert_eq!(meta.format_version(), 2);
        // the tree rides unpack/, verbatim, dep groups included
        let unpack = dir.join("unpack");
        assert_eq!(
            std::fs::read_to_string(unpack.join("rut.jsonc")).unwrap(),
            r#"{"name": "ink"}"#
        );
        assert_eq!(
            std::fs::read_to_string(unpack.join("src/mod.rut")).unwrap(),
            "pub fn dot()\n"
        );
        assert!(
            unpack.join("deps/gen@2f6e6a20c3d4e5f6/rut.jsonc").is_file(),
            "the embedded dep group rides"
        );
        // and the depot answers the entry — the staged tree
        let mut fs = rut_native::Disk::new();
        let depot = FileDepot::at(&mut fs, &rut_native::rut_home());
        let entry = depot.entry("ink", &pin, url).expect("the depot vouches");
        assert!(
            entry.tree().iter().any(|(path, _)| path == "src/mod.rut"),
            "the entry answers the staged tree"
        );
    }

    #[test]
    fn eviction_removes_only_the_poisoned_url() {
        let _home = Home::new("evict");
        let url = "https://x/util.zip";
        let other_url = "https://x/gen.zip";
        let util = leaf_zip(
            "evict leaf util",
            "util",
            "pub fn twice(v: i64) -> i64 {\n    return v * 2;\n}\n",
        );
        let gen = leaf_zip(
            "evict leaf gen",
            "gen",
            "pub fn seven() -> i64 { return 7; }\n",
        );
        // the pins are the bytes' real hashes — the lock rows name the
        // entries the depot laid
        let pin = EntryMeta::of("util", url, &util).sha256().to_string();
        let other = EntryMeta::of("gen", other_url, &gen).sha256().to_string();
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = FileDepot::at(&mut fs, &rut_native::rut_home());
            publish(&mut depot, "util", url, &util).unwrap();
            publish(&mut depot, "gen", other_url, &gen).unwrap();
        }
        // the lock references both — eviction rides the lock row
        let project = locked_project(
            "evict-lock",
            &[("util", url, &pin), ("gen", other_url, &other)],
        );

        // a non-pin error evicts nothing
        evict_poisoned_cache(&project, "some unrelated failure");
        assert!(store_dep_dir("util", &pin).is_dir());

        // the pin error's phrase (the mount door's exact law) names the
        // url — the lock row names the entry, and the depot evicts it
        // entry-precise: the poisoned dir goes, the innocent neighbor
        // stays
        let err = format!(
            "dep `util` — sha256 pin mismatch for {url}: rut.lock pins {pin}, the fetched bytes hash to deadbeef"
        );
        evict_poisoned_cache(&project, &err);
        assert!(
            !store_dep_dir("util", &pin).exists(),
            "the poisoned dir is gone"
        );
        assert!(store_dep_dir("gen", &other).is_dir(), "the neighbor stays");
    }
}
