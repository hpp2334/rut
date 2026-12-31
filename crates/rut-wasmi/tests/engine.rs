mod common;

use common::*;
use rut_abi::shape::Shape;
use rut_host::HostEngine;
use rut_wasmi::Engine;

fn simple_offer_guest() -> Vec<u8> {
    let wat = r#"
(module
  (import "rut:memory" "memory" (memory 0))
  (import "rut:table" "table" (table 2 2 funcref))
  (import "rut:runtime" "rut_runtime_packet_alloc" (func $packet_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_fuel_exhausted" (func $fuel_exhausted))
  (import "rut:runtime" "__fuel" (global $fuel (mut i64)))
  (import "rut:runtime" "__fuel_used" (global $fuel_used (mut i64)))
  (export "memory" (memory 0))
  (func (export "main") (param i32 i32) (result i32)
    (local $p i32)
    (local.set $p (call $packet_alloc (i32.const 28)))
    (i32.store (local.get $p) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $p) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $p) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 12)) (i32.const 4))
    (i32.store (i32.add (local.get $p) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 24)) (i32.const 42))
    (local.get $p))
  (func (export "rut_poll") (param i32 i32 i32) (result i32) (i32.const 0)))
"#;
    wat::parse_str(wat).unwrap()
}

#[test]
fn wasmi_basic_offer_packet_and_static_end() {
    let input = base_input(
        simple_offer_guest(),
        vec![offer(
            "main",
            "main",
            vec![],
            Shape::elem(rut_abi::shape::TY_I32),
        )],
        vec![],
        vec![],
    );
    let mut engine = Engine::builder(input).build().expect("engine builds");
    let out: i32 = engine.call_offer("main", ()).expect("call main");
    assert_eq!(out, 42);
    assert_eq!(engine.pending(), 0);
    assert_eq!(engine.next_deadline(), None);
}

#[test]
fn wasmi_provider_sync_ping_roundtrip() {
    use rut_abi::provider::ProviderKind;
    use rut_abi::shape::Shape;
    let record = fixture_record(
        ProviderKind::WebWasm,
        "wasm32-unknown-unknown",
        "host/web-wasm/fixture.web.wasm",
        "fixture.web.wasm",
    );
    let demands = fixture_demands(record.package_hash);
    let field = binding_field(demands[0].binding_id);
    let input = base_input(
        ping_guest(&field),
        vec![offer(
            "ping",
            "ping",
            vec![],
            Shape::elem(rut_abi::shape::TY_I32),
        )],
        demands,
        vec![record],
    );
    let mut engine = Engine::builder(input).build().expect("build");
    let out: i32 = engine.call_offer("ping", ()).expect("ping");
    assert_eq!(out, 42);
}

#[test]
fn wasmi_fuel_trap_reset_and_fresh_budget() {
    use rut_abi::shape::Shape;
    use rut_host::{Limits, TrapKind};
    let input = base_input(
        fuel_guest(),
        vec![offer(
            "fuel",
            "fuel",
            vec![],
            Shape::elem(rut_abi::shape::TY_I32),
        )],
        vec![],
        vec![],
    );
    let limits = Limits {
        fuel: 1,
        cancel_fuel: 100,
        heap_limit_bytes: None,
    };
    let mut engine = Engine::builder(input)
        .limits(limits)
        .build()
        .expect("build");
    let err = engine.call_offer::<_, i32>("fuel", ()).unwrap_err();
    assert_eq!(err.kind, TrapKind::OutOfFuel);
    assert_eq!(engine.pending(), 0);
    engine.set_fuel(4).expect("set fuel");
    let out: i32 = engine.call_offer("fuel", ()).expect("fresh retry");
    assert_eq!(out, 0);
    assert!(engine.fuel_used() >= 3);
}

#[test]
fn wasmi_fatal_out_of_memory_trap_resets_and_recovers() {
    use rut_abi::shape::Shape;
    use rut_host::TrapKind;
    let input = base_input(
        oom_guest(),
        vec![
            offer("oom", "oom", vec![], Shape::elem(rut_abi::shape::TY_I32)),
            offer("ok", "ok", vec![], Shape::elem(rut_abi::shape::TY_I32)),
        ],
        vec![],
        vec![],
    );
    let mut engine = Engine::builder(input).build().expect("build");
    let err = engine.call_offer::<_, i32>("oom", ()).unwrap_err();
    assert_eq!(err.kind, TrapKind::OutOfMemory);
    let ok: i32 = engine.call_offer("ok", ()).expect("ok after reset");
    assert_eq!(ok, 5);
}

