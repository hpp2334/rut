//! The global dep store's direct law — publish, idempotence, unpack,
//! and poisoned-entry eviction.

mod common;

use common::{leaf_zip, locked_project, store_dep_dir, store_hit, store_meta_of, store_root, Home};
use rut_cli::logic::deps::store::{depot, evict_poisoned, publish};
use rut_driver::{Depot, EntryMeta};

fn depot_at(fs: &mut rut_native::Disk) -> rut_driver::FileDepot<'_> {
    depot(fs).expect("resolve the depot home")
}

// ---- the store publish / hit laws ----

#[test]
fn store_publish_lays_out_the_dir_and_hit_answers() {
    let _home = Home::new("publish");
    let url = "https://x/util.zip";
    let body = "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n";
    let bytes = leaf_zip("publish leaf", "util", body);
    // the pin IS the bytes' hash — the door derives it (the entry
    // stays internally truthful by construction)
    let pin = EntryMeta::of("util", url, &bytes).sha256().to_string();
    {
        let mut fs = rut_native::Disk::new();
        let mut depot = depot_at(&mut fs);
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
        std::fs::read_to_string(dir.join("unpack").join("src/index.rut")).unwrap(),
        body
    );

    // the hit: the meta vouches the pin ⇒ the staged tree, no
    // re-hash
    let tree = store_hit("util", url, &pin).expect("the depot vouches");
    assert!(
        tree.iter()
            .any(|(path, src)| path == "src/index.rut" && src == body.as_bytes()),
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
        let mut depot = depot_at(&mut fs);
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
        "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n",
    );
    let pin = EntryMeta::of("util", url, &bytes).sha256().to_string();
    let project = locked_project("idempotent-lock", &[("util", url, &pin)]);
    {
        let mut fs = rut_native::Disk::new();
        let mut depot = depot_at(&mut fs);
        publish(&mut depot, "util", url, &bytes).expect("first publish");
    }
    let artifact = store_dep_dir("util", &pin).join("artifact.zip");
    let stamp = std::fs::metadata(&artifact).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));

    // the second publish of the same pin: the meta vouches ⇒ skip,
    // the artifact untouched
    {
        let mut fs = rut_native::Disk::new();
        let mut depot = depot_at(&mut fs);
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
        let mut depot = depot_at(&mut fs);
        publish(&mut depot, "util", url, &bytes).expect("the vouch still skips");
    }
    assert_eq!(std::fs::read(&artifact).unwrap(), b"garbage");
    let err = format!(
        "dep `util` — sha256 pin mismatch for {url}: rut.lock pins {pin}, the fetched bytes hash to deadbeef"
    );
    evict_poisoned(&project, &err).expect("evict on readable lock");
    assert!(!store_dep_dir("util", &pin).exists(), "evicted");
    {
        let mut fs = rut_native::Disk::new();
        let mut depot = depot_at(&mut fs);
        publish(&mut depot, "util", url, &bytes).expect("re-publish after eviction");
    }
    assert_eq!(std::fs::read(&artifact).unwrap(), bytes, "healed");

    // a corrupt META, by contrast, vouches nothing — the publish
    // repairs the whole dir in place
    let meta_path = store_dep_dir("util", &pin).join("meta.json");
    std::fs::write(&meta_path, b"not json at all").unwrap();
    {
        let mut fs = rut_native::Disk::new();
        let mut depot = depot_at(&mut fs);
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
        (
            "src/index.rut".to_string(),
            b"export function dot()\n".to_vec(),
        ),
        (
            "deps/gen@2f6e6a20c3d4e5f6/rut.jsonc".to_string(),
            br#"{"name": "gen"}"#.to_vec(),
        ),
    ];
    let zip = rut_driver::bundle::write_srczip(&entries).expect("pack the zip");
    let pin = EntryMeta::of("ink", url, &zip).sha256().to_string();
    {
        let mut fs = rut_native::Disk::new();
        let mut depot = depot_at(&mut fs);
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
        std::fs::read_to_string(unpack.join("src/index.rut")).unwrap(),
        "export function dot()\n"
    );
    assert!(
        unpack.join("deps/gen@2f6e6a20c3d4e5f6/rut.jsonc").is_file(),
        "the embedded dep group rides"
    );
    // and the depot answers the entry — the staged tree
    let mut fs = rut_native::Disk::new();
    let depot = depot_at(&mut fs);
    let entry = depot.entry("ink", &pin, url).expect("the depot vouches");
    assert!(
        entry.tree().iter().any(|(path, _)| path == "src/index.rut"),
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
        "export function twice(v: int64) -> int64 {\n    return v * 2;\n}\n",
    );
    let gen = leaf_zip(
        "evict leaf gen",
        "gen",
        "export function seven() -> int64 { return 7; }\n",
    );
    // the pins are the bytes' real hashes — the lock rows name the
    // entries the depot laid
    let pin = EntryMeta::of("util", url, &util).sha256().to_string();
    let other = EntryMeta::of("gen", other_url, &gen).sha256().to_string();
    {
        let mut fs = rut_native::Disk::new();
        let mut depot = depot_at(&mut fs);
        publish(&mut depot, "util", url, &util).unwrap();
        publish(&mut depot, "gen", other_url, &gen).unwrap();
    }
    // the lock references both — eviction rides the lock row
    let project = locked_project(
        "evict-lock",
        &[("util", url, &pin), ("gen", other_url, &other)],
    );

    // a non-pin error evicts nothing
    assert_eq!(
        evict_poisoned(&project, "some unrelated failure").unwrap(),
        None
    );
    assert!(store_dep_dir("util", &pin).is_dir());

    // the pin error's phrase (the mount door's exact law) names the
    // url — the lock row names the entry, and the depot evicts it
    // entry-precise: the poisoned dir goes, the innocent neighbor
    // stays
    let err = format!(
        "dep `util` — sha256 pin mismatch for {url}: rut.lock pins {pin}, the fetched bytes hash to deadbeef"
    );
    assert_eq!(
        evict_poisoned(&project, &err).unwrap().as_deref(),
        Some(url)
    );
    assert!(
        !store_dep_dir("util", &pin).exists(),
        "the poisoned dir is gone"
    );
    assert!(store_dep_dir("gen", &other).is_dir(), "the neighbor stays");
}

#[test]
fn eviction_reports_an_unreadable_or_malformed_lock_loudly() {
    let _home = Home::new("evict-bad-lock");
    let project = locked_project("evict-bad-lock-project", &[]);
    let lock = project.join("rut.lock");
    std::fs::write(&lock, "{ not a lock").unwrap();
    let err =
        evict_poisoned(&project, "some unrelated failure").expect_err("a malformed lock is loud");
    assert!(err.contains("rut.lock"), "{err}");
    assert!(err.contains("format") || err.contains("expected"), "{err}");

    std::fs::remove_file(&lock).unwrap();
    std::fs::create_dir(&lock).unwrap();
    let err =
        evict_poisoned(&project, "some unrelated failure").expect_err("a directory lock is loud");
    assert!(err.contains("rut.lock"), "{err}");
    assert!(
        err.contains("cannot read") || err.contains("Is a directory"),
        "{err}"
    );
    std::fs::remove_dir(&lock).unwrap();
}
