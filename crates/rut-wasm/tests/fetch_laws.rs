#![cfg(not(target_arch = "wasm32"))]
//! Browser pending-fetch continuation laws through the public `RutEngine`
//! face: the embedded `http` package awaits a pending `browser:fetch`
//! continuation, resumes after the capability host completes the fetch,
//! maps failed/cancelled fetches to status 0 plus error text, and cancels
//! live fetch ids on abandon/drop/session teardown.

mod common;

use common::{top_level_keys, MockCapabilityHost};
use rut_wasm::RutEngine;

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

const HTTP_PROBE: &str = r#"
import { decode_utf8_lossy, launch_future } from "builtin";
import { HttpClient } from "http";
import { Logger } from "ink";

async function probe(log: Logger, url: string) -> nil {
    let client = HttpClient::new();
    let (resp, err) = await client.get(url).build().send();
    if (err != nil) {
        let why: string = err!.reason;
        log.info(f"send-err={why}");
        return;
    }
    let status = resp!.status();
    let body = await resp!.body();
    log.info(f"status={status}");
    let v = decode_utf8_lossy(body); log.info(f"body={v}");
}

offer function main() -> nil {
    let log = Logger::new("http");
    launch_future(probe(log, "https://example.invalid/data"));
}
"#;

const RAW_HTTP_SEND: &str = r#"
import { encode_utf8, launch_future } from "builtin";
import { http_err, http_send, http_status } from "http";
import { Logger } from "ink";

async function probe(log: Logger, url: string) -> nil {
    let r = await http_send(opaque(nil), "GET", url, "", encode_utf8(""));
    let status = http_status(r);
    let reason = http_err(r);
    log.info(f"status={status}");
    if (reason == nil) {
        log.info("err=nil");
    } else {
        let why: string = reason!;
        log.info(f"err={why}");
    }
}

offer function main() -> nil {
    let log = Logger::new("raw");
    launch_future(probe(log, "https://example.invalid/raw"));
}
"#;

fn start_pending(mock: &MockCapabilityHost, src: &str) -> (RutEngine, String) {
    let engine = RutEngine::with_capability_host(mock.clone());
    let compiled = engine.compile(src);
    assert!(
        compiled.contains("\"runnable\":true"),
        "program compiles with the embedded http package: {compiled}"
    );
    let run = engine.run(0, 0);
    (engine, run)
}

#[test]
fn pending_http_fetch_resumes_and_settles_through_the_embedded_package() {
    let mock = MockCapabilityHost::new();
    mock.set_response(201, b"created-body");
    let (engine, first) = start_pending(&mock, HTTP_PROBE);

    // First run parks on the pending browser fetch: wakeable Blocked,
    // no deadline, no hang/trap/unwakeable, exactly one live fetch id.
    assert_eq!(field(&first, "pending"), "true", "{first}");
    assert_eq!(field(&first, "trap"), "null", "{first}");
    assert_eq!(field(&first, "err"), "null", "{first}");
    assert_eq!(field(&first, "nextDeadline"), "null", "{first}");
    assert!(lines_of(&first).is_empty(), "{first}");
    assert_eq!(mock.active_fetches(), 1, "the pending fetch id is live");

    // Completing the host fetch and resuming re-invokes the stored
    // continuation through wasmi's poll_async; the response and body land.
    mock.complete_pending();
    let settled = engine.resume();
    assert_eq!(field(&settled, "pending"), "false", "{settled}");
    assert_eq!(field(&settled, "trap"), "null", "{settled}");
    assert_eq!(field(&settled, "err"), "null", "{settled}");
    assert_eq!(
        lines_of(&settled),
        vec!["status=201".to_string(), "body=created-body".to_string()],
        "the guest receives the completed response through http"
    );
    assert_eq!(
        mock.active_fetches(),
        0,
        "the terminal fetch_take consumes the fetch id"
    );
}