#[test]
fn wasmi_async_ready_host_future() {
    use rut_abi::provider::ProviderKind;
    use rut_abi::shape::Shape;
    let record = fixture_record(
        ProviderKind::WebWasm,
        "wasm32-unknown-unknown",
        "host/web-wasm/fixture.web.wasm",
        "fixture.web.wasm",
    );
    let demands = fixture_demands(record.package_hash);
    let d = demands
        .iter()
        .find(|d| d.leaf == "async_ready")
        .unwrap()
        .clone();
    let field = binding_field(d.binding_id);
    let input = base_input(
        async_ready_guest(&field),
        vec![offer(
            "async_ready",
            "async_ready",
            vec![],
            Shape::elem(rut_abi::shape::TY_I32),
        )],
        demands,
        vec![record],
    );
    let mut engine = Engine::builder(input).build().expect("build");
    let out: i32 = engine.call_offer("async_ready", ()).expect("async ready");
    assert_eq!(out, 15);
}

#[test]
fn wasmi_unwakeable_pending_outcome_and_cancel() {
    use rut_abi::provider::ProviderKind;
    use rut_abi::shape::Shape;
    use rut_host::{ClockMode, DriveOutcome, TrapKind, Wait};
    let record = fixture_record(
        ProviderKind::WebWasm,
        "wasm32-unknown-unknown",
        "host/web-wasm/fixture.web.wasm",
        "fixture.web.wasm",
    );
    let demands = fixture_demands(record.package_hash);
    let d = demands
        .iter()
        .find(|d| d.leaf == "async_cancel")
        .unwrap()
        .clone();
    let field = binding_field(d.binding_id);
    let mut input = base_input(
        async_task_guest(&field, 3),
        vec![
            offer(
                "start_task",
                "start_task",
                vec![],
                Shape::elem(rut_abi::shape::TY_I32),
            ),
            offer(
                "read_value",
                "read_value",
                vec![],
                Shape::elem(rut_abi::shape::TY_I32),
            ),
        ],
        demands,
        vec![record],
    );
    input.static_end = rut_abi::layout::STATIC_BASE + 0x10;
    let mut engine = Engine::builder(input).build().expect("build");
    engine.clock_mode(ClockMode::Virtual);
    let _: i32 = engine.call_offer("start_task", ()).expect("start");
    assert_eq!(engine.pending(), 1);
    let out = engine.drive(Wait::NonBlock).expect("drive");
    assert_eq!(out, DriveOutcome::Unwakeable);
    assert_eq!(engine.pending(), 1);
    engine.cancel_all().expect("cancel all");
    assert_eq!(engine.pending(), 0);
    // Terminal trap path from UnwakeablePending requires top-level conversion;
    // explicit reset returns to a clean idle engine.
    engine.reset().expect("reset");
    let _ = TrapKind::UnwakeablePending;
}

struct MockConsole {
    logs: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}
impl rut_host::CapabilityHost for MockConsole {
    fn console_log(&self, line: &str) {
        self.logs.lock().unwrap().push(line.to_owned());
    }
}

#[test]
fn wasmi_web_console_provider_and_str_handoff() {
    use rut_abi::provider::ProviderKind;
    use rut_abi::shape::Shape;
    let hash = 0x1111_2222_3333_4444;
    let record = provider_record(
        "console_fixture",
        "console_fixture",
        hash,
        ProviderKind::WebWasm,
        "wasm32-unknown-unknown",
        "host/web-wasm/console_fixture.web.wasm",
        "console_fixture.web.wasm",
        &["browser:console", "browser:fetch"],
    );
    let demands = console_demands(hash);
    let field = binding_field(demands[0].binding_id);
    let input = base_input(
        say_guest(&field),
        vec![offer(
            "say",
            "say",
            vec![],
            Shape::elem(rut_abi::shape::TY_STR),
        )],
        demands,
        vec![record],
    );
    let logs = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mock = MockConsole { logs: logs.clone() };
    let mut engine = Engine::builder(input)
        .capability_host(mock)
        .build()
        .expect("build");
    let out: rut_host::RutStrHandle = engine.call_offer("say", ()).expect("say");
    assert_eq!(out.as_str(), "say:hi");
    assert_eq!(&logs.lock().unwrap()[..], &["hi".to_owned()]);
    assert_eq!(engine.take_output_lines(), vec!["hi".to_owned()]);
}

