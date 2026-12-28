//! The source-zip round-trip laws — moved verbatim from
//! `src/bundle/srczip.rs`'s `#[cfg(test)]` module (Phase 5, the
//! movers): byte-determinism, the DEFLATE-carrying reader, the
//! placement grammar's refusals, and the publication rewrite's
//! wire-row drop + drift refusal.

use std::collections::BTreeMap;

use rut_driver::bundle::manifest::parse_manifest;
use rut_driver::bundle::srczip::validate_grammar;
use rut_driver::bundle::{read_srczip, rewrite_for_zip, write_srczip};

fn stage(entries: &[(&str, &str)]) -> Vec<(String, Vec<u8>)> {
    entries
        .iter()
        .map(|(n, b)| (n.to_string(), b.as_bytes().to_vec()))
        .collect()
}

#[test]
fn round_trip_and_determinism() {
    let entries = stage(&[
        ("rut.jsonc", "{\"name\": \"app\"}"),
        ("src/index.rut", "offer function main() {}\n"),
        (
            "src/util/index.rut",
            "export function one() -> i64 { return 1; }\n",
        ),
        ("deps/gen@e3b0c44298fc1c14/rut.jsonc", "{\"name\": \"gen\"}"),
        (
            "deps/gen@e3b0c44298fc1c14/src/index.rut",
            "export function bag() {}\n",
        ),
        ("README.md", "hello\n"),
    ]);
    let a = write_srczip(&entries).unwrap();
    let b = write_srczip(&entries).unwrap();
    assert_eq!(a, b, "same input ⇒ byte-identical zip");
    let parsed = read_srczip(&a).unwrap();
    assert_eq!(parsed, entries);
}

#[test]
fn deflate_reads_back() {
    // a DEFLATE entry: user-made zips compress; the reader carries
    // the codec even though our writer is STORE-only
    use std::io::{Cursor, Write as _};
    // the EXTERNAL zip crate — the internal `zip` module is this
    // file's mechanical layer
    use ::zip as zipc;
    use zipc::write::SimpleFileOptions;
    use zipc::{CompressionMethod, DateTime, ZipWriter};
    let mut buf = Cursor::new(Vec::new());
    {
        let mut w = ZipWriter::new(&mut buf);
        let opts = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .last_modified_time(DateTime::from_date_and_time(1980, 1, 1, 0, 0, 0).unwrap());
        w.start_file("rut.jsonc", opts).unwrap();
        w.write_all(b"{\"name\": \"app\"}").unwrap();
        w.start_file("src/index.rut", opts).unwrap();
        w.write_all(b"offer function main() {}\n").unwrap();
        w.finish().unwrap();
    }
    let parsed = read_srczip(&buf.into_inner()).unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[1].0, "src/index.rut");
}

#[test]
fn grammar_refusals() {
    let ok = stage(&[
        ("rut.jsonc", "{}"),
        ("src/index.rut", "x"),
        ("deps/u@0123456789abcdef/rut.jsonc", "{}"),
    ]);
    assert!(validate_grammar(&ok).is_ok());
    // rut code beside the manifest — THE refusal
    let stray = stage(&[("rut.jsonc", "{}"), ("index.rut", "x")]);
    assert!(validate_grammar(&stray).is_err());
    // two manifests: the source-zip root's PLUS a dep's own — legal
    // (each package root carries one; the count law is about the
    // ROOT manifest existing)
    let two = stage(&[
        ("rut.jsonc", "{}"),
        ("deps/u@0123456789abcdef/rut.jsonc", "{}"),
    ]);
    assert!(validate_grammar(&two).is_ok());
    // a dep dir that is not an identity
    let bare = stage(&[("rut.jsonc", "{}"), ("deps/gen/rut.jsonc", "{}")]);
    assert!(validate_grammar(&bare).is_err());
    // slip shapes
    let slip = stage(&[("rut.jsonc", "{}"), ("../evil.rut", "x")]);
    assert!(validate_grammar(&slip).is_err());
    // a `.rutbundle` entry refuses at any depth: the source zip has no
    // IR payload — a dep rides as a source tree
    let stray_bundle = stage(&[("rut.jsonc", "{}"), ("x.rutbundle", "ir")]);
    let err = validate_grammar(&stray_bundle).unwrap_err();
    assert!(
        err.0.contains("not a source-zip payload"),
        "the `.rutbundle` entry refusal: {err}"
    );
    let nested_bundle = stage(&[
        ("rut.jsonc", "{}"),
        ("deps/u@0123456789abcdef/rut.jsonc", "{}"),
        ("deps/u@0123456789abcdef/u.rutbundle", "ir"),
    ]);
    assert!(
        validate_grammar(&nested_bundle).is_err(),
        "a nested `.rutbundle` refuses too"
    );
}

const MANIFEST: &str = r#"{
  // ink — the logger package: rut source with the `Logger` struct
  // (its `pub host fn` rows ride the same tree).
  "name": "ink",
    "deps": {
    "logger": {
      "path": "../logger"
    },
    "widget": { "url": "https://cdn.example/widget.zip" }
  }
}"#;

