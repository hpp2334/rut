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
/// rut-native's [`rut_native::rut_home`]. The only production spelling
/// of `FileDepot::at` for the dep store.
pub(crate) fn depot(fs: &mut rut_native::Disk) -> FileDepot<'_> {
    FileDepot::at(fs, &rut_native::rut_home())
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
pub(crate) fn publish(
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

/// Why the install-first gate refused: the lock itself did not parse,
/// or the named url rows are not in the store yet.
pub(crate) enum EnsureError {
    Lock(String),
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
/// line — this lane prints nothing), `None` for any other error.
pub(crate) fn evict_poisoned(project: &Path, err: &str) -> Option<String> {
    let text = std::fs::read_to_string(project.join("rut.lock")).ok()?;
    let lock = rut_driver::parse_lock(&text).ok()?;
    // the mount gate's refusal opens with the url (`{url}: {message}`
    // — the walk's origin is the url it vouched; the pack prefix rides
    // in front). The lock row that pins the url names the entry.
    let row = lock
        .deps()
        .iter()
        .find(|r| err.contains(&format!("{}: ", r.url)))?;
    let url = row.url.clone();
    let mut fs = rut_native::Disk::new();
    let mut depot = depot(&mut fs);
    if matches!(depot.remove(&row.pkg, &row.sha256, &url), Ok(true)) {
        return Some(url);
    }
    None
}

/// The install-first gate: every url dep of the closure must already
/// sit in the store — run/pack never download. `Ok(())` when the
/// closure is fully cached (or has no url deps, or carries no
/// manifest — that one is the walk's diagnostic, not ours). A missing
/// set is ONE aggregated refusal naming the fix, not a first-miss
/// mid-walk. The per-row hit check rides the depot's vouching read
/// (`entry(spec, pin, url)` — the meta vouches, the full sha256).
pub(crate) fn ensure_cached(closure: &UrlDepClosure) -> Result<(), EnsureError> {
    // a malformed lock refuses with the walk's own message — the
    // "not cached" complaint would misname the problem
    if let Some(e) = &closure.lock_error {
        return Err(EnsureError::Lock(e.clone()));
    }
    let mut fs = rut_native::Disk::new();
    let depot = depot(&mut fs);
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

/// The gate's refusal text: the lock error unchanged, or the ONE
/// aggregated "not in the global dep store" block naming the fix.
pub(crate) fn ensure_refusal(cmd: &str, err: &EnsureError) -> String {
    match err {
        EnsureError::Lock(text) => text.clone(),
        EnsureError::Missing(rows) => {
            let mut msg = format!(
                "{cmd}: {} url dep{} not in the global dep store — run `rut install` first:",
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

#[cfg(test)]
mod tests {
    use super::*;

    use crate::test_support::{
        leaf_zip, locked_project, store_dep_dir, store_hit, store_meta_of, store_root, Home,
    };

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
            let mut depot = depot(&mut fs);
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
            let mut depot = depot(&mut fs);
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
            let mut depot = depot(&mut fs);
            publish(&mut depot, "util", url, &bytes).expect("first publish");
        }
        let artifact = store_dep_dir("util", &pin).join("artifact.zip");
        let stamp = std::fs::metadata(&artifact).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));

        // the second publish of the same pin: the meta vouches ⇒ skip,
        // the artifact untouched
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = depot(&mut fs);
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
            let mut depot = depot(&mut fs);
            publish(&mut depot, "util", url, &bytes).expect("the vouch still skips");
        }
        assert_eq!(std::fs::read(&artifact).unwrap(), b"garbage");
        let err = format!(
            "dep `util` — sha256 pin mismatch for {url}: rut.lock pins {pin}, the fetched bytes hash to deadbeef"
        );
        evict_poisoned(&project, &err);
        assert!(!store_dep_dir("util", &pin).exists(), "evicted");
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = depot(&mut fs);
            publish(&mut depot, "util", url, &bytes).expect("re-publish after eviction");
        }
        assert_eq!(std::fs::read(&artifact).unwrap(), bytes, "healed");

        // a corrupt META, by contrast, vouches nothing — the publish
        // repairs the whole dir in place
        let meta_path = store_dep_dir("util", &pin).join("meta.json");
        std::fs::write(&meta_path, b"not json at all").unwrap();
        {
            let mut fs = rut_native::Disk::new();
            let mut depot = depot(&mut fs);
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
            let mut depot = depot(&mut fs);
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
        let depot = depot(&mut fs);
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
            let mut depot = depot(&mut fs);
            publish(&mut depot, "util", url, &util).unwrap();
            publish(&mut depot, "gen", other_url, &gen).unwrap();
        }
        // the lock references both — eviction rides the lock row
        let project = locked_project(
            "evict-lock",
            &[("util", url, &pin), ("gen", other_url, &other)],
        );

        // a non-pin error evicts nothing
        evict_poisoned(&project, "some unrelated failure");
        assert!(store_dep_dir("util", &pin).is_dir());

        // the pin error's phrase (the mount door's exact law) names the
        // url — the lock row names the entry, and the depot evicts it
        // entry-precise: the poisoned dir goes, the innocent neighbor
        // stays
        let err = format!(
            "dep `util` — sha256 pin mismatch for {url}: rut.lock pins {pin}, the fetched bytes hash to deadbeef"
        );
        assert_eq!(evict_poisoned(&project, &err).as_deref(), Some(url));
        assert!(
            !store_dep_dir("util", &pin).exists(),
            "the poisoned dir is gone"
        );
        assert!(store_dep_dir("gen", &other).is_dir(), "the neighbor stays");
    }
}
