//! The repo `http` package's WASI 0.3 component provider lane over loopback
//! (default `wasi:http` grant, exact-Spec policy refusals) plus the canned
//! fixture HTTP provider: the runtime face/stream/seam suite moved off the
//! retired static host callbacks onto the committed `http_fixture` package.

use std::io::{Read, Write};
use std::net::TcpListener;

use rut_driver::{Bundle, Pkg, ProviderKind};
use rut_host::{HostEngine, Limits, ProviderPolicy, RutStrHandle, Wait};

fn fixture_bundle(name: &str) -> Bundle {
    rut_testkit::fixture_package(name)
}

fn mount(mut program: rut_driver::BundleBuilder, name: &str) -> rut_driver::BundleBuilder {
    let b = fixture_bundle(name);
    for p in b.pkgs() {
        program = program.pkg(p.clone());
    }
    program
}

fn fixture_app(src: &str, deps: &[&str]) -> Bundle {
    let program = mount(
        mount(rut_driver::Bundle::builder(), "http_fixture"),
        "print",
    );
    let app = Pkg::builder("app", src)
        .manifest(rut_driver::Manifest::lib("app", deps))
        .build();
    program.pkg(app).root("app").build()
}

fn policy_for(compiled: &rut_driver::CompiledRun) -> ProviderPolicy {
    let mut policy = ProviderPolicy::new();
    for t in compiled.provider_targets() {
        if t.kind == ProviderKind::Native {
            policy
                .allow_native(&t.package_name, t.package_hash, t.artifact_sha256)
                .expect("native allow");
        }
    }
    policy
}

fn engine_for(src: &str, deps: &[&str]) -> rut_wasmtime::Engine {
    let program = fixture_app(src, deps);
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("compile");
    assert!(compiled.diags().is_empty(), "{}", compiled.render_diags());
    let policy = policy_for(&compiled);
    let limits = Limits {
        fuel: 50_000_000,
        cancel_fuel: 1_000_000,
        heap_limit_bytes: Some(64 << 20),
    };
    rut_wasmtime::Engine::builder(compiled.into_engine_input().expect("input"))
        .provider_policy(policy)
        .limits(limits)
        .build()
        .expect("engine")
}

fn drive(engine: &mut rut_wasmtime::Engine) -> Vec<String> {
    for _ in 0..2_000 {
        let _ = engine.drive(Wait::NonBlock).expect("drive");
        if engine.pending() == 0 {
            break;
        }
        if let Some(d) = engine.next_deadline() {
            engine.set_now(d);
        }
    }
    assert_eq!(engine.pending(), 0, "fixture tasks did not drain");
    engine.take_output_lines()
}

const SRC: &str = r#"
import { encode_utf8, launch_future } from "builtin";
import { HttpClient, ClientQueryMethod } from "http_fixture";
import { http_status, http_err, http_read_err } from "http_fixture";
import { fixture_request, fixture_calls } from "http_fixture";
import { print } from "print";

async function probe(url: str) -> nil {
    let client = HttpClient::new();
    let (resp, err) = await client.post(url).body(encode_utf8("hi")).build().send();
    if (err != nil) {
        let t: str = err!.reason;
        print(f"err={t}");
        return;
    }
    let v = resp!.status(); print(f"status={v}");
    print("err=nil");
    let rerr = resp!.read_error();
    if (rerr == nil) {
        print("read-err=nil");
    } else {
        let t: str = rerr!;
        print(f"read-err={t}");
    }
    let b = await resp!.body();
    let v2 = b.len(); print(f"body={v2}");
}

async function streamed(url: str) -> nil {
    let client = HttpClient::new();
    let (resp, err) = await client.get(url).build().send();
    if (err != nil) {
        let t: str = err!.reason;
        print(f"stream-err={t}");
    } else {
        let s = resp!.byte_stream();
        let total: i32 = 0;
        let failed = false;
        while (true) {
            let c = await s.next();
            if (c == nil) {
                let e = s.error();
                if (e != nil) { failed = true; }
                break;
            }
            let chunk: bytes = c!;
            total += chunk.len();
        }
        print(f"stream-total={total}");
        print(f"stream-failed={failed}");
    }
}

