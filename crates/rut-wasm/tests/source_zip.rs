#![cfg(not(target_arch = "wasm32"))]
//! Source-zip mounting and provider-world laws through the browser
//! `RutEngine` public face: mount_package success/idempotence, provider
//! validation failures, same-name ambiguity, locally built provider
//! fixtures, and capability denial before boot.

mod common;

use common::top_level_keys;
use rut_wasm::RutEngine;

fn write_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let owned: Vec<(String, Vec<u8>)> = entries
        .iter()
        .map(|(name, bytes)| ((*name).to_string(), bytes.to_vec()))
        .collect();
    rut_driver::bundle::write_srczip(&owned).expect("write srczip")
}

fn lib_zip(name: &str, src: &str) -> Vec<u8> {
    let manifest = format!("{{\"name\": \"{name}\"}}");
    write_zip(&[
        ("rut.jsonc", manifest.as_bytes()),
        ("src/index.rut", src.as_bytes()),
    ])
}

fn field<'a>(json: &'a str, key: &str) -> &'a str {
    let needle = format!("\"{key}\":");
    let at = json
        .find(&needle)
        .unwrap_or_else(|| panic!("no {key} in {json}"))
        + needle.len();
    let rest = &json[at..];
    if let Some(stripped) = rest.strip_prefix('"') {
        let end = stripped.find('"').unwrap_or(0);
        &stripped[..end]
    } else {
        let end = rest.find([',', '}']).unwrap_or(rest.len());
        rest[..end].trim()
    }
}

fn lines_of(json: &str) -> Vec<String> {
    let key = "\"lines\":[";
    let start = json.find(key).expect("lines key") + key.len();
    let end = json[start..].find(']').expect("lines close") + start;
    let body = &json[start..end];
    if body.is_empty() {
        return Vec::new();
    }
    body.split("\",\"")
        .map(|s| s.trim_matches('"').to_string())
        .collect()
}

