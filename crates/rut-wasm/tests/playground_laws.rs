#![cfg(not(target_arch = "wasm32"))]
//! The playground's browser engine laws on the native rlib:
//! compile+run, line capture, terminal fuel trap + fresh reset, timer
//! pending/resume, abandon, resume idle/unchanged, err-channel decoding,
//! and mock capability hosts.

mod common;

use std::time::Duration;

use common::{top_level_keys, MockCapabilityHost};
use rut_wasm::{HeadlessCapabilityHost, RutEngine};

const HELLO: &str = r#"
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("case");
    log.info("hello");
}
"#;

const FUEL_LOOP: &str = r#"
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("fuel");
    let i = 0;
    while (i < 100000) {
        i += 1;
    }
    log.info(f"done {i}");
}
"#;

const TIMER: &str = r#"
import { launch_future, sleep } from "builtin";
import { Logger } from "ink";

async function countdown(log: Logger) {
    log.info("start");
    await sleep(200);
    log.info("after");
}

offer function main() {
    let log = Logger::new("timer");
    launch_future(countdown(log));
}
"#;

const SOFT_FAIL: &str = r#"
offer function main() -> (?string, string) {
    return (nil, "boom");
}
"#;

const SOFT_OK: &str = r#"
offer function main() -> (?string, string) {
    return ("the value", "");
}
"#;

const SOFT_PANIC: &str = r#"
import { panic } from "builtin";
offer function main() -> (?string, string) {
    panic("wiring drift");
    return (nil, "");
}
"#;

fn lines_of(json: &str) -> Vec<String> {
    let key = "\"lines\":[";
    let start = json.find(key).expect("lines key") + key.len();
    let end = json[start..].find(']').expect("lines close") + start;
    let body = &json[start..end];
    if body.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(q) = rest.find('"') {
        rest = &rest[q + 1..];
        let mut s = String::new();
        let mut chars = rest.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                if let Some(esc) = chars.next() {
                    s.push(match esc {
                        'n' => '\n',
                        'r' => '\r',
                        't' => '\t',
                        '"' => '"',
                        '\\' => '\\',
                        other => other,
                    });
                }
            } else if c == '"' {
                break;
            } else {
                s.push(c);
            }
        }
        out.push(s);
        let used: usize = rest.find('"').unwrap_or(0);
        rest = &rest[used + 1..];
    }
    out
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

#[test]
fn hello_run_captures_output_lines_and_typed_result() {
    let engine = RutEngine::new();
    let json = engine.compile(HELLO);
    assert!(json.contains("\"runnable\":true"), "{json}");
    let run = engine.run(0, 4 * 1024 * 1024);
    assert_eq!(lines_of(&run), vec!["hello".to_string()], "{run}");
    assert_eq!(field(&run, "trap"), "null", "{run}");
    assert_eq!(field(&run, "err"), "null", "{run}");
    assert_eq!(field(&run, "pending"), "false", "{run}");
    assert_eq!(field(&run, "nextDeadline"), "null", "{run}");
    assert!(field(&run, "fuelUsed").parse::<u64>().unwrap() > 0, "{run}");
    assert!(field(&run, "heapBytes").parse::<u64>().is_ok(), "{run}");
}

#[test]
fn fuel_trap_is_terminal_and_fresh_run_resets() {
    let engine = RutEngine::new();
    assert!(engine.compile(FUEL_LOOP).contains("\"runnable\":true"));
    let trapped = engine.run(5, 0);
    assert_eq!(field(&trapped, "trap"), "OutOfFuel", "{trapped}");
    assert_eq!(field(&trapped, "pending"), "false", "{trapped}");
    assert!(field(&trapped, "fuelUsed").parse::<u64>().unwrap() > 0);
    // resume after trap returns last envelope unchanged (no refuel)
    let resumed = engine.resume();
    assert_eq!(resumed, trapped);

    // a fresh run starts with a new budget and resets the fuel counter
    let fresh = engine.run(0, 0);
    assert_eq!(field(&fresh, "trap"), "null", "{fresh}");
    assert_eq!(lines_of(&fresh), vec!["done 100000".to_string()], "{fresh}");
    let used: u64 = field(&fresh, "fuelUsed").parse().unwrap();
    assert!(used > 100_000, "fresh run counts from zero: {fresh}");
}