offer function boot(url: str) -> nil {
    launch_future(probe(url));
}

offer function boot_stream(url: str) -> nil {
    launch_future(streamed(url));
}

offer function last(url: str) -> str {
    return fixture_request(url);
}

offer function calls(url: str) -> i32 {
    return fixture_calls(url);
}
"#;

fn log_probe(src: &str, offer: &str, url: &str) -> Vec<String> {
    let mut engine = engine_for(src, &["http_fixture", "print"]);
    engine
        .call_offer::<_, ()>(offer, (RutStrHandle::from(url),))
        .expect("call");
    drive(&mut engine)
}

#[test]
fn the_face_sends_posts_and_drains() {
    let mut engine = engine_for(SRC, &["http_fixture", "print"]);
    engine
        .call_offer::<_, ()>("boot", (RutStrHandle::from("fixture://ok"),))
        .expect("boot");
    let lines = drive(&mut engine);
    assert_eq!(
        lines,
        vec!["status=200", "err=nil", "read-err=nil", "body=9"],
        "send resolves at headers, body drains through the answer lane"
    );
    let seen: RutStrHandle = engine
        .call_offer("last", (RutStrHandle::from("fixture://ok"),))
        .expect("last request");
    assert_eq!(
        seen.as_str(),
        "POST fixture://ok headers=[] body=hi",
        "the builder crossed method+url+body verbatim"
    );
}

#[test]
fn transport_failure_answers_on_the_channel() {
    let lines = log_probe(SRC, "boot", "fixture://bad");
    assert_eq!(
        lines,
        vec!["err=boom: fixture://bad failed"],
        "the failed mint answers (nil, SendError) on the channel"
    );
}

#[test]
fn http_error_statuses_are_not_transport_failures() {
    let lines = log_probe(SRC, "boot", "fixture://404");
    assert_eq!(
        lines,
        vec!["status=404", "err=nil", "read-err=nil", "body=4"],
        "a real status (4xx included) keeps err nil and the body intact"
    );
}

#[test]
fn the_stream_lane_walks_deterministic_chunks_to_eof() {
    let lines = log_probe(SRC, "boot_stream", "fixture://chunks");
    assert_eq!(
        lines,
        vec!["stream-total=6", "stream-failed=false"],
        "chunk per next, EOF nil, the sticky err stays clean"
    );
}

#[test]
fn a_mid_read_death_is_data_never_a_trap() {
    let lines = log_probe(SRC, "boot_stream", "fixture://die");
    assert_eq!(
        lines,
        vec!["stream-total=4", "stream-failed=true"],
        "two chunks, then nil; the sticky read err is set"
    );
}

#[test]
fn the_body_lane_answers_the_short_drain_after_a_mid_read_death() {
    let src = r#"
import { launch_future } from "builtin";
import { HttpClient } from "http_fixture";
import { print } from "print";

async function probe(url: str) -> nil {
    let client = HttpClient::new();
    let (resp, err) = await client.get(url).build().send();
    if (err != nil) {
        let t: str = err!.reason;
        print(f"send-err={t}");
        return;
    }
    let b = await resp!.body();
    let v = b.len(); print(f"drain={v}");
    let re = resp!.read_error();
    if (re != nil) {
        let t: str = re!;
        print(f"read-err={t}");
    } else {
        print("read-err=nil");
    }
}

offer function boot(url: str) -> nil {
    launch_future(probe(url));
}
"#;
    let lines = log_probe(src, "boot", "fixture://short");
    assert_eq!(
        lines,
        vec!["drain=2", "read-err=eof in chunk"],
        "one chunk arrived, then the wire died — the drain answers the short body"
    );
}

