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

use rut_driver::{Depot, EntryMeta, FileDepot, Key};

/// a full 64-hex pin — the lock's shape (the tests never hash: the
/// depot derives its own sha, and the pins here answer `entry`'s
/// vouch gate with the meta the put laid)
const PIN: &str = "4197b14904bd9a5d8b0995d86b7d1b1e50d80e9cb1a1c1e6e2a5e8e9c0d1b2a3";
const OTHER_PIN: &str = "2f6e6a20c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e";
const ZIP_URL: &str = "https://fixtures.test/ink.zip";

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
    let mut depot = FileDepot::at(&mut fs, &Key::root().resolve(home));
    let artifact = b"the-pinned-zip-bytes";
    let entries = tree(&[
        ("rut.jsonc", br#"{"name": "ink"}"#),
        ("src/index.rut", b"export function dot()\n"),
    ]);

    let meta = depot.put("ink", ZIP_URL, artifact, &entries).expect("put");
    assert_eq!(meta.name(), "ink");
    assert_eq!(meta.url(), ZIP_URL);
    assert_eq!(meta.format_version(), 2, "meta grammar v2");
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
    assert_eq!(entry.tree(), entries.as_slice(), "the tree rides back flat");
    assert_eq!(
        entry.artifact_bytes(),
        artifact.len(),
        "the artifact's own length"
    );

    // idempotent: the second put of the same bytes answers the same
    // meta and never disturbs the entry
    let again = depot.put("ink", ZIP_URL, artifact, &entries).expect("put");
    assert_eq!(again, meta);
    assert!(
        depot.entry("ink", meta.sha256(), ZIP_URL).is_some(),
        "still held"
    );
}

#[test]
fn the_entry_answers_its_origin_key() {
    // THE ORIGINS LAW, the seam's arm: `entry` answers the ORIGIN —
    // the home-relative store key `deps/<name>@<pin16>`, computed
    // where the dir is (the pin16 cut stays INSIDE FileDepot; the key
    // arrives already cut — the same key `rut install` publishes to,
    // asserted literally).
    let mut fs = MemFs::new();
    let mut depot = FileDepot::at(&mut fs, &Key::root().resolve("/store-home"));
    let meta = depot
        .put(
            "ink",
            ZIP_URL,
            b"ink-bytes",
            &tree(&[("src/index.rut", b"export function dot()\n")]),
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
}

#[test]
fn a_wrong_sha_misses() {
    let mut fs = MemFs::new();
    let mut depot = FileDepot::at(&mut fs, &Key::root().resolve("/store-home"));
    let meta = depot
        .put(
            "ink",
            ZIP_URL,
            b"bytes",
            &tree(&[("src/index.rut", b"export function dot()\n")]),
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
        depot.entry("gen", meta.sha256(), ZIP_URL).is_none(),
        "a foreign name is a different address"
    );
}

#[test]
fn remove_evicts_exactly_one_entry() {
    let mut fs = MemFs::new();
    let (first_sha, second_sha) = {
        let mut depot = FileDepot::at(&mut fs, &Key::root().resolve("/store-home"));
        let first = depot
            .put(
                "ink",
                ZIP_URL,
                b"ink-bytes",
                &tree(&[("src/index.rut", b"export function dot()\n")]),
            )
            .expect("put");
        let second = depot
            .put(
                "gen",
                ZIP_URL,
                b"gen-bytes",
                &tree(&[("src/index.rut", b"export function dot()\n")]),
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
        assert!(depot.entry("gen", &second_sha, ZIP_URL).is_some());
        // evicting again answers false — the entry is simply not held
        assert!(!depot.remove("ink", &first_sha, ZIP_URL).expect("remove"));
        // a dir whose meta does not vouch is not an entry either
        assert!(!depot.remove("gen", OTHER_PIN, ZIP_URL).expect("remove"));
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
            "/store-home/deps/{}/unpack/src/index.rut",
            store_dir("gen", &second_sha)
        )),
        Some(b"export function dot()\n".as_slice()),
        "the neighbor's tree rides"
    );
}

