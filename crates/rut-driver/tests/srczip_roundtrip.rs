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
        ("src/mod.rut", "entry fn main() {}\n"),
        ("src/util/mod.rut", "pub fn one() -> i64 { return 1; }\n"),
        (
            "deps/pouch@e3b0c44298fc1c14/rut.jsonc",
            "{\"name\": \"pouch\"}",
        ),
        (
            "deps/pouch@e3b0c44298fc1c14/src/mod.rut",
            "pub fn bag() {}\n",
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
        w.start_file("src/mod.rut", opts).unwrap();
        w.write_all(b"entry fn main() {}\n").unwrap();
        w.finish().unwrap();
    }
    let parsed = read_srczip(&buf.into_inner()).unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[1].0, "src/mod.rut");
}

#[test]
fn grammar_refusals() {
    let ok = stage(&[
        ("rut.jsonc", "{}"),
        ("src/mod.rut", "x"),
        ("deps/u@0123456789abcdef/rut.jsonc", "{}"),
    ]);
    assert!(validate_grammar(&ok).is_ok());
    // rut code beside the manifest — THE refusal
    let stray = stage(&[("rut.jsonc", "{}"), ("mod.rut", "x")]);
    assert!(validate_grammar(&stray).is_err());
    // two manifests: the archive root's PLUS a dep's own — legal
    // (each package root carries one; the count law is about the
    // ROOT manifest existing)
    let two = stage(&[
        ("rut.jsonc", "{}"),
        ("deps/u@0123456789abcdef/rut.jsonc", "{}"),
    ]);
    assert!(validate_grammar(&two).is_ok());
    // a dep dir that is not an identity
    let bare = stage(&[("rut.jsonc", "{}"), ("deps/pouch/rut.jsonc", "{}")]);
    assert!(validate_grammar(&bare).is_err());
    // slip shapes
    let slip = stage(&[("rut.jsonc", "{}"), ("../evil.rut", "x")]);
    assert!(validate_grammar(&slip).is_err());
    // a rutbundle at the root
    let stray_bundle = stage(&[("rut.jsonc", "{}"), ("x.rutbundle", "ir")]);
    assert!(validate_grammar(&stray_bundle).is_err());
}

const MANIFEST: &str = r#"{
  // ink — the logger package: rut source wrapping the `ink_host`
  // host surface in the `Logger` class. Publishes COMPILED.
  "name": "ink",
    "deps": {
    "ink_host": {
      "path": "../ink_host"
    },
    "calc": { "url": "https://cdn.example/calc.rutbundle" }
  }
}"#;

#[test]
fn rewrite_drops_wire_rows_and_paths_every_dep() {
    let mut idents = BTreeMap::new();
    idents.insert(
        "ink_host".to_string(),
        "deps/ink_host@a1b2c3d4e5f60718".to_string(),
    );
    idents.insert("calc".to_string(), "deps/calc@b1b2c3d4e5f60718".to_string());
    let out = rewrite_for_zip(MANIFEST, &idents, &[]).unwrap();
    assert!(!out.contains("rutbundle\""), "the wire rows drop: {out}");
    assert!(!out.contains("format_version"), "{out}");
    assert!(
        out.contains("// ink — the logger package"),
        "comments ride: {out}"
    );
    assert!(
        out.contains(r#""path": "deps/ink_host@a1b2c3d4e5f60718""#),
        "{out}"
    );
    assert!(
        out.contains(r#""path": "deps/calc@b1b2c3d4e5f60718""#),
        "{out}"
    );
    assert!(!out.contains("../ink_host"), "{out}");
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
        "ink_host".to_string(),
        "deps/ink_host@a1b2c3d4e5f60718".to_string(),
    );
    // a dep the closure did not collect stays behind → refuse
    assert!(rewrite_for_zip(MANIFEST, &idents, &[]).is_err());
}
