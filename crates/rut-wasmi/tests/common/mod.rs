#![allow(dead_code)]

use std::path::PathBuf;

use rut_abi::provider::ProviderKind;
use rut_abi::shape::Shape;
use rut_host::{EngineDemand, EngineInput, EngineOffer, ProviderRecord};

pub fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn fixture_artifact(name: &str) -> Vec<u8> {
    let base = workspace_root().join("crates/rut-testkit/tests/data/provider-fixtures/fixture");
    let path = if name.contains(".wasi.") {
        base.join("host/wasi/wasm32-wasip3").join(name)
    } else if name.contains(".web.") {
        base.join("host/web-wasm").join(name)
    } else {
        base.join("host/native")
            .join(rut_host::host_target_triple())
            .join(name)
    };
    std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

pub fn fixture_record(
    kind: ProviderKind,
    target: &str,
    artifact_path: &str,
    name: &str,
) -> ProviderRecord {
    let bytes = fixture_artifact(name);
    let sha = rut_host::sha256(&bytes);
    let imports = match kind {
        ProviderKind::Wasi => vec![
            "wasi:cli".to_owned(),
            "wasi:clocks".to_owned(),
            "wasi:random".to_owned(),
        ],
        ProviderKind::WebWasm => vec!["browser:fetch".to_owned()],
        ProviderKind::Native | ProviderKind::Rust => Vec::new(),
    };
    ProviderRecord {
        package_name: "fixture".into(),
        package_hash: 0xfeed_beef_1234_5678,
        kind,
        target: target.into(),
        artifact_path: artifact_path.into(),
        abi: 1,
        imports,
        artifact_sha256: sha,
        artifact_bytes: bytes,
    }
}

pub fn row_hash(
    module: &str,
    leaf: &str,
    type_params: u32,
    params: &[Shape],
    ret: Shape,
    is_async: bool,
) -> u64 {
    rut_abi::provider::row_hash(&rut_abi::provider::RowSpec {
        package_name: "fixture",
        module_path: module,
        leaf,
        type_params,
        params,
        ret,
        is_async,
    })
}

pub fn demand(
    package_hash: u64,
    module: &str,
    leaf: &str,
    type_params: u32,
    params: &[Shape],
    ret: Shape,
    is_async: bool,
) -> EngineDemand {
    let rh = row_hash(module, leaf, type_params, params, ret, is_async);
    EngineDemand {
        package_name: "fixture".into(),
        package_hash,
        module_path: module.into(),
        leaf: leaf.into(),
        row_hash: rh,
        binding_id: rut_abi::provider::host_binding_id(package_hash, rh),
        type_params,
        params: params.to_vec(),
        ret,
        is_async,
    }
}

pub fn binding_field(binding_id: u32) -> String {
    let mut buf = [0u8; 9];
    rut_abi::provider::write_binding_field(binding_id, &mut buf).to_owned()
}

pub fn offer(name: &str, symbol: &str, params: Vec<Shape>, ret: Shape) -> EngineOffer {
    EngineOffer {
        name: name.into(),
        export_symbol: symbol.into(),
        params,
        ret,
    }
}

pub fn base_input(
    module: Vec<u8>,
    offers: Vec<EngineOffer>,
    demands: Vec<EngineDemand>,
    providers: Vec<ProviderRecord>,
) -> EngineInput {
    EngineInput {
        module,
        static_end: rut_abi::layout::STATIC_BASE,
        table_size: 2,
        offers,
        demands,
        providers,
        rust_declarations: Vec::new(),
    }
}

pub fn ok_i32_packet(value: i32) -> Vec<u8> {
    let hdr = rut_abi::packet::PacketHeader::new(rut_abi::packet::RutPacketStatus::Ok, 4, 0);
    let mut b = vec![0u8; rut_abi::packet::PACKET_HEADER_BYTES + 4];
    hdr.encode(&mut b).unwrap();
    b[24..].copy_from_slice(&value.to_le_bytes());
    b
}

pub fn ping_guest(field: &str) -> Vec<u8> {
    let wat = format!(
        r#"
(module
  (import "rut:memory" "memory" (memory 0))
  (import "rut:table" "table" (table 2 2 funcref))
  (import "rut:runtime" "rut_runtime_packet_alloc" (func $packet_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_temp_alloc" (func $temp_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_temp_free" (func $temp_free (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_adopt_host_result" (func $adopt (param i32 i32) (result i64)))
  (import "rut:runtime" "__fuel" (global $fuel (mut i64)))
  (import "rut:runtime" "__fuel_used" (global $fuel_used (mut i64)))
  (import "rut:host" "{field}" (func $row (param i32 i32) (result i32)))
  (export "memory" (memory 0))
  (func (export "ping") (param i32 i32) (result i32)
    (local $args i32) (local $tok i32) (local $val i64) (local $p i32)
    (local.set $args (call $temp_alloc (i32.const 28)))
    (i32.store (local.get $args) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $args) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $args) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 12)) (i32.const 4))
    (i32.store (i32.add (local.get $args) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 24)) (i32.const 41))
    (local.set $tok (call $row (local.get $args) (i32.const 28)))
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
  (func (export "rut_poll") (param i32 i32 i32) (result i32) (i32.const 0)))
"#
    );
    wat::parse_str(&wat).unwrap()
}

pub fn fuel_guest() -> Vec<u8> {
    let wat = r#"
(module
  (import "rut:memory" "memory" (memory 0))
  (import "rut:table" "table" (table 2 2 funcref))
  (import "rut:runtime" "rut_runtime_packet_alloc" (func $packet_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_fuel_exhausted" (func $fuel_exhausted))
  (import "rut:runtime" "__fuel" (global $fuel (mut i64)))
  (import "rut:runtime" "__fuel_used" (global $fuel_used (mut i64)))
  (export "memory" (memory 0))
  (func $tick
    (global.get $fuel)
    (i64.const 0)
    (i64.lt_s)
    (if
      (then
        (global.set $fuel_used (i64.add (global.get $fuel_used) (i64.const 1))))
      (else
        (if (i64.lt_s (global.get $fuel) (i64.const 1))
          (then (call $fuel_exhausted) (unreachable)))
        (global.set $fuel (i64.sub (global.get $fuel) (i64.const 1)))
        (global.set $fuel_used (i64.add (global.get $fuel_used) (i64.const 1))))))
  (func (export "fuel") (param i32 i32) (result i32)
    (local $p i32)
    (call $tick)
    (call $tick)
    (local.set $p (call $packet_alloc (i32.const 28)))
    (i32.store (local.get $p) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $p) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $p) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 12)) (i32.const 4))
    (i32.store (i32.add (local.get $p) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 24)) (i32.const 0))
    (local.get $p))
  (func (export "rut_poll") (param i32 i32 i32) (result i32) (i32.const 0)))