#[test]
fn the_layout_lands_where_the_law_spells() {
    let mut fs = MemFs::new();
    let home = "/store-home";
    let ink_dir;
    let gen_addr;
    {
        let mut depot = FileDepot::at(&mut fs, &Key::root().resolve(home));
        let meta = depot
            .put(
                "ink",
                ZIP_URL,
                b"ink-bytes",
                &tree(&[("src/index.rut", b"export function dot()\n")]),
            )
            .expect("put");
        ink_dir = format!("{home}/deps/{}", store_dir("ink", meta.sha256()));

        // the pin16 cut is the address's whole tail: a name +
        // first-16-hex dir, lowercase (the lock stores lowercase; the
        // derivation refuses to depend on caller discipline)
        let upper = depot
            .put(
                "gen",
                ZIP_URL,
                b"p",
                &tree(&[("src/index.rut", b"export function dot()\n")]),
            )
            .expect("put");
        gen_addr = format!("{home}/deps/{}@{}", "gen", &upper.sha256()[..16]);
    }
    // back on the fake (the depot's borrow ended): the layout the API
    // exposes NONE of — the fs sees keys, the trait face stays CRUD.
    // ONE artifact kind: `artifact.zip`, the bare address, one body.
    let mut laid = fs.keys_under(&format!("{home}/deps"));
    laid.sort();
    let mut want = vec![
        format!("{ink_dir}/artifact.zip"),
        format!("{ink_dir}/meta.json"),
        format!("{ink_dir}/unpack/src/index.rut"),
        format!("{gen_addr}/artifact.zip"),
        format!("{gen_addr}/meta.json"),
        format!("{gen_addr}/unpack/src/index.rut"),
    ];
    want.sort();
    assert_eq!(laid, want, "the layout");
    assert!(
        laid.iter().all(|k| !k.contains(".v")),
        "no wire tag in any address: {laid:?}"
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
    // field order, 2-space indent, trailing newline; meta grammar v2
    // carries no artifact-kind field)
    let mut fs = MemFs::new();
    let home = "/store-home";
    let mut depot = FileDepot::at(&mut fs, &Key::root().resolve(home));
    let meta = depot
        .put(
            "ink",
            ZIP_URL,
            b"the-bytes",
            &tree(&[("src/index.rut", b"export function dot()\n")]),
        )
        .expect("put");
    let laid = fs
        .file(&format!(
            "{home}/deps/{}/meta.json",
            store_dir("ink", meta.sha256())
        ))
        .expect("the meta laid");
    let want = format!(
        "{{\n  \"name\": \"ink\",\n  \"url\": \"{ZIP_URL}\",\n  \"sha256\": \"{}\",\n  \"format_version\": 2\n}}\n",
        meta.sha256()
    );
    assert_eq!(laid, want.as_bytes(), "the meta renders today's bytes");
    assert!(!want.contains("\"format\""), "no artifact-kind field");

    // the grammar refuses what it does not spell — today's texts,
    // verbatim
    let err = EntryMeta::parse("[]").unwrap_err();
    assert_eq!(err.to_string(), "meta.json: expected a JSON object");
    let err = EntryMeta::parse(r#"{"name":"n","url":"u","sha256":"0"}"#).unwrap_err();
    assert!(err.to_string().contains("format_version"), "{err}");
    let err = EntryMeta::parse(r#"{"url":"u","sha256":"0","format_version":2}"#).unwrap_err();
    assert_eq!(err.to_string(), "meta.json: missing 'name'");
    let err =
        EntryMeta::parse(r#"{"name":3,"url":"u","sha256":"0","format_version":2}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "meta.json: expected a string for 'name', found 3"
    );
    let err = EntryMeta::parse(r#"{"name":"n","url":"u","sha256":"nothex","format_version":2}"#)
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "meta.json: sha256: must be 64 hex digits, found 'nothex'"
    );
    // a FOREIGN grammar version refuses at the one-line gate
    let err =
        EntryMeta::parse(r#"{"name":"n","url":"u","sha256":"0","format_version":3}"#).unwrap_err();
    assert!(
        err.to_string()
            .contains("format_version: expected 2, found 3"),
        "{err}"
    );

    // the canonical bytes parse to the same shape (uppercase input
    // normalizes to lowercase — the lock's law)
    let parsed = EntryMeta::parse(&want).expect("the canonical meta parses");
    assert_eq!(parsed, meta);
    let upper = format!(
        r#"{{"name":"ink","url":"{ZIP_URL}","sha256":"{}","format_version":2}}"#,
        PIN.to_ascii_uppercase()
    );
    let parsed = EntryMeta::parse(&upper).expect("uppercase hex normalizes");
    assert_eq!(parsed.sha256(), PIN);
}

#[test]
fn a_garbage_tree_refuses_before_anything_lands() {
    // archive-relative keys only — the entry-key law at the write
    // boundary; a `..` entry poisons the put. The ENTRY never lands
    // (the tmp sibling the failed pass left behind is a stale tmp —
    // the next put's pre-clear removes it, the same law the CLI's
    // publish always carried)
    let mut fs = MemFs::new();
    let home = "/store-home";
    {
        let mut depot = FileDepot::at(&mut fs, &Key::root().resolve(home));
        let bad = depot.put(
            "ink",
            ZIP_URL,
            b"bytes",
            &tree(&[("../escape/index.rut", b"export function dot()\n")]),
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
        let mut depot = FileDepot::at(&mut fs, &Key::root().resolve(home));
        depot
            .put(
                "ink",
                ZIP_URL,
                b"bytes",
                &tree(&[("src/index.rut", b"export function dot()\n")]),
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
        ("src/index.rut", b"export function dot()\n"),
    ]);
    let meta;
    let dir;
    {
        let mut depot = FileDepot::at(&mut fs, &Key::root().resolve(home));
        meta = depot.put("ink", ZIP_URL, artifact, &entries).expect("put");
        dir = format!("{home}/deps/{}", store_dir("ink", meta.sha256()));
    }
    let artifact_key = format!("{dir}/artifact.zip");
    let meta_key = format!("{dir}/meta.json");

    // corrupt the ARTIFACT bytes under the still-vouching meta
    fs.files.insert(artifact_key.clone(), b"garbage".to_vec());
    {
        let mut depot = FileDepot::at(&mut fs, &Key::root().resolve(home));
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
        let mut depot = FileDepot::at(&mut fs, &Key::root().resolve(home));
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
        let mut depot = FileDepot::at(&mut fs, &Key::root().resolve(home));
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
        let mut depot = FileDepot::at(&mut fs, &Key::root().resolve(home));
        depot
            .put("ink", ZIP_URL, artifact, &entries)
            .expect("the in-place repair");
        let healed = depot
            .entry("ink", meta.sha256(), ZIP_URL)
            .expect("the entry vouches after the repair");
        assert_eq!(healed.meta(), &meta, "the same record rides back");
        assert_eq!(
            healed.tree(),
            entries.as_slice(),
            "the tree rides back flat"
        );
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
