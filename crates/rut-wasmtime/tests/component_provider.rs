//! WASI 0.3 component provider runtime suite through the public
//! `rut-wasmtime` engine builder doors: real fixture components for sync
//! roundtrips/traps/stdio, async settle/cancel through `WakeSource::
//! WasiComponent`, opaque dedupe/reset, and boot refusals (wrong target,
//! core-module artifact, missing/wrong exports, undeclared/ungranted
//! capabilities).

mod common;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::time::Duration;

use common::*;
use rut_abi::shape::{Shape, TY_I32, TY_NIL, TY_STR};
use rut_driver::{Bundle, Manifest, Pkg, Session};
use rut_host::{
    ClockMode, DriveOutcome, EngineDemand, EngineInput, HostEngine, HostOpaque, ProviderPolicy,
    ProviderRecord, TrapKind, Wait,
};
use rut_wasmtime::Engine;

const HASH: u64 = 0x3333_4444_5555_6666;

fn wasi_record(package: &str, hash: u64) -> ProviderRecord {
    provider_record(
        package,
        package,
        hash,
        rut_abi::provider::ProviderKind::Wasi,
        "wasm32-wasip3",
        &format!("host/wasi/wasm32-wasip3/{package}.wasi.wasm"),
        &format!("{package}.wasi.wasm"),
        &["wasi:cli", "wasi:clocks", "wasi:random"],
    )
}

fn ping_input(record: ProviderRecord) -> EngineInput {
    let hash = record.package_hash;
    let demands = fixture_demands(hash);
    let field = binding_field(demands[0].binding_id);
    base_input(
        ping_guest(&field),
        vec![offer("ping", "ping", vec![], Shape::elem(TY_I32))],
        demands,
        vec![record],
    )
}

fn print_demand(hash: u64) -> EngineDemand {
    let str_shape = Shape::elem(TY_STR);
    let ret = Shape::elem(TY_NIL);
    let row_hash = rut_abi::provider::row_hash(&rut_abi::provider::RowSpec {
        package_name: "print",
        module_path: "index.rut",
        leaf: "print",
        type_params: 0,
        params: &[str_shape],
        ret,
        is_async: false,
    });
    EngineDemand {
        package_name: "print".into(),
        package_hash: hash,
        module_path: "index.rut".into(),
        leaf: "print".into(),
        row_hash,
        binding_id: rut_abi::provider::host_binding_id(hash, row_hash),
        type_params: 0,
        params: vec![str_shape],
        ret,
        is_async: false,
    }
}

