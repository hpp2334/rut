#![cfg(not(target_arch = "wasm32"))]

//! Provider SDK ABI v1 export-surface tests: result blocks, statuses, async
//! pending/wake, opaque local handles, panic confinement, descriptor framing
//! and the shared RowHash encoder.

use rut_abi::packet::{
    ProviderResultStatus, ResultBlockHeader, TrapKind, TrapPacket, RESULT_BLOCK_HEADER_BYTES,
};
use rut_abi::provider::{encode_descriptor, host_binding_id, row_hash, DescriptorRow, RowSpec};
use rut_abi::shape::{Shape, TY_I32, TY_OPAQUE, TY_STR};
use rut_provider::{
    async_row, opaque, provider, resolve_async, sync_row, AsyncPoll, Opaque, RowOutcome, Trap,
};

fn add_one(x: i32) -> RowOutcome<i32> {
    RowOutcome::Ok(x + 1)
}

fn echo_str(s: String) -> RowOutcome<String> {
    let mut out = String::from("p:");
    out.push_str(&s);
    RowOutcome::Ok(out)
}

fn store_new() -> RowOutcome<Opaque> {
    RowOutcome::Ok(opaque())
}

fn fail_row(_x: i32) -> RowOutcome<i32> {
    RowOutcome::Failed(Trap::new(TrapKind::Panic, "bad row"))
}

fn cancel_row() -> RowOutcome<i32> {
    RowOutcome::Cancelled
}

fn panic_row(_x: i32) -> RowOutcome<i32> {
    panic!("provider panic confined")
}

fn async_ready(x: i32) -> RowOutcome<i32> {
    RowOutcome::Ok(x + 10)
}

fn async_pending(x: i32) -> AsyncPoll<i32> {
    let fut = rut_provider::current_fut_id();
    let _ = x;
    let _ = fut;
    AsyncPoll::Pending
}

fn async_resolve_inline(x: i32) -> AsyncPoll<i32> {
    let _ = resolve_async(rut_provider::current_fut_id(), RowOutcome::Ok::<i32>(x));
    AsyncPoll::Pending
}

provider!(
    package = "abi_test",
    rows = [
        sync_row!(module = "index.rut", add_one: (i32) -> i32),
        sync_row!(module = "index.rut", echo_str: (str) -> str),
        sync_row!(module = "index.rut", store_new: () -> opaque),
        sync_row!(module = "index.rut", fail_row: (i32) -> i32),
        sync_row!(module = "index.rut", cancel_row: () -> i32),
        sync_row!(module = "index.rut", panic_row: (i32) -> i32),
        async_row!(module = "net/index.rut", async_ready: (i32) -> i32),
        async_row!(module = "net/index.rut", async_pending: (i32) -> i32),
        async_row!(module = "net/index.rut", async_resolve_inline: (i32) -> i32),
    ]
);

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

fn row_hash_for(leaf: &str, module: &str, params: &[Shape], ret: Shape, is_async: bool) -> u64 {
    row_hash(&RowSpec {
        package_name: "abi_test",
        module_path: module,
        leaf,
        type_params: 0,
        params,
        ret,
        is_async,
    })
}

extern "C" fn test_wake(userdata: *mut std::os::raw::c_void, fut_id: u32) -> i32 {
    if userdata.is_null() || fut_id == 0 {
        return -1;
    }
    unsafe {
        (*(userdata as *const std::sync::Mutex<Vec<u32>>))
            .lock()
            .unwrap()
            .push(fut_id);
    }
    0
}