#[test]
fn wasmi_provider_refusal_paths() {
    use rut_abi::provider::ProviderKind;
    use rut_abi::shape::Shape;
    use rut_host::{ProviderPolicy, TrapKind};
    let hash = 0x1111_2222_3333_4444;
    let record = provider_record(
        "console_fixture",
        "console_fixture",
        hash,
        ProviderKind::WebWasm,
        "wasm32-unknown-unknown",
        "host/web-wasm/console_fixture.web.wasm",
        "console_fixture.web.wasm",
        &["browser:console", "browser:fetch"],
    );
    let demands = console_demands(hash);
    let field = binding_field(demands[0].binding_id);
    let module = say_guest(&field);
    let offers = vec![offer(
        "say",
        "say",
        vec![],
        Shape::elem(rut_abi::shape::TY_STR),
    )];

    // capability denied by policy
    let mut policy = ProviderPolicy::new();
    policy.set_browser_grants(&[]).unwrap();
    let input = base_input(
        module.clone(),
        offers.clone(),
        demands.clone(),
        vec![record.clone()],
    );
    let err = Engine::builder(input)
        .provider_policy(policy)
        .build()
        .err()
        .expect("denied");
    assert_eq!(err.kind, TrapKind::ProviderProtocol);
    assert!(err.message.contains("denied"));

    // wrong target
    let mut bad_target = record.clone();
    bad_target.target = "wasm32-wasip3".into();
    let input = base_input(
        module.clone(),
        offers.clone(),
        demands.clone(),
        vec![bad_target],
    );
    let err = Engine::builder(input).build().err().expect("target");
    assert!(err.message.contains("target"));

    // missing provider
    let input = base_input(module, offers, demands, vec![]);
    let err = Engine::builder(input).build().err().expect("missing");
    assert!(err.message.contains("no web-wasm provider"));
}

#[test]
fn wasmi_timer_and_clock_virtual_drive() {
    use rut_abi::shape::Shape;
    use rut_host::{ClockMode, DriveOutcome, Wait};
    let mut input = base_input(
        timer_guest(),
        vec![
            offer(
                "start_timer",
                "start_timer",
                vec![],
                Shape::elem(rut_abi::shape::TY_I32),
            ),
            offer(
                "read_value",
                "read_value",
                vec![],
                Shape::elem(rut_abi::shape::TY_I32),
            ),
        ],
        vec![],
        vec![],
    );
    input.static_end = rut_abi::layout::STATIC_BASE + 0x10;
    let mut engine = Engine::builder(input).build().expect("build");
    engine.clock_mode(ClockMode::Virtual);
    engine.set_now(0);
    let _: i32 = engine.call_offer("start_timer", ()).expect("start");
    assert_eq!(engine.pending(), 1);
    let out = engine.drive(Wait::NonBlock).expect("drive");
    assert_eq!(
        out,
        DriveOutcome::Blocked {
            next_deadline: Some(10)
        }
    );
    assert_eq!(engine.next_deadline(), Some(10));
    engine.set_now(10);
    let out = engine.drive(Wait::NonBlock).expect("drive 2");
    assert_eq!(out, DriveOutcome::Idle);
    assert_eq!(engine.pending(), 0);
    let v: i32 = engine.call_offer("read_value", ()).expect("read");
    assert_eq!(v, 77);
}

#[test]
fn wasmi_opaque_handoff_dedupe_and_drop() {
    use rut_abi::provider::ProviderKind;
    use rut_abi::shape::Shape;
    let record = fixture_record(
        ProviderKind::WebWasm,
        "wasm32-unknown-unknown",
        "host/web-wasm/fixture.web.wasm",
        "fixture.web.wasm",
    );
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
    let mut engine = Engine::builder(input).build().expect("build");
    let tok: rut_host::HostOpaque = engine.call_offer("opaque_new", ()).expect("new");
    assert!(!tok.is_nil());
    let h1 = tok.handle().expect("handle");
    assert!(h1 > 0);
    let tok2: rut_host::HostOpaque = engine
        .call_offer("opaque_echo", (tok.clone(),))
        .expect("echo");
    let h2 = tok2.handle().expect("handle2");
    assert_eq!(
        h1, h2,
        "provider handles round-trip identity via global dedupe"
    );
    drop(tok2);
    drop(tok);
    engine.reset().expect("reset flushes opaque drop");
}

