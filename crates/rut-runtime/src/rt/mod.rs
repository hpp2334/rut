//! The rut-runtime core: wasm32-only no_std implementation exporting the
//! complete runtime ABI pinned in `rut-abi::runtime`.

mod builtins;
mod cells;
mod faults;
mod float;
mod float_fmt;
mod futures;
mod heap;
mod hostfut;
mod map;
mod reflect;
mod size;
mod state;
mod support;
mod sys;

use rut_abi::packet::TrapKind;

#[panic_handler]
fn panic(_info: &core::panic::PanicInfo) -> ! {
    sys::fatal_trap_kind(TrapKind::Panic)
}

// ---- lifecycle / heap / fuel ----

#[no_mangle]
pub extern "C" fn rut_runtime_init(static_end: i32, heap_limit_bytes: i64) {
    if static_end < 0 {
        sys::fatal_trap_kind(TrapKind::Invalid);
    }
    state::init(static_end as u32, heap_limit_bytes);
}

#[no_mangle]
pub extern "C" fn rut_runtime_heap_used() -> i64 {
    heap::used() as i64
}

#[no_mangle]
pub extern "C" fn rut_runtime_heap_peak() -> i64 {
    heap::peak() as i64
}

#[no_mangle]
pub extern "C" fn rut_runtime_drain() {
    faults::drain();
}

// ---- faults / traps ----

#[no_mangle]
pub extern "C" fn rut_runtime_fault_pending() -> i32 {
    faults::fault_pending()
}

#[no_mangle]
pub extern "C" fn rut_runtime_fault_take() -> i32 {
    faults::fault_take()
}

#[no_mangle]
pub extern "C" fn rut_runtime_fault_raise(handle: i32) {
    faults::fault_raise(handle);
}

#[no_mangle]
pub extern "C" fn rut_runtime_fault_new(
    kind: i32,
    msg_ptr: i32,
    msg_len: i32,
    span_start: i32,
    span_end: i32,
    trace_meta: i32,
) -> i32 {
    faults::fault_new(
        kind,
        msg_ptr as u32,
        msg_len,
        span_start,
        span_end,
        trace_meta,
    )
}

#[no_mangle]
pub extern "C" fn rut_runtime_trap_len(handle: i32) -> i32 {
    faults::trap_len(handle)
}

#[no_mangle]
pub extern "C" fn rut_runtime_trap_read(handle: i32, dst: i32, len: i32) -> i32 {
    faults::trap_read(handle, dst, len)
}

#[no_mangle]
pub extern "C" fn rut_runtime_trap_free(handle: i32) {
    faults::trap_free(handle);
}

#[no_mangle]
pub extern "C" fn rut_runtime_terminal_trap(handle: i32) {
    faults::terminal_trap(handle);
}

#[no_mangle]
pub extern "C" fn rut_runtime_terminal_trap_take() -> i32 {
    faults::terminal_trap_take()
}

#[no_mangle]
pub extern "C" fn rut_runtime_terminal_trap_len() -> i32 {
    faults::terminal_trap_len()
}

#[no_mangle]
pub extern "C" fn rut_runtime_terminal_fault(kind: i32) {
    faults::terminal_fault(kind);
}

// ---- tasks / futures / clock ----

#[no_mangle]
pub extern "C" fn rut_runtime_ready() -> i32 {
    futures::ready()
}

#[no_mangle]
pub extern "C" fn rut_runtime_task_poll_fn(task: i32) -> i32 {
    futures::task_poll_fn(task)
}

#[no_mangle]
pub extern "C" fn rut_runtime_task_fut(task: i32) -> i32 {
    futures::task_fut(task)
}

#[no_mangle]
pub extern "C" fn rut_runtime_task_state_ptr(task: i32) -> i32 {
    futures::task_state_ptr(task)
}

#[no_mangle]
pub extern "C" fn rut_runtime_complete_poll(task: i32, status: i32) {
    futures::complete_poll(task, status);
}

#[no_mangle]
pub extern "C" fn rut_runtime_pending() -> i32 {
    futures::pending()
}