#[test]
fn timer_session_parks_pending_and_resume_completes() {
    let engine = RutEngine::new();
    let json = engine.compile(TIMER);
    assert!(json.contains("\"runnable\":true"), "{json}");
    let first = engine.run(0, 0);
    assert_eq!(field(&first, "pending"), "true", "{first}");
    assert_eq!(field(&first, "trap"), "null", "{first}");
    let dl: u64 = field(&first, "nextDeadline")
        .parse()
        .expect("deadline epoch");
    assert!(dl > 0, "{first}");
    assert_eq!(lines_of(&first), vec!["start".to_string()], "{first}");

    // wait past the timer deadline, then resume until idle
    std::thread::sleep(Duration::from_millis(230));
    let mut res = engine.resume();
    for _ in 0..20 {
        if field(&res, "pending") != "true" {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
        res = engine.resume();
    }
    assert_eq!(field(&res, "pending"), "false", "{res}");
    assert_eq!(field(&res, "trap"), "null", "{res}");
    assert_eq!(
        lines_of(&res),
        vec!["start".to_string(), "after".to_string()],
        "{res}"
    );
    // completed session: resume returns the last envelope unchanged
    let again = engine.resume();
    assert_eq!(again, res);
}

#[test]
fn abandon_cancels_pending_session_and_next_resume_is_idle() {
    let engine = RutEngine::new();
    assert!(engine.compile(TIMER).contains("\"runnable\":true"));
    let running = engine.run(0, 0);
    assert_eq!(field(&running, "pending"), "true", "{running}");

    let abandoned = engine.abandon();
    let keys = top_level_keys(&abandoned);
    assert!(
        keys.len() == 2 && keys.iter().any(|k| k == "ok") && keys.iter().any(|k| k == "trap"),
        "{abandoned}"
    );
    assert_eq!(field(&abandoned, "ok"), "true", "{abandoned}");
    assert_eq!(field(&abandoned, "trap"), "null", "{abandoned}");

    let idle = engine.resume();
    assert_eq!(lines_of(&idle), Vec::<String>::new(), "{idle}");
    assert_eq!(field(&idle, "trap"), "null", "{idle}");
    assert_eq!(field(&idle, "pending"), "false", "{idle}");
    assert_eq!(field(&idle, "fuelUsed"), "0", "{idle}");
    assert_eq!(field(&idle, "heapBytes"), "0", "{idle}");
    assert_eq!(field(&idle, "nextDeadline"), "null", "{idle}");
}

#[test]
fn resume_without_a_session_is_the_idle_envelope() {
    let engine = RutEngine::new();
    let idle = engine.resume();
    assert_eq!(lines_of(&idle), Vec::<String>::new(), "{idle}");
    assert_eq!(field(&idle, "trap"), "null", "{idle}");
    assert_eq!(field(&idle, "err"), "null", "{idle}");
    assert_eq!(field(&idle, "fuelUsed"), "0", "{idle}");
    assert_eq!(field(&idle, "heapBytes"), "0", "{idle}");
    assert_eq!(field(&idle, "pending"), "false", "{idle}");
    assert_eq!(field(&idle, "nextDeadline"), "null", "{idle}");

    let not_runnable = engine.run(10, 10);
    assert_eq!(
        field(&not_runnable, "trap"),
        "NotRunnable",
        "{not_runnable}"
    );
    assert_eq!(field(&not_runnable, "err"), "null", "{not_runnable}");
    assert_eq!(field(&not_runnable, "fuelUsed"), "0", "{not_runnable}");
    assert_eq!(field(&not_runnable, "pending"), "false", "{not_runnable}");
}

#[test]
fn err_channel_is_distinct_from_trap() {
    let engine = RutEngine::new();
    assert!(engine.compile(SOFT_FAIL).contains("\"runnable\":true"));
    let run = engine.run(0, 0);
    assert_eq!(field(&run, "trap"), "null", "{run}");
    assert_eq!(field(&run, "err"), "boom", "{run}");

    assert!(engine.compile(SOFT_OK).contains("\"runnable\":true"));
    let run = engine.run(0, 0);
    assert_eq!(field(&run, "trap"), "null", "{run}");
    assert_eq!(field(&run, "err"), "null", "{run}");

    assert!(engine.compile(SOFT_PANIC).contains("\"runnable\":true"));
    let run = engine.run(0, 0);
    assert_ne!(field(&run, "trap"), "null", "{run}");
    assert_eq!(field(&run, "err"), "null", "{run}");
}

#[test]
fn headless_is_the_default_and_denies_fetch() {
    let host = HeadlessCapabilityHost;
    use rut_host::CapabilityHost;
    assert_eq!(
        host.fetch_start("GET", "https://example.invalid/", &[], &[]),
        rut_abi::capabilities::FETCH_ERR_DENIED
    );
    assert_eq!(host.fetch_status(1), -1);
    assert_eq!(host.fetch_result_len(1), -1);
    let mut out = [0u8; 4];
    assert_eq!(host.fetch_take(1, &mut out).0, -1);
    host.fetch_cancel(1);
    host.reset();
}

#[test]
fn mock_capability_host_is_usable_through_with_capability_host() {
    let mock = MockCapabilityHost::new();
    let engine = RutEngine::with_capability_host(mock.clone());
    let zip = rut_native::pack_dir(&rut_testkit::fixture_package_dir("console_fixture"))
        .expect("pack console_fixture");
    let mounted = engine.mount_package(&zip);
    assert!(mounted.contains("\"ok\":true"), "{mounted}");
    let src = r#"
import { probe_fetch } from "console_fixture";
import { Logger } from "ink";
offer function main() {
    let log = Logger::new("probe");
    let id = probe_fetch();
    log.info(f"id={id}");
}
"#;
    let compiled = engine.compile(src);
    assert!(
        compiled.contains("\"runnable\":true"),
        "console_fixture mount compiles: {compiled}"
    );
    let run = engine.run(0, 0);
    assert_eq!(field(&run, "trap"), "null", "{run}");
    assert_eq!(lines_of(&run), vec!["id=1".to_string()], "{run}");
    assert_eq!(mock.active_fetches(), 1, "pending fetch id is live");
    drop(engine);
    assert_eq!(
        mock.active_fetches(),
        0,
        "dropping the engine cancels its pending fetch ids"
    );
    mock.complete_pending();
}