"#;
    wat::parse_str(wat).unwrap()
}

pub fn oom_guest() -> Vec<u8> {
    let wat = r#"
(module
  (import "rut:memory" "memory" (memory 0))
  (import "rut:table" "table" (table 2 2 funcref))
  (import "rut:runtime" "rut_runtime_packet_alloc" (func $packet_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_terminal_fault" (func $terminal_fault (param i32)))
  (import "rut:runtime" "__fuel" (global $fuel (mut i64)))
  (import "rut:runtime" "__fuel_used" (global $fuel_used (mut i64)))
  (export "memory" (memory 0))
  (func (export "oom") (param i32 i32) (result i32)
    (call $terminal_fault (i32.const 1))
    (i32.const 0))
  (func (export "ok") (param i32 i32) (result i32)
    (local $p i32)
    (local.set $p (call $packet_alloc (i32.const 28)))
    (i32.store (local.get $p) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $p) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $p) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 12)) (i32.const 4))
    (i32.store (i32.add (local.get $p) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 24)) (i32.const 5))
    (local.get $p))
  (func (export "rut_poll") (param i32 i32 i32) (result i32) (i32.const 0)))
"#;
    wat::parse_str(wat).unwrap()
}

pub fn fixture_demands(hash: u64) -> Vec<EngineDemand> {
    use rut_abi::shape::{TY_BYTES, TY_I32, TY_OPAQUE, TY_STR, TY_U32};
    let i32s = Shape::elem(TY_I32);
    let mut out = Vec::new();
    for (module, leaf, tp, params, ret, is_async) in [
        ("index.rut", "ping", 0u32, vec![i32s], i32s, false),
        (
            "index.rut",
            "echo_str",
            0,
            vec![Shape::elem(TY_STR)],
            Shape::elem(TY_STR),
            false,
        ),
        (
            "index.rut",
            "echo_bytes",
            0,
            vec![Shape::elem(TY_BYTES)],
            Shape::elem(TY_BYTES),
            false,
        ),
        (
            "index.rut",
            "opaque_new",
            0,
            vec![],
            Shape::elem(TY_OPAQUE),
            false,
        ),
        (
            "index.rut",
            "opaque_echo",
            0,
            vec![Shape::elem(TY_OPAQUE)],
            Shape::elem(TY_OPAQUE),
            false,
        ),
        ("index.rut", "boom", 0, vec![i32s], i32s, false),
        ("index.rut", "cancelled", 0, vec![], i32s, false),
        ("net/index.rut", "net_ping", 0, vec![i32s], i32s, false),
        (
            "net/index.rut",
            "pick",
            1,
            vec![Shape::elem(TY_U32), i32s],
            i32s,
            false,
        ),
        ("index.rut", "async_ready", 0, vec![i32s], i32s, true),
        ("index.rut", "async_pending", 0, vec![i32s], i32s, true),
        ("index.rut", "async_cancel", 0, vec![i32s], i32s, true),
        ("index.rut", "async_fetch", 0, vec![i32s], i32s, true),
    ] {
        out.push(demand(hash, module, leaf, tp, &params, ret, is_async));
    }
    out
}

