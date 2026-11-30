//! The depot laws — [`FileDepot`]'s CRUD over the local [`MemFs`]
//! fake, env-free, public doors only. The store.rs helper pins these
//! replace died with the helper family (the helpers are `FileDepot`'s
//! private law now); what was observable through them is observable
//! through the FAKE's map — the fs sees keys, the API exposes none,
//! so the layout asserts ride the map while the trait face stays
//! CRUD.
//!
//! The fake is a plain `BTreeMap` keyed by the fs's own strings, all
//! six doors, `remove_dir` EMPTY-only like std — so `remove` must
//! exercise the depot's composed eviction (leaves first, dirs
//! bottom-up) to clear an entry at all. It lives in `common/memfs`
//! (the purity gate packs over the same fake — the seam's sufficiency
//! falsifier).

mod common;

use common::memfs::MemFs;

use rut_driver::{DepBody, Depot, EntryMeta, FileDepot};

/// a full 64-hex pin — the lock's shape (the tests never hash: the
/// depot derives its own sha, and the pins here answer `entry`'s
/// vouch gate with the meta the put laid)
const PIN: &str = "4197b14904bd9a5d8b0995d86b7d1b1e50d80e9cb1a1c1e6e2a5e8e9c0d1b2a3";
const OTHER_PIN: &str = "2f6e6a20c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e";
const ZIP_URL: &str = "https://cdn.jsdelivr.net/gh/hpp2334/rut@std-v19/dist/std/ink.zip";
const BUNDLE_URL: &str = "https://example.com/futures.rutbundle";

/// A tree entry — the unpack payload the tests put.
fn tree(entries: &[(&str, &[u8])]) -> Vec<(String, Vec<u8>)> {
    entries
        .iter()
        .map(|(k, b)| (k.to_string(), b.to_vec()))
        .collect()
}

/// The store dir one pinned dep lands at (`<home>/deps/<name>@<pin16>`)
/// — the pin IS the address. Local twin: the derivation is
/// `FileDepot`'s private law; the fake's keys are how the tests see it.
fn store_dir(name: &str, pin: &str) -> String {
    let pin = pin.to_ascii_lowercase();
    format!("{name}@{}", &pin[..pin.len().min(16)])
}