#[test]
fn wasmi_bytes_handoff() {
    use rut_abi::provider::ProviderKind;
    use rut_abi::shape::Shape;
    let record = fixture_record(
        ProviderKind::WebWasm,
        "wasm32-unknown-unknown",
        "host/web-wasm/fixture.web.wasm",
        "fixture.web.wasm",
    );
    let demands = fixture_demands(record.package_hash);
    let d = demands.iter().find(|d| d.leaf == "echo_bytes").unwrap();
    let field = binding_field(d.binding_id);
    let input = base_input(
        bytes_guest(&field),
        vec![offer(
            "echo_bytes",
            "echo_bytes",
            vec![],
            Shape::elem(rut_abi::shape::TY_BYTES),
        )],
        demands,
        vec![record],
    );
    let mut engine = Engine::builder(input).build().expect("build");
    let out: rut_host::RutBytesHandle = engine.call_offer("echo_bytes", ()).expect("bytes");
    assert_eq!(out.as_slice(), &[7, 7]);
}

struct MockFetch;

impl rut_host::CapabilityHost for MockFetch {
    fn fetch_start(
        &self,
        _method: &str,
        _url: &str,
        _headers: &[(String, String)],
        _body: &[u8],
    ) -> i32 {
        7
    }
    fn fetch_status(&self, id: i32) -> i32 {
        if id == 7 {
            0
        } else {
            -1
        }
    }
    fn fetch_result_len(&self, id: i32) -> i64 {
        if id == 7 {
            0
        } else {
            -1
        }
    }
    fn fetch_take(&self, _id: i32, _out: &mut [u8]) -> (i32, i64) {
        (
            rut_abi::capabilities::RutFetchTakeStatus::Pending.as_i32(),
            0,
        )
    }
    fn fetch_cancel(&self, _id: i32) {}
}

#[test]
fn wasmi_web_fetch_pending_id_is_a_wake_source() {
    use rut_abi::provider::ProviderKind;
    use rut_abi::shape::Shape;
    use rut_host::{ClockMode, DriveOutcome, Wait};
    let record = fixture_record(
        ProviderKind::WebWasm,
        "wasm32-unknown-unknown",
        "host/web-wasm/fixture.web.wasm",
        "fixture.web.wasm",
    );
    let demands = fixture_demands(record.package_hash);
    let d = demands
        .iter()
        .find(|d| d.leaf == "async_fetch")
        .unwrap()
        .clone();
    let field = binding_field(d.binding_id);
    let mut input = base_input(
        async_task_guest(&field, 4),
        vec![
            offer(
                "start_task",
                "start_task",
                vec![],
                Shape::elem(rut_abi::shape::TY_I32),
            ),
            offer(
                "read_value",
                "read_value",
                vec![],
                Shape::elem(rut_abi::shape::TY_I32),
            ),
        ],
        demands,
        vec![record],
    );
    input.static_end = rut_abi::layout::STATIC_BASE + 0x10;
    let mut engine = Engine::builder(input)
        .capability_host(MockFetch)
        .build()
        .expect("build");
    engine.clock_mode(ClockMode::Virtual);
    let _: i32 = engine.call_offer("start_task", ()).expect("start");
    assert_eq!(engine.pending(), 1);
    assert_eq!(
        engine.drive(Wait::NonBlock).expect("drive"),
        DriveOutcome::Blocked {
            next_deadline: None
        }
    );
    assert_eq!(engine.pending(), 1);
    engine.cancel_all().expect("cancel");
    assert_eq!(engine.pending(), 0);
}

#[test]
fn wasmi_rust_only_declaration_fails_missing_web_wasm() {
    use rut_abi::provider::ProviderKind;
    use rut_abi::shape::Shape;
    use rut_host::{RustProviderDecl, TrapKind};
    let record = fixture_record(
        ProviderKind::WebWasm,
        "wasm32-unknown-unknown",
        "host/web-wasm/fixture.web.wasm",
        "fixture.web.wasm",
    );
    let hash = record.package_hash;
    let demands = fixture_demands(hash);
    let field = binding_field(demands[0].binding_id);
    let mut input = base_input(
        ping_guest(&field),
        vec![offer(
            "ping",
            "ping",
            vec![],
            Shape::elem(rut_abi::shape::TY_I32),
        )],
        demands,
        vec![],
    );
    input.rust_declarations.push(RustProviderDecl {
        package_name: "fixture".into(),
        package_hash: hash,
        abi: 1,
    });
    let err = Engine::builder(input)
        .build()
        .err()
        .expect("rust-only demands cannot boot in the browser engine");
    assert_eq!(err.kind, TrapKind::ProviderProtocol);
    assert!(
        err.message.contains(&format!(
            "no web-wasm provider for demanded package fixture spec {hash:016x}"
        )),
        "{}",
        err.message
    );
}

