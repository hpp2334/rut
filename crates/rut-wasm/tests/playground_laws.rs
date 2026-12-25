//! The playground's host-side laws: the ABI is testable natively (the
//! crate-type includes rlib; the same methods the wasm struct offers
//! run under `cargo test`) — the park/resume law is gated HERE, in the
//! workspace gate, not only in the demo smoke. Each test owns a fresh
//! engine instance, so no serialization is needed across tests.
//!
//! Every door is PUBLIC (`RutEngine`'s compile / compile_manifest /
//! run / resume / drop_frame) and every fixture is an inline const —
//! the suite reads no filesystem.

use rut_wasm::RutEngine;

const FUEL_DEMO: &str = r#"
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("case");
    let i = 0;
    while (true) {
        i += 1;
        if (i % 1000000 == 0) {
            log.info(f"tick {i}");
        }
    }
}
"#;

const HELLO: &str = r#"
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("case");
    log.info("hello");
}
"#;

/// scrape a top-level scalar/array field's raw text from the
/// envelope — the SHAPE pin (the spelling itself is the contract)
fn field<'a>(json: &'a str, key: &str) -> &'a str {
    let needle = format!("\"{key}\":");
    let at = json
        .find(&needle)
        .unwrap_or_else(|| panic!("no {key} in {json}"));
    let rest = &json[at + needle.len()..];
    // array values (output) scan to their MATCHING bracket — a naive
    // cut at the first comma would split ["a","b"]
    if rest.starts_with('[') {
        let mut depth = 0usize;
        let mut in_str = false;
        for (i, c) in rest.char_indices() {
            match c {
                '"' => in_str = !in_str,
                '[' if !in_str => depth += 1,
                ']' if !in_str => {
                    depth -= 1;
                    if depth == 0 {
                        return &rest[..=i];
                    }
                }
                _ => {}
            }
        }
        panic!("unbalanced array for {key} in {json}");
    }
    let end = rest.find([',', '}']).unwrap();
    rest[..end].trim_matches('"')
}

/// the `diags` row at index `i` as `(start, msg)` — scraped from the
/// envelope (the shape is `{"diags":[{"start":N,"end":N,"msg":"..."},
/// ...],"ast":...}` — the ABI's own writer, no serde on this path), the
/// style `tests/envelope_law.rs` established. `None` = no row `i`.
fn diag_at(json: &str, i: usize) -> Option<(u64, String)> {
    let start = json.find("\"diags\":[").expect("diags key") + "\"diags\":[".len();
    let end = json[start..].find("],\"ast\"").expect("diags close") + start;
    let mut rest = &json[start..end];
    for n in 0..=i {
        let row_at = rest.find("{\"start\":")?;
        rest = &rest[row_at + "{\"start\":".len()..];
        if n != i {
            continue;
        }
        let comma = rest.find(',').expect("start value close");
        let at: u64 = rest[..comma].parse().expect("start value");
        let msg_at = rest.find("\"msg\":\"").expect("msg key") + "\"msg\":\"".len();
        let after = &rest[msg_at..];
        let close = after.find("\"}").expect("msg close");
        return Some((
            at,
            after[..close].replace("\\\"", "\"").replace("\\\\", "\\"),
        ));
    }
    None
}

