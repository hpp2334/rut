#![cfg(not(target_arch = "wasm32"))]

//! Provider SDK async continuation state machine tests: `AsyncPoll::Poll`
//! storage, repeated/nested polling, unwakeable transition, cancellation,
//! `resolve_async` override, cross-thread resolution and the fetch poll helper
//! surface.

use std::sync::atomic::{AtomicUsize, Ordering};

use rut_abi::packet::{ProviderResultStatus, ResultBlockHeader, RESULT_BLOCK_HEADER_BYTES};
use rut_abi::provider::{row_hash, RowSpec};
use rut_abi::shape::{Shape, TY_INT32, TY_STRING};
use rut_provider::{
    async_row, provider, resolve_async, AsyncPoll, Cursor, RowOutcome, RutStringHandle, Wire,
};

struct DropCounter(&'static AtomicUsize);

impl Drop for DropCounter {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

static READY_POLLS: AtomicUsize = AtomicUsize::new(0);

fn poll_ready(x: i32) -> AsyncPoll<i32> {
    AsyncPoll::Poll(Box::new(move || {
        READY_POLLS.fetch_add(1, Ordering::SeqCst);
        AsyncPoll::Ready(RowOutcome::Ok(x + 1))
    }))
}

static PENDING_POLLS: AtomicUsize = AtomicUsize::new(0);

fn poll_pending_then_ready(x: i32) -> AsyncPoll<i32> {
    AsyncPoll::Poll(Box::new(move || {
        let n = PENDING_POLLS.fetch_add(1, Ordering::SeqCst) + 1;
        if n < 3 {
            AsyncPoll::Pending
        } else {
            AsyncPoll::Ready(RowOutcome::Ok(x + 100))
        }
    }))
}

static NESTED_OUTER_POLLS: AtomicUsize = AtomicUsize::new(0);
static NESTED_INNER_POLLS: AtomicUsize = AtomicUsize::new(0);

fn poll_nested(x: i32) -> AsyncPoll<i32> {
    AsyncPoll::Poll(Box::new(move || {
        NESTED_OUTER_POLLS.fetch_add(1, Ordering::SeqCst);
        AsyncPoll::Poll(Box::new(move || {
            NESTED_INNER_POLLS.fetch_add(1, Ordering::SeqCst);
            AsyncPoll::Ready(RowOutcome::Ok(x + 2))
        }))
    }))
}

static UNWAKEABLE_POLLS: AtomicUsize = AtomicUsize::new(0);
static UNWAKEABLE_DROPS: AtomicUsize = AtomicUsize::new(0);

fn poll_unwakeable(_x: i32) -> AsyncPoll<i32> {
    let probe = DropCounter(&UNWAKEABLE_DROPS);
    AsyncPoll::Poll(Box::new(move || {
        let _ = &probe;
        UNWAKEABLE_POLLS.fetch_add(1, Ordering::SeqCst);
        AsyncPoll::PendingUnwakeable
    }))
}

static CANCEL_POLLS: AtomicUsize = AtomicUsize::new(0);
static CANCEL_DROPS: AtomicUsize = AtomicUsize::new(0);

fn poll_cancel(_x: i32) -> AsyncPoll<i32> {
    let probe = DropCounter(&CANCEL_DROPS);
    AsyncPoll::Poll(Box::new(move || {
        let _ = &probe;
        CANCEL_POLLS.fetch_add(1, Ordering::SeqCst);
        AsyncPoll::Ready(RowOutcome::Ok(1))
    }))
}

static RESOLVE_POLLS: AtomicUsize = AtomicUsize::new(0);
static RESOLVE_DROPS: AtomicUsize = AtomicUsize::new(0);

fn poll_resolve(_x: i32) -> AsyncPoll<i32> {
    let probe = DropCounter(&RESOLVE_DROPS);
    AsyncPoll::Poll(Box::new(move || {
        let _ = &probe;
        RESOLVE_POLLS.fetch_add(1, Ordering::SeqCst);
        AsyncPoll::Pending
    }))
}

static WAKE_POLLS: AtomicUsize = AtomicUsize::new(0);

fn poll_wake(x: i32) -> AsyncPoll<i32> {
    AsyncPoll::Poll(Box::new(move || {
        WAKE_POLLS.fetch_add(1, Ordering::SeqCst);
        AsyncPoll::Ready(RowOutcome::Ok(x + 3))
    }))
}

static HANDLE_POLLS: AtomicUsize = AtomicUsize::new(0);

fn poll_handle(s: RutStringHandle) -> AsyncPoll<RutStringHandle> {
    // The continuation captures a !Send handle over the argument cursor's
    // shared backing; it must outlive the cursor and store without `Send`.
    AsyncPoll::Poll(Box::new(move || {
        HANDLE_POLLS.fetch_add(1, Ordering::SeqCst);
        AsyncPoll::Ready(RowOutcome::Ok(RutStringHandle::from(format!(
            "r:{}",
            s.as_str()
        ))))
    }))
}

provider!(
    package = "continuation_test",
    rows = [
        async_row!(module = "index.rut", poll_ready: (int32) -> int32),
        async_row!(module = "index.rut", poll_pending_then_ready: (int32) -> int32),
        async_row!(module = "index.rut", poll_nested: (int32) -> int32),
        async_row!(module = "index.rut", poll_unwakeable: (int32) -> int32),
        async_row!(module = "index.rut", poll_cancel: (int32) -> int32),
        async_row!(module = "index.rut", poll_resolve: (int32) -> int32),
        async_row!(module = "index.rut", poll_wake: (int32) -> int32),
        async_row!(module = "index.rut", poll_handle: (string) -> string),
    ]
);

const PACKAGE: &str = "continuation_test";

fn row_hash_for(leaf: &str) -> u64 {
    row_hash(&RowSpec {
        package_name: PACKAGE,
        module_path: "index.rut",
        leaf,
        type_params: 0,
        params: &[Shape::elem(TY_INT32)],
        ret: Shape::elem(TY_INT32),
        is_async: true,
    })
}

fn start(leaf: &str, fut_id: u32, x: i32) -> i32 {
    let args = x.to_le_bytes();
    match rut_provider::call_async_entry(
        RUT_PROVIDER_ROWS,
        PACKAGE,
        row_hash_for(leaf),
        &args,
        fut_id,
    ) {
        Ok(()) => 0,
        Err(_) => -1,
    }
}

fn block_bytes(ptr: *mut u8) -> (ResultBlockHeader, Vec<u8>) {
    assert!(!ptr.is_null());
    let hdr_bytes = unsafe { std::slice::from_raw_parts(ptr, RESULT_BLOCK_HEADER_BYTES) };
    let hdr = ResultBlockHeader::decode(hdr_bytes).expect("block header");
    let payload = if hdr.payload_len == 0 {
        Vec::new()
    } else {
        unsafe {
            std::slice::from_raw_parts(ptr.add(RESULT_BLOCK_HEADER_BYTES), hdr.payload_len as usize)
                .to_vec()
        }
    };
    (hdr, payload)
}

fn poll_block(fut_id: u32) -> Result<i32, i32> {
    let out = rut_provider::poll_result_block(fut_id);
    if out.is_null() {
        return Err(0);
    }
    if out == usize::MAX as *mut u8 {
        return Err(-1);
    }
    let (hdr, payload) = block_bytes(out);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    let value = i32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
    assert_eq!(rut_provider::free_result_block(out), 0);
    Ok(value)
}

#[test]
fn poll_continuation_runs_once_per_poll_and_ready_produces_block_once() {
    assert_eq!(start("poll_ready", 100, 5), 0);
    assert_eq!(READY_POLLS.load(Ordering::SeqCst), 0);
    let out = rut_provider::poll_result_block(100);
    assert!(!out.is_null());
    let (hdr, payload) = block_bytes(out);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    assert_eq!(
        i32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]),
        6
    );
    assert_eq!(rut_provider::free_result_block(out), 0);
    assert_eq!(READY_POLLS.load(Ordering::SeqCst), 1);
    assert_eq!(poll_block(100), Err(-1));
    assert_eq!(READY_POLLS.load(Ordering::SeqCst), 1);
}

