//! The rooted-key law: [`Key`] is total string math over a rooted
//! canonical path, and the packer sees equivalent spellings of one
//! directory as the same rooted key.

mod common;

use std::collections::BTreeSet;

use common::memfs::MemFs;
use rut_driver::{Bundle, Fs, Key, Packer};

#[test]
fn key_resolve_is_total_and_canonical() {
    let root = Key::root();
    assert_eq!(root.as_str(), "/");
    assert_eq!(root.to_string(), "/");

    // empty, `.`, and `..` at root all stay at root
    assert_eq!(root.resolve(""), root);
    assert_eq!(root.resolve("."), root);
    assert_eq!(root.resolve(".."), root);
    assert_eq!(root.resolve("../.."), root);
    assert_eq!(root.resolve("././"), root);

    // relative steps collapse and pop against the receiver
    let app = root.resolve("app");
    assert_eq!(app.as_str(), "/app");
    assert_eq!(app.resolve("."), app);
    assert_eq!(app.resolve("src/./main.rut").as_str(), "/app/src/main.rut");
    assert_eq!(app.resolve("src/../lib").as_str(), "/app/lib");
    assert_eq!(app.resolve("../sibling").as_str(), "/sibling");
    assert_eq!(app.resolve("../../..").as_str(), "/");

    // an absolute `rel` resets to `/` before processing
    assert_eq!(app.resolve("/other/./x/../y").as_str(), "/other/y");
    assert_eq!(app.resolve("/").as_str(), "/");
    assert_eq!(app.resolve("/..").as_str(), "/");

    // repeated/trailing slashes collapse; display equals as_str
    let slashy = root.resolve("a//b/./c//");
    assert_eq!(slashy.as_str(), "/a/b/c");
    assert_eq!(slashy.to_string(), "/a/b/c");
}

#[test]
fn key_ord_is_lexicographic_over_the_canonical_spelling() {
    let mut set = BTreeSet::new();
    for spelling in ["/b", "/a/b", "/", "/a"] {
        set.insert(Key::root().resolve(spelling));
    }
    let ordered: Vec<&str> = set.iter().map(Key::as_str).collect();
    assert_eq!(ordered, vec!["/", "/a", "/a/b", "/b"]);
    assert!(Key::root().resolve("a") < Key::root().resolve("b"));
    assert_eq!(
        Key::root().resolve("a"),
        Key::root().resolve("/a/./"), // canonical equality
    );
}

#[test]
fn packer_packs_equivalent_spellings_identically() {
    // one directory over the fake filesystem, reached through four
    // equivalent spellings of the same rooted key
    let mut fake = MemFs::new();
    let app = Key::root().resolve("app");
    fake.write(&app.resolve("rut.jsonc"), br#"{"name": "app"}"#)
        .expect("write manifest");
    fake.write(
        &app.resolve("src/index.rut"),
        b"offer function main() -> int64 { return 0; }\n",
    )
    .expect("write source");
    let depot = rut_native::MemDepot::new();

    let mut baseline: Option<(Vec<u8>, rut_driver::Spec)> = None;
    for spelling in ["/app", "/app/.", "/app/../app", "/app//"] {
        let root = Key::root().resolve(spelling);
        assert_eq!(root, app, "spelling `{spelling}` canonicalizes to /app");
        let packed = Packer::builder(&fake, &depot)
            .build()
            .pack(&root)
            .unwrap_or_else(|e| panic!("pack `{spelling}`: {e}"));
        let parsed = Bundle::parse(packed.bytes()).expect("parse packed source zip");
        let spec = parsed.root_spec().expect("root spec").clone();
        match &baseline {
            Some((bytes, first_spec)) => {
                assert_eq!(packed.bytes(), bytes.as_slice(), "bytes for `{spelling}`");
                assert_eq!(&spec, first_spec, "spec for `{spelling}`");
            }
            None => baseline = Some((packed.bytes().to_vec(), spec)),
        }
    }
    assert!(baseline.is_some(), "the spellings packed");
}