#[no_mangle]
pub extern "C" fn rut_runtime_next_deadline() -> i64 {
    futures::next_deadline()
}

#[no_mangle]
pub extern "C" fn rut_runtime_advance(now_ms: i64) -> i32 {
    futures::advance(now_ms)
}

#[no_mangle]
pub extern "C" fn rut_runtime_cancel_all() -> i32 {
    futures::cancel_all()
}

#[no_mangle]
pub extern "C" fn rut_runtime_cancel_task(task: i32) -> i32 {
    futures::cancel_task(task)
}

#[no_mangle]
pub extern "C" fn rut_runtime_future_cancelled(fut: i32) -> i32 {
    futures::future_cancelled(fut)
}

// ---- temp / packet / trace / opaque ----

#[no_mangle]
pub extern "C" fn rut_runtime_temp_alloc(len: i32) -> i32 {
    if len <= 0 {
        return 0;
    }
    heap::alloc_raw(len as u32, heap::AllocKind::Temp)
}

#[no_mangle]
pub extern "C" fn rut_runtime_temp_free(ptr: i32) -> i32 {
    heap::temp_free(ptr)
}

#[no_mangle]
pub extern "C" fn rut_runtime_packet_alloc(len: i32) -> i32 {
    if len <= 0 {
        return 0;
    }
    heap::alloc_raw(len as u32, heap::AllocKind::Packet)
}

#[no_mangle]
pub extern "C" fn rut_runtime_packet_free(ptr: i32) -> i32 {
    heap::packet_free(ptr)
}

#[no_mangle]
pub extern "C" fn rut_runtime_trace_push(fn_id: i32) {
    sys::trace_push(fn_id.max(0) as u32);
}

#[no_mangle]
pub extern "C" fn rut_runtime_trace_site(call_site_id: i32) {
    sys::trace_site(call_site_id.max(0) as u32);
}

#[no_mangle]
pub extern "C" fn rut_runtime_trace_pop() {
    sys::trace_pop();
}

#[no_mangle]
pub extern "C" fn rut_runtime_site_set(span_start: i32, span_end: i32, trace_meta: i32) {
    faults::site_set(span_start, span_end, trace_meta);
}

#[no_mangle]
pub extern "C" fn rut_runtime_opaque_retain(handle: i32) -> i32 {
    sys::opaque_retain_hook(handle)
}

#[no_mangle]
pub extern "C" fn rut_runtime_opaque_drop(handle: i32) -> i32 {
    sys::opaque_drop_hook(handle)
}

// ---- host future / result delivery ----

#[no_mangle]
pub extern "C" fn rut_runtime_host_buffer(len: i32) -> i32 {
    hostfut::host_buffer(len)
}

#[no_mangle]
pub extern "C" fn rut_runtime_host_future_settle(
    host_handle: i32,
    packet_ptr: i32,
    packet_len: i32,
) -> i32 {
    hostfut::host_future_settle(host_handle, packet_ptr, packet_len)
}

#[no_mangle]
pub extern "C" fn rut_runtime_future_from_host(host_handle: i32, desc: i32) -> i32 {
    hostfut::future_from_host(host_handle, desc as u32)
}

#[no_mangle]
pub extern "C" fn rut_runtime_adopt_host_result(token: i32, desc: i32) -> i64 {
    hostfut::adopt_host_result(token, desc as u32)
}

// ---- future intrinsics ----

#[no_mangle]
pub extern "C" fn rut_runtime_state_alloc(desc: i32) -> i32 {
    futures::state_alloc(desc as u32)
}

#[no_mangle]
pub extern "C" fn rut_runtime_future_mint(poll_fn: i32, release_fn: i32, state_ptr: i32) -> i32 {
    futures::future_mint(poll_fn, release_fn, state_ptr)
}

#[no_mangle]
pub extern "C" fn rut_runtime_future_retain(fut: i32) -> i32 {
    cells::retain(fut)
}

#[no_mangle]
pub extern "C" fn rut_runtime_future_release(fut: i32) {
    cells::release(fut);
}

