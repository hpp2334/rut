//! Native wasmtime `Builder::rust_provider`/`rust_provider_for` registration
//! doors: exact-`Spec` boot join via the public engine API, sync/async/opaque
//! in-process Rust host rows end to end through a fixture guest module and the
//! committed runtime artifact.

mod common;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::*;
use rut_abi::provider::{ProviderKind, WEB_WASM_TARGET};
use rut_abi::shape::{Shape, TY_INT32, TY_OPAQUE};
use rut_host::rust::{RustFuture, RustPoll, RustProvider, RustWake};
use rut_host::{
    ClockMode, DriveOutcome, EngineDemand, EngineInput, EngineOffer, HostEngine, HostOpaque,
    HostValue, ProviderRecord, RustProviderDecl, RutStringHandle, Trap, TrapKind, Wait,
};
use rut_wasmtime::Engine;

const HASH: u64 = 0xfeed_beef_1234_5678;
const OTHER_HASH: u64 = 0x1111_2222_3333_4444;

fn i32_shape() -> Shape {
    Shape::elem(TY_INT32)
}

fn opaque_shape() -> Shape {
    Shape::elem(TY_OPAQUE)
}

fn decl(name: &str, hash: u64) -> RustProviderDecl {
    RustProviderDecl {
        package_name: name.into(),
        package_hash: hash,
        abi: 1,
    }
}

fn rust_input(
    module: Vec<u8>,
    offers: Vec<EngineOffer>,
    demands: Vec<EngineDemand>,
    decls: Vec<RustProviderDecl>,
    providers: Vec<ProviderRecord>,
) -> EngineInput {
    let mut input = base_input(module, offers, demands, providers);
    input.rust_declarations = decls;
    input
}

fn ping_provider(add: i32) -> RustProvider {
    RustProvider::new("fixture")
        .sync_row::<(i32,), i32, _>("index.rut", "ping", move |(x,)| Ok(x + add))
        .build()
        .expect("valid rust provider")
}

fn ping_demand(hash: u64) -> EngineDemand {
    demand(
        hash,
        "index.rut",
        "ping",
        0,
        &[i32_shape()],
        i32_shape(),
        false,
    )
}

fn ping_input(hash: u64, with_rust_decl: bool) -> EngineInput {
    let d = ping_demand(hash);
    let field = binding_field(d.binding_id);
    let mut input = base_input(
        ping_guest(&field),
        vec![offer("ping", "ping", vec![], i32_shape())],
        vec![d],
        vec![],
    );
    if with_rust_decl {
        input.rust_declarations.push(decl("fixture", hash));
    }
    input
}

fn assert_provider_refusal(err: &Trap, needles: &[&str]) {
    assert_eq!(err.kind, TrapKind::ProviderProtocol, "{}", err.message);
    for needle in needles {
        assert!(
            err.message.contains(needle),
            "error {:?} does not mention {needle:?}",
            err.message
        );
    }
}

fn async_task_guest(field: &str, poll_fn: i32) -> Vec<u8> {
    let wat = format!(
        r#"
(module
  (import "rut:memory" "memory" (memory 0))
  (import "rut:table" "table" (table 2 2 funcref))
  (import "rut:runtime" "rut_runtime_packet_alloc" (func $packet_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_temp_alloc" (func $temp_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_temp_free" (func $temp_free (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_future_from_host" (func $from_host (param i32 i32) (result i32)))
  (import "rut:runtime" "rut_runtime_state_alloc" (func $state_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_future_mint" (func $mint (param i32 i32 i32) (result i32)))
  (import "rut:runtime" "rut_runtime_launch" (func $launch (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_future_await" (func $await (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_future_take" (func $take (param i32 i32) (result i64)))
  (import "rut:runtime" "rut_runtime_future_resolve" (func $resolve (param i32 i64 i32)))
  (import "rut:runtime" "rut_runtime_future_raise" (func $future_raise (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_terminal_trap" (func $terminal_trap (param i32)))
  (import "rut:runtime" "rut_runtime_future_cancelled" (func $cancelled (param i32) (result i32)))
  (import "rut:runtime" "__fuel" (global $fuel (mut i64)))
  (import "rut:runtime" "__fuel_used" (global $fuel_used (mut i64)))
  (import "rut:host" "{field}" (func $row (param i32 i32) (result i32)))
  (export "memory" (memory 0))
  (data (i32.const 0x400000) "\00\00\00\00\00\00\00\00")
  (func (export "start_task") (param i32 i32) (result i32)
    (local $args i32) (local $h i32) (local $cf i32) (local $st i32) (local $tf i32) (local $p i32)
    (local.set $args (call $temp_alloc (i32.const 28)))
    (i32.store (local.get $args) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $args) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $args) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 12)) (i32.const 4))
    (i32.store (i32.add (local.get $args) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 24)) (i32.const 3))
    (local.set $h (call $row (local.get $args) (i32.const 28)))
    (drop (call $temp_free (local.get $args)))
    (local.set $cf (call $from_host (local.get $h) (i32.const 7)))
    (i32.store (i32.const 0x400000) (local.get $cf))
    (local.set $st (call $state_alloc (i32.const 0)))
    (local.set $tf (call $mint (i32.const {poll_fn}) (i32.const 0) (local.get $st)))
    (drop (call $launch (local.get $tf)))
    (local.set $p (call $packet_alloc (i32.const 28)))
    (i32.store (local.get $p) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $p) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $p) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 12)) (i32.const 4))
    (i32.store (i32.add (local.get $p) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 24)) (i32.const 0))
    (local.get $p))
  (func (export "read_value") (param i32 i32) (result i32)
    (local $p i32)
    (local.set $p (call $packet_alloc (i32.const 28)))
    (i32.store (local.get $p) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $p) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $p) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 12)) (i32.const 4))
    (i32.store (i32.add (local.get $p) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 24)) (i32.load (i32.const 0x400004)))
    (local.get $p))
  (func (export "rut_poll") (param $pf i32) (param $fut i32) (param $st i32) (result i32)
    (local $cf i32) (local $r i32) (local $v i64) (local $th i32)
    (if (i32.eq (local.get $pf) (i32.const {poll_fn}))
      (then
        (if (i32.eq (call $cancelled (local.get $fut)) (i32.const 1))
          (then (return (i32.const 3))))
        (local.set $cf (i32.load (i32.const 0x400000)))
        (local.set $r (call $await (local.get $cf)))
        (if (i32.eq (local.get $r) (i32.const 0))
          (then
            (local.set $v (call $take (local.get $cf) (i32.const 7)))
            (i32.store (i32.const 0x400004) (i32.wrap_i64 (local.get $v)))
            (call $resolve (local.get $fut) (local.get $v) (i32.const 7))
            (return (i32.const 1))))
        (if (i32.eq (local.get $r) (i32.const 2))
          (then
            (local.set $th (call $future_raise (local.get $cf)))
            (call $terminal_trap (local.get $th))
            (unreachable)))
        (if (i32.eq (local.get $r) (i32.const 3))
          (then
            (i32.store (i32.const 0x400004) (i32.const 3))
            (return (i32.const 3))))
        (return (i32.const 0))))
    (i32.const 0)))