#[test]
fn poll_pending_keeps_continuation_until_ready() {
    assert_eq!(start("poll_pending_then_ready", 101, 7), 0);
    assert_eq!(PENDING_POLLS.load(Ordering::SeqCst), 0);
    assert_eq!(poll_block(101), Err(0));
    assert_eq!(PENDING_POLLS.load(Ordering::SeqCst), 1);
    assert_eq!(poll_block(101), Err(0));
    assert_eq!(PENDING_POLLS.load(Ordering::SeqCst), 2);
    assert_eq!(poll_block(101), Ok(107));
    assert_eq!(PENDING_POLLS.load(Ordering::SeqCst), 3);
    assert_eq!(poll_block(101), Err(-1));
    assert_eq!(PENDING_POLLS.load(Ordering::SeqCst), 3);
}

#[test]
fn poll_nested_continuation_waits_for_next_poll() {
    assert_eq!(start("poll_nested", 102, 9), 0);
    assert_eq!(NESTED_OUTER_POLLS.load(Ordering::SeqCst), 0);
    assert_eq!(NESTED_INNER_POLLS.load(Ordering::SeqCst), 0);
    assert_eq!(poll_block(102), Err(0));
    assert_eq!(NESTED_OUTER_POLLS.load(Ordering::SeqCst), 1);
    assert_eq!(NESTED_INNER_POLLS.load(Ordering::SeqCst), 0);
    assert_eq!(poll_block(102), Ok(11));
    assert_eq!(NESTED_OUTER_POLLS.load(Ordering::SeqCst), 1);
    assert_eq!(NESTED_INNER_POLLS.load(Ordering::SeqCst), 1);
    assert_eq!(poll_block(102), Err(-1));
}