#[no_mangle]
pub extern "C" fn rut_runtime_future_await(child: i32) -> i32 {
    futures::future_await(child)
}

#[no_mangle]
pub extern "C" fn rut_runtime_future_take(fut: i32, desc: i32) -> i64 {
    futures::future_take(fut, desc as u32) as i64
}

#[no_mangle]
pub extern "C" fn rut_runtime_future_raise(fut: i32) -> i32 {
    futures::future_raise(fut)
}

#[no_mangle]
pub extern "C" fn rut_runtime_future_resolve(fut: i32, bits: i64, desc: i32) {
    futures::future_resolve(fut, bits as u64, desc as u32);
}

#[no_mangle]
pub extern "C" fn rut_runtime_future_reject(fut: i32, trap: i32, desc: i32) {
    futures::future_reject(fut, trap, desc as u32);
}

#[no_mangle]
pub extern "C" fn rut_runtime_future_cancel(fut: i32) {
    futures::future_cancel(fut);
}

#[no_mangle]
pub extern "C" fn rut_runtime_release_state(release_fn: i32, state_ptr: i32) {
    futures::release_state(release_fn, state_ptr);
}

// ---- value accessors ----

#[no_mangle]
pub extern "C" fn rut_runtime_str_ptr(handle: i32) -> i32 {
    cells::str_ptr(handle)
}

#[no_mangle]
pub extern "C" fn rut_runtime_str_byte_len(handle: i32) -> i32 {
    cells::str_byte_len(handle)
}

#[no_mangle]
pub extern "C" fn rut_runtime_bytes_ptr(handle: i32) -> i32 {
    cells::bytes_ptr(handle)
}

#[no_mangle]
pub extern "C" fn rut_runtime_bytes_len(handle: i32) -> i32 {
    cells::bytes_len(handle)
}

#[no_mangle]
pub extern "C" fn rut_runtime_opt_tag(handle: i32) -> i32 {
    cells::opt_tag(handle)
}

#[no_mangle]
pub extern "C" fn rut_runtime_field_get(handle: i32, idx: i32) -> i64 {
    cells::field_get(handle, idx)
}

#[no_mangle]
pub extern "C" fn rut_runtime_opaque_handle(handle: i32) -> i32 {
    cells::opaque_handle(handle)
}

// ---- value/heap/Nat rows ----