"#,
        poll_fn = poll_fn
    );
    wat::parse_str(&wat).unwrap()
}

fn two_ping_guest(field_a: &str, field_b: &str) -> Vec<u8> {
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
  (import "rut:runtime" "__fuel" (global $fuel (mut i64)))
  (import "rut:runtime" "__fuel_used" (global $fuel_used (mut i64)))
  (import "rut:host" "{field_a}" (func $row_a (type $row_sig)))
  (import "rut:host" "{field_b}" (func $row_b (type $row_sig)))
  (export "memory" (memory 0))
  (elem (i32.const 0) $row_a $row_b)
  (func $ping (param $row i32) (result i32)
    (local $args i32) (local $tok i32) (local $val i64) (local $p i32)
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
    (local.set $p (call $packet_alloc (i32.const 28)))
    (i32.store (local.get $p) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $p) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $p) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 12)) (i32.const 4))
    (i32.store (i32.add (local.get $p) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 24)) (i32.wrap_i64 (local.get $val)))
    (local.get $p))
  (func (export "ping_a") (param i32 i32) (result i32)
    (call $ping (i32.const 0)))
  (func (export "ping_b") (param i32 i32) (result i32)
    (call $ping (i32.const 1)))
  (func (export "rut_poll") (param i32 i32 i32) (result i32) (i32.const 0)))
"#
    );
    wat::parse_str(&wat).unwrap()
}

struct ReadyFuture {
    result: Option<Result<HostValue, Trap>>,
    polls: Arc<AtomicUsize>,
}

impl ReadyFuture {
    fn ok(value: HostValue, polls: Arc<AtomicUsize>) -> ReadyFuture {
        ReadyFuture {
            result: Some(Ok(value)),
            polls,
        }
    }

    fn err(trap: Trap, polls: Arc<AtomicUsize>) -> ReadyFuture {
        ReadyFuture {
            result: Some(Err(trap)),
            polls,
        }
    }
}

impl RustFuture for ReadyFuture {
    fn poll(&mut self, _wake: &RustWake) -> RustPoll {
        self.polls.fetch_add(1, Ordering::SeqCst);
        RustPoll::Ready(self.result.take().expect("polled after completion"))
    }

    fn cancel(&mut self) {
        self.result = None;
    }
}

struct GateFuture {
    ready: Arc<AtomicBool>,
    polls: Arc<AtomicUsize>,
    cancellations: Arc<AtomicUsize>,
    saved_wake: Arc<Mutex<Option<RustWake>>>,
}

impl RustFuture for GateFuture {
    fn poll(&mut self, wake: &RustWake) -> RustPoll {
        self.polls.fetch_add(1, Ordering::SeqCst);
        *self.saved_wake.lock().unwrap() = Some(wake.clone());
        if self.ready.load(Ordering::SeqCst) {
            RustPoll::Ready(Ok(HostValue::Int32(77)))
        } else {
            RustPoll::Pending { wakeable: true }
        }
    }

    fn cancel(&mut self) {
        self.cancellations.fetch_add(1, Ordering::SeqCst);
    }
}

struct UnwakeableFuture {
    cancellations: Arc<AtomicUsize>,
}

impl RustFuture for UnwakeableFuture {
    fn poll(&mut self, _wake: &RustWake) -> RustPoll {
        RustPoll::Pending { wakeable: false }
    }

    fn cancel(&mut self) {
        self.cancellations.fetch_add(1, Ordering::SeqCst);
    }
}

struct CancelledFuture;

impl RustFuture for CancelledFuture {
    fn poll(&mut self, _wake: &RustWake) -> RustPoll {
        RustPoll::Cancelled
    }

    fn cancel(&mut self) {}
}

#[derive(Debug)]
struct Tracked {
    tag: i32,
    drops: Arc<AtomicUsize>,
}

