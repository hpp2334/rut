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
    async_row, opaque, provider, resolve_async, sync_row, AsyncPoll, Cursor, Opaque, RowOutcome,
    Trap, Wire,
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

fn zero_args() -> RowOutcome<i32> {
    RowOutcome::Ok(7)
}

#[allow(clippy::too_many_arguments)] // the 8-arg row macro arity limit is under test
fn eight_args(a: i32, b: i32, c: i32, d: i32, e: i32, f: i32, g: i32, h: i32) -> RowOutcome<i32> {
    RowOutcome::Ok(a + b + c + d + e + f + g + h)
}

fn opt_str(x: Option<String>) -> RowOutcome<Option<String>> {
    RowOutcome::Ok(x)
}

fn opt_i32(x: Option<i32>) -> RowOutcome<Option<i32>> {
    RowOutcome::Ok(x.map(|v| v * 2))
}

fn tuple_swap(value: (i32, String)) -> RowOutcome<(String, i32)> {
    RowOutcome::Ok((value.1, value.0))
}

fn one_tuple(value: (i32,)) -> RowOutcome<(i32,)> {
    RowOutcome::Ok((value.0 + 1,))
}

fn async_zero() -> RowOutcome<i32> {
    RowOutcome::Ok(9)
}

#[allow(clippy::too_many_arguments)] // the 8-arg row macro arity limit is under test
fn async_eight(a: i32, b: i32, c: i32, d: i32, e: i32, f: i32, g: i32, h: i32) -> RowOutcome<i32> {
    RowOutcome::Ok(a + b + c + d + e + f + g + h)
}