#[test]
fn run_parks_on_fuel_and_resume_continues_never_restarts() {
    let engine = RutEngine::new();
    let json = engine.compile(FUEL_DEMO);
    assert!(
        json.contains("\"diags\":[],"),
        "test case must compile: {json}"
    );

    // leg 1 at 12M: one tick (~10M ops to reach i=1M), parked
    let j1 = engine.run(12_000_000, 4 * 1024 * 1024);
    assert_eq!(field(&j1, "output"), "[\"tick 1000000\"]", "{j1}");
    assert_eq!(field(&j1, "trap"), "OutOfFuel", "{j1}");
    assert_eq!(field(&j1, "parked"), "true", "{j1}");
    let f1: u64 = field(&j1, "fuelUsed").parse().unwrap();
    assert!((11_000_000..13_000_000).contains(&f1), "{j1}");

    // resume with ZERO added fuel: re-traps at the parked pc — same
    // output, same spent counter. A restart could not burn 12M on a
    // zero budget; this pins the PARK.
    let j2 = engine.resume(0);
    assert_eq!(field(&j2, "output"), "[\"tick 1000000\"]", "{j2}");
    assert_eq!(field(&j2, "trap"), "OutOfFuel", "{j2}");
    assert_eq!(field(&j2, "parked"), "true", "{j2}");
    let f2: u64 = field(&j2, "fuelUsed").parse().unwrap();
    assert!(f2 >= f1 && f2 < f1 + 1_000, "{j2} (f1={f1})");

    // resume with 16M more: the frame CONTINUES — tick 2000000 fires
    // (i never went back to 0; a restart's line would be a second
    // "tick 1000000"), tick 3000000 does not (16M can't reach it),
    // and the cumulative counter spans BOTH legs (>26M — a fresh
    // 16M run can never report that).
    let j3 = engine.resume(16_000_000);
    assert_eq!(
        field(&j3, "output"),
        "[\"tick 1000000\",\"tick 2000000\"]",
        "{j3}"
    );
    assert_eq!(field(&j3, "trap"), "OutOfFuel", "{j3}");
    assert_eq!(field(&j3, "parked"), "true", "{j3}");
    let f3: u64 = field(&j3, "fuelUsed").parse().unwrap();
    assert!(f3 > 26_000_000, "{j3} (f1={f1})");
    assert!(!j3.contains("tick 3000000"), "{j3}");
}

#[test]
fn clean_run_does_not_park_and_drop_retires_the_frame() {
    let engine = RutEngine::new();
    let json = engine.compile(HELLO);
    assert!(
        json.contains("\"diags\":[],"),
        "test case must compile: {json}"
    );
    let j = engine.run(10_000_000, 4 * 1024 * 1024);
    assert_eq!(field(&j, "trap"), "null", "{j}");
    assert_eq!(field(&j, "parked"), "false", "{j}");
    assert_eq!(field(&j, "output"), "[\"hello\"]", "{j}");
    assert_eq!(engine.drop_frame(), 0, "nothing was parked");
}

#[test]
fn resume_without_a_frame_is_loud() {
    let engine = RutEngine::new();
    let j = engine.resume(10_000_000);
    assert!(j.contains("no parked frame"), "{j}");
    assert_eq!(field(&j, "parked"), "false", "{j}");
    assert_eq!(field(&j, "output"), "[]", "{j}");
}

#[test]
fn fresh_run_supersedes_a_parked_frame_and_resets_output() {
    let engine = RutEngine::new();
    let json = engine.compile(FUEL_DEMO);
    assert!(
        json.contains("\"diags\":[],"),
        "test case must compile: {json}"
    );
    // park a frame
    let j1 = engine.run(12_000_000, 4 * 1024 * 1024);
    assert_eq!(field(&j1, "parked"), "true", "{j1}");
    // a fresh run drops it and RESETS the accumulated output —
    // the new envelope carries exactly the new run's lines
    let j2 = engine.run(12_000_000, 4 * 1024 * 1024);
    assert_eq!(field(&j2, "output"), "[\"tick 1000000\"]", "{j2}");
    assert_eq!(field(&j2, "parked"), "true", "{j2}");
    assert_eq!(engine.drop_frame(), 1, "the second run's frame was parked");
}

// ---- the book lane's mounts: `use json::` / `use strbuild::`
// resolve inside THIS host exactly like the CLI's run chain —
// the docs run buttons must answer the same `rut run` does ----

const BOOK_JSON: &str = r#"
import { decode_json } from "json";
import { StringBuilder } from "strbuild";
import { Logger } from "ink";

offer function main() {
    let log = Logger::new("book");
    let (n, e) = decode_json<i64>("42");
    if (e == nil) {
        log.info(f"n={n!}");
    }
    let b = StringBuilder::new();
    b.append("count: ");
    b.append(f"up to 42");
    log.info(b.build());
}
"#;

#[test]
fn the_book_lane_json_and_strbuild_mounts_resolve() {
    let engine = RutEngine::new();
    let json = engine.compile(BOOK_JSON);
    assert!(
        json.contains("\"diags\":[],"),
        "test case must compile: {json}"
    );
    let j = engine.run(10_000_000, 4 * 1024 * 1024);
    assert_eq!(field(&j, "trap"), "null", "{j}");
    assert_eq!(field(&j, "output"), "[\"n=42\",\"count: up to 42\"]", "{j}");
}