impl Drop for Tracked {
    fn drop(&mut self) {
        self.drops.fetch_add(1, Ordering::SeqCst);
    }
}

fn web_record(package: &str, hash: u64) -> ProviderRecord {
    let bytes = b"web-provider-bytes".to_vec();
    let sha = rut_host::sha256(&bytes);
    ProviderRecord {
        package_name: package.into(),
        package_hash: hash,
        kind: ProviderKind::WebWasm,
        target: WEB_WASM_TARGET.into(),
        artifact_path: format!("host/web-wasm/{package}.web.wasm"),
        abi: 1,
        imports: Vec::new(),
        artifact_sha256: sha,
        artifact_bytes: bytes,
    }
}

#[test]
fn rust_provider_boot_join_errors_surface_from_build() {
    let spec = format!("{HASH:016x}");
    let wrong_spec = format!("{OTHER_HASH:016x}");

    // Missing registration names package Spec and row count.
    let err = Engine::builder(ping_input(HASH, true))
        .build()
        .err()
        .expect("missing rust registration must fail");
    assert_provider_refusal(
        &err,
        &[
            "missing rust provider registration",
            "package `fixture`",
            &spec,
            "row count 1",
        ],
    );

    // Registration for a package with no rust declaration is injection.
    let input = rust_input(
        ping_guest(&binding_field(0)),
        Vec::new(),
        Vec::new(),
        Vec::new(),
        vec![web_record("fixture", HASH)],
    );
    let err = Engine::builder(input)
        .rust_provider(ping_provider(1))
        .build()
        .err()
        .expect("injected provider must fail");
    assert_provider_refusal(&err, &["fixture", &spec, "injection refused"]);

    // Exact-hash registration naming no declaration is refused, naming the
    // declared Spec instead of calling a declared package an injection.
    let err = Engine::builder(ping_input(HASH, true))
        .rust_provider_for(OTHER_HASH, ping_provider(1))
        .build()
        .err()
        .expect("wrong hash must fail");
    assert_provider_refusal(
        &err,
        &[
            "fixture",
            &wrong_spec,
            "matches no declared Spec",
            &spec,
            "register with the declared Spec",
        ],
    );
    assert!(
        !err.message.contains("injection refused"),
        "{}",
        err.message
    );

    // Provider package name must equal the declared package name; a Spec
    // owned by another declared package says which package owns it.
    let err = Engine::builder(ping_input(HASH, true))
        .rust_provider_for(
            HASH,
            RustProvider::new("other")
                .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 1))
                .build()
                .unwrap(),
        )
        .build()
        .err()
        .expect("wrong provider package name must fail");
    assert_provider_refusal(
        &err,
        &[
            "other",
            "that Spec belongs to package `fixture`",
            &spec,
            "package `other` is declared at none",
        ],
    );
    assert!(
        !err.message.contains("injection refused"),
        "{}",
        err.message
    );

    // Duplicate registration of the same exact Spec is refused.
    let err = Engine::builder(ping_input(HASH, true))
        .rust_provider(ping_provider(1))
        .rust_provider(ping_provider(2))
        .build()
        .err()
        .expect("duplicate registration must fail");
    assert_provider_refusal(
        &err,
        &[
            "duplicate rust provider registration",
            "package `fixture`",
            &spec,
        ],
    );

    // Extra row on the provider is refused naming locator and Spec.
    let err = Engine::builder(ping_input(HASH, true))
        .rust_provider(
            RustProvider::new("fixture")
                .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 1))
                .sync_row::<(i32, i32), i32, _>("net/index.rut", "sum", |(a, b)| Ok(a + b))
                .build()
                .unwrap(),
        )
        .build()
        .err()
        .expect("extra row must fail");
    assert_provider_refusal(
        &err,
        &["extra row", "net/index.rut/sum", "package `fixture`", &spec],
    );

    // Missing row: compiled demand has no provider row.
    let ping = ping_demand(HASH);
    let sum = demand(
        HASH,
        "net/index.rut",
        "sum",
        0,
        &[i32_shape(), i32_shape()],
        i32_shape(),
        false,
    );
    let field = binding_field(ping.binding_id);
    let input = rust_input(
        ping_guest(&field),
        vec![offer("ping", "ping", vec![], i32_shape())],
        vec![ping.clone(), sum],
        vec![decl("fixture", HASH)],
        vec![],
    );
    let err = Engine::builder(input)
        .rust_provider(ping_provider(1))
        .build()
        .err()
        .expect("missing row must fail");
    assert_provider_refusal(
        &err,
        &[
            "missing row",
            "net/index.rut/sum",
            "package `fixture`",
            &spec,
        ],
    );

    // Mismatched row shape at the same locator is refused.
    let input = ping_input(HASH, true);
    let err = Engine::builder(input)
        .rust_provider(
            RustProvider::new("fixture")
                .sync_row::<(i32,), RutStringHandle, _>("index.rut", "ping", |(x,)| {
                    Ok(RutStringHandle::from(x.to_string()))
                })
                .build()
                .unwrap(),
        )
        .build()
        .err()
        .expect("shape mismatch must fail");
    assert_provider_refusal(
        &err,
        &[
            "mismatches compiled demand",
            "index.rut/ping",
            "package `fixture`",
            &spec,
        ],
    );

    // Sync vs async mismatch at the same locator is refused.
    let input = ping_input(HASH, true);
    let polls = Arc::new(AtomicUsize::new(0));
    let err = Engine::builder(input)
        .rust_provider(
            RustProvider::new("fixture")
                .async_row::<(i32,), i32, _>("index.rut", "ping", move |(x,)| {
                    Box::new(ReadyFuture::ok(HostValue::Int32(x + 1), polls.clone()))
                })
                .build()
                .unwrap(),
        )
        .build()
        .err()
        .expect("async mismatch must fail");
    assert_provider_refusal(
        &err,
        &[
            "mismatches compiled demand",
            "index.rut/ping",
            "is_async",
            "package `fixture`",
            &spec,
        ],
    );

    // Duplicate compiled demand row hash is refused one-for-one.
    let mut dup = ping.clone();
    dup.binding_id = dup.binding_id.wrapping_add(1);
    let input = rust_input(
        ping_guest(&field),
        vec![offer("ping", "ping", vec![], i32_shape())],
        vec![ping, dup],
        vec![decl("fixture", HASH)],
        vec![],
    );
    let err = Engine::builder(input)
        .rust_provider(ping_provider(1))
        .build()
        .err()
        .expect("duplicate demand row must fail");
    assert_provider_refusal(
        &err,
        &["duplicate demand row hash", "package `fixture`", &spec],
    );

    // Zero-demand rust declaration still requires a registration and accepts
    // an empty provider.
    let input = rust_input(
        ping_guest(&binding_field(0)),
        Vec::new(),
        Vec::new(),
        vec![decl("empty", OTHER_HASH)],
        Vec::new(),
    );
    let err = Engine::builder(input)
        .build()
        .err()
        .expect("zero-demand missing registration must fail");
    assert_provider_refusal(
        &err,
        &[
            "missing rust provider registration",
            "package `empty`",
            &wrong_spec,
            "row count 0",
        ],
    );
}

