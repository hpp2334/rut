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
fn wasmtime_basic_offer_packet_and_static_end() {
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
fn wasmtime_provider_sync_ping_roundtrip() {
    use rut_abi::provider::ProviderKind;
    use rut_abi::shape::Shape;
    let target = rut_host::host_target_triple().to_owned();
    let ext = if cfg!(target_os = "macos") {
        "dylib"
    } else if cfg!(windows) {
        "dll"
    } else {
        "so"
    };
    let record = fixture_record(
        ProviderKind::Native,
        &target,
        &format!("host/native/{target}/libfixture_provider.{ext}"),
        &format!("libfixture_provider.{ext}"),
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
        vec![record.clone()],
    );
    let mut policy = rut_host::ProviderPolicy::new();
    policy
        .allow_native(
            &record.package_name,
            record.package_hash,
            record.artifact_sha256,
        )
        .expect("allow native");
    let mut engine = Engine::builder(input)
        .provider_policy(policy)
        .build()
        .expect("build");
    let out: i32 = engine.call_offer("ping", ()).expect("ping");
    assert_eq!(out, 42);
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
fn wasmtime_fatal_out_of_memory_trap_resets_and_recovers() {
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
fn wasmtime_async_ready_host_future() {
    use rut_abi::provider::ProviderKind;
    use rut_abi::shape::Shape;
    let target = rut_host::host_target_triple().to_owned();
    let ext = if cfg!(target_os = "macos") {
        "dylib"
    } else if cfg!(windows) {
        "dll"
    } else {
        "so"
    };
    let record = fixture_record(
        ProviderKind::Native,
        &target,
        &format!("host/native/{target}/libfixture_provider.{ext}"),
        &format!("libfixture_provider.{ext}"),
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
        vec![record.clone()],
    );
    let mut policy = rut_host::ProviderPolicy::new();
    policy
        .allow_native(
            &record.package_name,
            record.package_hash,
            record.artifact_sha256,
        )
        .unwrap();
    let mut engine = Engine::builder(input)
        .provider_policy(policy)
        .build()
        .expect("build");
    let out: i32 = engine.call_offer("async_ready", ()).expect("async ready");
    assert_eq!(out, 15);
}

#[test]
fn wasmtime_native_async_pending_task_settles_and_reads_value() {
    use rut_abi::provider::ProviderKind;
    use rut_abi::shape::Shape;
    use rut_host::{ClockMode, DriveOutcome, Wait};
    let target = rut_host::host_target_triple().to_owned();
    let ext = if cfg!(target_os = "macos") {
        "dylib"
    } else if cfg!(windows) {
        "dll"
    } else {
        "so"
    };
    let record = fixture_record(
        ProviderKind::Native,
        &target,
        &format!("host/native/{target}/libfixture_provider.{ext}"),
        &format!("libfixture_provider.{ext}"),
    );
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
        vec![record.clone()],
    );
    input.static_end = rut_abi::layout::STATIC_BASE + 0x10;
    let mut policy = rut_host::ProviderPolicy::new();
    policy
        .allow_native(
            &record.package_name,
            record.package_hash,
            record.artifact_sha256,
        )
        .unwrap();
    let mut engine = Engine::builder(input)
        .provider_policy(policy)
        .build()
        .expect("build");
    engine.clock_mode(ClockMode::Virtual);
    let _: i32 = engine.call_offer("start_task", ()).expect("start");
    assert_eq!(engine.pending(), 1);
    let mut reached_idle = false;
    for _ in 0..200 {
        match engine.drive(Wait::NonBlock).expect("drive") {
            DriveOutcome::Idle => {
                reached_idle = true;
                break;
            }
            DriveOutcome::Blocked { .. } | DriveOutcome::Unwakeable => {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
    }
    assert!(reached_idle, "async pending task should settle");
    let v: i32 = engine.call_offer("read_value", ()).expect("read");
    assert_eq!(v, 9);
    // Let the fixture's detached resolver thread return from its wake call
    // before the engine drops and dlclose()s the native provider library.
    std::thread::sleep(std::time::Duration::from_millis(20));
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
            Shape::elem(rut_abi::shape::TY_STR),
        )],
        demands.clone(),
        vec![record.clone()],
    );
    let mut engine = Engine::builder(input).build().expect("wasi build");
    let out: rut_host::RutStrHandle = engine.call_offer("say", ()).expect("say");
    assert_eq!(out.as_str(), "say:hi");

    let field_log = binding_field(demands[1].binding_id);
    let input = base_input(
        log_guest(&field_log),
        vec![offer(
            "log",
            "log",
            vec![],
            Shape::elem(rut_abi::shape::TY_I32),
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
    use rut_host::{ProviderPolicy, TrapKind};
    let target = rut_host::host_target_triple().to_owned();
    let ext = if cfg!(target_os = "macos") {
        "dylib"
    } else if cfg!(windows) {
        "dll"
    } else {
        "so"
    };
    let record = fixture_record(
        ProviderKind::Native,
        &target,
        &format!("host/native/{target}/libfixture_provider.{ext}"),
        &format!("libfixture_provider.{ext}"),
    );
    let demands = fixture_demands(record.package_hash);
    let field = binding_field(demands[0].binding_id);
    let module = ping_guest(&field);
    let offers = vec![offer(
        "ping",
        "ping",
        vec![],
        Shape::elem(rut_abi::shape::TY_I32),
    )];

    // native denied by policy default
    let input = base_input(
        module.clone(),
        offers.clone(),
        demands.clone(),
        vec![record.clone()],
    );
    let err = Engine::builder(input).build().err().expect("denied");
    assert_eq!(err.kind, TrapKind::ProviderProtocol);
    assert!(err.message.contains("not allowlisted"));

    // sha mismatch
    let mut bad_sha = record.clone();
    let mut bad = record.clone();
    bad.artifact_sha256[0] ^= 0xff;
    bad_sha.artifact_sha256[0] ^= 0xff;
    let mut policy = ProviderPolicy::new();
    policy
        .allow_native(&bad.package_name, bad.package_hash, bad.artifact_sha256)
        .ok();
    let input = base_input(module.clone(), offers.clone(), demands.clone(), vec![bad]);
    let err = Engine::builder(input)
        .provider_policy(policy)
        .build()
        .err()
        .expect("sha");
    assert_eq!(err.kind, TrapKind::ProviderProtocol);

    // wrong abi
    let mut bad_abi = record.clone();
    bad_abi.abi = 2;
    let mut policy = ProviderPolicy::new();
    policy
        .allow_native(
            &record.package_name,
            record.package_hash,
            record.artifact_sha256,
        )
        .ok();
    let input = base_input(
        module.clone(),
        offers.clone(),
        demands.clone(),
        vec![bad_abi],
    );
    let err = Engine::builder(input)
        .provider_policy(policy)
        .build()
        .err()
        .expect("abi");
    assert!(err.message.contains("abi"));

    // duplicate provider rows
    let mut policy = ProviderPolicy::new();
    policy
        .allow_native(
            &record.package_name,
            record.package_hash,
            record.artifact_sha256,
        )
        .ok();
    let input = base_input(
        module.clone(),
        offers.clone(),
        demands.clone(),
        vec![record.clone(), record.clone()],
    );
    let err = Engine::builder(input)
        .provider_policy(policy)
        .build()
        .err()
        .expect("dup");
    assert!(err.message.contains("duplicate"));

    // extra/missing descriptor rows
    let mut short = demands.clone();
    short.pop();
    let mut policy = ProviderPolicy::new();
    policy
        .allow_native(
            &record.package_name,
            record.package_hash,
            record.artifact_sha256,
        )
        .ok();
    let input = base_input(module.clone(), offers.clone(), short, vec![record.clone()]);
    let err = Engine::builder(input)
        .provider_policy(policy)
        .build()
        .err()
        .expect("rows");
    assert!(err.message.contains("extra rows:"));
    assert!(err.message.contains("extra row (row_hash"));
    assert!(err.message.contains("type_params"));
    assert!(err.message.contains("is_async"));
    assert!(!err.message.contains("descriptor rows"));

    // missing provider
    let input = base_input(module, offers, demands, vec![]);
    let err = Engine::builder(input).build().err().expect("missing");
    assert!(err.message.contains("no provider"));
}

fn native_fixture() -> (rut_host::ProviderRecord, Vec<rut_host::EngineDemand>) {
    use rut_abi::provider::ProviderKind;
    let target = rut_host::host_target_triple().to_owned();
    let ext = if cfg!(target_os = "macos") {
        "dylib"
    } else if cfg!(windows) {
        "dll"
    } else {
        "so"
    };
    let record = fixture_record(
        ProviderKind::Native,
        &target,
        &format!("host/native/{target}/libfixture_provider.{ext}"),
        &format!("libfixture_provider.{ext}"),
    );
    let demands = fixture_demands(record.package_hash);
    (record, demands)
}

fn native_policy(record: &rut_host::ProviderRecord) -> rut_host::ProviderPolicy {
    let mut policy = rut_host::ProviderPolicy::new();
    policy
        .allow_native(
            &record.package_name,
            record.package_hash,
            record.artifact_sha256,
        )
        .unwrap();
    policy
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
    engine.set_now(10);
    let out = engine.drive(Wait::NonBlock).expect("drive 2");
    assert_eq!(out, DriveOutcome::Idle);
    let v: i32 = engine.call_offer("read_value", ()).expect("read");
    assert_eq!(v, 77);
}

#[test]
fn wasmtime_opaque_handoff_dedupe_and_drop() {
    use rut_abi::shape::Shape;
    let (record, demands) = native_fixture();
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
        vec![record.clone()],
    );
    let mut engine = Engine::builder(input)
        .provider_policy(native_policy(&record))
        .build()
        .expect("build");
    let tok: rut_host::HostOpaque = engine.call_offer("opaque_new", ()).expect("new");
    assert!(!tok.is_nil());
    let h1 = tok.handle().unwrap();
    let tok2: rut_host::HostOpaque = engine
        .call_offer("opaque_echo", (tok.clone(),))
        .expect("echo");
    assert_eq!(tok2.handle().unwrap(), h1);
    drop(tok2);
    drop(tok);
    engine.reset().expect("reset");
}

#[test]
fn wasmtime_bytes_handoff() {
    use rut_abi::shape::Shape;
    let (record, demands) = native_fixture();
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
        demands.clone(),
        vec![record.clone()],
    );
    let mut engine = Engine::builder(input)
        .provider_policy(native_policy(&record))
        .build()
        .expect("build");
    let out: rut_host::RutBytesHandle = engine.call_offer("echo_bytes", ()).expect("bytes");
    assert_eq!(out.as_slice(), &[7, 7]);

    let _ = &demands;
    let _ = &record;
}

#[test]
fn wasmtime_native_pending_without_wake_is_unwakeable() {
    use rut_abi::shape::Shape;
    use rut_host::{ClockMode, DriveOutcome, Wait};
    let (record, demands) = native_fixture();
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
        vec![record.clone()],
    );
    input.static_end = rut_abi::layout::STATIC_BASE + 0x10;
    let mut engine = Engine::builder(input)
        .provider_policy(native_policy(&record))
        .build()
        .expect("build");
    engine.clock_mode(ClockMode::Virtual);
    let _: i32 = engine.call_offer("start_task", ()).expect("start");
    assert_eq!(engine.pending(), 1);
    let out = engine.drive(Wait::Block).expect("drive");
    assert_eq!(out, DriveOutcome::Unwakeable);
    assert_eq!(engine.pending(), 1);
    engine.cancel_all().expect("cancel");
    assert_eq!(engine.pending(), 0);
}