// the book's async block: launch + sleep must DRAIN like `rut run` —
// the driving loop advances the virtual clock to each armed timer,
// so the countdown completes (a clock that never moves parks after
// the first sleep and the lines after it never fire)
const BOOK_ASYNC: &str = r#"
import { launch_future, sleep } from "futures";
import { Logger } from "ink";

async function countdown(log: Logger, n: u32) {
    let i = n;
    while (i > 0) {
        log.info(f"t-{i}");
        await sleep(500);
        i -= 1;
    }
    log.info("lift-off");
}

offer function main() {
    let log = Logger::new("countdown");
    launch_future(countdown(log, 3));
}
"#;

#[test]
fn the_book_lane_async_lane_drains_to_completion() {
    let engine = RutEngine::new();
    let json = engine.compile(BOOK_ASYNC);
    assert!(
        json.contains("\"diags\":[],"),
        "test case must compile: {json}"
    );
    let j = engine.run(10_000_000, 4 * 1024 * 1024);
    assert_eq!(field(&j, "trap"), "null", "{j}");
    assert_eq!(
        field(&j, "output"),
        "[\"t-3\",\"t-2\",\"t-1\",\"lift-off\"]",
        "{j}"
    );
}

// ---- the net-park lane (the fetch era): a host wait with NO
// timer armed parks the machine beside a NULL trap — the net
// shape (the fuel shape is the OutOfFuel pair) — and the pump
// legs re-drive it. The vehicle is the real std row family over
// the native arm's `park:` URL (the completer stays pending —
// the `#hframe@` host future waits outside this synchronous
// export exactly the way a browser fetch does between pump legs).
// Natively nothing ever completes it, so the legs re-park: the
// honest pin of the park itself. In the browser the fetch
// backend's completers land between legs (JS microtasks), and the
// same legs carry the session to idle. ----

const NET_PARK: &str = r#"
import { HttpClient } from "http";
import { launch_future } from "futures";
import { Logger } from "ink";

async function waiter(log: Logger, client: HttpClient) {
    let (resp, err) = await client.get("park:the-completer-stays-pending").build().send();
    if (err != nil) {
        let why: str = err!.reason;
        log.info(why);
        return;
    }
    log.info(f"status={resp!.status()}");
}

offer function main() {
    let log = Logger::new("net");
    launch_future(waiter(log, HttpClient::new()));
    log.info("launched");
}
"#;

// the fuel-then-net transition: main fuel-parks inside its loop;
// the resumed leg runs main to its return while the launched
// waiter keeps waiting — the session lands in the NET park with
// the fuel legs' lines accumulated
const FUEL_THEN_NET: &str = r#"
import { HttpClient } from "http";
import { launch_future } from "futures";
import { Logger } from "ink";

async function waiter(log: Logger, client: HttpClient) {
    let (resp, err) = await client.get("park:the-completer-stays-pending").build().send();
    if (err != nil) {
        let why: str = err!.reason;
        log.info(why);
        return;
    }
    log.info(f"status={resp!.status()}");
}

offer function main() {
    let log = Logger::new("net");
    launch_future(waiter(log, HttpClient::new()));
    let i = 0;
    while (i < 2000000) {
        i += 1;
        if (i % 1000000 == 0) {
            log.info(f"tick {i}");
        }
    }
}
"#;