#[test]
fn native_provider_abi_v1_exports_and_descriptor() {
    let wakes = Box::new(std::sync::Mutex::new(Vec::<u32>::new()));
    let api = rut_abi::provider::RutHostApiV1 {
        version: 1,
        userdata: (&*wakes as *const std::sync::Mutex<Vec<u32>>) as *mut std::os::raw::c_void,
        wake: test_wake,
    };
    assert_eq!(rut_host_abi_v1(), 1);
    assert_eq!(rut_host_init_v1(&api as *const _), 0);
    assert_eq!(rut_host_reset_v1(), 0);

    // describe produces the exact shared `encode_descriptor` framing and row
    // hashes (including nested module path).
    let mut block: *mut u8 = std::ptr::null_mut();
    assert_eq!(rut_host_describe_v1(&mut block), 0);
    let (hdr, payload) = block_bytes(block);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    let i32_shape = Shape::elem(TY_I32);
    let str_shape = Shape::elem(TY_STR);
    let opaque_shape = Shape::elem(TY_OPAQUE);
    let i32s = [i32_shape];
    let strs = [str_shape];
    let empty: [Shape; 0] = [];
    let rows = vec![
        DescriptorRow {
            row_hash: row_hash_for("add_one", "index.rut", &[i32_shape], i32_shape, false),
            type_params: 0,
            params: &i32s,
            ret: i32_shape,
            is_async: false,
        },
        DescriptorRow {
            row_hash: row_hash_for("echo_str", "index.rut", &[str_shape], str_shape, false),
            type_params: 0,
            params: &strs,
            ret: str_shape,
            is_async: false,
        },
        DescriptorRow {
            row_hash: row_hash_for("store_new", "index.rut", &[], opaque_shape, false),
            type_params: 0,
            params: &empty,
            ret: opaque_shape,
            is_async: false,
        },
        DescriptorRow {
            row_hash: row_hash_for("fail_row", "index.rut", &[i32_shape], i32_shape, false),
            type_params: 0,
            params: &i32s,
            ret: i32_shape,
            is_async: false,
        },
        DescriptorRow {
            row_hash: row_hash_for("cancel_row", "index.rut", &[], i32_shape, false),
            type_params: 0,
            params: &empty,
            ret: i32_shape,
            is_async: false,
        },
        DescriptorRow {
            row_hash: row_hash_for("panic_row", "index.rut", &[i32_shape], i32_shape, false),
            type_params: 0,
            params: &i32s,
            ret: i32_shape,
            is_async: false,
        },
        DescriptorRow {
            row_hash: row_hash_for(
                "async_ready",
                "net/index.rut",
                &[i32_shape],
                i32_shape,
                true,
            ),
            type_params: 0,
            params: &i32s,
            ret: i32_shape,
            is_async: true,
        },
        DescriptorRow {
            row_hash: row_hash_for(
                "async_pending",
                "net/index.rut",
                &[i32_shape],
                i32_shape,
                true,
            ),
            type_params: 0,
            params: &i32s,
            ret: i32_shape,
            is_async: true,
        },
        DescriptorRow {
            row_hash: row_hash_for(
                "async_resolve_inline",
                "net/index.rut",
                &[i32_shape],
                i32_shape,
                true,
            ),
            type_params: 0,
            params: &i32s,
            ret: i32_shape,
            is_async: true,
        },
    ];
    let mut expected = vec![0u8; 4096];
    let n = encode_descriptor("abi_test", &rows, &mut expected).unwrap();
    assert_eq!(payload, expected[..n]);
    assert_eq!(rut_host_result_free_v1(block), 0);

    // binding id distinct per package hash while row hash is spec-independent
    let rh = rows[0].row_hash;
    assert_ne!(host_binding_id(1, rh), host_binding_id(2, rh));
}

