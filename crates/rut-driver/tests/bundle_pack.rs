//! Source file-set tests — the source group a declared-but-unused dep
//! rides inside a bundle (manifest first, then the root module), the
//! missing-root-module refusal through the same lane, entry-name
//! normalization, and the conventional output path. The pack/load
//! round trips live in the sibling driver tests — this file never
//! builds a session. The group-collection law itself sealed
//! `pub(crate)` with the packer's homecoming; the tests below pin it
//! through the door every embedder spells ([`rut_driver::Packer`]).

use std::path::{Path, PathBuf};

use rut_driver::bundle::bundle_key;
use rut_native::default_out_path;

mod common;
use common::{empty, pack_bin};

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("bundle-pack-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

#[test]
fn bundles_the_source_file_set_in_manifest_order() {
    // a FLAT package's file set: its `rut.jsonc` byte-for-byte and the
    // root module (`mod.rut`) — the post-repeal group shape. The shape
    // rides a declared-but-unused dep (nothing links it, so it never
    // compiles to a `.rutc`): the group stages as its source file set,
    // the manifest first.
    let root = scratch("order");
    let app = root.join("app");
    let json = root.join("json");
    write(&json, "rut.jsonc", r#"{"name": "json"}"#);
    write(
        &json,
        "src/mod.rut",
        "pub fn f() -> str { return \"j\"; }\n",
    );
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"json": {"path": "../json"}}}"#,
    );
    write(
        &app,
        "src/mod.rut",
        "entry fn main() -> i64 { return 0; }\n", // no `use json::` — the dep stays source
    );
    let bytes = pack_bin(&app, &empty()).expect("pack");
    let names: Vec<String> = rut_driver::bundle::parse_bundle(&bytes)
        .unwrap()
        .into_iter()
        .map(|(n, _)| n)
        .collect();
    let group_at = names
        .iter()
        .find_map(|n| {
            n.strip_prefix("deps/")
                .and_then(|rest| rest.split('/').next())
                .filter(|comp| {
                    rut_driver::bundle::parse_identity(comp)
                        .map(|(nm, _)| nm == "json")
                        .unwrap_or(false)
                })
                .map(|comp| format!("deps/{comp}"))
        })
        .expect("the json group rides");
    let idx = names
        .iter()
        .enumerate()
        .find(|(_, n)| n.starts_with(&format!("{group_at}/rut.jsonc")))
        .unwrap()
        .0;
    assert!(
        names[idx + 1].starts_with(&format!("{group_at}/mod.rut")),
        "the manifest rides first, then the root module: {names:?}"
    );

    // the OLD envelope's spelling (the repealed keys) REFUSES at
    // parse — no lane repacks it: the group shape is the root module
    // + the rows entry, nothing else
    let bad = root.join("bad");
    write(
        &bad,
        "rut.jsonc",
        r#"{"name": "bad", "entry": {"lib": "./bad.rut", "libs": ["./store.rut"]}}"#,
    );
    write(&bad, "src/mod.rut", "pub fn b()\n");
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"bad": {"path": "../bad"}}}"#,
    );
    let err = pack_bin(&app, &empty()).unwrap_err().to_string();
    assert!(err.contains("entry.lib: repealed"), "{err}");
}

#[test]
fn a_manifest_named_file_the_tree_lacks_is_a_read_error() {
    // a flat pkg with no root module and no spelled surface — the
    // walk's entry law, surfaced through the pack: the same texts the
    // group collector spelled when the read seam was a closure.
    let root = scratch("noentry");
    let app = root.join("app");
    let json = root.join("json");
    write(&json, "rut.jsonc", r#"{"name": "json"}"#);
    write(
        &app,
        "rut.jsonc",
        r#"{"name": "app", "deps": {"json": {"path": "../json"}}}"#,
    );
    write(
        &app,
        "src/mod.rut",
        "entry fn main() -> i64 { return 0; }\n",
    );
    let err = pack_bin(&app, &empty()).unwrap_err().to_string();
    assert!(err.contains("has no entry"), "{err}");
    assert!(err.contains("the root module is `src/mod.rut`"), "{err}");
}

#[test]
fn entry_names_normalize_and_escape_refuses() {
    assert_eq!(bundle_key("./a.rut").unwrap(), "a.rut");
    assert_eq!(bundle_key("deps/a.rut").unwrap(), "deps/a.rut");
    let err = bundle_key("../evil.rut").unwrap_err();
    assert!(err.contains("escapes"), "{err}");
    assert!(bundle_key("/abs.rut").is_err());
}

#[test]
fn default_out_path_is_a_sibling() {
    let p = default_out_path(Path::new("demo/mod"), rut_driver::PackMode::Bin);
    assert_eq!(p, PathBuf::from("demo/mod.rutbundle"));
    let z = default_out_path(Path::new("demo/mod"), rut_driver::PackMode::Source);
    assert_eq!(z, PathBuf::from("demo/mod.zip"));
}
