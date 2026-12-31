//! Web-wasm provider fetch cancellation/reset laws through the public
//! `rut-wasmi` engine door: provider future cancel and reset cancel every
//! mapped browser fetch id, and a terminal `fetch_take` clears the mapping.

mod common;

use std::sync::{Arc, Mutex};

use common::*;
use rut_abi::capabilities::{RutFetchStatus, RutFetchTakeStatus};
use rut_abi::packet::{ProviderResultStatus, ResultBlockHeader};
use rut_abi::provider::{encode_descriptor, DescriptorRow, ProviderKind};
use rut_abi::shape::{Shape, TY_INT32};
use rut_host::{CapabilityHost, ClockMode, DriveOutcome, HostEngine, Wait};
use rut_wasmi::Engine;

#[derive(Clone)]
struct RecordingFetch {
    cancelled: Arc<Mutex<Vec<i32>>>,
    consumed: Arc<Mutex<bool>>,
    fetch_id: i32,
    take_ok: bool,
}

impl RecordingFetch {
    fn new(take_ok: bool) -> (Self, Arc<Mutex<Vec<i32>>>) {
        let cancelled = Arc::new(Mutex::new(Vec::new()));
        (
            RecordingFetch {
                cancelled: cancelled.clone(),
                consumed: Arc::new(Mutex::new(false)),
                fetch_id: 7,
                take_ok,
            },
            cancelled,
        )
    }
}

impl CapabilityHost for RecordingFetch {
    fn fetch_start(
        &self,
        _method: &str,
        _url: &str,
        _headers: &[(String, String)],
        _body: &[u8],
    ) -> i32 {
        self.fetch_id
    }

    fn fetch_status(&self, id: i32) -> i32 {
        if id == self.fetch_id {
            RutFetchStatus::Pending.as_i32()
        } else {
            RutFetchStatus::Invalid.as_i32()
        }
    }

    fn fetch_result_len(&self, id: i32) -> i64 {
        if id == self.fetch_id {
            0
        } else {
            -1
        }
    }

    fn fetch_take(&self, id: i32, _out: &mut [u8]) -> (i32, i64) {
        if id != self.fetch_id {
            return (RutFetchTakeStatus::Invalid.as_i32(), -1);
        }
        let mut consumed = self.consumed.lock().unwrap();
        if self.take_ok && !*consumed {
            *consumed = true;
            (RutFetchTakeStatus::Ok.as_i32(), 0)
        } else {
            (RutFetchTakeStatus::Pending.as_i32(), 0)
        }
    }

    fn fetch_cancel(&self, id: i32) {
        self.cancelled.lock().unwrap().push(id);
    }
}

enum InlinePoll {
    /// Return a Ready i32 result block without taking the fetch: the
    /// future settles while its fetch id stays mapped for reset drain.
    ReadyWithoutTake,
    /// Consume the fetch id through `fetch_take`, then stay Pending: the
    /// terminal take removes the mapping before reset/wake checks.
    TakeThenPending,
}

fn escaped(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("\\{b:02x}")).collect()
}

fn result_block(payload: &[u8]) -> Vec<u8> {
    let mut block = vec![0u8; rut_abi::packet::RESULT_BLOCK_HEADER_BYTES];
    ResultBlockHeader::new(ProviderResultStatus::Ok, payload.len() as u64)
        .encode(&mut block)
        .expect("encode block header");
    block.extend_from_slice(payload);
    block
}

fn inline_fetch_provider(poll: InlinePoll) -> Vec<u8> {
    let i32s = Shape::elem(TY_INT32);
    let row_hash = row_hash("index.rut", "async_fetch", 0, &[i32s], i32s, true);
    let rows = [DescriptorRow {
        row_hash,
        type_params: 0,
        params: std::slice::from_ref(&i32s),
        ret: i32s,
        is_async: true,
    }];
    let mut desc = vec![0u8; 512];
    let desc_len = encode_descriptor("fixture", &rows, &mut desc).expect("descriptor");
    desc.truncate(desc_len);
    let descriptor_block = result_block(&desc);
    let ready_block = result_block(&42i32.to_le_bytes());
    let headers = [0u8; 4];
    let poll_body = match poll {
        InlinePoll::ReadyWithoutTake => "i32.const 2048",
        InlinePoll::TakeThenPending => {
            "(drop (call $fetch_take (i32.const 7) (i32.const 12288) (i32.const 256)))
   i32.const 0"
        }
    };
    let wat = format!(
        r#"
(module
  (import "rut:fetch" "start" (func $fetch_start (param i32 i32 i32 i32 i32 i32 i32 i32) (result i32)))
  (import "rut:fetch" "fetch_take" (func $fetch_take (param i32 i32 i32) (result i32)))
  (memory (export "memory") 1 2)
  (data (i32.const 1024) "{headers}")
  (data (i32.const 2048) "{ready}")
  (data (i32.const 4096) "{descriptor}")
  (func (export "rut_host_abi_v1") (result i32) i32.const 1)
  (func (export "rut_host_init_v1") (result i32) i32.const 0)
  (func (export "rut_host_reset_v1") (result i32) i32.const 0)
  (func (export "rut_host_alloc_v1") (param i32) (result i32) i32.const 8192)
  (func (export "rut_host_free_v1") (param i32 i32) (result i32) i32.const 0)
  (func (export "rut_host_result_free_v1") (param i32) (result i32) i32.const 0)
  (func (export "rut_host_describe_v1") (result i32) i32.const 4096)
  (func (export "rut_host_call_v1") (param i64 i32 i32) (result i32) i32.const 0)
  (func (export "rut_host_call_async_v1") (param i64 i32 i32 i32) (result i32)
    (drop (call $fetch_start (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 0)
      (i32.const 1024) (i32.const 4) (i32.const 0) (i32.const 0)))
    i32.const 0)
  (func (export "rut_host_poll_async_v1") (param i32) (result i32)
    {poll_body})
  (func (export "rut_host_cancel_async_v1") (param i32) (result i32) i32.const 0)
  (func (export "rut_host_opaque_drop_v1") (param i32) (result i32) i32.const 0))
"#,
        headers = escaped(&headers),
        ready = escaped(&ready_block),
        descriptor = escaped(&descriptor_block),
    );
    wat::parse_str(&wat).expect("inline provider wat")
}