#[test]
fn explicit_rust_provider_for_selects_multi_spec_same_name() {
    let s1 = format!("{HASH:016x}");
    let s2 = format!("{OTHER_HASH:016x}");
    let d1 = ping_demand(HASH);
    let d2 = ping_demand(OTHER_HASH);
    let module = two_ping_guest(&binding_field(d1.binding_id), &binding_field(d2.binding_id));
    let input = rust_input(
        module,
        vec![
            offer("ping_a", "ping_a", vec![], i32_shape()),
            offer("ping_b", "ping_b", vec![], i32_shape()),
        ],
        vec![d1, d2],
        vec![decl("fixture", HASH), decl("fixture", OTHER_HASH)],
        vec![],
    );

    // Bare registration is ambiguous across two loaded specs of one name.
    let err = Engine::builder(input.clone())
        .rust_provider(ping_provider(1))
        .build()
        .err()
        .expect("ambiguous bare registration must fail");
    assert_provider_refusal(
        &err,
        &[
            "ambiguous rust provider registration",
            "package `fixture`",
            &s1,
            &s2,
            "rust_provider_for",
        ],
    );

    // One explicit registration leaves the other Spec missing.
    let err = Engine::builder(input.clone())
        .rust_provider_for(HASH, ping_provider(1))
        .build()
        .err()
        .expect("missing second spec registration must fail");
    assert_provider_refusal(
        &err,
        &[
            "missing rust provider registration",
            "package `fixture`",
            &s2,
            "row count 1",
        ],
    );

    // Explicit per-hash registrations bind each Spec's own rows.
    let mut engine = Engine::builder(input)
        .rust_provider_for(HASH, ping_provider(1))
        .rust_provider_for(OTHER_HASH, ping_provider(100))
        .build()
        .expect("explicit multi-spec registration builds");
    assert_eq!(engine.call_offer::<_, i32>("ping_a", ()).unwrap(), 42);
    assert_eq!(engine.call_offer::<_, i32>("ping_b", ()).unwrap(), 141);
}

#[test]
fn mixed_rust_and_web_wasm_binds_rust_on_native() {
    let spec = format!("{HASH:016x}");
    let input = rust_input(
        ping_guest(&binding_field(ping_demand(HASH).binding_id)),
        vec![offer("ping", "ping", vec![], i32_shape())],
        vec![ping_demand(HASH)],
        vec![decl("fixture", HASH)],
        vec![web_record("fixture", HASH)],
    );

    // Native binds the rust rows (web-wasm record ignored on native).
    let mut engine = Engine::builder(input.clone())
        .rust_provider(ping_provider(1))
        .build()
        .expect("mixed package builds natively");
    assert_eq!(engine.call_offer::<_, i32>("ping", ()).unwrap(), 42);

    // Missing registration on the mixed package fails loudly.
    let err = Engine::builder(input.clone())
        .build()
        .err()
        .expect("missing registration on mixed package must fail");
    assert_provider_refusal(
        &err,
        &[
            "missing rust provider registration",
            "package `fixture`",
            &spec,
            "row count 1",
        ],
    );

    // Mismatched row on the mixed package is refused.
    let err = Engine::builder(input.clone())
        .rust_provider(
            RustProvider::new("fixture")
                .sync_row::<(i32,), RutStringHandle, _>("index.rut", "ping", |(x,)| {
                    Ok(RutStringHandle::from(x.to_string()))
                })
                .build()
                .unwrap(),
        )
        .build()
        .err()
        .expect("mismatched mixed registration must fail");
    assert_provider_refusal(
        &err,
        &["mismatches compiled demand", "index.rut/ping", &spec],
    );

    // Registration under another package name at this Spec names the owner
    // and this package's declared Spec.
    let err = Engine::builder(input)
        .rust_provider_for(
            HASH,
            RustProvider::new("other")
                .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 1))
                .build()
                .unwrap(),
        )
        .build()
        .err()
        .expect("wrong package name registration must fail");
    assert_provider_refusal(
        &err,
        &[
            "other",
            "that Spec belongs to package `fixture`",
            &spec,
            "package `other` is declared at none",
        ],
    );
    assert!(
        !err.message.contains("injection refused"),
        "{}",
        err.message
    );
}

