//! The manifest renderer's law: canonical strict JSON in the fixed key
//! order, absent keys omitted, every map in sorted order, JSON escaping.

use rut_driver::bundle::{parse_manifest, render_manifest, Manifest};

#[test]
fn lib_manifest_renders_with_an_empty_descriptor() {
    let m = Manifest::lib("app", &["util"]);
    assert_eq!(render_manifest(&m), r#"{"name":"app","deps":{"util":{}}}"#);
}

#[test]
fn a_parsed_manifest_round_trips_to_its_canonical_text() {
    let m = parse_manifest(r#"{"name": "app", "deps": {"util": {"path": "dep/util"}}}"#)
        .expect("a legal manifest");
    assert_eq!(
        render_manifest(&m),
        r#"{"name":"app","deps":{"util":{"path":"dep/util"}}}"#
    );
}

#[test]
fn a_path_holding_a_quote_escapes() {
    let m = parse_manifest(r#"{"name": "app", "deps": {"util": {"path": "dep/\"util\""}}}"#)
        .expect("a legal manifest");
    assert_eq!(
        render_manifest(&m),
        r#"{"name":"app","deps":{"util":{"path":"dep/\"util\""}}}"#
    );
}

#[test]
fn keys_render_in_order_and_absent_keys_are_omitted() {
    let m = parse_manifest(
        r#"{
            "registry": "https://example.com",
            "style": {"indent": "two"},
            "builtin": {"reflect": true},
            "dev-deps": {"dev": {"path": "dep/dev"}},
            "version": "1.2.3",
            "name": "app",
            "deps": {"util": {"url": "https://example.com/util.zip"}}
        }"#,
    )
    .expect("a legal manifest");
    assert_eq!(
        render_manifest(&m),
        r#"{"name":"app","version":"1.2.3","registry":"https://example.com","deps":{"util":{"url":"https://example.com/util.zip"}},"dev-deps":{"dev":{"path":"dep/dev"}},"style":{"indent":"two"},"builtin":{"reflect":true}}"#
    );
    let empty = Manifest::default();
    assert_eq!(render_manifest(&empty), "{}");
}