fn inline_fetch_record(package_hash: u64, bytes: Vec<u8>) -> rut_host::ProviderRecord {
    let sha = rut_host::sha256(&bytes);
    rut_host::ProviderRecord {
        package_name: "fixture".into(),
        package_hash,
        kind: ProviderKind::WebWasm,
        target: "wasm32-unknown-unknown".into(),
        artifact_path: "host/web-wasm/inline_fetch.web.wasm".into(),
        abi: 1,
        imports: vec!["browser:fetch".into()],
        artifact_sha256: sha,
        artifact_bytes: bytes,
    }
}

fn inline_fetch_demands(package_hash: u64) -> Vec<rut_host::EngineDemand> {
    let i32s = Shape::elem(TY_INT32);
    vec![demand(
        package_hash,
        "index.rut",
        "async_fetch",
        0,
        &[i32s],
        i32s,
        true,
    )]
}

fn task_input(
    field: &str,
    demands: Vec<rut_host::EngineDemand>,
    record: rut_host::ProviderRecord,
) -> rut_host::EngineInput {
    let mut input = base_input(
        async_task_guest(field, 4),
        vec![
            offer("start_task", "start_task", vec![], Shape::elem(TY_INT32)),
            offer("read_value", "read_value", vec![], Shape::elem(TY_INT32)),
        ],
        demands,
        vec![record],
    );
    input.static_end = rut_abi::layout::STATIC_BASE + 0x10;
    input
}

#[test]
fn wasmi_cancel_async_cancels_pending_fetch_and_is_idempotent() {
    let record = fixture_record(
        ProviderKind::WebWasm,
        "wasm32-unknown-unknown",
        "host/web-wasm/fixture.web.wasm",
        "fixture.web.wasm",
    );
    let demands = fixture_demands(record.package_hash);
    let field = binding_field(
        demands
            .iter()
            .find(|d| d.leaf == "async_fetch")
            .unwrap()
            .binding_id,
    );
    let input = task_input(&field, demands, record);
    let (host, cancelled) = RecordingFetch::new(false);
    let mut engine = Engine::builder(input)
        .capability_host(host)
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
    assert!(cancelled.lock().unwrap().is_empty());

    engine.cancel_all().expect("cancel all");
    assert_eq!(engine.pending(), 0);
    assert_eq!(&cancelled.lock().unwrap()[..], &[7]);

    // A second cancel/reset cycle does not double-cancel or panic.
    engine.cancel_all().expect("second cancel all");
    assert_eq!(&cancelled.lock().unwrap()[..], &[7]);
    engine.reset().expect("reset");
    assert_eq!(&cancelled.lock().unwrap()[..], &[7]);
}

#[test]
fn wasmi_reset_drains_remaining_pending_fetch_ids() {
    let hash = 0x0f0f_1e1e_2d2d_3c3c;
    let record = inline_fetch_record(hash, inline_fetch_provider(InlinePoll::ReadyWithoutTake));
    let demands = inline_fetch_demands(hash);
    let field = binding_field(demands[0].binding_id);
    let input = task_input(&field, demands, record);
    let (host, cancelled) = RecordingFetch::new(false);
    let mut engine = Engine::builder(input)
        .capability_host(host)
        .build()
        .expect("build");
    engine.clock_mode(ClockMode::Virtual);
    let _: i32 = engine.call_offer("start_task", ()).expect("start");
    let _ = engine.drive(Wait::NonBlock).expect("drive");
    assert_eq!(engine.pending(), 0);
    // The future settled Ready without taking its fetch id, leaving the
    // mapping for provider reset to drain.
    assert!(cancelled.lock().unwrap().is_empty());

    engine.reset().expect("reset");
    assert_eq!(&cancelled.lock().unwrap()[..], &[7]);

    engine.reset().expect("fresh reset");
    assert_eq!(&cancelled.lock().unwrap()[..], &[7]);
}

#[test]
fn wasmi_terminal_fetch_take_removes_mapping_before_wake_and_reset() {
    let hash = 0x1a1a_2b2b_3c3c_4d4d;
    let record = inline_fetch_record(hash, inline_fetch_provider(InlinePoll::TakeThenPending));
    let demands = inline_fetch_demands(hash);
    let field = binding_field(demands[0].binding_id);
    let input = task_input(&field, demands, record);
    let (host, cancelled) = RecordingFetch::new(true);
    let mut engine = Engine::builder(input)
        .capability_host(host)
        .build()
        .expect("build");
    engine.clock_mode(ClockMode::Virtual);
    let _: i32 = engine.call_offer("start_task", ()).expect("start");
    assert_eq!(engine.pending(), 1);
    assert_eq!(
        engine.drive(Wait::NonBlock).expect("drive"),
        DriveOutcome::Unwakeable
    );
    // The terminal take cleared the fetch mapping: neither cancel nor reset
    // sees an orphan id for the still-pending future.
    assert_eq!(engine.pending(), 1);
    engine.cancel_all().expect("cancel");
    assert_eq!(engine.pending(), 0);
    engine.reset().expect("reset");
    assert!(cancelled.lock().unwrap().is_empty());
}