#[test]
fn failed_fetch_maps_to_status_zero_and_error_text() {
    let mock = MockCapabilityHost::new();
    let (engine, first) = start_pending(&mock, RAW_HTTP_SEND);
    assert_eq!(field(&first, "pending"), "true", "{first}");
    assert_eq!(mock.active_fetches(), 1);

    mock.fail_pending("upstream exploded");
    let settled = engine.resume();
    assert_eq!(field(&settled, "pending"), "false", "{settled}");
    assert_eq!(field(&settled, "trap"), "null", "{settled}");
    assert_eq!(
        lines_of(&settled),
        vec!["status=0".to_string(), "err=upstream exploded".to_string()],
        "a failed fetch maps to status 0 plus the error text"
    );
    assert_eq!(mock.active_fetches(), 0);
}

#[test]
fn cancelled_fetch_maps_to_status_zero_and_fetch_cancelled_text() {
    let mock = MockCapabilityHost::new();
    let (engine, first) = start_pending(&mock, RAW_HTTP_SEND);
    assert_eq!(field(&first, "pending"), "true", "{first}");
    assert_eq!(mock.active_fetches(), 1);

    mock.cancel_pending();
    let settled = engine.resume();
    assert_eq!(field(&settled, "pending"), "false", "{settled}");
    assert_eq!(field(&settled, "trap"), "null", "{settled}");
    assert_eq!(
        lines_of(&settled),
        vec!["status=0".to_string(), "err=fetch cancelled".to_string()],
        "a cancelled fetch maps to status 0 plus `fetch cancelled`"
    );
    assert_eq!(
        mock.active_fetches(),
        0,
        "the terminal fetch_take consumes the cancelled fetch id"
    );
}

#[test]
fn abandon_cancels_pending_fetch_and_resets_capabilities() {
    let mock = MockCapabilityHost::new();
    let (engine, first) = start_pending(&mock, HTTP_PROBE);
    assert_eq!(field(&first, "pending"), "true", "{first}");
    assert_eq!(mock.active_fetches(), 1);

    let abandoned = engine.abandon();
    let keys = top_level_keys(&abandoned);
    assert!(
        keys.len() == 2 && keys.iter().any(|k| k == "ok") && keys.iter().any(|k| k == "trap"),
        "{abandoned}"
    );
    assert_eq!(field(&abandoned, "ok"), "true", "{abandoned}");
    assert_eq!(field(&abandoned, "trap"), "null", "{abandoned}");
    assert_eq!(
        mock.active_fetches(),
        0,
        "abandon cancels the provider future and resets fetch ids"
    );
    assert_eq!(
        mock.cancelled_ids(),
        vec![1],
        "provider cancel_async reached CapabilityHost::fetch_cancel"
    );
    assert!(
        mock.reset_calls() >= 1,
        "abandon runs the capability reset hook"
    );

    let idle = engine.resume();
    assert_eq!(field(&idle, "pending"), "false", "{idle}");
    assert_eq!(field(&idle, "trap"), "null", "{idle}");
    assert!(lines_of(&idle).is_empty(), "{idle}");
}

#[test]
fn drop_cancels_pending_fetch_through_capability_reset() {
    let mock = MockCapabilityHost::new();
    let (engine, first) = start_pending(&mock, HTTP_PROBE);
    assert_eq!(field(&first, "pending"), "true", "{first}");
    assert_eq!(mock.active_fetches(), 1);

    drop(engine);
    assert_eq!(
        mock.active_fetches(),
        0,
        "dropping the engine cancels its pending fetch ids"
    );
    assert!(
        mock.reset_calls() >= 1,
        "dropping the engine runs the capability reset hook"
    );
}

#[test]
fn session_teardown_by_compile_cancels_pending_fetch() {
    let mock = MockCapabilityHost::new();
    let (engine, first) = start_pending(&mock, HTTP_PROBE);
    assert_eq!(field(&first, "pending"), "true", "{first}");
    assert_eq!(mock.active_fetches(), 1);

    let recompiled = engine.compile(HTTP_PROBE);
    assert!(recompiled.contains("\"runnable\":true"), "{recompiled}");
    assert_eq!(
        mock.active_fetches(),
        0,
        "replacing the session cancels the pending fetch"
    );
    assert_eq!(
        mock.cancelled_ids(),
        vec![1],
        "session teardown cancelled the mapped fetch id"
    );
}