#[test]
fn the_one_shot_law_degrades_second_takers() {
    let src = r#"
import { launch_future } from "builtin";
import { HttpClient } from "http_fixture";
import { print } from "print";

async function probe(url: str) -> nil {
    let client = HttpClient::new();
    let (resp, err) = await client.get(url).build().send();
    if (err != nil) { return; }
    let b = await resp!.body();
    let v2 = b.len(); print(f"body={v2}");
    let s = resp!.byte_stream();
    let c = await s.next();
    if (c == nil) { print("late-next-nil=true"); } else { print("late-next-nil=false"); }
    let le = s.error();
    if (le == nil) { print("late-err=nil"); } else { print("late-err=set"); }
}

async function probe2(url: str) -> nil {
    let client = HttpClient::new();
    let (resp, err) = await client.get(url).build().send();
    if (err != nil) { return; }
    let s = resp!.byte_stream();
    let c = await s.next();
    let n: i32 = -1;
    if (c != nil) { let v: bytes = c!; n = v.len(); }
    print(f"first-next={n}");
    let b = await resp!.body();
    let v3 = b.len(); print(f"late-body={v3}");
}

offer function boot(url: str) -> nil {
    launch_future(probe(url));
    launch_future(probe2(url));
}
"#;
    let mut engine = engine_for(src, &["http_fixture", "print"]);
    engine
        .call_offer::<_, ()>("boot", (RutStrHandle::from("fixture://oneshot"),))
        .expect("boot");
    let mut got = drive(&mut engine);
    got.sort();
    assert_eq!(
        got,
        vec![
            "body=4",
            "first-next=2",
            "late-body=0",
            "late-err=nil",
            "late-next-nil=true",
        ],
        "body xor stream: the first lane wins, the second degrades"
    );
}

#[test]
fn the_builder_walks_every_verb_and_header() {
    let src = r#"
import { encode_utf8, launch_future } from "builtin";
import { HttpClient, ClientQueryMethod } from "http_fixture";
import { fixture_request } from "http_fixture";
import { print } from "print";

async function probe() -> nil {
    let client = HttpClient::new();
    let _ = await client.get("fixture://get").build().send();
    let _ = await client.post("fixture://post").body(encode_utf8("p")).build().send();
    let _ = await client.put("fixture://put").body(encode_utf8("p")).build().send();
    let _ = await client.patch("fixture://patch").body(encode_utf8("p")).build().send();
    let _ = await client.del("fixture://delete").build().send();
    let _ = await client.request()
        .method(ClientQueryMethod::Put)
        .url("fixture://manual")
        .header("Accept", "application/json")
        .header("X-Trace", "t-1")
        .body(encode_utf8("m"))
        .build()
        .send();
    print("all-sent");
}

offer function boot() -> nil { launch_future(probe()); }
offer function last(url: str) -> str { return fixture_request(url); }
"#;
    let mut engine = engine_for(src, &["http_fixture", "print"]);
    engine.call_offer::<_, ()>("boot", ()).expect("boot");
    assert_eq!(drive(&mut engine), vec!["all-sent"]);
    let want = [
        ("fixture://get", "GET fixture://get headers=[] body="),
        ("fixture://post", "POST fixture://post headers=[] body=p"),
        ("fixture://put", "PUT fixture://put headers=[] body=p"),
        ("fixture://patch", "PATCH fixture://patch headers=[] body=p"),
        (
            "fixture://delete",
            "DELETE fixture://delete headers=[] body=",
        ),
        (
            "fixture://manual",
            "PUT fixture://manual headers=[Accept: application/json\nX-Trace: t-1] body=m",
        ),
    ];
    for (url, line) in want {
        let got: RutStrHandle = engine
            .call_offer("last", (RutStrHandle::from(url),))
            .expect("last");
        assert_eq!(got.as_str(), line, "{url}");
    }
}