fn sync_call_guest(ping_field: &str, boom_field: &str) -> Vec<u8> {
    let wat = format!(
        r#"
(module
  (type $row_sig (func (param i32 i32) (result i32)))
  (import "rut:memory" "memory" (memory 0))
  (import "rut:table" "table" (table 2 2 funcref))
  (import "rut:runtime" "rut_runtime_packet_alloc" (func $packet_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_temp_alloc" (func $temp_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_temp_free" (func $temp_free (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_adopt_host_result" (func $adopt (param i32 i32) (result i64)))
  (import "rut:runtime" "rut_runtime_fault_pending" (func $fault_pending (result i32)))
  (import "rut:runtime" "rut_runtime_fault_take" (func $fault_take (result i32)))
  (import "rut:runtime" "rut_runtime_trap_len" (func $trap_len (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_trap_read" (func $trap_read (param i32 i32 i32) (result i32)))
  (import "rut:runtime" "rut_runtime_trap_free" (func $trap_free (param i32)))
  (import "rut:runtime" "__fuel" (global $fuel (mut i64)))
  (import "rut:runtime" "__fuel_used" (global $fuel_used (mut i64)))
  (import "rut:host" "{ping_field}" (func $ping (type $row_sig)))
  (import "rut:host" "{boom_field}" (func $boom (type $row_sig)))
  (export "memory" (memory 0))
  (elem (i32.const 0) $ping $boom)
  (func $call_row (param $row i32) (result i32)
    (local $args i32) (local $tok i32) (local $val i64) (local $p i32)
    (local $th i32) (local $tl i32) (local $tmp i32)
    (local.set $args (call $temp_alloc (i32.const 28)))
    (i32.store (local.get $args) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $args) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $args) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 12)) (i32.const 4))
    (i32.store (i32.add (local.get $args) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 24)) (i32.const 41))
    (local.set $tok (call_indirect (type $row_sig) (local.get $args) (i32.const 28) (local.get $row)))
    (drop (call $temp_free (local.get $args)))
    (local.set $val (call $adopt (local.get $tok) (i32.const 7)))
    (if (call $fault_pending)
      (then
        (local.set $th (call $fault_take))
        (local.set $tl (call $trap_len (local.get $th)))
        (local.set $tmp (call $temp_alloc (local.get $tl)))
        (drop (call $trap_read (local.get $th) (local.get $tmp) (local.get $tl)))
        (local.set $p (call $packet_alloc (i32.add (i32.const 24) (local.get $tl))))
        (i32.store (local.get $p) (i32.const 0x5254504b))
        (i32.store (i32.add (local.get $p) (i32.const 4)) (i32.const 1))
        (i32.store (i32.add (local.get $p) (i32.const 8)) (i32.const 1))
        (i32.store (i32.add (local.get $p) (i32.const 12)) (local.get $tl))
        (i32.store (i32.add (local.get $p) (i32.const 16)) (i32.const 0))
        (i32.store (i32.add (local.get $p) (i32.const 20)) (i32.const 0))
        (memory.copy (i32.add (local.get $p) (i32.const 24)) (local.get $tmp) (local.get $tl))
        (drop (call $temp_free (local.get $tmp)))
        (call $trap_free (local.get $th))
        (return (local.get $p))))
    (local.set $p (call $packet_alloc (i32.const 28)))
    (i32.store (local.get $p) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $p) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $p) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 12)) (i32.const 4))
    (i32.store (i32.add (local.get $p) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 24)) (i32.wrap_i64 (local.get $val)))
    (local.get $p))
  (func (export "ping") (param i32 i32) (result i32) (call $call_row (i32.const 0)))
  (func (export "boom") (param i32 i32) (result i32) (call $call_row (i32.const 1)))
  (func (export "rut_poll") (param i32 i32 i32) (result i32) (i32.const 0)))
"#
    );
    wat::parse_str(&wat).expect("sync component guest wat")
}

#[test]
fn component_wasi_sync_roundtrip_and_trap() {
    let record = wasi_record("fixture", HASH);
    let demands = fixture_demands(record.package_hash);
    let d_ping = demands.iter().find(|d| d.leaf == "ping").unwrap();
    let d_boom = demands.iter().find(|d| d.leaf == "boom").unwrap();
    let field_ping = binding_field(d_ping.binding_id);
    let field_boom = binding_field(d_boom.binding_id);
    let input = base_input(
        sync_call_guest(&field_ping, &field_boom),
        vec![
            offer("ping", "ping", vec![], Shape::elem(TY_I32)),
            offer("boom", "boom", vec![], Shape::elem(TY_I32)),
        ],
        demands,
        vec![record],
    );
    let mut engine = Engine::builder(input).build().expect("component build");
    let out: i32 = engine.call_offer("ping", ()).expect("ping");
    assert_eq!(out, 42);
    let err = engine
        .call_offer::<_, i32>("boom", ())
        .expect_err("boom row fails");
    assert_eq!(err.kind, TrapKind::Panic);
    assert!(err.message.contains("boom"), "{}", err.message);
}