pub fn async_ready_guest(field: &str) -> Vec<u8> {
    let wat = format!(
        r#"
(module
  (import "rut:memory" "memory" (memory 0))
  (import "rut:table" "table" (table 2 2 funcref))
  (import "rut:runtime" "rut_runtime_packet_alloc" (func $packet_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_temp_alloc" (func $temp_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_temp_free" (func $temp_free (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_future_from_host" (func $from_host (param i32 i32) (result i32)))
  (import "rut:runtime" "rut_runtime_future_take" (func $take (param i32 i32) (result i64)))
  (import "rut:runtime" "rut_runtime_future_release" (func $fut_release (param i32)))
  (import "rut:runtime" "__fuel" (global $fuel (mut i64)))
  (import "rut:runtime" "__fuel_used" (global $fuel_used (mut i64)))
  (import "rut:host" "{field}" (func $row (param i32 i32) (result i32)))
  (export "memory" (memory 0))
  (func (export "async_ready") (param i32 i32) (result i32)
    (local $args i32) (local $h i32) (local $fut i32) (local $val i64) (local $p i32)
    (local.set $args (call $temp_alloc (i32.const 28)))
    (i32.store (local.get $args) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $args) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $args) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 12)) (i32.const 4))
    (i32.store (i32.add (local.get $args) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 24)) (i32.const 10))
    (local.set $h (call $row (local.get $args) (i32.const 28)))
    (drop (call $temp_free (local.get $args)))
    (local.set $fut (call $from_host (local.get $h) (i32.const 7)))
    (local.set $val (call $take (local.get $fut) (i32.const 7)))
    (call $fut_release (local.get $fut))
    (local.set $p (call $packet_alloc (i32.const 28)))
    (i32.store (local.get $p) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $p) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $p) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 12)) (i32.const 4))
    (i32.store (i32.add (local.get $p) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 24)) (i32.wrap_i64 (local.get $val)))
    (local.get $p))
  (func (export "rut_poll") (param i32 i32 i32) (result i32) (i32.const 0)))