#[test]
fn poll_pending_unwakeable_transition_drops_continuation() {
    assert_eq!(start("poll_unwakeable", 103, 1), 0);
    assert_eq!(UNWAKEABLE_DROPS.load(Ordering::SeqCst), 0);
    assert_eq!(poll_block(103), Err(0));
    assert_eq!(UNWAKEABLE_POLLS.load(Ordering::SeqCst), 1);
    assert_eq!(UNWAKEABLE_DROPS.load(Ordering::SeqCst), 1);
    assert_eq!(poll_block(103), Err(0));
    assert_eq!(UNWAKEABLE_POLLS.load(Ordering::SeqCst), 1);
    assert_eq!(UNWAKEABLE_DROPS.load(Ordering::SeqCst), 1);
    assert!(resolve_async(103, RowOutcome::Ok::<i32>(55)));
    assert_eq!(poll_block(103), Ok(55));
    assert_eq!(UNWAKEABLE_POLLS.load(Ordering::SeqCst), 1);
}

#[test]
fn poll_cancel_drops_continuation_and_is_idempotent() {
    assert_eq!(start("poll_cancel", 104, 1), 0);
    assert_eq!(CANCEL_DROPS.load(Ordering::SeqCst), 0);
    assert_eq!(rut_provider::cancel_async_id(104), 0);
    assert_eq!(CANCEL_DROPS.load(Ordering::SeqCst), 1);
    assert_eq!(rut_provider::cancel_async_id(104), 0);
    assert_eq!(CANCEL_DROPS.load(Ordering::SeqCst), 1);
    assert_eq!(CANCEL_POLLS.load(Ordering::SeqCst), 0);
    assert_eq!(poll_block(104), Err(-1));
    assert_eq!(CANCEL_POLLS.load(Ordering::SeqCst), 0);
}

#[test]
fn resolve_async_overrides_polling_and_drops_continuation() {
    assert_eq!(start("poll_resolve", 105, 1), 0);
    assert_eq!(RESOLVE_DROPS.load(Ordering::SeqCst), 0);
    assert_eq!(poll_block(105), Err(0));
    assert_eq!(RESOLVE_POLLS.load(Ordering::SeqCst), 1);
    assert!(resolve_async(105, RowOutcome::Ok::<i32>(77)));
    assert_eq!(RESOLVE_DROPS.load(Ordering::SeqCst), 1);
    assert_eq!(poll_block(105), Ok(77));
    assert_eq!(RESOLVE_POLLS.load(Ordering::SeqCst), 1);
    assert_eq!(poll_block(105), Err(-1));
    assert!(!resolve_async(105, RowOutcome::Ok::<i32>(1)));

    assert_eq!(start("poll_resolve", 106, 1), 0);
    assert!(resolve_async(106, RowOutcome::Ok::<i32>(88)));
    assert_eq!(RESOLVE_DROPS.load(Ordering::SeqCst), 2);
    assert_eq!(poll_block(106), Ok(88));
    assert_eq!(RESOLVE_POLLS.load(Ordering::SeqCst), 1);
}