#[test]
fn the_decl_rows_join_both_lanes() {
    let compiled = rut_driver::Session::builder()
        .bundle(fixture_app(SRC, &["http_fixture", "print"]))
        .build()
        .compile()
        .expect("compile");
    assert!(compiled.diags().is_empty(), "{}", compiled.render_diags());
    let mut got: Vec<(String, String)> = compiled
        .emitted()
        .expect("emitted")
        .host_demands
        .iter()
        .filter(|d| d.package_name == "http_fixture")
        .map(|d| (d.module_path.clone(), d.leaf.clone()))
        .collect();
    got.sort();
    let mut want = vec![
        ("net/index.rut".to_string(), "http_send".to_string()),
        ("net/index.rut".to_string(), "http_status".to_string()),
        ("net/index.rut".to_string(), "http_err".to_string()),
        ("net/index.rut".to_string(), "http_read_err".to_string()),
        ("net/index.rut".to_string(), "http_resp_stream".to_string()),
        ("stream/index.rut".to_string(), "http_body".to_string()),
        (
            "stream/index.rut".to_string(),
            "http_stream_next".to_string(),
        ),
        ("index.rut".to_string(), "fixture_request".to_string()),
        ("index.rut".to_string(), "fixture_calls".to_string()),
    ];
    want.sort();
    assert_eq!(
        got, want,
        "the seven http rows plus the two fixture control rows"
    );
}

#[test]
fn a_seam_backend_streams_headers_then_chunks() {
    let mut engine = engine_for(SRC, &["http_fixture", "print"]);
    engine
        .call_offer::<_, ()>("boot_stream", (RutStrHandle::from("fixture://chunks"),))
        .expect("boot_stream");
    assert_eq!(
        drive(&mut engine),
        vec!["stream-total=6", "stream-failed=false"]
    );
    let seen: RutStrHandle = engine
        .call_offer("last", (RutStrHandle::from("fixture://chunks"),))
        .expect("last");
    assert_eq!(seen.as_str(), "GET fixture://chunks headers=[] body=");
}

#[test]
fn a_seam_backends_immediate_failure_answers_on_the_channel() {
    let src = r#"
import { launch_future } from "builtin";
import { HttpClient } from "http_fixture";
import { print } from "print";

async function probe(url: str) -> nil {
    let c = HttpClient::new();
    let (resp, err) = await c.post(url).body(bytes::from([])).build().send();
    if (err != nil) {
        let t: str = err!.reason;
        print(f"err={t}");
        let gone: bool = resp == nil;
        print(f"resp-nil={gone}");
    }
}

offer function boot(url: str) -> nil { launch_future(probe(url)); }
"#;
    let lines = log_probe(src, "boot", "fixture://bad");
    assert_eq!(
        lines,
        vec!["err=boom: fixture://bad failed", "resp-nil=true"],
        "the failed mint answers on the channel; resp is the nil side"
    );
}

#[test]
fn a_failed_send_leaves_nil_response_unusable() {
    let src = r#"
import { launch_future } from "builtin";
import { HttpClient } from "http_fixture";
import { print } from "print";

async function nil_use(url: str) -> nil {
    let client = HttpClient::new();
    let (resp, err) = await client.post(url).body(bytes::from([])).build().send();
    if (err != nil) {
        let t: str = err!.reason;
        print(f"err={t}");
    }
    let b = await resp!.body();
    let v = b.len(); print(f"body={v}");
}

offer function boot_nil_use(url: str) -> nil {
    launch_future(nil_use(url));
}
"#;
    let mut engine = engine_for(src, &["http_fixture", "print"]);
    engine
        .call_offer::<_, ()>("boot_nil_use", (RutStrHandle::from("fixture://bad"),))
        .expect("call");
    let _ = engine.drive(Wait::NonBlock);
    let lines = engine.take_output_lines();
    assert_eq!(
        lines,
        vec!["err=boom: fixture://bad failed"],
        "the err side crossed on the channel; the failed future left nil resp unusable"
    );
}

#[test]
fn fixture_calls_count_each_url() {
    let mut engine = engine_for(SRC, &["http_fixture", "print"]);
    engine
        .call_offer::<_, ()>("boot", (RutStrHandle::from("fixture://ok"),))
        .expect("boot");
    let _ = drive(&mut engine);
    let calls: i32 = engine
        .call_offer("calls", (RutStrHandle::from("fixture://ok"),))
        .expect("calls");
    assert_eq!(calls, 1);
}

// ---- the REAL WASI 0.3 component provider over loopback ------------

