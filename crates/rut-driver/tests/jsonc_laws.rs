//! The one located JSONC grammar's laws: `{,}`/`[,]` and trailing-comma
//! legality, duplicate-key refusal at every object position, comment and
//! trailing-comma preservation through the publication rewrite, named
//! manifest/lock diagnostics (`path:line:column: message`), and the shared
//! package-name law.

use std::collections::BTreeMap;

use rut_driver::bundle::rewrite_for_zip;
use rut_driver::{check_pkg_name, parse_manifest_named};
use rut_driver::{parse_lock, parse_lock_named, parse_manifest};

const SHA: &str = "2f6e6a20c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e";

// ---- the container comma grammar ----

#[test]
fn leading_commas_in_empty_containers_refuse() {
    // `{,}` is not an empty object — a comma is only a separator after a member
    let err = parse_manifest(r#"{"deps": {,}}"#).unwrap_err();
    assert_eq!(err.to_string(), "1:11: expected object key");
    // `[,]` is not an empty array — a comma only follows a value
    let err = parse_manifest(r#"{"host": {"providers": [,]}}"#).unwrap_err();
    assert_eq!(err.to_string(), "1:25: expected value");
    // a doubled comma is not one trailing comma
    let err = parse_manifest(r#"{"name": "x", "style": {"a": 1,,}}"#).unwrap_err();
    assert_eq!(err.to_string(), "1:32: expected object key");
    // the lock rides the same grammar
    let err = parse_lock(r#"{"deps": [,], "format": "rutlock", "format_version": 2}"#).unwrap_err();
    assert_eq!(err.to_string(), "1:11: expected value");
}

#[test]
fn trailing_commas_only_after_a_member_or_value() {
    let m = parse_manifest(r#"{"name": "x", "deps": {"p": {"path": "a",},},}"#).unwrap();
    assert_eq!(m.deps["p"].path(), Some("a"));
    let err = parse_manifest(r#"{"name": "x", "deps": {,},}"#).unwrap_err();
    assert!(err.to_string().contains("expected object key"), "{err}");
    let err = parse_manifest(r#"{"name": "x", "deps": {"p": {"path": "a",,}}}"#).unwrap_err();
    assert!(err.to_string().contains("expected object key"), "{err}");
}

// ---- duplicate keys at every object position ----

#[test]
fn duplicate_keys_refuse_at_top_deps_descriptor_provider_and_style() {
    let cases = [
        (
            r#"{"name": "a", "name": "b"}"#,
            "1:15: duplicate key `name` in manifest",
        ),
        (
            r#"{"deps": {"core": {"path": "a"}, "core": {"path": "b"}}}"#,
            "1:34: duplicate key `core` in deps",
        ),
        (
            r#"{"deps": {"p": {"path": "a", "path": "b"}}}"#,
            "1:30: duplicate key `path` in deps.p",
        ),
        (
            r#"{"host": {"providers": [{"kind": "rust", "abi": 1, "abi": 1}]}}"#,
            "1:52: duplicate key `abi` in host.providers[0]",
        ),
        (
            r#"{"style": {"indent": "2", "indent": "4"}}"#,
            "1:27: duplicate key `indent` in style",
        ),
    ];
    for (text, want) in cases {
        let err = parse_manifest(text).unwrap_err();
        assert_eq!(err.to_string(), want);
    }
    // the named door prefixes the path
    let err = parse_manifest_named(
        "app/rut.jsonc",
        "{\n  \"name\": \"app\",\n  \"deps\": {\n    \"core\": {\"path\": \"a\"},\n    \"core\": {\"path\": \"b\"}\n  }\n}",
    )
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        "app/rut.jsonc:5:5: duplicate key `core` in deps"
    );
}

#[test]
fn duplicate_lock_keys_refuse_at_root_and_row() {
    let err = parse_lock(
        r#"{"format": "rutlock", "format": "rutlock", "format_version": 2, "deps": []}"#,
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "1:23: duplicate key `format` in rut.lock");
    let row = format!(
        r#"{{"format": "rutlock", "format_version": 2, "deps": [{{"pkg": "p", "url": "https://x/p.zip", "url": "https://x/q.zip", "sha256": "{SHA}"}}]}}"#
    );
    let err = parse_lock(&row).unwrap_err();
    assert_eq!(err.to_string(), "1:92: duplicate key `url` in deps[0]");
    // the named door carries the path and location
    let err = parse_lock_named(
        "app/rut.lock",
        r#"{"format": "rutlock", "format_version": 2, "deps": [{"pkg": "p", "url": "https://x/p.zip", "sha256": "a", "sha256": "b"}]}"#,
    )
    .unwrap_err();
    assert!(
        err.to_string()
            .starts_with("app/rut.lock:1:107: duplicate key `sha256` in deps[0]"),
        "{err}"
    );
}

// ---- named manifest/lock diagnostics ----

#[test]
fn named_manifest_diagnostics_carry_path_location_or_prefix() {
    // syntax: path:line:column: message, unnamed: line:column: message
    let text = "{\n  \"name\": \"x\",\n  \"style\": {\"indent\": six},\n}";
    let err = parse_manifest_named("app/rut.jsonc", text).unwrap_err();
    assert_eq!(err.to_string(), "app/rut.jsonc:3:23: expected value");
    let err = parse_manifest(text).unwrap_err();
    assert_eq!(err.to_string(), "3:23: expected value");
    // value laws stay path-targeted and gain the file path when named
    let bad = r#"{"deps": {"gen": {"path": "..", "feats": "x"}}}"#;
    let err = parse_manifest_named("app/rut.jsonc", bad).unwrap_err();
    assert_eq!(
        err.to_string(),
        "app/rut.jsonc: deps.gen: unknown key 'feats'"
    );
    assert_eq!(
        parse_manifest(bad).unwrap_err().to_string(),
        "deps.gen: unknown key 'feats'"
    );
    // unterminated strings and comments are located
    let err = parse_manifest("{\n  \"name\": \"x").unwrap_err();
    assert_eq!(err.to_string(), "2:11: unterminated string");
    let err = parse_manifest("{\n  /* never closed\n}").unwrap_err();
    assert_eq!(err.to_string(), "2:3: unterminated block comment");
}

#[test]
fn named_lock_diagnostics_carry_path_location_or_prefix() {
    let text = "{\n  \"format\": \"rutlock\",\n  \"format_version\": six\n}";
    let err = parse_lock_named("app/rut.lock", text).unwrap_err();
    assert_eq!(err.to_string(), "app/rut.lock:3:21: expected value");
    let err = parse_lock(text).unwrap_err();
    assert_eq!(err.to_string(), "3:21: expected value");
    // value laws keep their path targeting under the named prefix
    let bad = r#"{"format": "rutlock", "format_version": 2, "deps": [{"pkg": "p"}]}"#;
    let err = parse_lock_named("app/rut.lock", bad).unwrap_err();
    assert_eq!(err.to_string(), "app/rut.lock: deps[0]: missing 'url'");
    assert_eq!(
        parse_lock(bad).unwrap_err().to_string(),
        "deps[0]: missing 'url'"
    );
}

// ---- rewrite over the located tree: comments survive; duplicates refuse ----

const REWRITE_MANIFEST: &str = r#"{
  // ink — the logger package
  "name": "ink",
  "registry": "https://registry.example",
  "deps": {
    // the embedded dep
    "logger": {
      "path": "../logger",
    },
    "widget": { "url": "https://cdn.example/widget.zip" }
  },
  // an untouched table with its trailing comma
  "style": { "indent": "2", },
}"#;

#[test]
fn rewrite_preserves_comments_trailing_commas_and_removes_registry() {
    let mut idents = BTreeMap::new();
    idents.insert(
        "logger".to_string(),
        "deps/logger@a1b2c3d4e5f60718".to_string(),
    );
    idents.insert(
        "widget".to_string(),
        "deps/widget@b1b2c3d4e5f60718".to_string(),
    );
    let out = rewrite_for_zip(REWRITE_MANIFEST, &idents, &[]).unwrap();
    assert!(out.contains("// ink — the logger package"), "{out}");
    assert!(out.contains("// the embedded dep"), "{out}");
    assert!(
        out.contains("// an untouched table with its trailing comma"),
        "{out}"
    );
    assert!(out.contains(r#""style": { "indent": "2", }"#), "{out}");
    assert!(!out.contains("\"registry\""), "{out}");
    assert!(!out.contains("registry.example"), "{out}");
    assert!(!out.contains("widget.zip"), "{out}");
    assert!(
        out.contains(r#""path": "deps/logger@a1b2c3d4e5f60718""#),
        "{out}"
    );
    assert!(
        out.contains(r#""path": "deps/widget@b1b2c3d4e5f60718""#),
        "{out}"
    );
    // the output re-parses under the one grammar and keeps the survival laws
    let parsed = parse_manifest(&out).unwrap();
    assert_eq!(parsed.name.as_deref(), Some("ink"));
    assert_eq!(parsed.deps.len(), 2);
    // a second rewrite is a fixed point on the already-rewritten manifest
    let again = rewrite_for_zip(&out, &idents, &[]).unwrap();
    assert_eq!(again, out);
}

#[test]
fn rewrite_refuses_duplicate_manifest_keys_before_editing() {
    let text = r#"{
  "name": "app",
  "deps": {
    "corelib": { "path": "a" },
    "corelib": { "path": "b" }
  }
}"#;
    let mut idents = BTreeMap::new();
    idents.insert(
        "corelib".to_string(),
        "deps/corelib@0123456789abcdef".to_string(),
    );
    let err = rewrite_for_zip(text, &idents, &[]).unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("rut.jsonc:5:5: duplicate key `corelib` in deps"),
        "{msg}"
    );
    assert!(
        !msg.contains("does not spell"),
        "the duplicate must refuse in the grammar, not the row check: {msg}"
    );
}

// ---- the one package-name law ----

#[test]
fn check_pkg_name_is_the_shared_name_law() {
    for ok in ["app", "app_1", "A0"] {
        check_pkg_name(ok).expect("a legal package name");
    }
    let err = check_pkg_name("my-app").unwrap_err();
    assert_eq!(
        err.to_string(),
        "`my-app` is not a legal package name — [a-zA-Z0-9_]+, non-empty"
    );
    let err = check_pkg_name("").unwrap_err();
    assert_eq!(
        err.to_string(),
        "`` is not a legal package name — [a-zA-Z0-9_]+, non-empty"
    );
    let err = check_pkg_name("builtin").unwrap_err();
    assert_eq!(
        err.to_string(),
        "`builtin` is reserved — it names the language's engine package; choose another package name"
    );
    // the manifest parses through the same home
    let err = parse_manifest(r#"{"name": "builtin"}"#).unwrap_err();
    assert_eq!(
        err.to_string(),
        "`builtin` is reserved — it names the language's engine package; choose another package name"
    );
}
