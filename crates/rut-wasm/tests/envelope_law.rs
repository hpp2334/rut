//! The pinned wasm-bindgen envelope law: exact key sets, compile
//! diagnostics/ast/dump/error, manifest lane, root-provider rejection,
//! capability grants/invalidation, mount_package envelopes.

mod common;

use common::top_level_keys;
use rut_wasm::RutEngine;

const HELLO: &str = r#"
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("case");
    log.info("hello");
}
"#;

const INK_JSON_SRC: &str = r#"
import { Logger } from "ink";
import { decode_json } from "json";
offer function main() -> nil {
    let log = Logger::new("envelope");
    let (n, e) = decode_json::<int64>("42");
    if (e == nil) {
        let v = n!; log.info(f"n={v}");
    }
}
"#;

fn has_key_set(keys: &[String], want: &[&str]) -> bool {
    keys.len() == want.len() && want.iter().all(|w| keys.iter().any(|k| k == w))
}

#[test]
fn compile_result_has_exact_keys_and_fields() {
    let engine = RutEngine::new();
    let json = engine.compile(HELLO);
    let keys = top_level_keys(&json);
    assert!(
        has_key_set(&keys, &["diags", "ast", "dump", "runnable", "error"]),
        "keys={keys:?} json={json}"
    );
    assert!(json.contains("\"diags\":[],"), "{json}");
    assert!(json.contains("\"runnable\":true"), "{json}");
    assert!(json.contains("\"error\":null"), "{json}");
    assert!(!json.contains("\"irDump\""), "{json}");
    assert!(
        !json.contains("\"ast\":null"),
        "ast key present with tree: {json}"
    );
    assert!(
        json.contains("\"dump\":\"wasm:"),
        "dump is the structured wasm summary: {json}"
    );

    let run = engine.run(0, 0);
    let run_keys = top_level_keys(&run);
    assert!(
        has_key_set(
            &run_keys,
            &[
                "lines",
                "trap",
                "err",
                "fuelUsed",
                "heapBytes",
                "pending",
                "nextDeadline"
            ]
        ),
        "run keys={run_keys:?} json={run}"
    );
    for legacy in ["\"output\"", "\"parked\"", "\"nextDeadline\":null}"] {
        let _ = legacy;
    }
    assert!(!run.contains("\"output\""), "{run}");
    assert!(!run.contains("\"parked\""), "{run}");
    assert!(!run.contains("\"dropFrame\""), "{run}");
}

#[test]
fn default_manifest_declares_the_offered_lib_names() {
    let engine = RutEngine::new();
    let json = engine.compile(INK_JSON_SRC);
    assert!(json.contains("\"diags\":[],"), "{json}");
    assert!(json.contains("\"runnable\":true"), "{json}");
}