fn async_opt(x: Option<i32>) -> RowOutcome<Option<i32>> {
    RowOutcome::Ok(x.map(|v| v + 1))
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
        sync_row!(module = "index.rut", zero_args: () -> i32),
        sync_row!(module = "index.rut", eight_args: (i32, i32, i32, i32, i32, i32, i32, i32) -> i32),
        sync_row!(module = "index.rut", opt_str: (?str) -> ?str),
        sync_row!(module = "index.rut", opt_i32: (Option<i32>) -> Option<i32>),
        sync_row!(module = "index.rut", tuple_swap: ((i32, str)) -> (str, i32)),
        sync_row!(module = "index.rut", one_tuple: ((i32)) -> (i32)),
        async_row!(module = "net/index.rut", async_ready: (i32) -> i32),
        async_row!(module = "net/index.rut", async_pending: (i32) -> i32),
        async_row!(module = "net/index.rut", async_resolve_inline: (i32) -> i32),
        async_row!(module = "net/index.rut", async_zero: () -> i32),
        async_row!(module = "net/index.rut", async_eight: (i32, i32, i32, i32, i32, i32, i32, i32) -> i32),
        async_row!(module = "net/index.rut", async_opt: (Option<i32>) -> ?i32),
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

fn native_call(rh: u64, args: &[u8]) -> (ResultBlockHeader, Vec<u8>) {
    let (ptr, len) = if args.is_empty() {
        (std::ptr::null_mut::<u8>(), 0)
    } else {
        let ptr = rut_host_alloc_v1(args.len());
        assert!(!ptr.is_null());
        unsafe { std::ptr::copy_nonoverlapping(args.as_ptr(), ptr, args.len()) };
        (ptr, args.len())
    };
    let mut block: *mut u8 = std::ptr::null_mut();
    assert_eq!(rut_host_call_v1(rh, ptr as *const u8, len, &mut block), 0);
    if len > 0 {
        assert_eq!(rut_host_free_v1(ptr, len), 0);
    }
    let out = block_bytes(block);
    assert_eq!(rut_host_result_free_v1(block), 0);
    out
}

fn decode_payload<T: Wire>(payload: &[u8]) -> T {
    let mut cur = Cursor::new(payload);
    let value = T::decode(&mut cur).expect("decode row payload");
    cur.finish().expect("payload consumed");
    value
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
    let opt_str_shape = Shape::opt(str_shape);
    let opt_i32_shape = Shape::opt(i32_shape);
    let swap_shape = Shape::tuple(&[i32_shape, str_shape]);
    let swapped_shape = Shape::tuple(&[str_shape, i32_shape]);
    let one_shape = Shape::tuple(&[i32_shape]);
    let i32s = [i32_shape];
    let strs = [str_shape];
    let empty: [Shape; 0] = [];
    let eight_i32s = [i32_shape; 8];
    let opt_strs = [opt_str_shape];
    let opt_i32s = [opt_i32_shape];
    let swap_shapes = [swap_shape];
    let one_shapes = [one_shape];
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
            row_hash: row_hash_for("zero_args", "index.rut", &[], i32_shape, false),
            type_params: 0,
            params: &empty,
            ret: i32_shape,
            is_async: false,
        },
        DescriptorRow {
            row_hash: row_hash_for("eight_args", "index.rut", &eight_i32s, i32_shape, false),
            type_params: 0,
            params: &eight_i32s,
            ret: i32_shape,
            is_async: false,
        },
        DescriptorRow {
            row_hash: row_hash_for("opt_str", "index.rut", &opt_strs, opt_str_shape, false),
            type_params: 0,
            params: &opt_strs,
            ret: opt_str_shape,
            is_async: false,
        },
        DescriptorRow {
            row_hash: row_hash_for("opt_i32", "index.rut", &opt_i32s, opt_i32_shape, false),
            type_params: 0,
            params: &opt_i32s,
            ret: opt_i32_shape,
            is_async: false,
        },
        DescriptorRow {
            row_hash: row_hash_for(
                "tuple_swap",
                "index.rut",
                &swap_shapes,
                swapped_shape,
                false,
            ),
            type_params: 0,
            params: &swap_shapes,
            ret: swapped_shape,
            is_async: false,
        },
        DescriptorRow {
            row_hash: row_hash_for("one_tuple", "index.rut", &one_shapes, one_shape, false),
            type_params: 0,
            params: &one_shapes,
            ret: one_shape,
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
        DescriptorRow {
            row_hash: row_hash_for("async_zero", "net/index.rut", &[], i32_shape, true),
            type_params: 0,
            params: &empty,
            ret: i32_shape,
            is_async: true,
        },
        DescriptorRow {
            row_hash: row_hash_for("async_eight", "net/index.rut", &eight_i32s, i32_shape, true),
            type_params: 0,
            params: &eight_i32s,
            ret: i32_shape,
            is_async: true,
        },
        DescriptorRow {
            row_hash: row_hash_for("async_opt", "net/index.rut", &opt_i32s, opt_i32_shape, true),
            type_params: 0,
            params: &opt_i32s,
            ret: opt_i32_shape,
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
    assert_eq!(tp.kind(), TrapKind::Panic);
    assert_eq!(tp.message(), b"bad row");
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
    assert_eq!(tp.kind(), TrapKind::Panic);
    assert_eq!(rut_host_result_free_v1(block), 0);

    // direct SDK dispatch contains the panic on native as a Panic failure
    let direct = rut_provider::call_sync_entry(RUT_PROVIDER_ROWS, "abi_test", rh_panic, &args);
    let block = rut_provider::make_result_block(direct);
    let (hdr, payload) = block_bytes(block);
    assert_eq!(hdr.status, ProviderResultStatus::Failed as u32);
    let tp = TrapPacket::decode(&payload).expect("direct panic trap packet");
    assert_eq!(tp.kind(), TrapKind::Panic);
    assert_eq!(rut_provider::free_result_block(block), 0);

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
fn row_type_grammar_option_tuples_and_arity_zero_to_eight() {
    let wakes = Box::new(std::sync::Mutex::new(Vec::<u32>::new()));
    let api = rut_abi::provider::RutHostApiV1 {
        version: 1,
        userdata: (&*wakes as *const std::sync::Mutex<Vec<u32>>) as *mut std::os::raw::c_void,
        wake: test_wake,
    };
    assert_eq!(rut_host_init_v1(&api as *const _), 0);
    assert_eq!(rut_host_reset_v1(), 0);
    let i32_shape = Shape::elem(TY_I32);
    let str_shape = Shape::elem(TY_STR);
    let opt_str_shape = Shape::opt(str_shape);
    let opt_i32_shape = Shape::opt(i32_shape);
    let swap_shape = Shape::tuple(&[i32_shape, str_shape]);
    let swapped_shape = Shape::tuple(&[str_shape, i32_shape]);
    let one_shape = Shape::tuple(&[i32_shape]);

    // zero-argument sync row
    let rh = row_hash_for("zero_args", "index.rut", &[], i32_shape, false);
    let (hdr, payload) = native_call(rh, &[]);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    assert_eq!(decode_payload::<i32>(&payload), 7);

    // eight-argument sync row
    let rh = row_hash_for("eight_args", "index.rut", &[i32_shape; 8], i32_shape, false);
    let mut args = Vec::new();
    for v in 1..=8i32 {
        v.encode(&mut args);
    }
    let (hdr, payload) = native_call(rh, &args);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    assert_eq!(decode_payload::<i32>(&payload), 36);

    // `?str` param and return
    let rh = row_hash_for(
        "opt_str",
        "index.rut",
        &[opt_str_shape],
        opt_str_shape,
        false,
    );
    let mut args = Vec::new();
    Option::<String>::None.encode(&mut args);
    let (hdr, payload) = native_call(rh, &args);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    assert_eq!(decode_payload::<Option<String>>(&payload), None);
    let mut args = Vec::new();
    Some("hi".to_owned()).encode(&mut args);
    let (hdr, payload) = native_call(rh, &args);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    assert_eq!(
        decode_payload::<Option<String>>(&payload),
        Some("hi".to_owned())
    );

    // `Option<i32>` param and return
    let rh = row_hash_for(
        "opt_i32",
        "index.rut",
        &[opt_i32_shape],
        opt_i32_shape,
        false,
    );
    let mut args = Vec::new();
    Some(21i32).encode(&mut args);
    let (hdr, payload) = native_call(rh, &args);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    assert_eq!(decode_payload::<Option<i32>>(&payload), Some(42));
    let mut args = Vec::new();
    Option::<i32>::None.encode(&mut args);
    let (hdr, payload) = native_call(rh, &args);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    assert_eq!(decode_payload::<Option<i32>>(&payload), None);

    // tuple params/returns: 2-tuple and 1-tuple
    let rh = row_hash_for(
        "tuple_swap",
        "index.rut",
        &[swap_shape],
        swapped_shape,
        false,
    );
    let mut args = Vec::new();
    (5i32, "xy".to_owned()).encode(&mut args);
    let (hdr, payload) = native_call(rh, &args);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    assert_eq!(
        decode_payload::<(String, i32)>(&payload),
        ("xy".to_owned(), 5)
    );
    let rh = row_hash_for("one_tuple", "index.rut", &[one_shape], one_shape, false);
    let mut args = Vec::new();
    (4i32,).encode(&mut args);
    let (hdr, payload) = native_call(rh, &args);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    assert_eq!(decode_payload::<(i32,)>(&payload), (5,));

    // async 0 args, 8 args, and Option param/return
    let rh = row_hash_for("async_zero", "net/index.rut", &[], i32_shape, true);
    assert_eq!(rut_host_call_async_v1(rh, std::ptr::null(), 0, 70), 0);
    let mut out: *mut u8 = std::ptr::null_mut();
    assert_eq!(rut_host_poll_async_v1(70, &mut out), 1);
    let (hdr, payload) = block_bytes(out);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    assert_eq!(decode_payload::<i32>(&payload), 9);
    assert_eq!(rut_host_result_free_v1(out), 0);

    let rh = row_hash_for(
        "async_eight",
        "net/index.rut",
        &[i32_shape; 8],
        i32_shape,
        true,
    );
    let mut args = Vec::new();
    for v in 1..=8i32 {
        v.encode(&mut args);
    }
    let ptr = rut_host_alloc_v1(args.len());
    assert!(!ptr.is_null());
    unsafe { std::ptr::copy_nonoverlapping(args.as_ptr(), ptr, args.len()) };
    assert_eq!(
        rut_host_call_async_v1(rh, ptr as *const u8, args.len(), 71),
        0
    );
    assert_eq!(rut_host_free_v1(ptr, args.len()), 0);
    let mut out: *mut u8 = std::ptr::null_mut();
    assert_eq!(rut_host_poll_async_v1(71, &mut out), 1);
    let (hdr, payload) = block_bytes(out);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    assert_eq!(decode_payload::<i32>(&payload), 36);
    assert_eq!(rut_host_result_free_v1(out), 0);

    let rh = row_hash_for(
        "async_opt",
        "net/index.rut",
        &[opt_i32_shape],
        opt_i32_shape,
        true,
    );
    let mut args = Vec::new();
    Some(41i32).encode(&mut args);
    let ptr = rut_host_alloc_v1(args.len());
    assert!(!ptr.is_null());
    unsafe { std::ptr::copy_nonoverlapping(args.as_ptr(), ptr, args.len()) };
    assert_eq!(
        rut_host_call_async_v1(rh, ptr as *const u8, args.len(), 72),
        0
    );
    assert_eq!(rut_host_free_v1(ptr, args.len()), 0);
    let mut out: *mut u8 = std::ptr::null_mut();
    assert_eq!(rut_host_poll_async_v1(72, &mut out), 1);
    let (hdr, payload) = block_bytes(out);
    assert_eq!(hdr.status, ProviderResultStatus::Ok as u32);
    assert_eq!(decode_payload::<Option<i32>>(&payload), Some(42));
    assert_eq!(rut_host_result_free_v1(out), 0);
}

static DROP_HOOKS_ONCE: std::sync::Once = std::sync::Once::new();
static DROP_EVENTS_A: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());
static DROP_EVENTS_B: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

fn record_drop_a(local: u32) {
    DROP_EVENTS_A.lock().unwrap().push(local);
}

fn record_drop_b(local: u32) {
    DROP_EVENTS_B.lock().unwrap().push(local);
}

fn ensure_drop_hooks() {
    DROP_HOOKS_ONCE.call_once(|| {
        rut_provider::on_opaque_drop(record_drop_a);
        rut_provider::on_opaque_drop(record_drop_b);
    });
}

fn drop_count(local: u32) -> (usize, usize) {
    let a = DROP_EVENTS_A
        .lock()
        .unwrap()
        .iter()
        .filter(|&&v| v == local)
        .count();
    let b = DROP_EVENTS_B
        .lock()
        .unwrap()
        .iter()
        .filter(|&&v| v == local)
        .count();
    (a, b)
}

#[test]
fn opaque_drop_hooks_fire_once_for_live_ids_and_reset_release() {
    ensure_drop_hooks();
    let unknown = 0x7fff_ff01u32;
    assert_eq!(rut_host_opaque_drop_v1(0), 0);
    assert_eq!(rut_host_opaque_drop_v1(unknown), 0);
    assert_eq!(drop_count(unknown), (0, 0));
    assert_eq!(drop_count(0), (0, 0));

    let first = rut_provider::opaque().local();
    let second = rut_provider::opaque().local();
    assert!(first > 0 && second > 0 && first != second);

    assert_eq!(rut_host_opaque_drop_v1(first), 0);
    assert_eq!(drop_count(first), (1, 1));
    assert_eq!(rut_host_opaque_drop_v1(first), 0);
    assert_eq!(drop_count(first), (1, 1));

    assert_eq!(rut_host_reset_v1(), 0);
    assert_eq!(drop_count(second), (1, 1));
    assert_eq!(rut_host_opaque_drop_v1(second), 0);
    assert_eq!(drop_count(second), (1, 1));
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