#[test]
fn a_net_wait_parks_beside_a_null_trap_and_the_legs_re_park() {
    let engine = RutEngine::new();
    let json = engine.compile(NET_PARK);
    assert!(
        json.contains("\"diags\":[],"),
        "test case must compile: {json}"
    );
    // leg 1: main retires after "launched"; the waiter parks on the
    // send completer — parked:true BESIDE a null trap (the fuel
    // park would name OutOfFuel)
    let j1 = engine.run(10_000_000, 4 * 1024 * 1024);
    assert_eq!(field(&j1, "trap"), "null", "{j1}");
    assert_eq!(field(&j1, "parked"), "true", "{j1}");
    assert_eq!(field(&j1, "output"), "[\"launched\"]", "{j1}");
    // leg 2 — the net leg: the frame machine is idle (main retired
    // at the park), so extra_fuel is meaningless; the leg re-drives
    // the async set and re-parks on the same wait
    let j2 = engine.resume(0);
    assert_eq!(field(&j2, "trap"), "null", "{j2}");
    assert_eq!(field(&j2, "parked"), "true", "{j2}");
    assert_eq!(field(&j2, "output"), "[\"launched\"]", "{j2}");
    // the parked session retires whole
    assert_eq!(engine.drop_frame(), 1, "{j2}");
}

#[test]
fn the_fuel_leg_can_land_in_net_waits_and_stays_parked() {
    let engine = RutEngine::new();
    let json = engine.compile(FUEL_THEN_NET);
    assert!(
        json.contains("\"diags\":[],"),
        "test case must compile: {json}"
    );
    // leg 1: the fuel park inside main (the fuel shape)
    let j1 = engine.run(12_000_000, 4 * 1024 * 1024);
    assert_eq!(field(&j1, "trap"), "OutOfFuel", "{j1}");
    assert_eq!(field(&j1, "parked"), "true", "{j1}");
    // leg 2 (+16M): main runs to its RETURN — the waiter's send
    // completer is still pending, so the session re-parks in the
    // net shape (null trap), the fuel legs' lines carried
    let j2 = engine.resume(16_000_000);
    assert_eq!(field(&j2, "trap"), "null", "{j2}");
    assert_eq!(field(&j2, "parked"), "true", "{j2}");
    assert_eq!(
        field(&j2, "output"),
        "[\"tick 1000000\",\"tick 2000000\"]",
        "{j2}"
    );
    assert_eq!(engine.drop_frame(), 1, "{j2}");
}

// ---- the http mounts (the fetch lane): the decl surface (its
// net/stream mod tree) + the struct face lower in
// `compile_playground`, so a `use http::` program compiles here
// exactly like the CLI's. The BODIES bind only on wasm32 (the
// fetch backend — `pkg_fetch`); natively the Vm join refuses the
// declared-but-unbound rows loudly, the construction error the
// boot law names. ----

const NET_PROBE: &str = r#"
import { HttpClient } from "http";
import { launch_future } from "futures";
import { Logger } from "ink";

async function drain(log: Logger, client: HttpClient, url: str) {
    let (resp, err) = await client.get(url).build().send();
    if (err != nil) {
        log.info("drain: transport failed");
        let w: str = err!.reason;
        log.info(w);
        return;
    }
    let body = await resp!.body();
    log.info(f"drain: status={resp!.status()} bytes={body.len()}");
}

offer function main() {
    let log = Logger::new("net");
    let client = HttpClient::new();
    launch_future(
        drain(log, client, "https://cdn.jsdelivr.net/gh/hpp2334/rut/dist/std/ink.zip"),
    );
}
"#;

#[test]
fn the_http_pair_mounts_and_a_use_http_program_compiles() {
    let engine = RutEngine::new();
    let json = engine.compile(NET_PROBE);
    assert!(
        json.contains("\"diags\":[],"),
        "the net probe compiles: {json}"
    );
    assert!(json.contains("\"runnable\":true"), "{json}");
}

#[test]
fn the_http_program_answers_the_immediate_transport_failure_natively() {
    // the native test rlib binds the seam's immediate-fail door
    // (the fetch backend is wasm32-only): the net case answers the
    // status-0 degrade synchronously — the same first-run shape
    // the node smoke rides through the no-window arm
    let engine = RutEngine::new();
    let json = engine.compile(NET_PROBE);
    assert!(
        json.contains("\"diags\":[],"),
        "test case must compile: {json}"
    );
    let j = engine.run(10_000_000, 4 * 1024 * 1024);
    assert_eq!(field(&j, "trap"), "null", "{j}");
    assert_eq!(field(&j, "parked"), "false", "{j}");
    assert_eq!(
        field(&j, "output"),
        "[\"drain: transport failed\",\"no fetch on this host (the fetch lane ships on wasm32)\"]",
        "{j}"
    );
}