#[test]
fn component_wasi_async_pending_settles_through_component_wake() {
    let record = wasi_record("fixture", HASH);
    let demands = fixture_demands(record.package_hash);
    let d = demands
        .iter()
        .find(|d| d.leaf == "async_pending")
        .unwrap()
        .clone();
    let field = binding_field(d.binding_id);
    let mut input = base_input(
        async_task_guest(&field, 2),
        vec![
            offer("start_task", "start_task", vec![], Shape::elem(TY_I32)),
            offer("read_value", "read_value", vec![], Shape::elem(TY_I32)),
        ],
        demands,
        vec![record],
    );
    input.static_end = rut_abi::layout::STATIC_BASE + 0x10;
    let mut engine = Engine::builder(input).build().expect("component build");
    engine.clock_mode(ClockMode::Virtual);
    let _: i32 = engine.call_offer("start_task", ()).expect("start");
    assert_eq!(engine.pending(), 1);
    let mut reached_idle = false;
    for _ in 0..2_000 {
        match engine.drive(Wait::NonBlock).expect("drive") {
            DriveOutcome::Idle => {
                reached_idle = true;
                break;
            }
            DriveOutcome::Blocked { .. } => std::thread::sleep(Duration::from_millis(1)),
            DriveOutcome::Unwakeable => {
                panic!("component async row must register a WasiComponent wake source")
            }
        }
    }
    assert!(
        reached_idle,
        "component async row should settle through the worker wake"
    );
    assert_eq!(engine.pending(), 0);
    let v: i32 = engine.call_offer("read_value", ()).expect("read");
    assert_eq!(v, 9);

    // Idle cancel is idempotent, and reset recreates the component instance
    // with a fresh guest that can run another async row.
    engine.cancel_all().expect("idle cancel");
    engine.cancel_all().expect("idempotent idle cancel");
    engine.reset().expect("reset recreates guest and component");
    let _: i32 = engine
        .call_offer("start_task", ())
        .expect("start after reset");
    let mut reached_idle = false;
    for _ in 0..2_000 {
        match engine.drive(Wait::NonBlock).expect("drive after reset") {
            DriveOutcome::Idle => {
                reached_idle = true;
                break;
            }
            DriveOutcome::Blocked { .. } => std::thread::sleep(Duration::from_millis(1)),
            DriveOutcome::Unwakeable => panic!("recreated component future must stay wakeable"),
        }
    }
    assert!(reached_idle, "recreated component settles the async row");
    let v: i32 = engine
        .call_offer("read_value", ())
        .expect("read after reset");
    assert_eq!(v, 9);
}

const PENDING_HTTP_APP: &str = r#"
import { HttpClient } from "http";
import { launch_future } from "builtin";

async function job(url: str) -> nil {
    let c = HttpClient::new();
    let (_resp, _err) = await c.get(url).build().send();
}

offer function boot(url: str) -> i32 {
    launch_future(job(url));
    return 7;
}
"#;

fn http_component_engine() -> Engine {
    let mut program = Bundle::builder().root("app");
    let bundle =
        Bundle::parse(&rut_testkit::package_zip("http")).expect("parse http package source zip");
    for p in bundle.pkgs() {
        program = program.pkg(p.clone());
    }
    let app = Pkg::builder("app", PENDING_HTTP_APP)
        .manifest(Manifest::lib("app", &["http"]))
        .build();
    let compiled = Session::builder()
        .bundle(program.pkg(app).build())
        .build()
        .compile()
        .expect("compile http app");
    assert!(compiled.diags().is_empty(), "{}", compiled.render_diags());
    let limits = rut_host::Limits {
        fuel: 100_000_000,
        cancel_fuel: 1_000_000,
        heap_limit_bytes: Some(64 << 20),
    };
    Engine::builder(compiled.into_engine_input().expect("engine input"))
        .limits(limits)
        .build()
        .expect("component engine build")
}

/// A loopback HTTP server that accepts a connection, reads its request, and
/// holds the socket without answering until released (a deterministic pending
/// `wasi:http` send).
struct HangingServer {
    port: u16,
    accepted: mpsc::Receiver<()>,
    release: Option<mpsc::Sender<()>>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl HangingServer {
    fn start() -> HangingServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind hanging server");
        let port = listener.local_addr().expect("local addr").port();
        let (accepted_tx, accepted) = mpsc::channel();
        let (release, release_rx) = mpsc::channel::<()>();
        let handle = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let _ = accepted_tx.send(());
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let _ = release_rx.recv();
            }
        });
        HangingServer {
            port,
            accepted,
            release: Some(release),
            handle: Some(handle),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn wait_accepted(&self) {
        self.accepted
            .recv_timeout(Duration::from_secs(30))
            .expect("component http provider connected");
    }

    fn finish(mut self) {
        if let Some(tx) = self.release.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for HangingServer {
    fn drop(&mut self) {
        if let Some(tx) = self.release.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn answering_server() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind answering server");
    let port = listener.local_addr().expect("local addr").port();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            let _ = stream.flush();
        }
    });
    port
}

fn start_pending_request(engine: &mut Engine, server: &HangingServer, path: &str) {
    let out: i32 = engine
        .call_offer("boot", (server.url(path),))
        .expect("boot pending http request");
    assert_eq!(out, 7);
    assert!(engine.pending() > 0);
    // Drive until the guest task blocks on the pending component host future.
    match engine.drive(Wait::NonBlock).expect("drive pending request") {
        DriveOutcome::Blocked { .. } | DriveOutcome::Unwakeable => {}
        DriveOutcome::Idle => panic!("pending request should block the guest task"),
    }
    assert!(engine.pending() > 0);
    server.wait_accepted();
}