#[test]
fn sync_rust_rows_ok_trap_and_panic() {
    let full_trap = Trap {
        kind: TrapKind::Overflow,
        message: "row failed".into(),
        site: Some(rut_host::TrapSite {
            module: "index.rut".into(),
            span_start: 3,
            span_end: 7,
            line: 1,
            column: 2,
        }),
        frames: vec![rut_host::TrapFrame {
            module: "index.rut".into(),
            line: 2,
            column: 1,
        }],
        truncated: true,
    };
    let provider = RustProvider::new("fixture")
        .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 1))
        .sync_row::<(i32,), i32, _>("index.rut", "fail", move |_| Err(full_trap.clone()))
        .sync_row::<(i32,), i32, _>("index.rut", "panic", |_| panic!("sync boom"))
        .build()
        .expect("valid rust provider");
    let rows: Vec<EngineDemand> = provider
        .rows()
        .iter()
        .map(|row| {
            demand(
                HASH,
                row.module_path(),
                row.leaf(),
                0,
                &[i32_shape()],
                i32_shape(),
                false,
            )
        })
        .collect();
    let fields: Vec<String> = rows.iter().map(|d| binding_field(d.binding_id)).collect();
    let wat = format!(
        r#"
(module
  (type $row_sig (func (param i32 i32) (result i32)))
  (import "rut:memory" "memory" (memory 0))
  (import "rut:table" "table" (table 3 3 funcref))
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
  (import "rut:host" "{ping}" (func $ping (type $row_sig)))
  (import "rut:host" "{fail}" (func $fail (type $row_sig)))
  (import "rut:host" "{panic}" (func $panic (type $row_sig)))
  (export "memory" (memory 0))
  (elem (i32.const 0) $ping $fail $panic)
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
  (func (export "fail") (param i32 i32) (result i32) (call $call_row (i32.const 1)))
  (func (export "panic") (param i32 i32) (result i32) (call $call_row (i32.const 2)))
  (func (export "rut_poll") (param i32 i32 i32) (result i32) (i32.const 0)))
"#,
        ping = fields[0],
        fail = fields[1],
        panic = fields[2]
    );
    let module = wat::parse_str(&wat).unwrap();
    let mut input = rust_input(
        module,
        vec![
            offer("ping", "ping", vec![], i32_shape()),
            offer("fail", "fail", vec![], i32_shape()),
            offer("panic", "panic", vec![], i32_shape()),
        ],
        rows,
        vec![decl("fixture", HASH)],
        vec![],
    );
    input.table_size = 3;
    let mut engine = Engine::builder(input)
        .rust_provider(provider)
        .build()
        .expect("sync rust engine builds");

    assert_eq!(engine.call_offer::<_, i32>("ping", ()).unwrap(), 42);

    let err = engine.call_offer::<_, i32>("fail", ()).unwrap_err();
    assert_eq!(err.kind, TrapKind::Overflow);
    assert_eq!(err.message, "row failed");
    let site = err.site.as_ref().expect("site");
    assert_eq!(site.module, "index.rut");
    assert_eq!(site.span_start, 3);
    assert_eq!(site.span_end, 7);
    assert_eq!((site.line, site.column), (1, 2));
    assert_eq!(
        err.frames,
        vec![rut_host::TrapFrame {
            module: "index.rut".into(),
            line: 2,
            column: 1,
        }]
    );
    assert!(err.truncated);

    let err = engine.call_offer::<_, i32>("panic", ()).unwrap_err();
    assert_eq!(err.kind, TrapKind::Panic);
    assert!(err.message.contains("sync boom"), "{}", err.message);
}