// ---- the manifest lane (`compile_manifest`): the page's own
// consumer manifest parses at the door and stamps the `main` pkg;
// a manifest that does not parse is the loud span-0 diagnostic;
// the no-manifest default keeps the std uses legal (every test
// case above rides it). ----

#[test]
fn the_manifest_lane_parses_at_the_door_and_stamps_the_main_pkg() {
    let engine = RutEngine::new();
    // a real (jsonc) consumer manifest — comments and a path row
    let man = r#"
// the page's narrower declaration
{
  "name": "main",
  "deps": { "ink": { "path": "rut/ink" } }
}
"#;
    let json = engine.compile_manifest(HELLO, man);
    assert!(
        json.contains("\"diags\":[],"),
        "the parsed manifest keeps the program compiling: {json}"
    );
    assert!(json.contains("\"runnable\":true"), "{json}");
    // a malformed manifest refuses at the door — span-0, named,
    // and no program is linked (runnable:false)
    let json = engine.compile_manifest(HELLO, "{\"name\": \"main\", ");
    assert!(
        json.contains("\"runnable\":false"),
        "the malformed manifest links no program: {json}"
    );
    let (start, msg) = diag_at(&json, 0).expect("the refusing diag row");
    assert_eq!(start, 0, "{json}");
    assert!(msg.contains("does not parse"), "{json}");
    assert!(diag_at(&json, 1).is_none(), "exactly one diag row: {json}");
}

// ---- the offer-err channel (err-channel phase 3): "err" beside
// "trap". A (?T, err) main crosses under the ORIGINAL rule (the
// nullable's element answers it — these cases compile ONLY with the
// phase-3 `crosses_boundary` arm, so each is the gap-closed pin). ----

const SOFT_FAIL: &str = r#"
offer function main() -> (?str, str) {
    return (nil, "boom");
}
"#;

const SOFT_OK: &str = r#"
offer function main() -> (?str, str) {
    return ("the value", "");
}
"#;

const SOFT_PANIC: &str = r#"
import { panic } from "builtin";
offer function main() -> (?str, str) {
    panic("wiring drift");
    return (nil, ""); // unreachable: the panic above is the loud answer
}
"#;

#[test]
fn a_returned_err_rides_err_beside_a_null_trap() {
    let engine = RutEngine::new();
    let json = engine.compile(SOFT_FAIL);
    assert!(
        json.contains("\"diags\":[],"),
        "test case must compile: {json}"
    );
    let j = engine.run(10_000_000, 4 * 1024 * 1024);
    assert_eq!(field(&j, "trap"), "null", "{j}");
    assert_eq!(field(&j, "err"), "boom", "{j}");
    assert_eq!(field(&j, "parked"), "false", "{j}");
}

#[test]
fn an_empty_err_and_every_other_shape_surfaces_no_err() {
    let engine = RutEngine::new();
    // the success leg: (value, "") — the value channel is live
    let json = engine.compile(SOFT_OK);
    assert!(
        json.contains("\"diags\":[],"),
        "test case must compile: {json}"
    );
    let j = engine.run(10_000_000, 4 * 1024 * 1024);
    assert_eq!(field(&j, "trap"), "null", "{j}");
    assert_eq!(field(&j, "err"), "null", "{j}");
    // the nil main — not the pair shape at all, just data
    let json = engine.compile(HELLO);
    assert!(
        json.contains("\"diags\":[],"),
        "test case must compile: {json}"
    );
    let j = engine.run(10_000_000, 4 * 1024 * 1024);
    assert_eq!(field(&j, "trap"), "null", "{j}");
    assert_eq!(field(&j, "err"), "null", "{j}");
    assert_eq!(field(&j, "output"), "[\"hello\"]", "{j}");
}

#[test]
fn a_panic_never_fills_err_the_channels_never_mix() {
    let engine = RutEngine::new();
    let json = engine.compile(SOFT_PANIC);
    assert!(
        json.contains("\"diags\":[],"),
        "test case must compile: {json}"
    );
    let j = engine.run(10_000_000, 4 * 1024 * 1024);
    assert_ne!(field(&j, "trap"), "null", "{j}");
    assert_eq!(field(&j, "err"), "null", "{j}");
}