#[test]
fn poll_continuation_ready_does_not_run_inline() {
    assert_eq!(start("poll_wake", 107, 4), 0);
    assert_eq!(WAKE_POLLS.load(Ordering::SeqCst), 0);
    assert_eq!(poll_block(107), Ok(7));
    assert_eq!(WAKE_POLLS.load(Ordering::SeqCst), 1);
    assert_eq!(poll_block(107), Err(-1));
}

#[test]
fn fetch_poll_helper_invalid() {
    use rut_provider::fetch::{self, FetchPoll};
    assert_eq!(fetch::poll_fetch(0), FetchPoll::Invalid);
    assert_eq!(fetch::poll_fetch(1), FetchPoll::Invalid);
    assert_eq!(fetch::poll_fetch(-7), FetchPoll::Invalid);
}

#[test]
fn cross_thread_resolve_updates_shared_state_and_drops_local_continuation() {
    assert_eq!(start("poll_pending_then_ready", 109, 7), 0);
    let worker = std::thread::spawn(|| {
        assert!(resolve_async(109, RowOutcome::Ok::<i32>(55)));
    });
    worker.join().unwrap();
    assert_eq!(poll_block(109), Ok(55));
    assert_eq!(poll_block(109), Err(-1));

    let rh = row_hash(&RowSpec {
        package_name: PACKAGE,
        module_path: "index.rut",
        leaf: "poll_handle",
        type_params: 0,
        params: &[Shape::elem(TY_STRING)],
        ret: Shape::elem(TY_STRING),
        is_async: true,
    });
    let mut args = Vec::new();
    RutStringHandle::from("yo").encode(&mut args);
    assert!(rut_provider::call_async_entry(RUT_PROVIDER_ROWS, PACKAGE, rh, &args, 110).is_ok());
    let worker = std::thread::spawn(|| {
        // The handle is constructed and encoded entirely on the worker
        // thread; only the encoded payload reaches shared SDK state.
        let value = RutStringHandle::from("from-worker");
        assert!(resolve_async(110, RowOutcome::Ok(value)));
    });
    worker.join().unwrap();
    let out = rut_provider::poll_result_block(110);
    assert!(!out.is_null());
    let (hdr, payload) = block_bytes(out);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    let mut cur = Cursor::new(&payload);
    let value = RutStringHandle::decode(&mut cur).unwrap();
    cur.finish().unwrap();
    assert_eq!(value.as_str(), "from-worker");
    assert_eq!(rut_provider::free_result_block(out), 0);
}

#[test]
fn non_send_handle_continuation_survives_argument_cursor() {
    let rh = row_hash(&RowSpec {
        package_name: PACKAGE,
        module_path: "index.rut",
        leaf: "poll_handle",
        type_params: 0,
        params: &[Shape::elem(TY_STRING)],
        ret: Shape::elem(TY_STRING),
        is_async: true,
    });
    let mut args = Vec::new();
    RutStringHandle::from("hi").encode(&mut args);
    assert!(rut_provider::call_async_entry(RUT_PROVIDER_ROWS, PACKAGE, rh, &args, 108).is_ok());
    assert_eq!(HANDLE_POLLS.load(Ordering::SeqCst), 0);
    let out = rut_provider::poll_result_block(108);
    assert!(!out.is_null());
    let (hdr, payload) = block_bytes(out);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    let mut cur = Cursor::new(&payload);
    let value = RutStringHandle::decode(&mut cur).unwrap();
    cur.finish().unwrap();
    assert_eq!(value.as_str(), "r:hi");
    assert_eq!(HANDLE_POLLS.load(Ordering::SeqCst), 1);
    assert_eq!(rut_provider::free_result_block(out), 0);
    assert_eq!(rut_provider::poll_result_block(108), usize::MAX as *mut u8);
}