#[test]
fn source_zip_mounts_embedded_dep_and_runs() {
    let base = rut_testkit::Scratch::new("rut-wasm-source-zip");
    let lib = base.join("lib");
    std::fs::create_dir_all(lib.join("src")).unwrap();
    std::fs::write(lib.join("rut.jsonc"), r#"{"name": "lib"}"#).unwrap();
    std::fs::write(
        lib.join("src/index.rut"),
        "export function four() -> int64 { return 4; }\n",
    )
    .unwrap();
    let app = base.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(
        app.join("rut.jsonc"),
        r#"{"name": "app", "deps": {"lib": {"path": "../lib"}}}"#,
    )
    .unwrap();
    std::fs::write(
        app.join("src/index.rut"),
        "import { four } from \"lib\";\nexport function five() -> int64 { return four() + 1; }\n",
    )
    .unwrap();
    let bytes = rut_native::pack_dir(&app).expect("pack app");
    let engine = RutEngine::new();
    let mounted = engine.mount_package(&bytes);
    assert!(mounted.contains("\"ok\":true"), "{mounted}");
    assert!(mounted.contains("\"package\":\"app\""), "{mounted}");
    // exact duplicate mount is idempotent (same name+Spec)
    assert_eq!(engine.mount_package(&bytes), mounted);

    let main_src = r#"
import { four } from "lib";
import { Logger } from "ink";
offer function main() {
    let log = Logger::new("zip");
    let v = four(); log.info(f"four={v}");
}
"#;
    let compiled = engine.compile(main_src);
    assert!(compiled.contains("\"runnable\":true"), "{compiled}");
    let run = engine.run(0, 0);
    assert_eq!(field(&run, "trap"), "null", "{run}");
    assert_eq!(lines_of(&run), vec!["four=4".to_string()], "{run}");
}

#[test]
fn same_name_different_spec_coexists_and_resolves_ambiguous() {
    let engine = RutEngine::new();
    let a = engine.mount_package(&lib_zip(
        "dup",
        "export function who() -> int32 { return 1; }\n",
    ));
    let b = engine.mount_package(&lib_zip(
        "dup",
        "export function who() -> int32 { return 2; }\n",
    ));
    assert!(a.contains("\"ok\":true"), "{a}");
    assert!(b.contains("\"ok\":true"), "{b}");
    assert_ne!(
        a, b,
        "different Spec is a side-by-side identity: {a} vs {b}"
    );

    let src = r#"
import { who } from "dup";
offer function main() -> int32 { return who(); }
"#;
    let compiled = engine.compile(src);
    assert!(compiled.contains("\"runnable\":false"), "{compiled}");
    assert!(compiled.contains("ambiguous"), "{compiled}");
}

#[test]
fn mounted_provider_fixture_runs_and_capability_denial_rejects_compile() {
    let engine = RutEngine::new();
    let zip = rut_native::pack_dir(&rut_testkit::fixture_package_dir("console_fixture"))
        .expect("pack console_fixture");
    let mounted = engine.mount_package(&zip);
    assert!(mounted.contains("\"ok\":true"), "{mounted}");
    assert!(
        mounted.contains("\"package\":\"console_fixture\""),
        "{mounted}"
    );

    let src = r#"
import { say } from "console_fixture";
import { Logger } from "ink";
offer function main() {
    let r = say("hi");
    let log = Logger::new("case");
    log.info(r);
}
"#;
    let compiled = engine.compile(src);
    assert!(compiled.contains("\"runnable\":true"), "{compiled}");
    let run = engine.run(0, 0);
    assert_eq!(field(&run, "trap"), "null", "{run}");
    assert_eq!(
        lines_of(&run),
        vec!["hi".to_string(), "say:hi".to_string()],
        "{run}"
    );

    // deny all browser capabilities: compile refuses loudly under the new policy
    let denied = engine.set_capabilities("[]");
    assert!(denied.contains("\"ok\":true"), "{denied}");
    let failed = engine.compile(src);
    assert!(failed.contains("\"runnable\":false"), "{failed}");
    assert!(failed.contains("\"error\":\""), "{failed}");
    assert!(failed.contains("denied by policy"), "{failed}");
    assert!(failed.contains("\"start\":0,\"end\":0"), "{failed}");

    // restore grants and recompile
    let restored = engine.set_capabilities("[\"browser:console\",\"browser:fetch\"]");
    assert!(restored.contains("\"ok\":true"), "{restored}");
    let ok = engine.compile(src);
    assert!(ok.contains("\"runnable\":true"), "{ok}");
}

#[test]
fn source_only_host_rows_without_web_provider_fail_mount_loudly() {
    let engine = RutEngine::new();
    let zip = write_zip(&[
        ("rut.jsonc", br#"{"name": "solo"}"#),
        ("src/index.rut", b"export host function ping() -> int32;\n"),
    ]);
    let out = engine.mount_package(&zip);
    let keys = top_level_keys(&out);
    assert!(
        keys.len() == 4 && keys.iter().any(|k| k == "error"),
        "{out}"
    );
    assert!(out.contains("\"ok\":false"), "{out}");
    assert!(out.contains("\"package\":null"), "{out}");
    assert!(out.contains("\"spec\":null"), "{out}");
    assert!(out.contains("web-wasm"), "{out}");
}

#[test]
fn source_only_host_row_in_a_child_module_fails_mount_loudly() {
    let engine = RutEngine::new();
    let zip = write_zip(&[
        ("rut.jsonc", br#"{"name": "solo"}"#),
        (
            "src/index.rut",
            b"import * as c from \"@/child\";\nexport function main() -> int32 { return c::ok(); }\n",
        ),
        (
            "src/child.rut",
            b"export host function ping() -> int32;\nexport function ok() -> int32 { return 0; }\n",
        ),
    ]);
    let out = engine.mount_package(&zip);
    assert!(out.contains("\"ok\":false"), "{out}");
    assert!(
        out.contains("no matching web-wasm provider artifact"),
        "{out}"
    );
}

#[test]
fn rust_only_package_fails_mount_naming_missing_web_wasm_provider() {
    let dir = rut_testkit::fixture_package_dir("rust-host");
    let zip = rut_native::pack_dir(&dir).expect("pack rust-host fixture");
    let fixture = rut_testkit::fixture_package("rust-host");
    let spec = fixture
        .pkgs()
        .iter()
        .find(|p| p.name() == "rust_host")
        .expect("rust_host fixture package")
        .spec();
    let engine = RutEngine::new();
    let out = engine.mount_package(&zip);
    let keys = top_level_keys(&out);
    assert!(
        keys.len() == 4 && keys.iter().any(|k| k == "error"),
        "{out}"
    );
    assert!(out.contains("\"ok\":false"), "{out}");
    assert!(out.contains("\"package\":null"), "{out}");
    assert!(out.contains("\"spec\":null"), "{out}");
    assert!(out.contains("`rust_host`"), "{out}");
    assert!(
        out.contains(&format!("{:016x}", spec.hash())),
        "mount refusal names the package Spec: {out}"
    );
    assert!(
        out.contains("no matching web-wasm provider artifact"),
        "browser reports the missing web-wasm provider loudly: {out}"
    );
}

#[test]
fn mixed_rust_and_web_wasm_mounts_and_runs_web_rows_ignoring_rust() {
    let fixture = rut_testkit::fixture_package_dir("console_fixture");
    let artifact = std::fs::read(fixture.join("host/web-wasm/console_fixture.web.wasm"))
        .expect("web artifact");
    let src = std::fs::read(fixture.join("src/index.rut")).expect("fixture source");
    let manifest = br#"{
        "name": "console_fixture",
        "version": "0.2.0",
        "host": {"providers": [
            {"kind": "rust", "abi": 1},
            {"kind": "web-wasm", "target": "wasm32-unknown-unknown",
             "artifact": "host/web-wasm/console_fixture.web.wasm", "abi": 1,
             "imports": ["browser:console", "browser:fetch"]}
        ]}
    }"#;
    let zip = write_zip(&[
        ("rut.jsonc", manifest),
        ("src/index.rut", &src),
        ("host/web-wasm/console_fixture.web.wasm", &artifact),
    ]);
    let engine = RutEngine::new();
    let mounted = engine.mount_package(&zip);
    assert!(mounted.contains("\"ok\":true"), "{mounted}");
    assert!(
        mounted.contains("\"package\":\"console_fixture\""),
        "{mounted}"
    );

    let app = r#"
import { say } from "console_fixture";
import { Logger } from "ink";
offer function main() {
    let r = say("hi");
    let log = Logger::new("mixed");
    log.info(r);
}
"#;
    let compiled = engine.compile(app);
    assert!(compiled.contains("\"runnable\":true"), "{compiled}");
    let run = engine.run(0, 0);
    assert_eq!(field(&run, "trap"), "null", "{run}");
    assert_eq!(
        lines_of(&run),
        vec!["hi".to_string(), "say:hi".to_string()],
        "host rows execute through web-wasm; the rust row is ignored: {run}"
    );
}

#[test]
fn declared_provider_missing_from_archive_fails_mount() {
    let engine = RutEngine::new();
    let manifest = br#"{
        "name": "broken",
        "host": {"providers": [
            {"kind": "web-wasm", "target": "wasm32-unknown-unknown",
             "artifact": "host/web-wasm/broken.web.wasm", "abi": 1}
        ]}
    }"#;
    let zip = write_zip(&[
        ("rut.jsonc", manifest),
        ("src/index.rut", b"export host function ping() -> int32;\n"),
    ]);
    let out = engine.mount_package(&zip);
    assert!(out.contains("\"ok\":false"), "{out}");
    assert!(out.contains("carries no such file"), "{out}");
}