#[test]
fn sync_rows_result_blocks_statuses_and_panic_confinement() {
    let wakes = Box::new(std::sync::Mutex::new(Vec::<u32>::new()));
    let api = rut_abi::provider::RutHostApiV1 {
        version: 1,
        userdata: (&*wakes as *const std::sync::Mutex<Vec<u32>>) as *mut std::os::raw::c_void,
        wake: test_wake,
    };
    assert_eq!(rut_host_init_v1(&api as *const _), 0);
    assert_eq!(rut_host_reset_v1(), 0);
    let i32_shape = Shape::elem(TY_I32);

    // OK row
    let rh = row_hash_for("add_one", "index.rut", &[i32_shape], i32_shape, false);
    let args = 41i32.to_le_bytes();
    let ptr = rut_host_alloc_v1(args.len());
    assert!(!ptr.is_null());
    unsafe { std::ptr::copy_nonoverlapping(args.as_ptr(), ptr, args.len()) };
    let mut block: *mut u8 = std::ptr::null_mut();
    assert_eq!(
        rut_host_call_v1(rh, ptr as *const u8, args.len(), &mut block),
        0
    );
    assert_eq!(rut_host_free_v1(ptr, args.len()), 0);
    let (hdr, payload) = block_bytes(block);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    assert_eq!(payload, 42i32.to_le_bytes());
    assert_eq!(rut_host_result_free_v1(block), 0);

    // FAILED row -> FAILED block carrying bounded TrapPacket
    let rh_fail = row_hash_for("fail_row", "index.rut", &[i32_shape], i32_shape, false);
    let ptr = rut_host_alloc_v1(args.len());
    unsafe { std::ptr::copy_nonoverlapping(args.as_ptr(), ptr, args.len()) };
    let mut block: *mut u8 = std::ptr::null_mut();
    assert_eq!(
        rut_host_call_v1(rh_fail, ptr as *const u8, args.len(), &mut block),
        0
    );
    assert_eq!(rut_host_free_v1(ptr, args.len()), 0);
    let (hdr, payload) = block_bytes(block);
    assert_eq!(hdr.status, ProviderResultStatus::Failed as u32);
    let tp = TrapPacket::decode(&payload).expect("trap packet");
    assert_eq!(tp.kind, TrapKind::Panic);
    assert_eq!(tp.message, b"bad row");
    assert_eq!(rut_host_result_free_v1(block), 0);

    // CANCELLED row -> empty CANCELLED block
    let rh_cancel = row_hash_for("cancel_row", "index.rut", &[], i32_shape, false);
    let mut block: *mut u8 = std::ptr::null_mut();
    assert_eq!(
        rut_host_call_v1(rh_cancel, std::ptr::null(), 0, &mut block),
        0
    );
    let (hdr, payload) = block_bytes(block);
    assert_eq!(hdr.status, ProviderResultStatus::Cancelled as u32);
    assert!(payload.is_empty());
    assert_eq!(rut_host_result_free_v1(block), 0);

    // panic is confined to a FAILED Panic result block (no unwind across FFI)
    let rh_panic = row_hash_for("panic_row", "index.rut", &[i32_shape], i32_shape, false);
    let ptr = rut_host_alloc_v1(args.len());
    unsafe { std::ptr::copy_nonoverlapping(args.as_ptr(), ptr, args.len()) };
    let mut block: *mut u8 = std::ptr::null_mut();
    assert_eq!(
        rut_host_call_v1(rh_panic, ptr as *const u8, args.len(), &mut block),
        0
    );
    assert_eq!(rut_host_free_v1(ptr, args.len()), 0);
    let (hdr, payload) = block_bytes(block);
    assert_eq!(hdr.status, ProviderResultStatus::Failed as u32);
    let tp = TrapPacket::decode(&payload).expect("panic trap packet");
    assert_eq!(tp.kind, TrapKind::Panic);
    assert_eq!(rut_host_result_free_v1(block), 0);

    // unknown row hash synthesizes FAILED
    let mut block: *mut u8 = std::ptr::null_mut();
    assert_eq!(
        rut_host_call_v1(0xdead_beef, std::ptr::null(), 0, &mut block),
        0
    );
    let (hdr, _) = block_bytes(block);
    assert_eq!(hdr.status, ProviderResultStatus::Failed as u32);
    assert_eq!(rut_host_result_free_v1(block), 0);

    // string arg/result roundtrip
    let rh_str = row_hash_for(
        "echo_str",
        "index.rut",
        &[Shape::elem(TY_STR)],
        Shape::elem(TY_STR),
        false,
    );
    let mut args = Vec::new();
    args.extend_from_slice(&2u32.to_le_bytes());
    args.extend_from_slice(b"hi");
    let ptr = rut_host_alloc_v1(args.len());
    unsafe { std::ptr::copy_nonoverlapping(args.as_ptr(), ptr, args.len()) };
    let mut block: *mut u8 = std::ptr::null_mut();
    assert_eq!(
        rut_host_call_v1(rh_str, ptr as *const u8, args.len(), &mut block),
        0
    );
    assert_eq!(rut_host_free_v1(ptr, args.len()), 0);
    let (hdr, payload) = block_bytes(block);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    assert_eq!(&payload[..4], &4u32.to_le_bytes());
    assert_eq!(&payload[4..], b"p:hi");
    assert_eq!(rut_host_result_free_v1(block), 0);
}