#[test]
fn wasmi_rust_declaration_with_web_wasm_selects_web_wasm() {
    use rut_abi::provider::ProviderKind;
    use rut_abi::shape::Shape;
    use rut_host::RustProviderDecl;
    let record = fixture_record(
        ProviderKind::WebWasm,
        "wasm32-unknown-unknown",
        "host/web-wasm/fixture.web.wasm",
        "fixture.web.wasm",
    );
    let hash = record.package_hash;
    let demands = fixture_demands(hash);
    let field = binding_field(demands[0].binding_id);
    let mut input = base_input(
        ping_guest(&field),
        vec![offer(
            "ping",
            "ping",
            vec![],
            Shape::elem(rut_abi::shape::TY_I32),
        )],
        demands,
        vec![record],
    );
    input.rust_declarations.push(RustProviderDecl {
        package_name: "fixture".into(),
        package_hash: hash,
        abi: 1,
    });
    let mut engine = Engine::builder(input)
        .build()
        .expect("browser engine ignores the rust declaration and loads web-wasm");
    let out: i32 = engine.call_offer("ping", ()).expect("ping");
    assert_eq!(out, 42);
}

#[test]
fn wasmi_browser_ignores_wasi_and_native_records() {
    use rut_abi::provider::ProviderKind;
    use rut_abi::shape::Shape;
    use rut_host::TrapKind;
    let hash = 0xfeed_beef_1234_5678u64;
    let demands = fixture_demands(hash);
    let field = binding_field(demands[0].binding_id);
    let module = ping_guest(&field);
    let offers = vec![offer(
        "ping",
        "ping",
        vec![],
        Shape::elem(rut_abi::shape::TY_I32),
    )];
    let triple = rut_host::host_target_triple();
    let wasi = fixture_record(
        ProviderKind::Wasi,
        "wasm32-wasip3",
        "host/wasi/wasm32-wasip3/fixture.wasi.wasm",
        "fixture.wasi.wasm",
    );
    let native = fixture_record(
        ProviderKind::Native,
        triple,
        &format!("host/native/{triple}/libfixture_provider.so"),
        "libfixture_provider.so",
    );
    for record in [wasi.clone(), native.clone()] {
        let input = base_input(
            module.clone(),
            offers.clone(),
            demands.clone(),
            vec![record],
        );
        let err = Engine::builder(input)
            .build()
            .err()
            .expect("browser/wasmi never loads wasi or native artifacts");
        assert_eq!(err.kind, TrapKind::ProviderProtocol);
        assert!(
            err.message.contains(&format!(
                "no web-wasm provider for demanded package fixture spec {hash:016x}"
            )),
            "{}",
            err.message
        );
    }

    // Rust records belong on the declaration lane, not the artifact lane.
    let rust_record = rut_host::ProviderRecord {
        package_name: "fixture".into(),
        package_hash: hash,
        kind: ProviderKind::Rust,
        target: String::new(),
        artifact_path: String::new(),
        abi: 1,
        imports: Vec::new(),
        artifact_sha256: [0u8; 32],
        artifact_bytes: Vec::new(),
    };
    let err = Engine::builder(base_input(
        module.clone(),
        offers.clone(),
        demands.clone(),
        vec![rust_record],
    ))
    .build()
    .err()
    .expect("kind rust cannot ride the artifact provider list");
    assert_eq!(err.kind, TrapKind::ProviderProtocol);
    assert!(
        err.message
            .contains("kind rust must ride rust_declarations, not artifact providers"),
        "{}",
        err.message
    );

    // With a web-wasm record alongside wasi/native rows, only web-wasm loads.
    let web = fixture_record(
        ProviderKind::WebWasm,
        "wasm32-unknown-unknown",
        "host/web-wasm/fixture.web.wasm",
        "fixture.web.wasm",
    );
    let input = base_input(module, offers, demands, vec![wasi, native, web]);
    let mut engine = Engine::builder(input)
        .build()
        .expect("browser selects web-wasm and ignores wasi/native records");
    let out: i32 = engine.call_offer("ping", ()).expect("ping");
    assert_eq!(out, 42);
}