#[test]
fn async_rust_rows_ready_ok_and_err_and_cancelled_settle() {
    // Ready Ok: eager first poll at mint, immediate value read through the
    // async-ready fixture guest.
    let polls = Arc::new(AtomicUsize::new(0));
    let polls_row = polls.clone();
    let provider = RustProvider::new("fixture")
        .async_row::<(i32,), i32, _>("index.rut", "async_ready", move |(x,)| {
            Box::new(ReadyFuture::ok(HostValue::Int32(x + 1), polls_row.clone()))
        })
        .build()
        .expect("valid async provider");
    let d = demand(
        HASH,
        "index.rut",
        "async_ready",
        0,
        &[i32_shape()],
        i32_shape(),
        true,
    );
    let input = rust_input(
        async_ready_guest(&binding_field(d.binding_id)),
        vec![offer("async_ready", "async_ready", vec![], i32_shape())],
        vec![d],
        vec![decl("fixture", HASH)],
        vec![],
    );
    let mut engine = Engine::builder(input)
        .rust_provider(provider)
        .build()
        .expect("async ready engine builds");
    assert_eq!(engine.call_offer::<_, i32>("async_ready", ()).unwrap(), 11);
    assert_eq!(polls.load(Ordering::SeqCst), 1);

    // Ready Err: the failed future settles and the guest surfaces the exact
    // trap through terminal_trap.
    let provider = RustProvider::new("fixture")
        .async_row::<(i32,), i32, _>("index.rut", "fail_async", move |_| {
            Box::new(ReadyFuture::err(
                Trap::new(TrapKind::DivByZero, "future trap"),
                Arc::new(AtomicUsize::new(0)),
            ))
        })
        .build()
        .unwrap();
    let d = demand(
        HASH,
        "index.rut",
        "fail_async",
        0,
        &[i32_shape()],
        i32_shape(),
        true,
    );
    let mut input = rust_input(
        async_task_guest(&binding_field(d.binding_id), 2),
        vec![
            offer("start_task", "start_task", vec![], i32_shape()),
            offer("read_value", "read_value", vec![], i32_shape()),
        ],
        vec![d],
        vec![decl("fixture", HASH)],
        vec![],
    );
    input.static_end = rut_abi::layout::STATIC_BASE + 0x10;
    let mut engine = Engine::builder(input)
        .rust_provider(provider)
        .build()
        .expect("async err engine builds");
    engine.clock_mode(ClockMode::Virtual);
    let _: i32 = engine.call_offer("start_task", ()).unwrap();
    assert_eq!(engine.pending(), 1);
    let err = engine
        .drive(Wait::NonBlock)
        .expect_err("failed async row must surface as trap");
    assert_eq!(err.kind, TrapKind::DivByZero);
    assert_eq!(err.message, "future trap");

    // RustPoll::Cancelled settles as a cancelled future; guest observes it.
    let provider = RustProvider::new("fixture")
        .async_row::<(i32,), i32, _>("index.rut", "cancelled", |_| Box::new(CancelledFuture))
        .build()
        .unwrap();
    let d = demand(
        HASH,
        "index.rut",
        "cancelled",
        0,
        &[i32_shape()],
        i32_shape(),
        true,
    );
    let mut input = rust_input(
        async_task_guest(&binding_field(d.binding_id), 3),
        vec![
            offer("start_task", "start_task", vec![], i32_shape()),
            offer("read_value", "read_value", vec![], i32_shape()),
        ],
        vec![d],
        vec![decl("fixture", HASH)],
        vec![],
    );
    input.static_end = rut_abi::layout::STATIC_BASE + 0x10;
    let mut engine = Engine::builder(input)
        .rust_provider(provider)
        .build()
        .expect("cancelled engine builds");
    engine.clock_mode(ClockMode::Virtual);
    let _: i32 = engine.call_offer("start_task", ()).unwrap();
    assert_eq!(engine.drive(Wait::NonBlock).unwrap(), DriveOutcome::Idle);
    assert_eq!(engine.call_offer::<_, i32>("read_value", ()).unwrap(), 3);
}

#[test]
fn async_wakeable_gate_wake_cancel_and_reset_release_once() {
    let ready = Arc::new(AtomicBool::new(false));
    let polls = Arc::new(AtomicUsize::new(0));
    let cancellations = Arc::new(AtomicUsize::new(0));
    let saved_wake: Arc<Mutex<Option<RustWake>>> = Arc::new(Mutex::new(None));
    let ready_row = ready.clone();
    let polls_row = polls.clone();
    let cancel_row = cancellations.clone();
    let wake_row = saved_wake.clone();
    let provider = RustProvider::new("fixture")
        .async_row::<(i32,), i32, _>("index.rut", "gate", move |_| {
            Box::new(GateFuture {
                ready: ready_row.clone(),
                polls: polls_row.clone(),
                cancellations: cancel_row.clone(),
                saved_wake: wake_row.clone(),
            })
        })
        .build()
        .unwrap();
    let d = demand(
        HASH,
        "index.rut",
        "gate",
        0,
        &[i32_shape()],
        i32_shape(),
        true,
    );
    let field = binding_field(d.binding_id);
    let mut input = rust_input(
        async_task_guest(&field, 2),
        vec![
            offer("start_task", "start_task", vec![], i32_shape()),
            offer("read_value", "read_value", vec![], i32_shape()),
        ],
        vec![d],
        vec![decl("fixture", HASH)],
        vec![],
    );
    input.static_end = rut_abi::layout::STATIC_BASE + 0x10;
    let mut engine = Engine::builder(input)
        .rust_provider(provider)
        .build()
        .expect("gate engine builds");
    engine.clock_mode(ClockMode::Virtual);

    let _: i32 = engine.call_offer("start_task", ()).unwrap();
    assert_eq!(engine.pending(), 1);
    assert_eq!(polls.load(Ordering::SeqCst), 1, "eager first poll at mint");
    let out = engine.drive(Wait::NonBlock).unwrap();
    assert_eq!(
        out,
        DriveOutcome::Blocked {
            next_deadline: None
        }
    );
    assert_eq!(polls.load(Ordering::SeqCst), 2);

    let wake = saved_wake
        .lock()
        .unwrap()
        .take()
        .expect("wake callback stored");
    wake();
    ready.store(true, Ordering::SeqCst);
    let out = engine.drive(Wait::NonBlock).unwrap();
    assert_eq!(out, DriveOutcome::Idle);
    assert_eq!(polls.load(Ordering::SeqCst), 3);
    assert_eq!(engine.call_offer::<_, i32>("read_value", ()).unwrap(), 77);
    assert_eq!(engine.pending(), 0);

    // Cancel barrier: cancel_all invokes cancel once and does not re-cancel on
    // later drive/release.
    ready.store(false, Ordering::SeqCst);
    let _: i32 = engine.call_offer("start_task", ()).unwrap();
    assert_eq!(engine.pending(), 1);
    engine.cancel_all().unwrap();
    assert_eq!(cancellations.load(Ordering::SeqCst), 1);
    assert_eq!(engine.pending(), 0);
    assert_eq!(engine.drive(Wait::NonBlock).unwrap(), DriveOutcome::Idle);
    assert_eq!(cancellations.load(Ordering::SeqCst), 1);

    // Reset also cancels a still-running future exactly once; registrations
    // persist and rows still work afterwards.
    ready.store(false, Ordering::SeqCst);
    let _: i32 = engine.call_offer("start_task", ()).unwrap();
    assert_eq!(engine.pending(), 1);
    engine.reset().unwrap();
    assert_eq!(cancellations.load(Ordering::SeqCst), 2);
    assert_eq!(engine.pending(), 0);
    assert_eq!(engine.drive(Wait::NonBlock).unwrap(), DriveOutcome::Idle);
    assert_eq!(cancellations.load(Ordering::SeqCst), 2);

    ready.store(true, Ordering::SeqCst);
    let _: i32 = engine.call_offer("start_task", ()).unwrap();
    assert_eq!(engine.pending(), 1);
    assert_eq!(engine.drive(Wait::NonBlock).unwrap(), DriveOutcome::Idle);
    assert_eq!(engine.call_offer::<_, i32>("read_value", ()).unwrap(), 77);
}