#[test]
fn component_wasi_pending_async_cancel_and_reset() {
    let mut engine = http_component_engine();

    // Pending component async row cancelled through Engine::cancel_all.
    let server = HangingServer::start();
    start_pending_request(&mut engine, &server, "/pending-cancel");
    engine
        .cancel_all()
        .expect("cancel pending component async row");
    assert_eq!(engine.pending(), 0);
    assert_eq!(
        engine.drive(Wait::NonBlock).expect("drive after cancel"),
        DriveOutcome::Idle
    );
    engine.cancel_all().expect("idempotent second cancel");
    server.finish();

    // Pending component async row reset/recreated through Engine::reset.
    let server = HangingServer::start();
    start_pending_request(&mut engine, &server, "/pending-reset");
    engine
        .reset()
        .expect("reset with pending component async row");
    assert_eq!(engine.pending(), 0);
    assert_eq!(
        engine.drive(Wait::NonBlock).expect("drive after reset"),
        DriveOutcome::Idle
    );
    server.finish();

    // The recreated component session still serves a fresh async HTTP row.
    let port = answering_server();
    let out: i32 = engine
        .call_offer("boot", (format!("http://127.0.0.1:{port}/ok"),))
        .expect("boot after reset");
    assert_eq!(out, 7);
    let _ = engine.drive(Wait::Block).expect("drive fresh request");
    assert_eq!(engine.pending(), 0);
}

#[test]
fn component_wasi_opaque_dedupe_and_reset() {
    let record = wasi_record("fixture", HASH);
    let demands = fixture_demands(record.package_hash);
    let d_new = demands.iter().find(|d| d.leaf == "opaque_new").unwrap();
    let d_echo = demands.iter().find(|d| d.leaf == "opaque_echo").unwrap();
    let field_new = binding_field(d_new.binding_id);
    let field_echo = binding_field(d_echo.binding_id);
    let input = base_input(
        opaque_guest(&field_new, &field_echo),
        vec![
            offer(
                "opaque_new",
                "opaque_new",
                vec![],
                Shape::elem(rut_abi::shape::TY_OPAQUE),
            ),
            offer(
                "opaque_echo",
                "opaque_echo",
                vec![Shape::elem(rut_abi::shape::TY_OPAQUE)],
                Shape::elem(rut_abi::shape::TY_OPAQUE),
            ),
        ],
        demands,
        vec![record],
    );
    let mut engine = Engine::builder(input).build().expect("component build");
    let tok: HostOpaque = engine.call_offer("opaque_new", ()).expect("new");
    assert!(!tok.is_nil());
    let h1 = tok.handle().expect("handle");
    let tok2: HostOpaque = engine
        .call_offer("opaque_echo", (tok.clone(),))
        .expect("echo");
    assert_eq!(tok2.handle().expect("handle2"), h1);
    drop(tok2);
    drop(tok);
    engine
        .reset()
        .expect("reset drops component opaque handles");
    let tok3: HostOpaque = engine
        .call_offer("opaque_new", ())
        .expect("new after reset");
    assert!(!tok3.is_nil());
}

#[test]
fn component_wasi_print_fixture_captures_stdout_line() {
    let record = wasi_record("print", HASH);
    let demand = print_demand(HASH);
    let field = binding_field(demand.binding_id);
    let input = base_input(
        log_guest(&field),
        vec![offer("log", "log", vec![], Shape::elem(TY_I32))],
        vec![demand],
        vec![record],
    );
    let mut engine = Engine::builder(input).build().expect("component build");
    let out: i32 = engine.call_offer("log", ()).expect("log");
    assert_eq!(out, 1);
    assert_eq!(engine.take_output_lines(), vec!["hi".to_owned()]);
}