#[test]
fn manifest_lane_d5_outside_declaration_and_parse_refusal() {
    let engine = RutEngine::new();
    let env = engine.compile_manifest(
        INK_JSON_SRC,
        r#"{"name": "main", "deps": {"ink": {"path": "../ink"}}}"#,
    );
    assert!(env.contains("cannot resolve `json`"), "{env}");
    assert!(env.contains("offered by the host"), "{env}");
    assert!(env.contains("\"runnable\":false"), "{env}");

    let env = engine.compile_manifest(HELLO, r#"{"name": "main", "#);
    assert!(env.contains("\"runnable\":false"), "{env}");
    assert!(env.contains("\"ast\":null"), "{env}");
    assert!(env.contains("\"error\":"), "{env}");
    assert!(env.contains("does not parse"), "{env}");
    assert!(env.contains("\"start\":0,\"end\":0"), "{env}");
    assert!(env.contains("\"file\":\"\""), "{env}");
    assert!(env.contains("\"kind\":\"error\""), "{env}");
    assert!(env.contains("\"message\":"), "{env}");
    assert!(!env.contains("\"msg\":"), "{env}");
}

#[test]
fn root_manifest_provider_rows_are_rejected_span_zero() {
    let engine = RutEngine::new();
    let man = r#"{"name":"main","host":{"providers":[{"kind":"web-wasm","target":"wasm32-unknown-unknown","artifact":"host/web-wasm/x.wasm","abi":1}]}}"#;
    let env = engine.compile_manifest(HELLO, man);
    assert!(env.contains("\"runnable\":false"), "{env}");
    assert!(env.contains("\"error\":\""), "{env}");
    assert!(env.contains("host.providers"), "{env}");
    assert!(env.contains("\"start\":0,\"end\":0"), "{env}");
    assert!(env.contains("\"kind\":\"error\""), "{env}");
}

#[test]
fn capability_grants_validate_deny_invalidate_and_recompile() {
    let engine = RutEngine::new();
    let json = engine.compile(HELLO);
    assert!(json.contains("\"runnable\":true"), "{json}");

    let keys = top_level_keys(&engine.set_capabilities("not json"));
    assert!(has_key_set(&keys, &["ok", "error"]), "{keys:?}");
    assert!(engine.set_capabilities("not json").contains("\"ok\":false"));

    let unknown = engine.set_capabilities("[\"browser:nope\"]");
    assert!(unknown.contains("\"ok\":false"), "{unknown}");
    assert!(unknown.contains("unknown capability"), "{unknown}");

    let not_browser = engine.set_capabilities("[\"wasi:cli\"]");
    assert!(not_browser.contains("\"ok\":false"), "{not_browser}");
    assert!(
        not_browser.contains("not a browser capability"),
        "{not_browser}"
    );

    let denied = engine.set_capabilities("[]");
    assert!(denied.contains("\"ok\":true"), "{denied}");
    assert!(denied.contains("\"error\":null"), "{denied}");
    // set_capabilities invalidates the compiled state
    let not_runnable = engine.run(0, 0);
    assert!(
        not_runnable.contains("\"trap\":\"NotRunnable\""),
        "{not_runnable}"
    );
    assert!(not_runnable.contains("\"lines\":[]"), "{not_runnable}");
    assert!(
        not_runnable.contains("\"fuelUsed\":\"0\""),
        "{not_runnable}"
    );
    assert!(not_runnable.contains("\"pending\":false"), "{not_runnable}");
    assert!(
        not_runnable.contains("\"nextDeadline\":null"),
        "{not_runnable}"
    );

    // next compile validates under the new grants and reports the denial
    let failed = engine.compile(HELLO);
    assert!(failed.contains("\"runnable\":false"), "{failed}");
    assert!(failed.contains("\"error\":\""), "{failed}");
    assert!(failed.contains("denied by policy"), "{failed}");
    assert!(failed.contains("\"start\":0,\"end\":0"), "{failed}");

    let restored = engine.set_capabilities("[\"browser:console\",\"browser:fetch\"]");
    assert!(restored.contains("\"ok\":true"), "{restored}");
    let ok = engine.compile(HELLO);
    assert!(ok.contains("\"runnable\":true"), "{ok}");
}

#[test]
fn mount_package_invalid_and_idempotent_source_zip() {
    let engine = RutEngine::new();
    let bad = engine.mount_package(b"not a zip");
    let keys = top_level_keys(&bad);
    assert!(
        has_key_set(&keys, &["ok", "package", "spec", "error"]),
        "{keys:?} {bad}"
    );
    assert!(bad.contains("\"ok\":false"), "{bad}");
    assert!(bad.contains("\"package\":null"), "{bad}");
    assert!(bad.contains("\"spec\":null"), "{bad}");
    assert!(bad.contains("\"error\":\""), "{bad}");

    let zip = rut_testkit::package_zip("flow");
    let first = engine.mount_package(&zip);
    assert!(first.contains("\"ok\":true"), "{first}");
    assert!(first.contains("\"package\":\"flow\""), "{first}");
    assert!(first.contains("\"error\":null"), "{first}");
    assert_eq!(first.matches("\"spec\":\"").count(), 1, "{first}");
    let again = engine.mount_package(&zip);
    assert!(again.contains("\"ok\":true"), "{again}");
    assert!(again.contains("\"package\":\"flow\""), "{again}");
    // mounting the same exact (name, Spec) is idempotent
    assert_eq!(first, again);

    // success invalidates compiled state
    let json = engine.compile(HELLO);
    assert!(json.contains("\"runnable\":true"), "{json}");
    let _ = engine.mount_package(&zip);
    let after = engine.run(0, 0);
    assert!(after.contains("\"trap\":\"NotRunnable\""), "{after}");
}
