mod common;

use common::*;
use rut_abi::shape::Shape;
use rut_host::HostEngine;
use rut_wasmtime::Engine;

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
    (local.set $p (call $packet_alloc (int32.const 28)))
    (int32.store (local.get $p) (int32.const 0x5254504b))
    (int32.store (int32.add (local.get $p) (int32.const 4)) (int32.const 1))
    (int32.store (int32.add (local.get $p) (int32.const 8)) (int32.const 0))
    (int32.store (int32.add (local.get $p) (int32.const 12)) (int32.const 4))
    (int32.store (int32.add (local.get $p) (int32.const 16)) (int32.const 0))
    (int32.store (int32.add (local.get $p) (int32.const 20)) (int32.const 0))
    (int32.store (int32.add (local.get $p) (int32.const 24)) (int32.const 42))
    (local.get $p))
  (func (export "rut_poll") (param i32 i32 i32) (result i32) (int32.const 0)))
"#;
    wat::parse_str(wat).unwrap()
}

#[test]
fn wasmtime_basic_offer_packet_and_static_end() {
    let input = base_input(
        simple_offer_guest(),
        vec![offer(
            "main",
            "main",
            vec![],
            Shape::elem(rut_abi::shape::TY_INT32),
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
fn wasmtime_fuel_trap_reset_and_fresh_budget() {
    use rut_abi::shape::Shape;
    use rut_host::{Limits, TrapKind};
    let input = base_input(
        fuel_guest(),
        vec![offer(
            "fuel",
            "fuel",
            vec![],
            Shape::elem(rut_abi::shape::TY_INT32),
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
fn wasmtime_fatal_out_of_memory_trap_resets_and_recovers() {
    use rut_abi::shape::Shape;
    use rut_host::TrapKind;
    let input = base_input(
        oom_guest(),
        vec![
            offer("oom", "oom", vec![], Shape::elem(rut_abi::shape::TY_INT32)),
            offer("ok", "ok", vec![], Shape::elem(rut_abi::shape::TY_INT32)),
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
fn wasmtime_async_ready_host_future() {
    use rut_abi::provider::ProviderKind;
    use rut_abi::shape::Shape;
    let record = fixture_record(
        ProviderKind::Wasi,
        "wasm32-wasip3",
        "host/wasi/wasm32-wasip3/fixture.wasi.wasm",
        "fixture.wasi.wasm",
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
            Shape::elem(rut_abi::shape::TY_INT32),
        )],
        demands,
        vec![record],
    );
    let mut engine = Engine::builder(input).build().expect("build");
    let out: i32 = engine.call_offer("async_ready", ()).expect("async ready");
    assert_eq!(out, 15);
}

#[test]
fn wasmtime_wasi_component_sync_and_stdout_lines() {
    use rut_abi::provider::ProviderKind;
    use rut_abi::shape::Shape;
    let hash = 0x2222_3333_4444_5555;
    let record = provider_record(
        "console_fixture",
        "console_fixture",
        hash,
        ProviderKind::Wasi,
        "wasm32-wasip3",
        "host/wasi/wasm32-wasip3/console_fixture.wasi.wasm",
        "console_fixture.wasi.wasm",
        &["wasi:cli", "wasi:clocks", "wasi:random"],
    );
    let demands = console_demands(hash);
    let field = binding_field(demands[0].binding_id);
    let input = base_input(
        say_guest(&field),
        vec![offer(
            "say",
            "say",
            vec![],
            Shape::elem(rut_abi::shape::TY_STRING),
        )],
        demands.clone(),
        vec![record.clone()],
    );
    let mut engine = Engine::builder(input).build().expect("wasi build");
    let out: rut_host::RutStringHandle = engine.call_offer("say", ()).expect("say");
    assert_eq!(out.as_str(), "say:hi");

    let field_log = binding_field(demands[1].binding_id);
    let input = base_input(
        log_guest(&field_log),
        vec![offer(
            "log",
            "log",
            vec![],
            Shape::elem(rut_abi::shape::TY_INT32),
        )],
        demands,
        vec![record],
    );
    let mut engine = Engine::builder(input).build().expect("wasi build 2");
    let out: i32 = engine.call_offer("log", ()).expect("log");
    assert_eq!(out, 1);
    assert_eq!(engine.take_output_lines(), vec!["hi".to_owned()]);
}

#[test]
fn wasmtime_provider_refusal_paths() {
    use rut_abi::provider::ProviderKind;
    use rut_abi::shape::Shape;
    use rut_host::TrapKind;
    let record = fixture_record(
        ProviderKind::Wasi,
        "wasm32-wasip3",
        "host/wasi/wasm32-wasip3/fixture.wasi.wasm",
        "fixture.wasi.wasm",
    );
    let demands = fixture_demands(record.package_hash);
    let field = binding_field(demands[0].binding_id);
    let module = ping_guest(&field);
    let offers = vec![offer(
        "ping",
        "ping",
        vec![],
        Shape::elem(rut_abi::shape::TY_INT32),
    )];

    // sha mismatch
    let mut bad = record.clone();
    bad.artifact_sha256[0] ^= 0xff;
    let input = base_input(module.clone(), offers.clone(), demands.clone(), vec![bad]);
    let err = Engine::builder(input).build().err().expect("sha");
    assert_eq!(err.kind, TrapKind::ProviderProtocol);

    // wrong abi
    let mut bad_abi = record.clone();
    bad_abi.abi = 2;
    let input = base_input(
        module.clone(),
        offers.clone(),
        demands.clone(),
        vec![bad_abi],
    );
    let err = Engine::builder(input).build().err().expect("abi");
    assert!(err.message.contains("abi"));

    // duplicate provider rows
    let input = base_input(
        module.clone(),
        offers.clone(),
        demands.clone(),
        vec![record.clone(), record.clone()],
    );
    let err = Engine::builder(input).build().err().expect("dup");
    assert!(err.message.contains("duplicate"));

    // extra/missing descriptor rows
    let mut short = demands.clone();
    short.pop();
    let input = base_input(module.clone(), offers.clone(), short, vec![record.clone()]);
    let err = Engine::builder(input).build().err().expect("rows");
    assert!(err.message.contains("extra rows:"));
    assert!(err.message.contains("extra row (row_hash"));
    assert!(err.message.contains("type_params"));
    assert!(err.message.contains("is_async"));
    assert!(!err.message.contains("descriptor rows"));

    // missing provider
    let input = base_input(module.clone(), offers.clone(), demands.clone(), vec![]);
    let err = Engine::builder(input).build().err().expect("missing");
    assert_eq!(err.kind, TrapKind::ProviderProtocol);
    assert!(
        err.message.contains(&format!(
            "no wasi provider selected for demanded package fixture spec {:016x}",
            record.package_hash
        )),
        "{}",
        err.message
    );

    // web-wasm artifact on the host engine is refused: only wasi is selected.
    let web = fixture_record(
        ProviderKind::WebWasm,
        "wasm32-unknown-unknown",
        "host/web-wasm/fixture.web.wasm",
        "fixture.web.wasm",
    );
    let input = base_input(module, offers, demands, vec![web]);
    let err = Engine::builder(input).build().err().expect("web refused");
    assert_eq!(err.kind, TrapKind::ProviderProtocol);
    assert!(
        err.message.contains(&format!(
            "no wasi provider selected for demanded package fixture spec {:016x}",
            record.package_hash
        )),
        "{}",
        err.message
    );
}

#[test]
fn wasmtime_timer_and_clock_virtual_drive() {
    use rut_abi::shape::Shape;
    use rut_host::{ClockMode, DriveOutcome, Wait};
    let mut input = base_input(
        timer_guest(),
        vec![
            offer(
                "start_timer",
                "start_timer",
                vec![],
                Shape::elem(rut_abi::shape::TY_INT32),
            ),
            offer(
                "read_value",
                "read_value",
                vec![],
                Shape::elem(rut_abi::shape::TY_INT32),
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
    engine.set_now(10);
    let out = engine.drive(Wait::NonBlock).expect("drive 2");
    assert_eq!(out, DriveOutcome::Idle);
    let v: i32 = engine.call_offer("read_value", ()).expect("read");
    assert_eq!(v, 77);
}

#[test]
fn wasmtime_bytes_handoff() {
    use rut_abi::provider::ProviderKind;
    use rut_abi::shape::Shape;
    let record = fixture_record(
        ProviderKind::Wasi,
        "wasm32-wasip3",
        "host/wasi/wasm32-wasip3/fixture.wasi.wasm",
        "fixture.wasi.wasm",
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
