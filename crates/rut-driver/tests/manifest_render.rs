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

#[test]
fn host_providers_render_canonically_in_declaration_order() {
    let m = parse_manifest(
        r#"{
            "host": {
                "providers": [
                    { "kind": "native", "target": "x86_64-unknown-linux-gnu",
                      "artifact": "host/native/x86_64-unknown-linux-gnu/libp.so", "abi": 1 },
                    { "kind": "wasi", "target": "wasm32-wasip1",
                      "artifact": "host/wasi/wasm32-wasip1/p.wasm", "abi": 1,
                      "imports": ["wasi:stdio", "wasi:clocks"] }
                ]
            },
            "name": "pkg"
        }"#,
    )
    .expect("provider manifest parses");
    assert_eq!(
        render_manifest(&m),
        r#"{"name":"pkg","host":{"providers":[{"kind":"native","target":"x86_64-unknown-linux-gnu","artifact":"host/native/x86_64-unknown-linux-gnu/libp.so","abi":1},{"kind":"wasi","target":"wasm32-wasip1","artifact":"host/wasi/wasm32-wasip1/p.wasm","abi":1,"imports":["wasi:stdio","wasi:clocks"]}]}}"#
    );
    let round = parse_manifest(&render_manifest(&m)).expect("rendered canonical text parses");
    assert_eq!(round, m);
}