"#
    );
    wat::parse_str(&wat).unwrap()
}

pub fn async_task_guest(field: &str, poll_fn: i32) -> Vec<u8> {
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
    (local $cf i32) (local $r i32) (local $v i64)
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
        (if (i32.eq (local.get $r) (i32.const 2)) (then (return (i32.const 2))))
        (if (i32.eq (local.get $r) (i32.const 3)) (then (return (i32.const 3))))
        (return (i32.const 0))))
    (i32.const 0)))
"#,
        poll_fn = poll_fn
    );
    wat::parse_str(&wat).unwrap()
}

#[allow(clippy::too_many_arguments)] // test fixture builder mirrors manifest fields
pub fn provider_record(
    fixture_dir: &str,
    package: &str,
    package_hash: u64,
    kind: ProviderKind,
    target: &str,
    artifact_path: &str,
    artifact_file: &str,
    imports: &[&str],
) -> ProviderRecord {
    let base = workspace_root()
        .join("crates/rut-testkit/tests/data/provider-fixtures")
        .join(fixture_dir);
    let path = if artifact_file.contains(".wasi.") {
        base.join("host/wasi/wasm32-wasip3").join(artifact_file)
    } else if artifact_file.contains(".web.") {
        base.join("host/web-wasm").join(artifact_file)
    } else {
        base.join("host/native")
            .join(rut_host::host_target_triple())
            .join(artifact_file)
    };
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let sha = rut_host::sha256(&bytes);
    ProviderRecord {
        package_name: package.into(),
        package_hash,
        kind,
        target: target.into(),
        artifact_path: artifact_path.into(),
        abi: 1,
        imports: imports.iter().map(|s| (*s).to_owned()).collect(),
        artifact_sha256: sha,
        artifact_bytes: bytes,
    }
}

pub fn say_guest(field: &str) -> Vec<u8> {
    let wat = format!(
        r#"
(module
  (import "rut:memory" "memory" (memory 0))
  (import "rut:table" "table" (table 2 2 funcref))
  (import "rut:runtime" "rut_runtime_packet_alloc" (func $packet_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_temp_alloc" (func $temp_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_temp_free" (func $temp_free (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_adopt_host_result" (func $adopt (param i32 i32) (result i64)))
  (import "rut:runtime" "rut_runtime_str_byte_len" (func $strlen (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_str_ptr" (func $strptr (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_value_release" (func $release (param i32)))
  (import "rut:runtime" "__fuel" (global $fuel (mut i64)))
  (import "rut:runtime" "__fuel_used" (global $fuel_used (mut i64)))
  (import "rut:host" "{field}" (func $row (param i32 i32) (result i32)))
  (export "memory" (memory 0))
  (func (export "say") (param i32 i32) (result i32)
    (local $args i32) (local $tok i32) (local $cell i32) (local $len i32) (local $ptr i32) (local $p i32)
    (local.set $args (call $temp_alloc (i32.const 30)))
    (i32.store (local.get $args) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $args) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $args) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 12)) (i32.const 6))
    (i32.store (i32.add (local.get $args) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 24)) (i32.const 2))
    (i32.store8 (i32.add (local.get $args) (i32.const 28)) (i32.const 104))
    (i32.store8 (i32.add (local.get $args) (i32.const 29)) (i32.const 105))
    (local.set $tok (call $row (local.get $args) (i32.const 30)))
    (drop (call $temp_free (local.get $args)))
    (local.set $cell (i32.wrap_i64 (call $adopt (local.get $tok) (i32.const 12))))
    (local.set $len (call $strlen (local.get $cell)))
    (local.set $ptr (call $strptr (local.get $cell)))
    (local.set $p (call $packet_alloc (i32.add (i32.const 28) (local.get $len))))
    (i32.store (local.get $p) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $p) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $p) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 12)) (i32.add (i32.const 4) (local.get $len)))
    (i32.store (i32.add (local.get $p) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 24)) (local.get $len))
    (memory.copy (i32.add (local.get $p) (i32.const 28)) (local.get $ptr) (local.get $len))
    (call $release (local.get $cell))
    (local.get $p))
  (func (export "rut_poll") (param i32 i32 i32) (result i32) (i32.const 0)))