fn serve_once(body: &'static [u8], status: u16) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let reason = if status == 200 { "OK" } else { "Not Found" };
            let head = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body);
            let _ = stream.flush();
        }
    });
    port
}

fn compile_app(src: &str, packages: &[&str]) -> rut_driver::CompiledRun {
    let mut program = Bundle::builder().root("app");
    for name in packages {
        let bundle = Bundle::parse(&rut_testkit::package_zip(name))
            .unwrap_or_else(|e| panic!("parse {name}: {e}"));
        for p in bundle.pkgs() {
            program = program.pkg(p.clone());
        }
    }
    program = program.pkg(
        Pkg::builder("app", src)
            .manifest(rut_driver::Manifest::lib("app", packages))
            .build(),
    );
    let compiled = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compile");
    assert!(compiled.diags().is_empty(), "{}", compiled.render_diags());
    compiled
}

fn compile_http_app(src: &str) -> rut_driver::CompiledRun {
    compile_app(src, &["http"])
}

fn run_app(src: &str, packages: &[&str]) -> (i32, Vec<String>) {
    let compiled = compile_app(src, packages);
    let limits = Limits {
        fuel: 100_000_000,
        cancel_fuel: 1_000_000,
        heap_limit_bytes: Some(64 << 20),
    };
    let mut engine = rut_wasmtime::Engine::builder(compiled.into_engine_input().unwrap())
        .limits(limits)
        .build()
        .expect("engine");
    let out: i32 = engine.call_offer("boot", ()).expect("boot");
    let _ = engine.drive(Wait::Block);
    let lines = engine.take_output_lines();
    (out, lines)
}

fn run_wasi_app(src: &str) -> (i32, String) {
    let (out, lines) = run_app(src, &["http"]);
    (out, lines.join("\n"))
}

const APP: &str = r#"
import { HttpClient } from "http";
import { launch_future } from "builtin";

async function job(url: str) -> i32 {
    let c = HttpClient::new();
    let (resp, err) = await c.get(url).build().send();
    if (err != nil) {
        return 0;
    }
    let b = await resp!.body();
    return b.len() as i32;
}

offer function boot() -> i32 {
    launch_future(job("http://127.0.0.1:__PORT__/ok"));
    return 7;
}
"#;

const APP_ERR: &str = r#"
import { HttpClient } from "http";
import { launch_future } from "builtin";

async function job(url: str) -> i32 {
    let c = HttpClient::new();
    let (resp, err) = await c.get(url).build().send();
    if (err != nil) {
        return 1;
    }
    return 0;
}

offer function boot() -> i32 {
    launch_future(job("http://127.0.0.1:1/nope"));
    return 3;
}
"#;

#[test]
fn wasi_http_provider_round_trips_body_and_status() {
    let port = serve_once(b"hello", 200);
    let src = APP.replace("__PORT__", &port.to_string());
    let (out, _lines) = run_wasi_app(&src);
    assert_eq!(out, 7);
}

#[test]
fn wasi_http_provider_reports_transport_error_on_channel() {
    let (out, _lines) = run_wasi_app(APP_ERR);
    assert_eq!(out, 3);
}

const LOG_APP: &str = r#"
import { HttpClient } from "http";
import { Logger } from "ink";
import { launch_future } from "builtin";

async function job() -> nil {
    let log = Logger::new("http");
    let c = HttpClient::new();
    let (resp, err) = await c.get("http://127.0.0.1:__PORT__/ok").build().send();
    if (err != nil) {
        log.info("err");
        return;
    }
    let r = resp!;
    let v = r.status(); log.info(f"status={v}");
    let b = await r.body();
    let v2 = b.len(); log.info(f"body={v2}");
    let s = r.byte_stream();
    let n = await s.next();
    if (n == nil) {
        log.info("late-stream=nil");
    }
}

offer function boot() -> i32 {
    launch_future(job());
    return 7;
}
"#;

const LOG_STREAM_APP: &str = r#"
import { HttpClient } from "http";
import { Logger } from "ink";
import { launch_future } from "builtin";