#[test]
fn async_unwakeable_pending_drives_unwakeable_and_cancels() {
    let cancellations = Arc::new(AtomicUsize::new(0));
    let cancel_row = cancellations.clone();
    let provider = RustProvider::new("fixture")
        .async_row::<(i32,), i32, _>("index.rut", "unwakeable", move |_| {
            Box::new(UnwakeableFuture {
                cancellations: cancel_row.clone(),
            })
        })
        .build()
        .unwrap();
    let d = demand(
        HASH,
        "index.rut",
        "unwakeable",
        0,
        &[i32_shape()],
        i32_shape(),
        true,
    );
    let field = binding_field(d.binding_id);
    let mut input = rust_input(
        async_task_guest(&field, 3),
        vec![
            offer("start_task", "start_task", vec![], i32_shape()),
            offer("read_value", "read_value", vec![], i32_shape()),
        ],
        vec![d],
        vec![decl("fixture", HASH)],
        vec![],
    );
    input.static_end = rut_abi::layout::STATIC_BASE + 0x10;
    let mut engine = Engine::builder(input)
        .rust_provider(provider)
        .build()
        .expect("unwakeable engine builds");
    engine.clock_mode(ClockMode::Virtual);
    let _: i32 = engine.call_offer("start_task", ()).unwrap();
    assert_eq!(engine.pending(), 1);
    assert_eq!(engine.drive(Wait::Block).unwrap(), DriveOutcome::Unwakeable);
    assert_eq!(engine.pending(), 1);
    engine.cancel_all().unwrap();
    assert_eq!(cancellations.load(Ordering::SeqCst), 1);
    assert_eq!(engine.pending(), 0);
    assert_eq!(engine.drive(Wait::NonBlock).unwrap(), DriveOutcome::Idle);
    assert_eq!(cancellations.load(Ordering::SeqCst), 1);
}

#[test]
fn opaque_rust_rows_roundtrip_downcast_drop_and_reset_release_once() {
    let drops = Arc::new(AtomicUsize::new(0));
    let new_drops = drops.clone();
    let echo_calls = Arc::new(AtomicUsize::new(0));
    let echo_calls_row = echo_calls.clone();
    let provider = RustProvider::new("fixture")
        .sync_row::<(), HostOpaque, _>("index.rut", "opaque_new", move |()| {
            Ok(HostOpaque::new(Tracked {
                tag: 7,
                drops: new_drops.clone(),
            }))
        })
        .sync_row::<(HostOpaque,), HostOpaque, _>("index.rut", "opaque_echo", move |(opaque,)| {
            let tracked = opaque.downcast::<Tracked>()?;
            assert_eq!(tracked.tag, 7);
            echo_calls_row.fetch_add(1, Ordering::SeqCst);
            Ok(opaque)
        })
        .build()
        .expect("valid opaque provider");
    let d_new = demand(
        HASH,
        "index.rut",
        "opaque_new",
        0,
        &[],
        opaque_shape(),
        false,
    );
    let d_echo = demand(
        HASH,
        "index.rut",
        "opaque_echo",
        0,
        &[opaque_shape()],
        opaque_shape(),
        false,
    );
    let input = rust_input(
        opaque_guest(
            &binding_field(d_new.binding_id),
            &binding_field(d_echo.binding_id),
        ),
        vec![
            offer("opaque_new", "opaque_new", vec![], opaque_shape()),
            offer(
                "opaque_echo",
                "opaque_echo",
                vec![opaque_shape()],
                opaque_shape(),
            ),
        ],
        vec![d_new, d_echo],
        vec![decl("fixture", HASH)],
        vec![],
    );
    let mut engine = Engine::builder(input)
        .rust_provider(provider)
        .build()
        .expect("opaque engine builds");

    let token: HostOpaque = engine.call_offer("opaque_new", ()).unwrap();
    assert!(!token.is_nil());
    assert_eq!(token.downcast::<Tracked>().unwrap().tag, 7);
    let handle = token.handle().unwrap();
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    let echoed: HostOpaque = engine.call_offer("opaque_echo", (token.clone(),)).unwrap();
    assert_eq!(echoed.handle().unwrap(), handle);
    assert_eq!(echo_calls.load(Ordering::SeqCst), 1);
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    drop(echoed);

    let outside_drops = Arc::new(AtomicUsize::new(0));
    let outside = HostOpaque::new(Tracked {
        tag: 9,
        drops: outside_drops.clone(),
    });
    assert_eq!(outside_drops.load(Ordering::SeqCst), 0);

    engine.reset().unwrap();
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(outside_drops.load(Ordering::SeqCst), 1);
    assert_eq!(token.handle().unwrap_err().kind, TrapKind::Invalid);
    assert_eq!(
        token.downcast::<Tracked>().unwrap_err().kind,
        TrapKind::Invalid
    );
    assert_eq!(outside.handle().unwrap_err().kind, TrapKind::Invalid);
    assert_eq!(
        outside.downcast::<Tracked>().unwrap_err().kind,
        TrapKind::Invalid
    );
    drop(token);
    drop(outside);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    assert_eq!(outside_drops.load(Ordering::SeqCst), 1);

    // Registrations persist across reset; a fresh payload is released once by
    // the next reset.
    let token2: HostOpaque = engine.call_offer("opaque_new", ()).unwrap();
    assert_eq!(drops.load(Ordering::SeqCst), 1);
    engine.reset().unwrap();
    assert_eq!(drops.load(Ordering::SeqCst), 2);
    assert_eq!(token2.handle().unwrap_err().kind, TrapKind::Invalid);
    drop(token2);
    assert_eq!(drops.load(Ordering::SeqCst), 2);
}