"#
    );
    wat::parse_str(&wat).unwrap()
}

pub fn log_guest(field: &str) -> Vec<u8> {
    let wat = format!(
        r#"
(module
  (import "rut:memory" "memory" (memory 0))
  (import "rut:table" "table" (table 2 2 funcref))
  (import "rut:runtime" "rut_runtime_packet_alloc" (func $packet_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_temp_alloc" (func $temp_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_temp_free" (func $temp_free (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_adopt_host_result" (func $adopt (param i32 i32) (result i64)))
  (import "rut:runtime" "__fuel" (global $fuel (mut i64)))
  (import "rut:runtime" "__fuel_used" (global $fuel_used (mut i64)))
  (import "rut:host" "{field}" (func $row (param i32 i32) (result i32)))
  (export "memory" (memory 0))
  (func (export "log") (param i32 i32) (result i32)
    (local $args i32) (local $tok i32) (local $p i32)
    (local.set $args (call $temp_alloc (i32.const 30)))
    (i32.store (local.get $args) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $args) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $args) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 12)) (i32.const 6))
    (i32.store (i32.add (local.get $args) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 24)) (i32.const 2))
    (i32.store8 (i32.add (local.get $args) (i32.const 28)) (i32.const 104))
    (i32.store8 (i32.add (local.get $args) (i32.const 29)) (i32.const 105))
    (local.set $tok (call $row (local.get $args) (i32.const 30)))
    (drop (call $temp_free (local.get $args)))
    (drop (call $adopt (local.get $tok) (i32.const 0)))
    (local.set $p (call $packet_alloc (i32.const 28)))
    (i32.store (local.get $p) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $p) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $p) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 12)) (i32.const 4))
    (i32.store (i32.add (local.get $p) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 24)) (i32.const 1))
    (local.get $p))
  (func (export "rut_poll") (param i32 i32 i32) (result i32) (i32.const 0)))
"#
    );
    wat::parse_str(&wat).unwrap()
}

pub fn console_demands(hash: u64) -> Vec<EngineDemand> {
    use rut_abi::shape::{TY_I32, TY_NIL, TY_STR};
    let str_shape = Shape::elem(TY_STR);
    let say_rh = rut_abi::provider::row_hash(&rut_abi::provider::RowSpec {
        package_name: "console_fixture",
        module_path: "index.rut",
        leaf: "say",
        type_params: 0,
        params: &[str_shape],
        ret: str_shape,
        is_async: false,
    });
    let log_rh = rut_abi::provider::row_hash(&rut_abi::provider::RowSpec {
        package_name: "console_fixture",
        module_path: "index.rut",
        leaf: "log",
        type_params: 0,
        params: &[str_shape],
        ret: Shape::elem(TY_NIL),
        is_async: false,
    });
    let probe_rh = rut_abi::provider::row_hash(&rut_abi::provider::RowSpec {
        package_name: "console_fixture",
        module_path: "index.rut",
        leaf: "probe_fetch",
        type_params: 0,
        params: &[],
        ret: Shape::elem(TY_I32),
        is_async: false,
    });
    vec![
        EngineDemand {
            package_name: "console_fixture".into(),
            package_hash: hash,
            module_path: "index.rut".into(),
            leaf: "say".into(),
            row_hash: say_rh,
            binding_id: rut_abi::provider::host_binding_id(hash, say_rh),
            type_params: 0,
            params: vec![str_shape],
            ret: str_shape,
            is_async: false,
        },
        EngineDemand {
            package_name: "console_fixture".into(),
            package_hash: hash,
            module_path: "index.rut".into(),
            leaf: "log".into(),
            row_hash: log_rh,
            binding_id: rut_abi::provider::host_binding_id(hash, log_rh),
            type_params: 0,
            params: vec![str_shape],
            ret: Shape::elem(TY_NIL),
            is_async: false,
        },
        EngineDemand {
            package_name: "console_fixture".into(),
            package_hash: hash,
            module_path: "index.rut".into(),
            leaf: "probe_fetch".into(),
            row_hash: probe_rh,
            binding_id: rut_abi::provider::host_binding_id(hash, probe_rh),
            type_params: 0,
            params: Vec::new(),
            ret: Shape::elem(TY_I32),
            is_async: false,
        },
    ]
}