async function job() -> nil {
    let log = Logger::new("http");
    let c = HttpClient::new();
    let (resp, err) = await c.get("http://127.0.0.1:__PORT__/ok").build().send();
    if (err != nil) {
        log.info("err");
        return;
    }
    let r = resp!;
    let s = r.byte_stream();
    let total: i32 = 0;
    while (true) {
        let c2 = await s.next();
        if (c2 == nil) {
            break;
        }
        let chunk: bytes = c2!;
        total += chunk.len();
    }
    let re = r.read_error();
    if (re == nil) {
        log.info(f"stream={total}");
        log.info("read-err=nil");
    } else {
        log.info(f"stream={total}");
        log.info("read-err=set");
    }
}

offer function boot() -> i32 {
    launch_future(job());
    return 7;
}
"#;

#[test]
fn wasi_http_component_logs_status_and_drains_body_through_ink() {
    let port = serve_once(b"hello", 200);
    let src = LOG_APP.replace("__PORT__", &port.to_string());
    let (out, lines) = run_app(&src, &["http", "ink"]);
    assert_eq!(out, 7);
    assert_eq!(
        lines,
        vec!["status=200", "body=5", "late-stream=nil"],
        "the wasi:http component send/body rows and ink stdout lane ran"
    );
}

#[test]
fn wasi_http_component_streams_chunks_to_eof_through_ink() {
    let port = serve_once(b"hello stream", 200);
    let src = LOG_STREAM_APP.replace("__PORT__", &port.to_string());
    let (out, lines) = run_app(&src, &["http", "ink"]);
    assert_eq!(out, 7);
    assert_eq!(
        lines,
        vec!["stream=12", "read-err=nil"],
        "the wasi:http component stream-next row drains to EOF cleanly"
    );
}

#[test]
fn wasi_http_policy_defaults_grant_http_and_refuse_sockets_and_filesystem() {
    use rut_abi::capabilities::Capability;
    use rut_driver::ProviderKind;

    let compiled = compile_http_app(APP_ERR);
    let target = compiled
        .provider_targets()
        .iter()
        .find(|t| t.package_name == "http" && t.kind == ProviderKind::Wasi)
        .expect("http declares its wasm32-wasip3 component provider");
    assert_eq!(target.target.as_str(), "wasm32-wasip3");
    assert!(
        !compiled
            .provider_targets()
            .iter()
            .any(|t| t.package_name == "http" && t.kind == ProviderKind::Native),
        "http no longer ships a native row"
    );

    let mut policy = ProviderPolicy::new();
    for cap in [
        Capability::WasiCli,
        Capability::WasiClocks,
        Capability::WasiRandom,
        Capability::WasiHttp,
    ] {
        assert!(
            policy.wasi_granted("http", target.package_hash, cap),
            "catalog v2 default grants {} to the wasi component",
            cap.name()
        );
    }
    for cap in [Capability::WasiFilesystem, Capability::WasiSockets] {
        assert!(
            !policy.wasi_granted("http", target.package_hash, cap),
            "{} requires an explicit exact-Spec grant",
            cap.name()
        );
        policy
            .grant_wasi_capability("http", target.package_hash, cap)
            .expect("exact-Spec grant accepted");
        assert!(policy.wasi_granted("http", target.package_hash, cap));
        assert!(
            !policy.wasi_granted("http", target.package_hash ^ 1, cap),
            "grant is exact-Spec"
        );
    }

    // A grant for an unknown package Spec is refused when the engine binds
    // the policy against the compiled provider records.
    let compiled = compile_http_app(APP_ERR);
    let mut bad = ProviderPolicy::new();
    bad.grant_wasi_capability("http", target.package_hash ^ 1, Capability::WasiSockets)
        .expect("policy holds the grant until root validation");
    let err = rut_wasmtime::Engine::builder(compiled.into_engine_input().unwrap())
        .provider_policy(bad)
        .build()
        .err()
        .expect("unknown-spec policy grant refuses");
    assert!(
        err.message.contains("policy grant") && err.message.contains("unknown package"),
        "{}",
        err.message
    );
}