#[no_mangle]
pub extern "C" fn rut_runtime_value_retain(handle: i32) -> i32 {
    cells::retain(handle)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_release(handle: i32) {
    cells::release(handle);
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_clone(bits: i64, desc: i32) -> i64 {
    cells::clone_bits(bits as u64, desc as u32) as i64
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_move(src: i32, dst: i32, desc: i32) {
    cells::value_move(src as u32, dst as u32, desc as u32);
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_equal(a: i64, b: i64, desc: i32) -> i32 {
    cells::value_equal(a as u64, b as u64, desc as u32)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_hash(bits: i64, desc: i32) -> i64 {
    cells::value_hash(bits as u64, desc as u32) as i64
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_new(desc: i32) -> i32 {
    cells::value_new(desc as u32)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_new_tuple(desc: i32, count: i32) -> i32 {
    cells::value_new_tuple(desc as u32, count)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_new_enum(desc: i32, member: i32) -> i32 {
    cells::value_new_enum(desc as u32, member)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_enum_member(handle: i32) -> i32 {
    cells::value_enum_member(handle)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_new_opt(desc: i32, bits: i64) -> i32 {
    cells::value_new_opt(desc as u32, bits as u64)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_opt_tag(handle: i32) -> i32 {
    cells::opt_tag(handle)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_opt_inner(handle: i32) -> i64 {
    cells::opt_inner(handle) as i64
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_field_count(handle: i32) -> i32 {
    cells::value_field_count(handle)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_field_get(handle: i32, idx: i32) -> i64 {
    cells::field_get(handle, idx)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_field_set(handle: i32, idx: i32, bits: i64, desc: i32) -> i32 {
    cells::value_field_set(handle, idx, bits as u64, desc as u32)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_new_str(ptr: i32, len: i32) -> i32 {
    cells::value_new_str(ptr as u32, len)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_str_len(handle: i32) -> i32 {
    cells::value_str_len(handle)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_str_byte_len(handle: i32) -> i32 {
    cells::str_byte_len(handle)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_str_ptr(handle: i32) -> i32 {
    cells::str_ptr(handle)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_str_code_at(handle: i32, idx: i32) -> i32 {
    cells::value_str_code_at(handle, idx)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_str_slice(handle: i32, from: i32, to: i32) -> i32 {
    cells::value_str_slice(handle, from, to)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_str_starts_with(s: i32, head: i32) -> i32 {
    cells::value_str_starts_with(s, head)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_str_from_code(code: i32) -> i32 {
    cells::value_str_from_code(code)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_str_join(arr: i32) -> i32 {
    cells::value_str_join(arr)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_str_concat(
    dst_hint: i32,
    parts_ptr: i32,
    parts_len: i32,
) -> i32 {
    cells::value_str_concat(dst_hint, parts_ptr as u32, parts_len)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_to_str(bits: i64, desc: i32) -> i32 {
    cells::value_to_str(bits as u64, desc as u32)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_new_bytes(ptr: i32, len: i32) -> i32 {
    cells::value_new_bytes(ptr as u32, len)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_bytes_len(handle: i32) -> i32 {
    cells::bytes_len(handle)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_bytes_ptr(handle: i32) -> i32 {
    cells::bytes_ptr(handle)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_bytes_zeroed(n: i32) -> i32 {
    cells::value_bytes_zeroed(n)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_bytes_slice(handle: i32, from: i32, to: i32) -> i32 {
    cells::value_bytes_slice(handle, from, to)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_bytes_concat(a: i32, b: i32) -> i32 {
    cells::value_bytes_concat(a, b)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_bytes_decode_utf8_lossy(b: i32) -> i32 {
    cells::value_bytes_decode_utf8_lossy(b)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_new_array(desc: i32, cap: i32) -> i32 {
    cells::value_new_array(desc as u32, cap)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_array_len(handle: i32) -> i32 {
    cells::value_array_len(handle)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_array_push(handle: i32, bits: i64) -> i32 {
    cells::value_array_push(handle, bits as u64)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_array_pop(handle: i32) -> i64 {
    cells::value_array_pop(handle) as i64
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_array_get(handle: i32, idx: i32) -> i64 {
    cells::value_array_get(handle, idx) as i64
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_array_set(handle: i32, idx: i32, bits: i64) {
    cells::value_array_set(handle, idx, bits as u64);
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_array_slice(handle: i32, from: i32, to: i32) -> i32 {
    cells::value_array_slice(handle, from, to)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_map_new(desc: i32, cap: i32) -> i32 {
    cells::value_map_new(desc as u32, cap)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_map_put(map: i32, key: i64, val: i64) -> i32 {
    cells::value_map_put(map, key as u64, val as u64)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_map_get(map: i32, key: i64, out_ptr: i32) -> i32 {
    cells::value_map_get(map, key as u64, out_ptr as u32)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_map_has(map: i32, key: i64) -> i32 {
    cells::value_map_has(map, key as u64)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_map_remove(map: i32, key: i64) -> i32 {
    cells::value_map_remove(map, key as u64)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_map_len(map: i32) -> i32 {
    cells::value_map_len(map)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_opaque_box(bits: i64, desc: i32) -> i32 {
    cells::value_opaque_box(bits as u64, desc as u32)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_opaque_downcast(handle: i32, desc: i32) -> i32 {
    cells::value_opaque_downcast(handle, desc as u32)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_opaque_unbox(handle: i32, desc: i32) -> i64 {
    cells::value_opaque_unbox(handle, desc as u32) as i64
}

#[no_mangle]
pub extern "C" fn rut_runtime_check_length(op: i32, n: i32) -> i32 {
    size::check_length(op, n)
}

#[no_mangle]
pub extern "C" fn rut_runtime_value_opaque_new_provider(handle: i32, ty: i32) -> i32 {
    cells::value_opaque_new_provider(handle, ty as u32)
}

// ---- stacktrace / weak / codec builtins ----

#[no_mangle]
pub extern "C" fn rut_runtime_stack_trace_capture() -> i32 {
    builtins::stack_trace_capture()
}

#[no_mangle]
pub extern "C" fn rut_runtime_stack_trace_len(handle: i32) -> i32 {
    builtins::stack_trace_len(handle)
}

#[no_mangle]
pub extern "C" fn rut_runtime_stack_trace_name(handle: i32, i: i32) -> i32 {
    builtins::stack_trace_name(handle, i)
}

#[no_mangle]
pub extern "C" fn rut_runtime_stack_trace_line(handle: i32, i: i32) -> i32 {
    builtins::stack_trace_line(handle, i)
}

#[no_mangle]
pub extern "C" fn rut_runtime_stack_trace_col(handle: i32, i: i32) -> i32 {
    builtins::stack_trace_col(handle, i)
}

#[no_mangle]
pub extern "C" fn rut_runtime_stack_trace_render(handle: i32) -> i32 {
    builtins::stack_trace_render(handle)
}

#[no_mangle]
pub extern "C" fn rut_runtime_weak_new(value: i32, desc: i32) -> i32 {
    builtins::weak_new(value, desc as u32)
}

#[no_mangle]
pub extern "C" fn rut_runtime_weak_upgrade(weak: i32) -> i32 {
    builtins::weak_upgrade(weak)
}

#[no_mangle]
pub extern "C" fn rut_runtime_weak_downgrade(value: i32, desc: i32) -> i32 {
    builtins::weak_downgrade(value, desc as u32)
}

#[no_mangle]
pub extern "C" fn rut_runtime_weak_clear(weak: i32) {
    builtins::weak_clear(weak);
}

#[no_mangle]
pub extern "C" fn rut_runtime_codec_encode_utf8(s: i32) -> i32 {
    builtins::codec_encode_utf8(s)
}

#[no_mangle]
pub extern "C" fn rut_runtime_codec_decode_utf8(b: i32) -> i64 {
    builtins::codec_decode_utf8(b)
}

#[no_mangle]
pub extern "C" fn rut_runtime_codec_decode_utf8_lossy(b: i32) -> i32 {
    builtins::codec_decode_utf8_lossy(b)
}

#[no_mangle]
pub extern "C" fn rut_runtime_codec_hex_encode(b: i32) -> i32 {
    builtins::codec_hex_encode(b)
}

#[no_mangle]
pub extern "C" fn rut_runtime_codec_hex_decode(b: i32) -> i32 {
    builtins::codec_hex_decode(b)
}

#[no_mangle]
pub extern "C" fn rut_runtime_codec_base64_encode(b: i32) -> i32 {
    builtins::codec_base64_encode(b)
}

#[no_mangle]
pub extern "C" fn rut_runtime_codec_base64_decode(b: i32) -> i32 {
    builtins::codec_base64_decode(b)
}

// ---- reflect builtins ----

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_value_ty(h: i32) -> i32 {
    reflect::value_ty(h) as i32
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_value_kind(h: i32) -> i32 {
    reflect::value_kind(h)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_value_field(h: i32, i: i32) -> i32 {
    reflect::value_field(h, i)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_value_set_field(h: i32, i: i32, x: i32) -> i32 {
    reflect::value_set_field(h, i, x)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_value_is_nil(h: i32) -> i32 {
    reflect::value_is_nil(h)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_value_unwrap(h: i32) -> i32 {
    reflect::value_unwrap(h)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_value_enum_member(h: i32) -> i32 {
    reflect::value_enum_member(h)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_value_len(h: i32) -> i32 {
    reflect::value_len(h)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_value_at(h: i32, i: i32) -> i32 {
    reflect::value_at(h, i)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_value_entries(h: i32) -> i32 {
    reflect::value_entries(h)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_value_get(h: i32, want: i32) -> i32 {
    reflect::value_get(h, want as u32)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_build(t: i32, fields: i32) -> i32 {
    reflect::reflect_build(t as u32, fields)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_array(t: i32, elems: i32) -> i32 {
    reflect::reflect_array(t as u32, elems)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_map(t: i32, pairs: i32) -> i32 {
    reflect::reflect_map(t as u32, pairs)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_enum_member(t: i32, i: i32) -> i32 {
    reflect::reflect_enum_member(t as u32, i)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_opt(t: i32, has: i32, inner: i32) -> i32 {
    reflect::reflect_opt(t as u32, has, inner)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_type_kind(t: i32) -> i32 {
    reflect::reflect_type_kind(t as u32)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_type_name(t: i32) -> i32 {
    reflect::reflect_type_name(t as u32)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_type_field_count(t: i32) -> i32 {
    reflect::reflect_type_field_count(t as u32)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_type_field_name(t: i32, i: i32) -> i32 {
    reflect::reflect_type_field_name(t as u32, i)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_type_field_type(t: i32, i: i32) -> i32 {
    reflect::reflect_type_field_type(t as u32, i)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_type_field_visible(t: i32, i: i32) -> i32 {
    reflect::reflect_type_field_visible(t as u32, i)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_type_member_count(t: i32) -> i32 {
    reflect::reflect_type_member_count(t as u32)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_type_member_name(t: i32, i: i32) -> i32 {
    reflect::reflect_type_member_name(t as u32, i)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_type_elem(t: i32) -> i32 {
    reflect::reflect_type_elem(t as u32)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_type_key_type(t: i32) -> i32 {
    reflect::reflect_type_key_type(t as u32)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_type_val_type(t: i32) -> i32 {
    reflect::reflect_type_val_type(t as u32)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_dispatch(t: i32, iface: i32, m: i32, args: i32) -> i32 {
    reflect::reflect_dispatch(t as u32, iface as u32, m, args)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_type_of(desc: i32) -> i32 {
    reflect::reflect_type_of(desc)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_is_same_type(a: i32, b: i32) -> i32 {
    reflect::reflect_is_same_type(a, b)
}

// ---- reflect packet codec ----

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_packet_new() -> i32 {
    reflect::packet_new()
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_packet_push(enc: i32, desc: i32, bits: i64) {
    reflect::packet_push(enc, desc, bits);
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_packet_finish(enc: i32) -> i32 {
    reflect::packet_finish(enc)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_packet_len(ptr: i32) -> i32 {
    reflect::packet_len(ptr)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_packet_decode_new(ptr: i32, len: i32) -> i32 {
    hostfut::packet_decode_new(ptr, len)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_packet_take(cur: i32, desc: i32) -> i64 {
    hostfut::packet_take(cur, desc)
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_packet_decode_end(cur: i32) {
    hostfut::packet_decode_end(cur);
}

#[no_mangle]
pub extern "C" fn rut_runtime_reflect_packet_failed(trap: i32) -> i32 {
    hostfut::packet_failed(trap)
}

// ---- launchers ----

#[no_mangle]
pub extern "C" fn rut_runtime_launch(fut: i32) -> i32 {
    futures::launch(fut)
}

#[no_mangle]
pub extern "C" fn rut_runtime_abort(fut: i32) -> i32 {
    futures::abort(fut)
}

#[no_mangle]
pub extern "C" fn rut_runtime_sleep(ms: i64) -> i32 {
    futures::sleep(ms)
}

#[no_mangle]
pub extern "C" fn rut_runtime_race2(a: i32, b: i32) -> i32 {
    futures::race2(a, b)
}

#[no_mangle]
pub extern "C" fn rut_runtime_race_all(futs: i32) -> i32 {
    futures::race_all(futs)
}

#[no_mangle]
pub extern "C" fn rut_runtime_completer() -> i32 {
    futures::completer()
}

#[no_mangle]
pub extern "C" fn rut_runtime_resolve(fut: i32, value_bits: i64, desc: i32) -> i32 {
    futures::resolve(fut, value_bits as u64, desc as u32)
}