#[test]
fn rewrite_paths_every_dep() {
    let mut idents = BTreeMap::new();
    idents.insert(
        "logger".to_string(),
        "deps/logger@a1b2c3d4e5f60718".to_string(),
    );
    idents.insert(
        "widget".to_string(),
        "deps/widget@b1b2c3d4e5f60718".to_string(),
    );
    let out = rewrite_for_zip(MANIFEST, &idents, &[]).unwrap();
    assert!(!out.contains("widget.zip\""), "the url rows drop: {out}");
    assert!(
        out.contains("// ink — the logger package"),
        "comments ride: {out}"
    );
    assert!(
        out.contains(r#""path": "deps/logger@a1b2c3d4e5f60718""#),
        "{out}"
    );
    assert!(
        out.contains(r#""path": "deps/widget@b1b2c3d4e5f60718""#),
        "{out}"
    );
    assert!(!out.contains("../logger"), "{out}");
    assert!(!out.contains("cdn.example"), "{out}");
    // the rewritten manifest parses and the fields survive
    let m = parse_manifest(&out).unwrap();
    assert_eq!(m.name.as_deref(), Some("ink"));
    assert_eq!(m.deps.len(), 2);
}

#[test]
fn rewrite_refuses_drift() {
    let mut idents = BTreeMap::new();
    idents.insert(
        "logger".to_string(),
        "deps/logger@a1b2c3d4e5f60718".to_string(),
    );
    // a dep the closure did not collect stays behind → refuse
    assert!(rewrite_for_zip(MANIFEST, &idents, &[]).is_err());
}

#[test]
fn rust_provider_manifest_round_trips_and_survives_the_publication_rewrite() {
    let manifest = r#"{
  "name": "myhost",
  "host": {
    "providers": [
      { "kind": "rust", "abi": 1 }
    ]
  }
}"#;
    let entries = stage(&[
        ("rut.jsonc", manifest),
        (
            "src/index.rut",
            "export host function ping(x: i32) -> i32;\n",
        ),
    ]);
    let zip = write_srczip(&entries).unwrap();
    let back = read_srczip(&zip).unwrap();
    assert_eq!(
        back, entries,
        "the source zip round-trips the rust declaration"
    );
    let parsed = parse_manifest(&String::from_utf8(back[0].1.clone()).unwrap()).unwrap();
    assert_eq!(parsed.host.providers.len(), 1);
    assert_eq!(
        parsed.host.providers[0].kind,
        rut_driver::ProviderKind::Rust
    );
    assert_eq!(parsed.host.providers[0].abi, 1);
    assert!(parsed.host.providers[0].artifact.is_empty());

    let rewritten = rewrite_for_zip(manifest, &BTreeMap::new(), &[]).unwrap();
    assert!(rewritten.contains(r#""kind": "rust""#), "{rewritten}");
    let re = parse_manifest(&rewritten).unwrap();
    assert_eq!(re.host.providers.len(), 1);
    assert_eq!(re.host.providers[0].kind, rut_driver::ProviderKind::Rust);
    assert_eq!(
        rewritten, manifest,
        "the rewrite leaves the rust manifest intact"
    );
}

#[test]
fn wasi_p3_provider_manifest_round_trips_and_refuses_preview1() {
    let manifest = r#"{
  "name": "pkg",
  "host": {
    "providers": [
      { "kind": "wasi", "target": "wasm32-wasip3",
        "artifact": "host/wasi/wasm32-wasip3/p.wasi.wasm", "abi": 1,
        "imports": ["wasi:cli", "wasi:clocks", "wasi:http"] }
    ]
  }
}"#;
    let entries = stage(&[
        ("rut.jsonc", manifest),
        ("src/index.rut", "export host function f() -> i32;\n"),
        ("host/wasi/wasm32-wasip3/p.wasi.wasm", "component"),
    ]);
    let zip = write_srczip(&entries).unwrap();
    let back = read_srczip(&zip).unwrap();
    assert_eq!(back, entries);
    let parsed = parse_manifest(&String::from_utf8(back[0].1.clone()).unwrap()).unwrap();
    assert_eq!(parsed.host.providers.len(), 1);
    assert_eq!(
        parsed.host.providers[0].kind,
        rut_driver::ProviderKind::Wasi
    );
    assert_eq!(parsed.host.providers[0].target, "wasm32-wasip3");
    assert_eq!(
        parsed.host.providers[0].artifact,
        "host/wasi/wasm32-wasip3/p.wasi.wasm"
    );
    assert_eq!(
        parsed.host.providers[0].imports,
        vec!["wasi:cli", "wasi:clocks", "wasi:http"]
    );
    let rewritten = rewrite_for_zip(manifest, &BTreeMap::new(), &[]).unwrap();
    assert!(
        rewritten.contains(r#""target": "wasm32-wasip3""#),
        "{rewritten}"
    );
    let re = parse_manifest(&rewritten).unwrap();
    assert_eq!(
        re.host.providers[0].imports,
        vec!["wasi:cli", "wasi:clocks", "wasi:http"]
    );

    let old = r#"{
  "name": "pkg",
  "host": {
    "providers": [
      { "kind": "wasi", "target": "wasm32-wasip1",
        "artifact": "host/wasi/wasm32-wasip1/p.wasi.wasm", "abi": 1,
        "imports": ["wasi:cli"] }
    ]
  }
}"#;
    let err = parse_manifest(old).unwrap_err().to_string();
    assert!(err.contains("expected wasm32-wasip3"), "{err}");
    let old_caps = r#"{
  "name": "pkg",
  "host": {
    "providers": [
      { "kind": "wasi", "target": "wasm32-wasip3",
        "artifact": "host/wasi/wasm32-wasip3/p.wasi.wasm", "abi": 1,
        "imports": ["wasi:stdio"] }
    ]
  }
}"#;
    let err = parse_manifest(old_caps).unwrap_err().to_string();
    assert!(err.contains("unknown capability 'wasi:stdio'"), "{err}");
}