#[test]
fn async_rows_eager_poll_pending_resolve_wake_and_opaque_drop() {
    let wakes = Box::new(std::sync::Mutex::new(Vec::<u32>::new()));
    let api = rut_abi::provider::RutHostApiV1 {
        version: 1,
        userdata: (&*wakes as *const std::sync::Mutex<Vec<u32>>) as *mut std::os::raw::c_void,
        wake: test_wake,
    };
    assert_eq!(rut_host_init_v1(&api as *const _), 0);
    assert_eq!(rut_host_reset_v1(), 0);
    let i32_shape = Shape::elem(TY_I32);

    // immediate ready async row
    let rh = row_hash_for(
        "async_ready",
        "net/index.rut",
        &[i32_shape],
        i32_shape,
        true,
    );
    let args = 5i32.to_le_bytes();
    let ptr = rut_host_alloc_v1(args.len());
    unsafe { std::ptr::copy_nonoverlapping(args.as_ptr(), ptr, args.len()) };
    assert_eq!(
        rut_host_call_async_v1(rh, ptr as *const u8, args.len(), 7),
        0
    );
    assert_eq!(rut_host_free_v1(ptr, args.len()), 0);
    let mut out: *mut u8 = std::ptr::null_mut();
    assert_eq!(rut_host_poll_async_v1(7, &mut out), 1);
    let (hdr, payload) = block_bytes(out);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    assert_eq!(payload, 15i32.to_le_bytes());
    assert_eq!(rut_host_result_free_v1(out), 0);

    // pending row: poll returns 0; external resolve stores Done and wakes;
    // poll returns 1 with the resolved block.
    let rh_pending = row_hash_for(
        "async_pending",
        "net/index.rut",
        &[i32_shape],
        i32_shape,
        true,
    );
    let ptr = rut_host_alloc_v1(args.len());
    unsafe { std::ptr::copy_nonoverlapping(args.as_ptr(), ptr, args.len()) };
    assert_eq!(
        rut_host_call_async_v1(rh_pending, ptr as *const u8, args.len(), 8),
        0
    );
    assert_eq!(rut_host_free_v1(ptr, args.len()), 0);
    let mut out: *mut u8 = std::ptr::null_mut();
    assert_eq!(rut_host_poll_async_v1(8, &mut out), 0);
    wakes.lock().unwrap().clear();
    assert!(resolve_async(8, RowOutcome::Ok::<i32>(99)));
    assert_eq!(&wakes.lock().unwrap()[..], &[8u32]);
    let mut out: *mut u8 = std::ptr::null_mut();
    assert_eq!(rut_host_poll_async_v1(8, &mut out), 1);
    let (hdr, payload) = block_bytes(out);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    assert_eq!(payload, 99i32.to_le_bytes());
    assert_eq!(rut_host_result_free_v1(out), 0);

    // inline resolve from inside the handler (pre-registered fut id accepted)
    let rh_inline = row_hash_for(
        "async_resolve_inline",
        "net/index.rut",
        &[i32_shape],
        i32_shape,
        true,
    );
    let ptr = rut_host_alloc_v1(args.len());
    unsafe { std::ptr::copy_nonoverlapping(args.as_ptr(), ptr, args.len()) };
    assert_eq!(
        rut_host_call_async_v1(rh_inline, ptr as *const u8, args.len(), 9),
        0
    );
    assert_eq!(rut_host_free_v1(ptr, args.len()), 0);
    let mut out: *mut u8 = std::ptr::null_mut();
    assert_eq!(rut_host_poll_async_v1(9, &mut out), 1);
    let (hdr, payload) = block_bytes(out);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    assert_eq!(payload, 5i32.to_le_bytes());
    assert_eq!(rut_host_result_free_v1(out), 0);
    assert_eq!(rut_host_cancel_async_v1(999), 0);
    assert_eq!(rut_host_poll_async_v1(999, &mut out), -1);

    // opaque local mint + idempotent drop
    let rh_opaque = row_hash_for("store_new", "index.rut", &[], Shape::elem(TY_OPAQUE), false);
    let mut block: *mut u8 = std::ptr::null_mut();
    assert_eq!(
        rut_host_call_v1(rh_opaque, std::ptr::null(), 0, &mut block),
        0
    );
    let (hdr, payload) = block_bytes(block);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    let local = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
    assert!(local > 0);
    assert_eq!(rut_host_result_free_v1(block), 0);
    assert_eq!(rut_host_opaque_drop_v1(local), 0);
    assert_eq!(rut_host_opaque_drop_v1(local), 0);
    assert_eq!(rut_host_opaque_drop_v1(0), 0);
}

#[test]
fn capability_wrappers_and_fetch_packet_layouts() {
    use rut_provider::{console, fetch};
    console::log("hello");
    console::error("oops");
    assert_eq!(
        fetch::start("GET", "https://x", &[], &[]),
        fetch::FETCH_ERR_DENIED
    );
    assert_eq!(fetch::status(1), fetch::RutFetchStatus::Invalid.as_i32());
    assert_eq!(fetch::result_len(1), -1);
    let mut buf = [0u8; 8];
    assert_eq!(
        fetch::take(1, &mut buf),
        fetch::RutFetchTakeStatus::Invalid.as_i32()
    );
    fetch::cancel(1);

    let headers = vec![
        ("x-a".to_owned(), "1".to_owned()),
        ("x-b".to_owned(), "two".to_owned()),
    ];
    let packet = fetch::encode_headers(&headers);
    let (decoded, used) = fetch::decode_headers(&packet).unwrap();
    assert_eq!(decoded, headers);
    assert_eq!(used, packet.len());

    let mut response = Vec::new();
    response.extend_from_slice(&201u32.to_le_bytes());
    response.extend_from_slice(&fetch::encode_headers(&headers));
    response.extend_from_slice(&3u32.to_le_bytes());
    response.extend_from_slice(b"ok!");
    let resp = fetch::decode_response(&response).unwrap();
    assert_eq!(resp.status, 201);
    assert_eq!(resp.headers, headers);
    assert_eq!(resp.body, b"ok!");
    assert_eq!(fetch::poll_fetch(1), fetch::FetchPoll::Invalid);
}