#[test]
fn put_entry_roundtrips_and_vouches() {
    let mut fs = MemFs::new();
    let home = "/store-home";
    let mut depot = FileDepot::at(&mut fs, home);
    let artifact = b"the-pinned-zip-bytes";
    let entries = tree(&[
        ("rut.jsonc", br#"{"name": "ink"}"#),
        ("src/mod.rut", b"pub fn dot()\n"),
    ]);

    let meta = depot.put("ink", ZIP_URL, artifact, &entries).expect("put");
    assert_eq!(meta.name(), "ink");
    assert_eq!(meta.url(), ZIP_URL);
    assert_eq!(meta.format(), "zip");
    assert_eq!(meta.format_version(), 1);
    assert_eq!(meta.sha256().len(), 64);
    assert!(
        meta.sha256().chars().all(|c| c.is_ascii_hexdigit())
            && meta.sha256().chars().all(|c| !c.is_ascii_uppercase()),
        "the derived sha is 64 lowercase hex digits"
    );

    // the vouching read: the entry answers with the meta + the tree
    let entry = depot
        .entry("ink", meta.sha256(), ZIP_URL)
        .expect("the vouched entry answers");
    assert_eq!(entry.meta(), &meta, "the same record rides back");
    match entry.body() {
        DepBody::Source(got) => assert_eq!(got, &entries, "the tree rides back flat"),
        b => panic!("a zip entry carries the Source tree, got {b:?}"),
    }

    // idempotent: the second put of the same bytes answers the same
    // meta and never disturbs the entry
    let again = depot.put("ink", ZIP_URL, artifact, &entries).expect("put");
    assert_eq!(again, meta);
    assert!(
        depot.entry("ink", meta.sha256(), ZIP_URL).is_some(),
        "still held"
    );

    // a compiled artifact's body is the artifact bytes
    let bundle = b"the-compiled-wire";
    let bmeta = depot.put("futures", BUNDLE_URL, bundle, &[]).expect("put");
    let bentry = depot
        .entry("futures", bmeta.sha256(), BUNDLE_URL)
        .expect("the bundle entry answers");
    match bentry.body() {
        DepBody::Compiled(bytes) => assert_eq!(bytes, bundle, "the artifact rides back"),
        b => panic!("a bundle entry carries the Compiled bytes, got {b:?}"),
    }
}

#[test]
fn the_entry_answers_its_origin_key() {
    // THE ORIGINS LAW, the seam's arm: `entry` answers the ORIGIN —
    // the home-relative store key `deps/<name>@<pin16>`, computed
    // where the dir is (the pin16 cut stays INSIDE FileDepot; the key
    // arrives already cut — the same key `rut install` publishes to,
    // asserted literally). The compiled flavor's PHYSICAL dir carries
    // the wire tag; the origin is the bare pin16 cut either way.
    let mut fs = MemFs::new();
    let mut depot = FileDepot::at(&mut fs, "/store-home");
    let meta = depot
        .put(
            "ink",
            ZIP_URL,
            b"ink-bytes",
            &tree(&[("src/mod.rut", b"pub fn dot()\n")]),
        )
        .expect("put");
    let entry = depot
        .entry("ink", meta.sha256(), ZIP_URL)
        .expect("the vouched entry answers");
    let pin16 = &meta.sha256()[..16];
    assert_eq!(
        entry.origin(),
        format!("deps/ink@{pin16}"),
        "the origin is the home-relative store key"
    );
    let rest = entry
        .origin()
        .strip_prefix("deps/ink@")
        .expect("the deps/<name>@ prefix");
    assert_eq!(rest, pin16, "the pin16 cut, lowercase hex");
    assert!(
        entry
            .origin()
            .chars()
            .all(|c| c.is_ascii_hexdigit() || c.is_ascii_lowercase() || c == '/' || c == '@'),
        "no uppercase hex, no wire tag: {}",
        entry.origin()
    );

    // the compiled flavor: the physical dir is wire-tagged
    // (`<addr>.v<wire>` — see the layout pin), the origin stays the
    // bare cut
    let bmeta = depot.put("futures", BUNDLE_URL, b"wire", &[]).expect("put");
    let bentry = depot
        .entry("futures", bmeta.sha256(), BUNDLE_URL)
        .expect("the bundle entry answers");
    assert_eq!(
        bentry.origin(),
        format!("deps/futures@{}", &bmeta.sha256()[..16]),
        "the origin is the bare pin16 cut for every artifact kind"
    );
    assert!(
        !bentry.origin().contains(".v"),
        "no wire tag in the origin: {}",
        bentry.origin()
    );
}

#[test]
fn a_wrong_sha_misses() {
    let mut fs = MemFs::new();
    let mut depot = FileDepot::at(&mut fs, "/store-home");
    let meta = depot
        .put(
            "ink",
            ZIP_URL,
            b"bytes",
            &tree(&[("src/mod.rut", b"pub fn dot()\n")]),
        )
        .expect("put");

    // the pin gate is the vouch: a different sha is a MISS, never a
    // load — however close the spelling
    assert!(depot.entry("ink", PIN, ZIP_URL).is_none(), "a foreign pin");
    assert!(
        depot.entry("ink", &meta.sha256()[1..], ZIP_URL).is_none(),
        "a truncated pin"
    );
    assert!(depot.entry("ink", "", ZIP_URL).is_none(), "no pin");
    assert!(
        depot.entry("pouch", meta.sha256(), ZIP_URL).is_none(),
        "a foreign name is a different address"
    );
}

#[test]
fn remove_evicts_exactly_one_entry() {
    let mut fs = MemFs::new();
    let (first_sha, second_sha) = {
        let mut depot = FileDepot::at(&mut fs, "/store-home");
        let first = depot
            .put(
                "ink",
                ZIP_URL,
                b"ink-bytes",
                &tree(&[("src/mod.rut", b"pub fn dot()\n")]),
            )
            .expect("put");
        let second = depot
            .put(
                "pouch",
                ZIP_URL,
                b"pouch-bytes",
                &tree(&[("src/mod.rut", b"pub fn dot()\n")]),
            )
            .expect("put");
        let first_sha = first.sha256().to_string();
        let second_sha = second.sha256().to_string();

        // the composed eviction: leaves first, dirs bottom-up — the
        // fake's EMPTY-only remove_dir makes any other order refuse
        assert!(depot.remove("ink", &first_sha, ZIP_URL).expect("remove"));
        assert!(
            depot.entry("ink", &first_sha, ZIP_URL).is_none(),
            "the evicted entry misses"
        );
        // the neighbor is untouched
        assert!(depot.entry("pouch", &second_sha, ZIP_URL).is_some());
        // evicting again answers false — the entry is simply not held
        assert!(!depot.remove("ink", &first_sha, ZIP_URL).expect("remove"));
        // a dir whose meta does not vouch is not an entry either
        assert!(!depot.remove("pouch", OTHER_PIN, ZIP_URL).expect("remove"));
        (first_sha, second_sha)
    };
    assert!(
        fs.keys_under(&format!(
            "/store-home/deps/{}",
            store_dir("ink", &first_sha)
        ))
        .is_empty(),
        "the first entry's keys are gone: {:?}",
        fs.keys_under("/store-home/deps")
    );
    assert_eq!(
        fs.file(&format!(
            "/store-home/deps/{}/unpack/src/mod.rut",
            store_dir("pouch", &second_sha)
        )),
        Some(b"pub fn dot()\n".as_slice()),
        "the neighbor's tree rides"
    );
}

#[test]
fn the_layout_lands_where_the_law_spells() {
    let mut fs = MemFs::new();
    let home = "/store-home";
    let ink_dir;
    let bundle_addr;
    let pouch_addr;
    {
        let mut depot = FileDepot::at(&mut fs, home);
        let meta = depot
            .put(
                "ink",
                ZIP_URL,
                b"ink-bytes",
                &tree(&[("src/mod.rut", b"pub fn dot()\n")]),
            )
            .expect("put");
        ink_dir = format!("{home}/deps/{}", store_dir("ink", meta.sha256()));

        // a `.rutbundle` url's entry carries the module-binary wire
        // VERSION — a compiled dependency is served only to the
        // toolchain that wrote it
        let bmeta = depot.put("futures", BUNDLE_URL, b"wire", &[]).expect("put");
        bundle_addr = format!(
            "{home}/deps/{}.v{}",
            store_dir("futures", bmeta.sha256()),
            rut_core::binary::VERSION
        );

        // and the pin16 cut is the address's whole tail: a name +
        // first-16-hex dir, lowercase (the lock stores lowercase; the
        // derivation refuses to depend on caller discipline)
        let upper = depot
            .put(
                "pouch",
                ZIP_URL,
                b"p",
                &tree(&[("src/mod.rut", b"pub fn dot()\n")]),
            )
            .expect("put");
        pouch_addr = format!("{home}/deps/{}@{}", "pouch", &upper.sha256()[..16]);
    }
    // back on the fake (the depot's borrow ended): the layout the API
    // exposes NONE of — the fs sees keys, the trait face stays CRUD
    let mut laid = fs.keys_under(&format!("{home}/deps"));
    laid.sort();
    let mut want = vec![
        format!("{ink_dir}/artifact.zip"),
        format!("{ink_dir}/meta.json"),
        format!("{ink_dir}/unpack/src/mod.rut"),
        format!("{bundle_addr}/artifact.rutbundle"),
        format!("{bundle_addr}/meta.json"),
        format!("{pouch_addr}/artifact.zip"),
        format!("{pouch_addr}/meta.json"),
        format!("{pouch_addr}/unpack/src/mod.rut"),
    ];
    want.sort();
    assert_eq!(laid, want, "the layout");
    assert!(
        laid.iter()
            .all(|k| !k.contains("futures@") || k.contains(".v")),
        "no bare-address bundle entry ever lands: {laid:?}"
    );
    assert_eq!(
        fs.file(&format!("{ink_dir}/meta.json")).map(|b| b[0]),
        Some(b'{'),
        "the vouching meta rides the pinned address"
    );
}

#[test]
fn the_meta_renders_today_bytes_exactly() {
    // to_json's bytes are FileDepot's private file format — pinned
    // through the put the depot lays (the wire is byte-stable: fixed
    // field order, 2-space indent, trailing newline)
    let mut fs = MemFs::new();
    let home = "/store-home";
    let mut depot = FileDepot::at(&mut fs, home);
    let meta = depot
        .put(
            "ink",
            ZIP_URL,
            b"the-bytes",
            &tree(&[("src/mod.rut", b"pub fn dot()\n")]),
        )
        .expect("put");
    let laid = fs
        .file(&format!(
            "{home}/deps/{}/meta.json",
            store_dir("ink", meta.sha256())
        ))
        .expect("the meta laid");
    let want = format!(
        "{{\n  \"name\": \"ink\",\n  \"url\": \"{ZIP_URL}\",\n  \"sha256\": \"{}\",\n  \"format\": \"zip\",\n  \"format_version\": 1\n}}\n",
        meta.sha256()
    );
    assert_eq!(laid, want.as_bytes(), "the meta renders today's bytes");

    // the grammar refuses what it does not spell — today's texts,
    // verbatim
    let err = EntryMeta::parse("[]").unwrap_err();
    assert_eq!(err.to_string(), "meta.json: expected a JSON object");
    for bad in [
        r#"{"name":"n","url":"u","sha256":"0","format":"zip"}"#,
        r#"{"name":"n","url":"u","sha256":"0","format":"zip","format_version":"1"}"#,
        r#"{"name":"n","url":"u","sha256":"0","format":"zip","format_version":2}"#,
    ] {
        let err = EntryMeta::parse(bad).unwrap_err();
        assert!(err.to_string().contains("format_version"), "{err}");
    }
    let err = EntryMeta::parse(r#"{"url":"u","sha256":"0","format":"zip","format_version":1}"#)
        .unwrap_err();
    assert_eq!(err.to_string(), "meta.json: missing 'name'");
    let err =
        EntryMeta::parse(r#"{"name":3,"url":"u","sha256":"0","format":"zip","format_version":1}"#)
            .unwrap_err();
    assert_eq!(
        err.to_string(),
        "meta.json: expected a string for 'name', found 3"
    );
    let err = EntryMeta::parse(
        r#"{"name":"n","url":"u","sha256":"nothex","format":"zip","format_version":1}"#,
    )
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        "meta.json: sha256: must be 64 hex digits, found 'nothex'"
    );

    // the canonical bytes parse to the same shape (uppercase input
    // normalizes to lowercase — the lock's law)
    let parsed = EntryMeta::parse(&want).expect("the canonical meta parses");
    assert_eq!(parsed, meta);
    let upper = format!(
        r#"{{"name":"ink","url":"{ZIP_URL}","sha256":"{}","format":"zip","format_version":1}}"#,
        PIN.to_ascii_uppercase()
    );
    let parsed = EntryMeta::parse(&upper).expect("uppercase hex normalizes");
    assert_eq!(parsed.sha256(), PIN);
}

#[test]
fn a_garbage_tree_refuses_before_anything_lands() {
    // archive-relative keys only — the bundle-key law at the write
    // boundary; a `..` entry poisons the put. The ENTRY never lands
    // (the tmp sibling the failed pass left behind is a stale tmp —
    // the next put's pre-clear removes it, the same law the CLI's
    // publish always carried)
    let mut fs = MemFs::new();
    let home = "/store-home";
    {
        let mut depot = FileDepot::at(&mut fs, home);
        let bad = depot.put(
            "ink",
            ZIP_URL,
            b"bytes",
            &tree(&[("../escape/mod.rut", b"pub fn dot()\n")]),
        );
        assert!(bad.is_err(), "{bad:?}");
    }
    assert!(
        fs.keys_under(&format!("{home}/deps"))
            .iter()
            .all(|k| k.contains(".tmp-")),
        "no entry address landed: {:?}",
        fs.keys_under(&format!("{home}/deps"))
    );
    // the next put clears the stale tmp and lands cleanly
    {
        let mut depot = FileDepot::at(&mut fs, home);
        depot
            .put(
                "ink",
                ZIP_URL,
                b"bytes",
                &tree(&[("src/mod.rut", b"pub fn dot()\n")]),
            )
            .expect("the clean put");
    }
    let laid = fs.keys_under(&format!("{home}/deps"));
    assert!(
        laid.iter().all(|k| !k.contains(".tmp-")),
        "the stale tmp is gone: {laid:?}"
    );
    assert_eq!(laid.len(), 3, "artifact + meta + the tree: {laid:?}");
}

#[test]
fn a_corrupted_dir_self_heals_at_the_same_address() {
    // THE SELF-HEAL LAW (the content-addressed store): meta.json is
    // the verification surface — a put never re-hashes a dir whose
    // meta vouches (the skip is `rut install`'s idempotence), so a
    // corrupted ARTIFACT under a vouching meta is not a put's problem:
    // the mount door refuses the bytes on the pin, and its hand is the
    // eviction (`Depot::remove` — the same door the CLI's
    // `evict_poisoned_cache` rides) — then the NEXT put of the same
    // bytes, hashing to the same address, re-lays the dir whole and
    // the entry vouches again. A corrupt META, by contrast, vouches
    // nothing: the very next put repairs the dir IN PLACE.
    //
    // Both repairs ride put's `let _ =` pre-clears, and best-effort is
    // the DESIGN, not sloppiness: a stale-tmp eviction failure is
    // transient, never data — the tmp sibling is garbage by definition
    // (a crashed pass's leftover; the next put re-clears it, the same
    // law the CLI's publish always carried), and the bytes a
    // pre-clear evicts from a real address are, the vouch having
    // refused them, not the incoming entry. Ignoring the result can
    // delay a heal by one put; it cannot lose an entry.
    let mut fs = MemFs::new();
    let home = "/store-home";
    let artifact = b"the-pinned-zip-bytes";
    let entries = tree(&[
        ("rut.jsonc", br#"{"name": "ink"}"#),
        ("src/mod.rut", b"pub fn dot()\n"),
    ]);
    let meta;
    let dir;
    {
        let mut depot = FileDepot::at(&mut fs, home);
        meta = depot.put("ink", ZIP_URL, artifact, &entries).expect("put");
        dir = format!("{home}/deps/{}", store_dir("ink", meta.sha256()));
    }
    let artifact_key = format!("{dir}/artifact.zip");
    let meta_key = format!("{dir}/meta.json");

    // corrupt the ARTIFACT bytes under the still-vouching meta
    fs.files.insert(artifact_key.clone(), b"garbage".to_vec());
    {
        let mut depot = FileDepot::at(&mut fs, home);
        // the same bytes hash to the same address, and the meta
        // vouches ⇒ the skip: the same record rides back, nothing
        // rewrites
        let again = depot
            .put("ink", ZIP_URL, artifact, &entries)
            .expect("the skipped put");
        assert_eq!(again, meta, "the same bytes answer the same meta");
        // the entry still vouches — the meta is the surface, and the
        // artifact lie is invisible to it (the mount door's hash pass
        // is what refuses those bytes)
        assert!(
            depot.entry("ink", meta.sha256(), ZIP_URL).is_some(),
            "the vouching read answers over the corrupted artifact"
        );
    }
    assert_eq!(
        fs.file(&artifact_key),
        Some(b"garbage".as_slice()),
        "the skip never re-hashed — the corrupted bytes stayed as laid"
    );
    // the eviction — the mount door's hand after its refusal
    {
        let mut depot = FileDepot::at(&mut fs, home);
        assert!(
            depot.remove("ink", meta.sha256(), ZIP_URL).expect("remove"),
            "the poisoned dir evicts"
        );
    }
    assert!(
        fs.keys_under(&dir).is_empty(),
        "the evicted dir is gone: {:?}",
        fs.keys_under(&dir)
    );

    // the next put re-lays the dir at the same content address
    {
        let mut depot = FileDepot::at(&mut fs, home);
        depot
            .put("ink", ZIP_URL, artifact, &entries)
            .expect("the healing put");
    }
    assert_eq!(
        fs.file(&artifact_key),
        Some(artifact.as_slice()),
        "the artifact is whole again"
    );
    assert_eq!(
        fs.keys_under(&dir).len(),
        4,
        "artifact + meta + the two-file tree, re-laid: {:?}",
        fs.keys_under(&dir)
    );

    // a corrupt META vouches nothing: the same put repairs IN PLACE —
    // the pre-clear evicts the poisoned dir, the same bytes re-land
    fs.files
        .insert(meta_key.clone(), b"not json at all".to_vec());
    {
        let mut depot = FileDepot::at(&mut fs, home);
        depot
            .put("ink", ZIP_URL, artifact, &entries)
            .expect("the in-place repair");
        let healed = depot
            .entry("ink", meta.sha256(), ZIP_URL)
            .expect("the entry vouches after the repair");
        assert_eq!(healed.meta(), &meta, "the same record rides back");
        match healed.body() {
            DepBody::Source(got) => assert_eq!(got, &entries, "the tree rides back flat"),
            b => panic!("a zip entry carries the Source tree, got {b:?}"),
        }
    }
    assert_eq!(
        fs.file(&meta_key).map(|b| b[0]),
        Some(b'{'),
        "the vouching meta is whole again"
    );
    assert_eq!(
        fs.file(&artifact_key),
        Some(artifact.as_slice()),
        "the in-place repair re-lays the artifact too"
    );
}