#[test]
fn component_wasi_boot_refusals_and_policy_grants() {
    use rut_abi::capabilities::Capability;

    let base = wasi_record("fixture", HASH);

    // wrong target for kind wasi
    let mut wrong_target = base.clone();
    wrong_target.target = "wasm32-unknown-unknown".into();
    let err = Engine::builder(ping_input(wrong_target))
        .build()
        .err()
        .expect("wrong target refuses");
    assert_eq!(err.kind, TrapKind::ProviderProtocol);
    assert!(
        err.message.contains("not valid for kind wasi"),
        "{}",
        err.message
    );

    // a core module under kind wasi is refused as non-component
    let mut core = base.clone();
    core.artifact_bytes = fixture_artifact("fixture.web.wasm");
    core.artifact_sha256 = rut_host::sha256(&core.artifact_bytes);
    let err = Engine::builder(ping_input(core))
        .build()
        .err()
        .expect("core module under wasi refuses");
    assert_eq!(err.kind, TrapKind::ProviderProtocol);
    assert!(
        err.message.contains("not a WASI 0.3 component"),
        "{}",
        err.message
    );

    // an empty component has no rut:provider/api export
    let empty = wat::parse_str("(component)").expect("empty component wat");
    let mut missing_api = base.clone();
    missing_api.artifact_bytes = empty;
    missing_api.artifact_sha256 = rut_host::sha256(&missing_api.artifact_bytes);
    let err = Engine::builder(ping_input(missing_api))
        .build()
        .err()
        .expect("missing provider api refuses");
    assert_eq!(err.kind, TrapKind::ProviderProtocol);
    assert!(
        err.message
            .contains("missing exported rut:provider/api interface"),
        "{}",
        err.message
    );

    // a wrong-shaped export (not an interface instance) is refused
    let wrong_export = wat::parse_str(
        r#"(component
             (type $t (func))
             (core module $m (func (export "f")))
             (core instance $i (instantiate $m))
             (alias core export $i "f" (core func $cf))
             (func $f (type $t) (canon lift (core func $cf)))
             (export "rut:provider/api" (func $f)))"#,
    )
    .expect("wrong export component wat");
    let mut bad_export = base.clone();
    bad_export.artifact_bytes = wrong_export;
    bad_export.artifact_sha256 = rut_host::sha256(&bad_export.artifact_bytes);
    let err = Engine::builder(ping_input(bad_export))
        .build()
        .err()
        .expect("wrong export shape refuses");
    assert_eq!(err.kind, TrapKind::ProviderProtocol);
    assert!(
        err.message.contains("is not an interface instance"),
        "{}",
        err.message
    );

    // the real component imports wasi:cli, so omitting it from the manifest
    // row is an undeclared-import refusal
    let mut undeclared = base.clone();
    undeclared.imports = vec!["wasi:clocks".into(), "wasi:random".into()];
    let err = Engine::builder(ping_input(undeclared))
        .build()
        .err()
        .expect("undeclared import refuses");
    assert_eq!(err.kind, TrapKind::ProviderProtocol);
    assert!(
        err.message.contains("undeclared capability") && err.message.contains("wasi:cli"),
        "{}",
        err.message
    );

    // filesystem and sockets require an explicit exact-Spec grant
    for name in ["wasi:filesystem", "wasi:sockets"] {
        let cap = Capability::from_name(name).expect("catalog v2 capability");
        let mut rec = base.clone();
        rec.imports.push(name.into());
        let err = Engine::builder(ping_input(rec.clone()))
            .build()
            .err()
            .expect("default policy denies filesystem/sockets");
        assert_eq!(err.kind, TrapKind::ProviderProtocol);
        assert!(
            err.message.contains(name) && err.message.contains("denied by policy"),
            "{}",
            err.message
        );

        let mut policy = ProviderPolicy::new();
        policy
            .grant_wasi_capability("fixture", HASH, cap)
            .expect("exact-Spec grant");
        assert!(policy.wasi_granted("fixture", HASH, cap));
        if name == "wasi:filesystem" {
            Engine::builder(ping_input(rec))
                .provider_policy(policy)
                .build()
                .expect("granted capability boots");
        }
    }

    // a grant for an unknown package Spec is refused at boot
    let mut bad_policy = ProviderPolicy::new();
    bad_policy
        .grant_wasi_capability("fixture", HASH ^ 1, Capability::WasiSockets)
        .expect("policy holds the grant until validation");
    let err = Engine::builder(ping_input(base))
        .provider_policy(bad_policy)
        .build()
        .err()
        .expect("unknown Spec grant refuses");
    assert_eq!(err.kind, TrapKind::Invalid);
    assert!(
        err.message.contains("policy grant") && err.message.contains("unknown package"),
        "{}",
        err.message
    );

    // The real component artifact is a component-model binary, not a core
    // module.
    let record = wasi_record("fixture", HASH);
    assert_eq!(&record.artifact_bytes[..8], b"\0asm\x0d\0\x01\0");
}
