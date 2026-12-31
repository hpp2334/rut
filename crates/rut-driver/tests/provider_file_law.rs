//! Provider-file law: the directory tree adapter and the archive-entries
//! adapter feed one validation home and speak one undeclared-provider-file
//! message. The directory package and the equivalent source-zip entries
//! refuse the same undeclared artifact with byte-identical message text.

use std::path::Path;

mod common;
use common::{empty, pack_zip};

const PLAIN_MANIFEST: &str = r#"{"name": "pkg"}"#;

const RUST_MANIFEST: &str = r#"{
  "name": "pkg",
  "host": {
    "providers": [
      { "kind": "rust", "abi": 1 }
    ]
  }
}"#;

const SRC: &str = "export function f() -> int32 { return 1; }\n";

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("provider-file-law-{tag}"))
}

fn write(dir: &Path, rel: &str, bytes: &[u8]) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, bytes).unwrap();
}

/// The directory lane error and the entries lane error for the same
/// undeclared provider file (both through their public doors).
fn lane_errors(rel: &str, manifest: &str) -> (String, String) {
    let root = scratch("pkg");
    let dir = root.join("pkg");
    write(&dir, "rut.jsonc", manifest.as_bytes());
    write(&dir, "src/index.rut", SRC.as_bytes());
    write(&dir, rel, b"x");
    let dir_err = pack_zip(&dir, &empty())
        .expect_err("the directory lane refuses an undeclared provider file")
        .to_string();

    let zip = rut_driver::bundle::write_srczip(&[
        ("rut.jsonc".to_string(), manifest.as_bytes().to_vec()),
        ("src/index.rut".to_string(), SRC.as_bytes().to_vec()),
        (rel.to_string(), b"x".to_vec()),
    ])
    .expect("the source zip writes");
    let zip_err = rut_driver::Bundle::parse(&zip)
        .expect_err("the entries lane refuses an undeclared provider file")
        .to_string();
    (dir_err, zip_err)
}

/// The shared undeclared-file message both lanes carry (the lane wrappers
/// `pack: ` / `rut.jsonc: ` are lane-owned; the message itself is one).
fn undeclared_message(err: &str) -> &str {
    let at = err
        .find("package `")
        .unwrap_or_else(|| panic!("the lane error carries the package-scoped message: {err}"));
    &err[at..]
}

fn assert_identical_refusal(rel: &str, manifest: &str) {
    let (dir_err, zip_err) = lane_errors(rel, manifest);
    let expected = format!(
        "package `pkg`: undeclared provider file '{rel}' under a provider channel directory (declare it in manifest host.providers or delete it)"
    );
    assert!(dir_err.ends_with(&expected), "directory lane: {dir_err}");
    assert!(zip_err.ends_with(&expected), "entries lane: {zip_err}");
    assert_eq!(
        undeclared_message(&dir_err),
        undeclared_message(&zip_err),
        "directory and entries lanes speak one undeclared-file message"
    );
}

#[test]
fn undeclared_provider_file_message_is_identical_across_directory_and_entries() {
    assert_identical_refusal("host/web-wasm/stray.wasm", PLAIN_MANIFEST);
}

#[test]
fn host_rust_and_web_wasm_channels_refuse_in_both_lanes() {
    assert_identical_refusal("host/rust/extra.wasm", RUST_MANIFEST);
    assert_identical_refusal("host/web-wasm/stray.wasm", PLAIN_MANIFEST);
}
