//! The manifest location contract: a manifest read from a path names
//! that path; syntax and duplicate-key refusals carry the path plus
//! 1-based line and 1-based column over the original bytes (comments,
//! trailing commas, and CRLF included); value laws stay path-targeted
//! naming the offending key; JSONC comments and trailing commas parse.

use rut_driver::{parse_manifest, parse_manifest_named};

const PATH: &str = "app/rut.jsonc";

#[test]
fn malformed_json_names_the_manifest_path_line_and_column() {
    // a missing object closer reports the EOF location over the
    // original text
    let missing_nested_close = "{\n  \"name\": \"app\",\n  \"deps\": {\n";
    let err = parse_manifest_named(PATH, missing_nested_close).unwrap_err();
    assert_eq!(err.path.as_deref(), Some(PATH));
    assert_eq!(err.line, Some(4));
    assert_eq!(err.column, Some(1));
    assert_eq!(
        err.to_string(),
        "app/rut.jsonc:4:1: EOF while parsing an object"
    );

    let missing_root_close = "{\n  \"name\": \"app\"\n";
    let err = parse_manifest_named(PATH, missing_root_close).unwrap_err();
    assert_eq!(err.path.as_deref(), Some(PATH));
    assert_eq!(err.line, Some(3));
    assert_eq!(err.column, Some(1));
    assert_eq!(
        err.to_string(),
        "app/rut.jsonc:3:1: EOF while parsing an object"
    );

    // the unnamed in-memory door keeps its pure-text contract: no
    // path, located line:column only
    let err = parse_manifest(missing_root_close).unwrap_err();
    assert_eq!(err.path, None);
    assert_eq!(err.to_string(), "3:1: EOF while parsing an object");
}

#[test]
fn unknown_key_names_the_manifest_path_and_the_offending_key() {
    let text = "{\n  \"name\": \"app\",\n  \"whatever\": true\n}\n";
    let err = parse_manifest_named(PATH, text).unwrap_err();
    assert_eq!(err.path.as_deref(), Some(PATH));
    assert_eq!(
        err.to_string(),
        "app/rut.jsonc: manifest: unknown key 'whatever'"
    );
    let err = parse_manifest(text).unwrap_err();
    assert_eq!(err.to_string(), "manifest: unknown key 'whatever'");

    // a nested key keeps its path-targeted key path under the file path
    let bad = r#"{"deps": {"gen": {"path": "..", "feats": "x"}}}"#;
    let err = parse_manifest_named(PATH, bad).unwrap_err();
    assert_eq!(err.path.as_deref(), Some(PATH));
    assert_eq!(
        err.to_string(),
        "app/rut.jsonc: deps.gen: unknown key 'feats'"
    );
}

#[test]
fn wrong_value_type_names_the_manifest_path_and_the_key() {
    let text = "{\n  \"name\": 3,\n  \"style\": \"indent=2\"\n}\n";
    let err = parse_manifest_named(PATH, text).unwrap_err();
    assert_eq!(err.path.as_deref(), Some(PATH));
    assert_eq!(
        err.to_string(),
        "app/rut.jsonc: name: expected a string, found 3"
    );

    let text = "{\"style\": \"indent=2\"}";
    let err = parse_manifest_named(PATH, text).unwrap_err();
    assert_eq!(err.path.as_deref(), Some(PATH));
    assert_eq!(
        err.to_string(),
        "app/rut.jsonc: style: expected an object, found \"indent=2\""
    );

    let err = parse_manifest(r#"{"name": 3}"#).unwrap_err();
    assert_eq!(err.to_string(), "name: expected a string, found 3");
}

#[test]
fn jsonc_comments_and_trailing_commas_parse_under_the_named_door() {
    let text = "// header prose\n{\n  /* block */\n  \"name\": \"app\", // inline\n  \"deps\": {\n    \"core\": { \"path\": \"../core\", },\n  },\n  \"style\": { \"indent\": \"2\", },\n}\n";
    let m = parse_manifest_named(PATH, text).expect("JSONC manifest parses");
    assert_eq!(m.name.as_deref(), Some("app"));
    assert_eq!(m.deps["core"].path(), Some("../core"));
    assert_eq!(m.style.get("indent").map(String::as_str), Some("2"));
}

#[test]
fn crlf_text_reports_the_original_line_and_column() {
    let text = "{\r\n  \"name\": \"app\",\r\n  \"style\": {\"indent\": six},\r\n}\r\n";
    let err = parse_manifest_named(PATH, text).unwrap_err();
    assert_eq!(err.path.as_deref(), Some(PATH));
    assert_eq!(err.line, Some(3));
    assert_eq!(err.column, Some(23));
    assert_eq!(err.to_string(), "app/rut.jsonc:3:23: expected value");

    // CRLF comments and trailing commas parse with the same bytes
    let text =
        "{\r\n  // header\r\n  \"name\": \"app\",\r\n  \"style\": {\"indent\": \"2\",},\r\n}\r\n";
    let m = parse_manifest_named(PATH, text).expect("CRLF JSONC parses");
    assert_eq!(m.name.as_deref(), Some("app"));
    assert_eq!(m.style.get("indent").map(String::as_str), Some("2"));
}