/// The final fixture hook: the committed `rust-host` fixture package declares
/// only `{ "kind": "rust", "abi": 1 }` (no artifact file anywhere), and its
/// provider crate supplies the sync/async/opaque rows in-process through the
/// native engine's explicit `rust_provider_for` registration.
#[test]
fn fixture_package_with_kind_rust_runs_through_native_engine() {
    use rut_driver::{Bundle, Manifest, Pkg, Session};

    const APP: &str = r#"
import { launch_future, panic } from "builtin";
import { ping, load, box_new, box_get } from "rust_host";

offer function ping_offer(x: int32) -> int32 {
    return ping(x);
}

offer function box_roundtrip(v: int32) -> int32 {
    let b = box_new(v);
    return box_get(b);
}

async function load_job(url: string) -> nil {
    let doc = await load(url);
    let n = doc.length();
    if (ping(n) != n + 1) {
        panic("rust host row mismatch");
    }
}

offer function boot(url: string) -> nil {
    launch_future(load_job(url));
}
"#;

    let fixture = rut_testkit::fixture_package("rust-host");
    let host_spec = fixture
        .pkgs()
        .iter()
        .find(|p| p.name() == "rust_host")
        .expect("fixture package rust_host")
        .spec()
        .hash();
    let app = Pkg::builder("app", APP)
        .manifest(Manifest::lib("app", &["rust_host"]))
        .build();
    let mut builder = Bundle::builder().root("app");
    for pkg in fixture.pkgs() {
        builder = builder.pkg(pkg.clone());
    }
    let bundle = builder.pkg(app).build();
    let compiled = Session::builder()
        .bundle(bundle)
        .build()
        .compile()
        .expect("fixture program compiles");
    assert!(compiled.diags().is_empty(), "{}", compiled.render_diags());
    let targets = compiled.rust_provider_targets();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].package_name, "rust_host");
    assert_eq!(targets[0].package_hash, host_spec);
    assert_eq!(targets[0].row_count, 4);
    assert!(
        compiled.provider_targets().is_empty(),
        "a rust declaration carries no artifact target"
    );
    let input = compiled.into_engine_input().expect("engine input");
    assert!(
        input.providers.is_empty(),
        "a rust declaration carries no artifact bytes"
    );
    assert_eq!(input.rust_declarations.len(), 1);
    assert_eq!(input.rust_declarations[0].package_name, "rust_host");
    assert_eq!(input.rust_declarations[0].package_hash, host_spec);
    assert_eq!(input.rust_declarations[0].abi, 1);

    // Boot join: missing registration names the package Spec and row count.
    let err = Engine::builder(input.clone())
        .build()
        .err()
        .expect("missing rust registration must fail boot");
    assert_provider_refusal(
        &err,
        &[
            "missing rust provider registration",
            "rust_host",
            &format!("{host_spec:016x}"),
            "row count 4",
        ],
    );

    let sink = Arc::new(Mutex::new(Vec::new()));
    let mut engine = Engine::builder(input)
        .rust_provider_for(
            host_spec,
            rut_rust_host_provider::provider_with_sink(sink.clone()),
        )
        .limits(rut_host::Limits {
            fuel: 1_000_000,
            cancel_fuel: 1_000_000,
            heap_limit_bytes: Some(4 * 1024 * 1024),
        })
        .build()
        .expect("fixture rust engine builds");
    assert_eq!(
        engine.call_offer::<_, i32>("ping_offer", (41,)).unwrap(),
        42
    );
    assert_eq!(
        engine.call_offer::<_, i32>("box_roundtrip", (9,)).unwrap(),
        9
    );
    engine
        .call_offer::<_, ()>("boot", (RutStringHandle::from("fixture"),))
        .expect("boot async fixture job");
    for _ in 0..200 {
        let _ = engine.drive(Wait::NonBlock).expect("drive");
        if engine.pending() == 0 {
            break;
        }
    }
    assert_eq!(engine.pending(), 0, "fixture async row settled");
    assert_eq!(
        *sink.lock().unwrap(),
        vec!["loaded:fixture".to_string()],
        "the async fixture row settled once with its answer"
    );
}