pub fn timer_guest() -> Vec<u8> {
    let wat = r#"
(module
  (import "rut:memory" "memory" (memory 0))
  (import "rut:table" "table" (table 2 2 funcref))
  (import "rut:runtime" "rut_runtime_packet_alloc" (func $packet_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_state_alloc" (func $state_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_future_mint" (func $mint (param i32 i32 i32) (result i32)))
  (import "rut:runtime" "rut_runtime_launch" (func $launch (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_sleep" (func $sleep (param i64) (result i32)))
  (import "rut:runtime" "rut_runtime_future_await" (func $await (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_future_resolve" (func $resolve (param i32 i64 i32)))
  (import "rut:runtime" "rut_runtime_future_cancelled" (func $cancelled (param i32) (result i32)))
  (import "rut:runtime" "__fuel" (global $fuel (mut i64)))
  (import "rut:runtime" "__fuel_used" (global $fuel_used (mut i64)))
  (export "memory" (memory 0))
  (data (i32.const 0x400000) "\00\00\00\00\00\00\00\00")
  (func (export "start_timer") (param i32 i32) (result i32)
    (local $st i32) (local $tf i32) (local $p i32)
    (local.set $st (call $state_alloc (i32.const 0)))
    (local.set $tf (call $mint (i32.const 1) (i32.const 0) (local.get $st)))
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
    (local $tm i32) (local $r i32)
    (if (i32.eq (local.get $pf) (i32.const 1))
      (then
        (if (i32.eq (call $cancelled (local.get $fut)) (i32.const 1))
          (then (return (i32.const 3))))
        (if (i32.eqz (i32.load (i32.const 0x400000)))
          (then
            (local.set $tm (call $sleep (i64.const 10)))
            (i32.store (i32.const 0x400000) (local.get $tm))))
        (local.set $tm (i32.load (i32.const 0x400000)))
        (local.set $r (call $await (local.get $tm)))
        (if (i32.eq (local.get $r) (i32.const 0))
          (then
            (i32.store (i32.const 0x400004) (i32.const 77))
            (call $resolve (local.get $fut) (i64.const 77) (i32.const 7))
            (return (i32.const 1))))
        (return (i32.const 0))))
    (i32.const 0)))
"#;
    wat::parse_str(wat).unwrap()
}

pub fn opaque_guest(field_new: &str, field_echo: &str) -> Vec<u8> {
    let wat = format!(
        r#"
(module
  (import "rut:memory" "memory" (memory 0))
  (import "rut:table" "table" (table 2 2 funcref))
  (import "rut:runtime" "rut_runtime_packet_alloc" (func $packet_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_temp_alloc" (func $temp_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_temp_free" (func $temp_free (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_adopt_host_result" (func $adopt (param i32 i32) (result i64)))
  (import "rut:runtime" "rut_runtime_opaque_handle" (func $ohandle (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_opaque_retain" (func $oretain (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_value_release" (func $release (param i32)))
  (import "rut:runtime" "__fuel" (global $fuel (mut i64)))
  (import "rut:runtime" "__fuel_used" (global $fuel_used (mut i64)))
  (import "rut:host" "{field_new}" (func $new (param i32 i32) (result i32)))
  (import "rut:host" "{field_echo}" (func $echo (param i32 i32) (result i32)))
  (export "memory" (memory 0))
  (func $pack_result (param $h i32) (result i32)
    (local $p i32)
    (local.set $p (call $packet_alloc (i32.const 28)))
    (i32.store (local.get $p) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $p) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $p) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 12)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 16)) (i32.const 1))
    (i32.store (i32.add (local.get $p) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 24)) (local.get $h))
    (local.get $p))
  (func $unpack (param $tok i32) (result i32)
    (local $cell i32) (local $h i32)
    (local.set $cell (i32.wrap_i64 (call $adopt (local.get $tok) (i32.const 13))))
    (local.set $h (call $ohandle (local.get $cell)))
    (drop (call $oretain (local.get $h)))
    (call $release (local.get $cell))
    (local.get $h))
  (func (export "opaque_new") (param i32 i32) (result i32)
    (local $args i32) (local $tok i32)
    (local.set $args (call $temp_alloc (i32.const 24)))
    (i32.store (local.get $args) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $args) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $args) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 12)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 20)) (i32.const 0))
    (local.set $tok (call $new (local.get $args) (i32.const 24)))
    (drop (call $temp_free (local.get $args)))
    (call $pack_result (call $unpack (local.get $tok))))
  (func (export "opaque_echo") (param $ap i32) (param $al i32) (result i32)
    (local $tok i32)
    (local.set $tok (call $echo (local.get $ap) (local.get $al)))
    (call $pack_result (call $unpack (local.get $tok))))
  (func (export "rut_poll") (param i32 i32 i32) (result i32) (i32.const 0)))
"#
    );
    wat::parse_str(&wat).unwrap()
}

pub fn bytes_guest(field: &str) -> Vec<u8> {
    let wat = format!(
        r#"
(module
  (import "rut:memory" "memory" (memory 0))
  (import "rut:table" "table" (table 2 2 funcref))
  (import "rut:runtime" "rut_runtime_packet_alloc" (func $packet_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_temp_alloc" (func $temp_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_temp_free" (func $temp_free (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_adopt_host_result" (func $adopt (param i32 i32) (result i64)))
  (import "rut:runtime" "rut_runtime_bytes_len" (func $blen (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_bytes_ptr" (func $bptr (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_value_release" (func $release (param i32)))
  (import "rut:runtime" "__fuel" (global $fuel (mut i64)))
  (import "rut:runtime" "__fuel_used" (global $fuel_used (mut i64)))
  (import "rut:host" "{field}" (func $row (param i32 i32) (result i32)))
  (export "memory" (memory 0))
  (func (export "echo_bytes") (param i32 i32) (result i32)
    (local $args i32) (local $tok i32) (local $cell i32) (local $len i32) (local $ptr i32) (local $p i32)
    (local.set $args (call $temp_alloc (i32.const 29)))
    (i32.store (local.get $args) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $args) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $args) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 12)) (i32.const 5))
    (i32.store (i32.add (local.get $args) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $args) (i32.const 24)) (i32.const 1))
    (i32.store8 (i32.add (local.get $args) (i32.const 28)) (i32.const 7))
    (local.set $tok (call $row (local.get $args) (i32.const 29)))
    (drop (call $temp_free (local.get $args)))
    (local.set $cell (i32.wrap_i64 (call $adopt (local.get $tok) (i32.const 14))))
    (local.set $len (call $blen (local.get $cell)))
    (local.set $ptr (call $bptr (local.get $cell)))
    (local.set $p (call $packet_alloc (i32.add (i32.const 28) (local.get $len))))
    (i32.store (local.get $p) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $p) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $p) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 12)) (i32.add (i32.const 4) (local.get $len)))
    (i32.store (i32.add (local.get $p) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 24)) (local.get $len))
    (memory.copy (i32.add (local.get $p) (i32.const 28)) (local.get $ptr) (local.get $len))
    (call $release (local.get $cell))
    (local.get $p))
  (func (export "rut_poll") (param i32 i32 i32) (result i32) (i32.const 0)))
"#
    );
    wat::parse_str(&wat).unwrap()
}
