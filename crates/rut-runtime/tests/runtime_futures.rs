mod common;

use std::sync::{Arc, Mutex};

use common::{Harness, StaticBuilder};
use rut_abi::packet::*;
use rut_abi::shape::{TY_I32, TY_STR};
use rut_abi::static_data::*;

fn descs() -> StaticBuilder {
    let mut b = StaticBuilder::new();
    b.add_record("State", &[("n", 7)]); // id 30
    b
}

#[test]
fn guest_task_poll_flow_and_inline_child_priority() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);
    let state = h
        .call::<(i32,), i32>("rut_runtime_state_alloc", (30,))
        .unwrap();
    assert!(state > 0);
    let fut = h
        .call::<(i32, i32, i32), i32>("rut_runtime_future_mint", (5, 0, state))
        .unwrap();
    assert!(fut > 0);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (fut,))
            .unwrap(),
        0
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_launch", (fut,)).unwrap(),
        0
    );
    assert_eq!(h.call::<(), i32>("rut_runtime_pending", ()).unwrap(), 1);
    let task = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert!(task > 0);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_task_poll_fn", (task,))
            .unwrap(),
        5
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_task_fut", (task,))
            .unwrap(),
        fut
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_task_state_ptr", (task,))
            .unwrap(),
        state
    );
    // simulate poll: resolve then complete Done
    h.call::<(i32, i64, i32), ()>("rut_runtime_future_resolve", (fut, 77, 7))
        .unwrap();
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (task, 1))
        .unwrap();
    assert_eq!(h.call::<(), i32>("rut_runtime_pending", ()).unwrap(), 0);
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_future_take", (fut, 7))
            .unwrap(),
        77
    );
    h.call::<(i32,), ()>("rut_runtime_future_release", (fut,))
        .unwrap();
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();

    // cold launched task cancelled before first drive via cancel_all
    let state2 = h
        .call::<(i32,), i32>("rut_runtime_state_alloc", (30,))
        .unwrap();
    let fut2 = h
        .call::<(i32, i32, i32), i32>("rut_runtime_future_mint", (5, 0, state2))
        .unwrap();
    h.call::<(i32,), i32>("rut_runtime_launch", (fut2,))
        .unwrap();
    assert_eq!(h.call::<(), i32>("rut_runtime_pending", ()).unwrap(), 1);
    assert_eq!(h.call::<(), i32>("rut_runtime_cancel_all", ()).unwrap(), 1);
    assert_eq!(h.call::<(), i32>("rut_runtime_pending", ()).unwrap(), 0);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (fut2,))
            .unwrap(),
        1
    );
    h.call::<(i32,), ()>("rut_runtime_future_release", (fut2,))
        .unwrap();

    // parent awaits timer: waiter wakes on advance; re-await reads READY
    let pstate = h
        .call::<(i32,), i32>("rut_runtime_state_alloc", (30,))
        .unwrap();
    let pfut = h
        .call::<(i32, i32, i32), i32>("rut_runtime_future_mint", (9, 0, pstate))
        .unwrap();
    h.call::<(i32,), i32>("rut_runtime_launch", (pfut,))
        .unwrap();
    let ptask = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    let sleep = h.call::<(i64,), i32>("rut_runtime_sleep", (10,)).unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (sleep,))
            .unwrap(),
        1
    );
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ptask, 0))
        .unwrap();
    assert_eq!(h.call::<(), i32>("rut_runtime_pending", ()).unwrap(), 1);
    assert_eq!(
        h.call::<(), i64>("rut_runtime_next_deadline", ()).unwrap(),
        10
    );
    assert_eq!(
        h.call::<(i64,), i32>("rut_runtime_advance", (10,)).unwrap(),
        1
    );
    let ptask2 = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(ptask2, ptask);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (sleep,))
            .unwrap(),
        0
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_future_take", (sleep, 0))
            .unwrap(),
        0
    );
    h.call::<(i32, i64, i32), ()>("rut_runtime_future_resolve", (pfut, 55, 7))
        .unwrap();
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ptask2, 1))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_future_take", (pfut, 7))
            .unwrap(),
        55
    );
    h.call::<(i32,), ()>("rut_runtime_future_release", (pfut,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (sleep,))
        .unwrap();

    // inline cold child runs before unrelated fifo task
    let pstate = h
        .call::<(i32,), i32>("rut_runtime_state_alloc", (30,))
        .unwrap();
    let pfut = h
        .call::<(i32, i32, i32), i32>("rut_runtime_future_mint", (9, 0, pstate))
        .unwrap();
    let cstate = h
        .call::<(i32,), i32>("rut_runtime_state_alloc", (30,))
        .unwrap();
    let cfut = h
        .call::<(i32, i32, i32), i32>("rut_runtime_future_mint", (6, 0, cstate))
        .unwrap();
    let ustate = h
        .call::<(i32,), i32>("rut_runtime_state_alloc", (30,))
        .unwrap();
    let ufut = h
        .call::<(i32, i32, i32), i32>("rut_runtime_future_mint", (7, 0, ustate))
        .unwrap();
    h.call::<(i32,), i32>("rut_runtime_launch", (pfut,))
        .unwrap();
    h.call::<(i32,), i32>("rut_runtime_launch", (ufut,))
        .unwrap();
    assert_eq!(h.call::<(), i32>("rut_runtime_pending", ()).unwrap(), 2);
    let ptask = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_task_fut", (ptask,))
            .unwrap(),
        pfut
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (cfut,))
            .unwrap(),
        4
    );
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ptask, 0))
        .unwrap();
    // cold child priority task comes before unrelated ufut task
    let ctask = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_task_fut", (ctask,))
            .unwrap(),
        cfut
    );
    h.call::<(i32, i64, i32), ()>("rut_runtime_future_resolve", (cfut, 8, 7))
        .unwrap();
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ctask, 1))
        .unwrap();
    // woken parent waiter precedes unrelated task too
    let ptask2 = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(ptask2, ptask);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (cfut,))
            .unwrap(),
        0
    );
    h.call::<(i32, i64, i32), ()>("rut_runtime_future_resolve", (pfut, 9, 7))
        .unwrap();
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ptask2, 1))
        .unwrap();
    let utask = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_task_fut", (utask,))
            .unwrap(),
        ufut
    );
    h.call::<(i32, i64, i32), ()>("rut_runtime_future_resolve", (ufut, 10, 7))
        .unwrap();
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (utask, 1))
        .unwrap();
    assert_eq!(h.call::<(), i32>("rut_runtime_pending", ()).unwrap(), 0);
    for f in [pfut, cfut, ufut] {
        h.call::<(i32,), ()>("rut_runtime_future_release", (f,))
            .unwrap();
    }
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
}

#[test]
fn queued_disposal_runs_lifo_and_fields_release() {
    let mut b = StaticBuilder::new();
    let ptr_ty = b.add_array("ArrI32", 7);
    let rec = b.add_record_with(
        "DropMe",
        &[("x", 7, field_flag::PUBLIC)],
        type_flag::DISPOSAL,
        1, // guest table slot 1 is the disposal thunk
        0,
    );
    let sd = b.build();
    let mut h = Harness::new(&sd, None);
    let order = Arc::new(Mutex::new(Vec::<i32>::new()));
    let order2 = order.clone();
    h.set_table_fn1(1, move |arg| {
        order2.lock().unwrap().push(arg);
    });
    let arr = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_array", (ptr_ty as i32, 0))
        .unwrap();
    let r1 = h
        .call::<(i32,), i32>("rut_runtime_value_new", (rec as i32,))
        .unwrap();
    let r2 = h
        .call::<(i32,), i32>("rut_runtime_value_new", (rec as i32,))
        .unwrap();
    // reference field retains its child ownership
    h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (r1, 0, arr as i64, 0))
        .unwrap();
    let used_before = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    h.call::<(i32,), ()>("rut_runtime_value_release", (r1,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_value_release", (r2,))
        .unwrap();
    // cells are pinned/queued until drain
    assert!(order.lock().unwrap().is_empty());
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
    let seen = order.lock().unwrap().clone();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0], r2, "drain is LIFO");
    assert_eq!(seen[1], r1);
    let used_after = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    assert!(used_after < used_before);
}

fn ok_packet_i32(v: i32) -> Vec<u8> {
    let hdr = PacketHeader::new(RutPacketStatus::Ok, 4, 0);
    let mut b = vec![0u8; PACKET_HEADER_BYTES + 4];
    hdr.encode(&mut b).unwrap();
    b[PACKET_HEADER_BYTES..].copy_from_slice(&v.to_le_bytes());
    b
}

fn failed_packet() -> Vec<u8> {
    let mut tbuf = vec![0u8; MAX_ENCODED_TRAP_PACKET_BYTES];
    let site = Some(TrapSiteRef {
        module: b"",
        span_start: 1,
        span_end: 2,
        line: 0,
        col: 0,
    });
    let frames = [TrapFrameRef {
        module: b"",
        line: 3,
        col: 4,
    }];
    let (n, _) = encode_trap_packet(
        TrapKind::Invalid as u32,
        site,
        b"bad",
        &frames,
        false,
        &mut tbuf,
    )
    .unwrap();
    let tbuf = &tbuf[..n];
    let hdr = PacketHeader::new(RutPacketStatus::Failed, tbuf.len() as u32, 0);
    let mut b = vec![0u8; PACKET_HEADER_BYTES + tbuf.len()];
    hdr.encode(&mut b).unwrap();
    b[PACKET_HEADER_BYTES..].copy_from_slice(tbuf);
    b
}

#[test]
fn host_future_immediate_and_running_settle() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);

    // immediate DONE
    let pkt = ok_packet_i32(77);
    {
        let mut g = h.hooks();
        g.host_future_status = 1;
        g.host_future_len = pkt.len() as i64;
        g.host_future_packet = pkt.clone();
    }
    let f = h
        .call::<(i32, i32), i32>("rut_runtime_future_from_host", (9, 7))
        .unwrap();
    assert!(f > 0);
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_future_take", (f, 7))
            .unwrap(),
        77
    );
    assert!(h.hooks().host_future_release.contains(&9));
    h.call::<(i32,), ()>("rut_runtime_future_release", (f,))
        .unwrap();

    // immediate FAILED -> FutureRaise trap
    let fp = failed_packet();
    {
        let mut g = h.hooks();
        g.host_future_status = 2;
        g.host_future_len = fp.len() as i64;
        g.host_future_packet = fp.clone();
    }
    let f = h
        .call::<(i32, i32), i32>("rut_runtime_future_from_host", (11, 7))
        .unwrap();
    assert!(f > 0);
    let tr = h
        .call::<(i32,), i32>("rut_runtime_future_raise", (f,))
        .unwrap();
    assert!(tr > 0);
    let l = h
        .call::<(i32,), i32>("rut_runtime_trap_len", (tr,))
        .unwrap();
    let d = h
        .call::<(i32,), i32>("rut_runtime_temp_alloc", (1024,))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32, i32), i32>("rut_runtime_trap_read", (tr, d, 1024))
            .unwrap(),
        0
    );
    let bytes = h.read_bytes(d as u32, l as usize);
    let tp = TrapPacket::decode(&bytes).unwrap();
    assert_eq!(tp.kind(), TrapKind::Invalid);
    assert_eq!(tp.message(), b"bad");
    h.call::<(i32,), ()>("rut_runtime_trap_free", (tr,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (f,))
        .unwrap();

    // RUNNING then engine settle with staged packet in host_buffer
    {
        let mut g = h.hooks();
        g.host_future_status = 0;
        g.host_future_len = -1;
        g.host_future_packet = Vec::new();
    }
    let f = h
        .call::<(i32, i32), i32>("rut_runtime_future_from_host", (12, 7))
        .unwrap();
    assert!(f > 0);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (f,))
            .unwrap(),
        0
    );
    let ok = ok_packet_i32(88);
    let ptr = h
        .call::<(i32,), i32>("rut_runtime_host_buffer", (ok.len() as i32,))
        .unwrap();
    assert!(ptr > 0);
    h.write_bytes(ptr as u32, &ok);
    assert_eq!(
        h.call::<(i32, i32, i32), i32>(
            "rut_runtime_host_future_settle",
            (12, ptr, ok.len() as i32)
        )
        .unwrap(),
        0
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_future_take", (f, 7))
            .unwrap(),
        88
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_temp_free", (ptr,))
            .unwrap(),
        -1
    );
    // late settle is ignored
    let ptr = h
        .call::<(i32,), i32>("rut_runtime_host_buffer", (ok.len() as i32,))
        .unwrap();
    h.write_bytes(ptr as u32, &ok);
    assert_eq!(
        h.call::<(i32, i32, i32), i32>(
            "rut_runtime_host_future_settle",
            (12, ptr, ok.len() as i32)
        )
        .unwrap(),
        0
    );
    // malformed packet -> -2 and temp freed
    let ptr = h
        .call::<(i32,), i32>("rut_runtime_host_buffer", (24,))
        .unwrap();
    h.write_bytes(ptr as u32, &[0u8; 24]);
    assert_eq!(
        h.call::<(i32, i32, i32), i32>("rut_runtime_host_future_settle", (12, ptr, 24))
            .unwrap(),
        -2
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_temp_free", (ptr,))
            .unwrap(),
        -1
    );
    h.call::<(i32,), ()>("rut_runtime_future_release", (f,))
        .unwrap();
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();

    // drop of a running host future calls cancel + release
    let hf = h
        .call::<(i32, i32), i32>("rut_runtime_future_from_host", (13, 7))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (hf,))
        .unwrap();
    let g = h.hooks();
    assert!(g.host_future_cancel.contains(&13));
    assert!(g.host_future_release.contains(&13));
}

#[test]
fn host_result_adoption_and_fault_propagation() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);
    let pkt = ok_packet_i32(123);
    {
        let mut g = h.hooks();
        g.host_result_status = 0;
        g.host_result_len = pkt.len() as i64;
        g.host_result_read_ret = 0;
        g.host_result_packet = pkt;
    }
    let v = h
        .call::<(i32, i32), i64>("rut_runtime_adopt_host_result", (3, 7))
        .unwrap();
    assert_eq!(v, 123);
    assert!(h.hooks().host_result_release.contains(&3));
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        0
    );

    let fp = failed_packet();
    {
        let mut g = h.hooks();
        g.host_result_status = 1;
        g.host_result_len = fp.len() as i64;
        g.host_result_read_ret = 0;
        g.host_result_packet = fp;
    }
    let v = h
        .call::<(i32, i32), i64>("rut_runtime_adopt_host_result", (4, 7))
        .unwrap();
    assert_eq!(v, 0);
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        1
    );
    let tr = h.call::<(), i32>("rut_runtime_fault_take", ()).unwrap();
    let l = h
        .call::<(i32,), i32>("rut_runtime_trap_len", (tr,))
        .unwrap();
    let d = h
        .call::<(i32,), i32>("rut_runtime_temp_alloc", (1024,))
        .unwrap();
    h.call::<(i32, i32, i32), i32>("rut_runtime_trap_read", (tr, d, 1024))
        .unwrap();
    let bytes = h.read_bytes(d as u32, l as usize);
    assert_eq!(
        TrapPacket::decode(&bytes).unwrap().kind(),
        TrapKind::Invalid
    );
    h.call::<(i32,), ()>("rut_runtime_trap_free", (tr,))
        .unwrap();

    // read failure leaves pins on token and release token every path
    {
        let mut g = h.hooks();
        g.host_result_status = 0;
        g.host_result_len = 24;
        g.host_result_read_ret = -2;
        g.host_result_packet = Vec::new();
    }
    let v = h
        .call::<(i32, i32), i64>("rut_runtime_adopt_host_result", (5, 7))
        .unwrap();
    assert_eq!(v, 0);
    assert_eq!(h.hooks().host_result_release.last(), Some(&5));
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        1
    );
    let tr = h.call::<(), i32>("rut_runtime_fault_take", ()).unwrap();
    h.call::<(i32,), ()>("rut_runtime_trap_free", (tr,))
        .unwrap();
}

#[test]
fn opaque_packet_pins_transfer_to_cells_and_release_once() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);
    // OK payload: opaque handle 42 (opaque is a crossing element for TY_OPAQUE)
    let hdr = PacketHeader::new(RutPacketStatus::Ok, 0, 1);
    let mut pkt = vec![0u8; PACKET_HEADER_BYTES + 4];
    hdr.encode(&mut pkt).unwrap();
    pkt[PACKET_HEADER_BYTES..].copy_from_slice(&42u32.to_le_bytes());
    {
        let mut g = h.hooks();
        g.host_future_status = 1;
        g.host_future_len = pkt.len() as i64;
        g.host_future_packet = pkt;
        g.opaque_refs.insert(42, 1);
    }
    let f = h
        .call::<(i32, i32), i32>("rut_runtime_future_from_host", (20, 13))
        .unwrap();
    assert!(f > 0);
    // take opaque future answer as opaque handle ref
    let cell = h
        .call::<(i32, i32), i64>("rut_runtime_future_take", (f, 13))
        .unwrap() as i32;
    assert!(cell > 0);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_opaque_handle", (cell,))
            .unwrap(),
        42
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (cell,))
        .unwrap();
    assert!(h.hooks().opaque_drops.is_empty());
    h.call::<(i32,), ()>("rut_runtime_future_release", (f,))
        .unwrap();
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
    assert_eq!(h.hooks().opaque_drops, vec![42]);
}

fn new_guest_future(h: &mut Harness, poll_fn: i32, release_fn: i32, desc: u32) -> (i32, i32) {
    let state = h
        .call::<(i32,), i32>("rut_runtime_state_alloc", (desc as i32,))
        .unwrap();
    let fut = h
        .call::<(i32, i32, i32), i32>("rut_runtime_future_mint", (poll_fn, release_fn, state))
        .unwrap();
    (fut, state)
}

#[test]
fn resolve_first_wins_on_settled_and_ownership() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);
    let f = h.call::<(), i32>("rut_runtime_completer", ()).unwrap();
    assert_eq!(
        h.call::<(i32, i64, i32), i32>("rut_runtime_resolve", (f, 42, TY_I32.0 as i32))
            .unwrap(),
        1
    );
    // settle-once: later resolves return 0 and leave the stored answer alone
    assert_eq!(
        h.call::<(i32, i64, i32), i32>("rut_runtime_resolve", (f, 99, TY_I32.0 as i32))
            .unwrap(),
        0
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_future_take", (f, TY_I32.0 as i32))
            .unwrap(),
        42
    );

    // cancelled and non-manual futures refuse resolve without consuming the
    // caller's value.
    let f2 = h.call::<(), i32>("rut_runtime_completer", ()).unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_abort", (f2,)).unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32, i64, i32), i32>("rut_runtime_resolve", (f2, 5, 0))
            .unwrap(),
        0
    );
    assert_eq!(
        h.call::<(i32, i64, i32), i32>("rut_runtime_resolve", (0, 5, 0))
            .unwrap(),
        0
    );
    h.write_bytes(0x200000, b"owned");
    let s = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200000, 5))
        .unwrap();
    let timer = h.call::<(i64,), i32>("rut_runtime_sleep", (10,)).unwrap();
    let used_before = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    assert_eq!(
        h.call::<(i32, i64, i32), i32>("rut_runtime_resolve", (timer, s as i64, TY_STR.0 as i32))
            .unwrap(),
        0
    );
    assert_eq!(
        h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap(),
        used_before,
        "failed resolve must not consume/release the caller value"
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (s,))
        .unwrap();
    assert!(h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap() < used_before);

    // future_resolve on an unknown handle still releases a moved ref value
    let s2 = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200000, 5))
        .unwrap();
    let used_before = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    h.call::<(i32, i64, i32), ()>(
        "rut_runtime_future_resolve",
        (0, s2 as i64, TY_STR.0 as i32),
    )
    .unwrap();
    assert!(h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap() < used_before);

    h.call::<(i32,), ()>("rut_runtime_future_release", (f,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (f2,))
        .unwrap();
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
}

#[test]
fn multi_waiter_wakes_in_order_and_takes_cloned_answers() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);
    // Warm the persistent runtime containers (task table, ready queues) so
    // the end-of-test heap baseline is exact.
    {
        let (pfut, _) = new_guest_future(&mut h, 5, 0, 30);
        h.call::<(i32,), i32>("rut_runtime_launch", (pfut,))
            .unwrap();
        let ptask = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
        let (cfut, _) = new_guest_future(&mut h, 6, 0, 30);
        assert_eq!(
            h.call::<(i32,), i32>("rut_runtime_future_await", (cfut,))
                .unwrap(),
            4
        );
        assert_eq!(
            h.call::<(i32,), i32>("rut_runtime_abort", (pfut,)).unwrap(),
            1
        );
        h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ptask, 3))
            .unwrap();
        h.call::<(i32,), ()>("rut_runtime_future_release", (pfut,))
            .unwrap();
        h.call::<(i32,), ()>("rut_runtime_future_release", (cfut,))
            .unwrap();
        h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
    }
    let baseline = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    let child = h.call::<(), i32>("rut_runtime_completer", ()).unwrap();
    let (p1, _) = new_guest_future(&mut h, 5, 0, 30);
    let (p2, _) = new_guest_future(&mut h, 6, 0, 30);
    h.call::<(i32,), i32>("rut_runtime_launch", (p1,)).unwrap();
    h.call::<(i32,), i32>("rut_runtime_launch", (p2,)).unwrap();
    let t1 = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_task_fut", (t1,))
            .unwrap(),
        p1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (child,))
            .unwrap(),
        1
    );
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (t1, 0))
        .unwrap();
    let t2 = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_task_fut", (t2,))
            .unwrap(),
        p2
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (child,))
            .unwrap(),
        1
    );
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (t2, 0))
        .unwrap();

    h.write_bytes(0x200000, b"hello");
    let s = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200000, 5))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i64, i32), i32>("rut_runtime_resolve", (child, s as i64, TY_STR.0 as i32))
            .unwrap(),
        1
    );
    // resolve borrows the caller's value: release our own reference now.
    h.call::<(i32,), ()>("rut_runtime_value_release", (s,))
        .unwrap();
    // woken waiters are queued to the priority deque in registration order
    let w1 = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(w1, t1);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (child,))
            .unwrap(),
        0
    );
    let w2 = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(w2, t2);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (child,))
            .unwrap(),
        0
    );
    // each waiter gets its own cloned str cell
    let c1 = h
        .call::<(i32, i32), i64>("rut_runtime_future_take", (child, TY_STR.0 as i32))
        .unwrap() as i32;
    let c2 = h
        .call::<(i32, i32), i64>("rut_runtime_future_take", (child, TY_STR.0 as i32))
        .unwrap() as i32;
    assert!(c1 > 0 && c2 > 0 && c1 != c2);
    for c in [c1, c2] {
        let len = h
            .call::<(i32,), i32>("rut_runtime_str_byte_len", (c,))
            .unwrap();
        let ptr = h.call::<(i32,), i32>("rut_runtime_str_ptr", (c,)).unwrap();
        assert_eq!(h.read_bytes(ptr as u32, len as usize), b"hello");
        h.call::<(i32,), ()>("rut_runtime_value_release", (c,))
            .unwrap();
    }
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (w1, 1))
        .unwrap();
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (w2, 1))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (child,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (p1,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (p2,))
        .unwrap();
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
    assert_eq!(
        h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap(),
        baseline,
        "releasing s, the taken clones, the future and its answer returns to baseline heap"
    );
}

#[test]
fn cancel_task_detaches_waits_and_requeues_cancelled_task() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);
    // timer wait: cancel removes only the waiter registration; the child
    // timer future's entry stays armed for any other waiter.
    // The timer is minted outside any task (a join), so cancelling the
    // waiter leaves the child armed for any other waiter.
    let timer = h.call::<(i64,), i32>("rut_runtime_sleep", (10,)).unwrap();
    let (pfut, _) = new_guest_future(&mut h, 5, 0, 30);
    h.call::<(i32,), i32>("rut_runtime_launch", (pfut,))
        .unwrap();
    let ptask = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (timer,))
            .unwrap(),
        1
    );
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ptask, 0))
        .unwrap();
    assert_eq!(
        h.call::<(), i64>("rut_runtime_next_deadline", ()).unwrap(),
        10
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_cancel_task", (ptask,))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(), i64>("rut_runtime_next_deadline", ()).unwrap(),
        10
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (pfut,))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_cancel_task", (ptask,))
            .unwrap(),
        0
    );
    assert_eq!(h.call::<(), i32>("rut_runtime_ready", ()).unwrap(), ptask);
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ptask, 3))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (pfut,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (timer,))
        .unwrap();
    assert_eq!(
        h.call::<(), i64>("rut_runtime_next_deadline", ()).unwrap(),
        -1
    );

    // child-future wait: cancel removes the waiter from the child
    let (cfut, _) = new_guest_future(&mut h, 6, 0, 30);
    h.call::<(i32,), i32>("rut_runtime_launch", (cfut,))
        .unwrap();
    let ctask = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ctask, 0))
        .unwrap();
    let (pfut2, _) = new_guest_future(&mut h, 7, 0, 30);
    h.call::<(i32,), i32>("rut_runtime_launch", (pfut2,))
        .unwrap();
    let ptask2 = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (cfut,))
            .unwrap(),
        1
    );
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ptask2, 0))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_cancel_task", (ptask2,))
            .unwrap(),
        1
    );
    assert_eq!(h.call::<(), i32>("rut_runtime_ready", ()).unwrap(), ptask2);
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ptask2, 3))
        .unwrap();
    // settling the child must not wake the removed waiter
    h.call::<(i32, i64, i32), ()>("rut_runtime_future_resolve", (cfut, 0, 0))
        .unwrap();
    assert_eq!(h.call::<(), i32>("rut_runtime_ready", ()).unwrap(), 0);
    h.call::<(i32,), ()>("rut_runtime_future_release", (pfut2,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (cfut,))
        .unwrap();
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        0
    );
}

#[test]
fn cancel_all_detaches_waiting_tasks_and_clears_timers() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);
    let mut tasks = Vec::new();
    let mut futs = Vec::new();
    for i in 0..2 {
        // Mint each timer outside any task (a join): cancel_all cancels the
        // waiting tasks and leaves the external timer futures armed.
        let timer = h
            .call::<(i64,), i32>("rut_runtime_sleep", (10 + i as i64,))
            .unwrap();
        let (pfut, _) = new_guest_future(&mut h, 5 + i, 0, 30);
        h.call::<(i32,), i32>("rut_runtime_launch", (pfut,))
            .unwrap();
        let task = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
        assert_eq!(
            h.call::<(i32,), i32>("rut_runtime_future_await", (timer,))
                .unwrap(),
            1
        );
        h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (task, 0))
            .unwrap();
        tasks.push(task);
        futs.push((pfut, timer));
    }
    assert_eq!(
        h.call::<(), i64>("rut_runtime_next_deadline", ()).unwrap(),
        10
    );
    assert_eq!(h.call::<(), i32>("rut_runtime_cancel_all", ()).unwrap(), 2);
    // child timers stay armed while the child futures are alive
    assert_eq!(
        h.call::<(), i64>("rut_runtime_next_deadline", ()).unwrap(),
        10
    );
    let r1 = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    let r2 = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert!(tasks.contains(&r1) && tasks.contains(&r2) && r1 != r2);
    for t in tasks {
        h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (t, 3))
            .unwrap();
    }
    for (pfut, timer) in futs {
        assert_eq!(
            h.call::<(i32,), i32>("rut_runtime_future_cancelled", (pfut,))
                .unwrap(),
            1
        );
        h.call::<(i32,), ()>("rut_runtime_future_release", (pfut,))
            .unwrap();
        h.call::<(i32,), ()>("rut_runtime_future_release", (timer,))
            .unwrap();
    }
    assert_eq!(
        h.call::<(), i64>("rut_runtime_next_deadline", ()).unwrap(),
        -1
    );
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
}

#[test]
fn teardown_guest_cell_detaches_timer_wait_and_releases_state_once() {
    let mut b = StaticBuilder::new();
    b.add_record("State", &[("n", 7)]);
    let sd = b.build();
    let mut h = Harness::new(&sd, None);
    let calls = Arc::new(Mutex::new(Vec::<i32>::new()));
    let calls2 = calls.clone();
    h.set_table_fn1(1, move |arg| calls2.lock().unwrap().push(arg));

    let (gp, _) = new_guest_future(&mut h, 5, 0, 30);
    h.call::<(i32,), i32>("rut_runtime_launch", (gp,)).unwrap();
    let gptask = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    let (cfut, cstate) = new_guest_future(&mut h, 6, 1, 30);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (cfut,))
            .unwrap(),
        4
    );
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (gptask, 0))
        .unwrap();
    let ctask = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_task_fut", (ctask,))
            .unwrap(),
        cfut
    );
    let timer = h.call::<(i64,), i32>("rut_runtime_sleep", (50,)).unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (timer,))
            .unwrap(),
        1
    );
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ctask, 0))
        .unwrap();
    assert_eq!(
        h.call::<(), i64>("rut_runtime_next_deadline", ()).unwrap(),
        50
    );

    // Future-cell death: removes the waiting task's waiter registration
    // from the still-alive child timer (its entry stays armed), cancels the
    // parent waiter task, calls release_fn once and frees the state cell.
    let used_before = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (cfut,))
        .unwrap();
    assert_eq!(
        h.call::<(), i64>("rut_runtime_next_deadline", ()).unwrap(),
        50
    );
    assert_eq!(*calls.lock().unwrap(), vec![cstate]);
    assert!(h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap() < used_before);
    // the grandparent waiter task is cancelled/requeued, and no stale task
    // for cfut remains.
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (gp,))
            .unwrap(),
        1
    );
    assert_eq!(h.call::<(), i32>("rut_runtime_ready", ()).unwrap(), gptask);
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (gptask, 3))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (gp,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (timer,))
        .unwrap();
    assert_eq!(
        h.call::<(), i64>("rut_runtime_next_deadline", ()).unwrap(),
        -1
    );
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
}

#[test]
fn waiter_teardown_leaves_host_future_and_other_waiter_alive() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);
    {
        let mut g = h.hooks();
        g.host_future_status = 0;
        g.host_future_len = -1;
        g.host_future_packet = Vec::new();
    }
    let hf = h
        .call::<(i32, i32), i32>("rut_runtime_future_from_host", (77, 7))
        .unwrap();
    let (gp, _) = new_guest_future(&mut h, 5, 0, 30);
    h.call::<(i32,), i32>("rut_runtime_launch", (gp,)).unwrap();
    let gptask = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    let (pkeep, _) = new_guest_future(&mut h, 7, 0, 30);
    h.call::<(i32,), i32>("rut_runtime_launch", (pkeep,))
        .unwrap();

    // gp awaits inline child pfut; pfut's task awaits host future hf.
    let (pfut, _) = new_guest_future(&mut h, 6, 0, 30);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (pfut,))
            .unwrap(),
        4
    );
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (gptask, 0))
        .unwrap();
    let ptask = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_task_fut", (ptask,))
            .unwrap(),
        pfut
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (hf,))
            .unwrap(),
        1
    );
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ptask, 0))
        .unwrap();
    // second waiter joins the host future
    let keep_task = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_task_fut", (keep_task,))
            .unwrap(),
        pkeep
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (hf,))
            .unwrap(),
        1
    );
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (keep_task, 0))
        .unwrap();

    // Dropping the first waiter's future cell removes only its waiter: the
    // host future record stays alive and is not cancelled/released.
    h.call::<(i32,), ()>("rut_runtime_future_release", (pfut,))
        .unwrap();
    {
        let g = h.hooks();
        assert!(g.host_future_cancel.is_empty());
        assert!(g.host_future_release.is_empty());
    }
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (gp,))
            .unwrap(),
        1
    );

    // Settling the host future resolves its remaining waiter and releases the
    // host record exactly once.
    let ok = ok_packet_i32(88);
    let ptr = h
        .call::<(i32,), i32>("rut_runtime_host_buffer", (ok.len() as i32,))
        .unwrap();
    h.write_bytes(ptr as u32, &ok);
    assert_eq!(
        h.call::<(i32, i32, i32), i32>(
            "rut_runtime_host_future_settle",
            (77, ptr, ok.len() as i32)
        )
        .unwrap(),
        0
    );
    assert_eq!(h.hooks().host_future_release, vec![77]);
    assert!(h.hooks().host_future_cancel.is_empty());
    let r1 = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    let r2 = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert!(r1 == gptask || r2 == gptask);
    assert!(r1 == keep_task || r2 == keep_task);
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (gptask, 3))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (hf,))
            .unwrap(),
        0
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_future_take", (hf, 7))
            .unwrap(),
        88
    );
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (keep_task, 1))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (gp,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (pkeep,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (hf,))
        .unwrap();
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        0
    );
}

#[test]
fn waiter_cancel_leaves_timer_for_other_waiter() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);
    let timer = h.call::<(i64,), i32>("rut_runtime_sleep", (10,)).unwrap();
    let (p1, _) = new_guest_future(&mut h, 5, 0, 30);
    let (p2, _) = new_guest_future(&mut h, 6, 0, 30);
    h.call::<(i32,), i32>("rut_runtime_launch", (p1,)).unwrap();
    let t1 = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (timer,))
            .unwrap(),
        1
    );
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (t1, 0))
        .unwrap();
    h.call::<(i32,), i32>("rut_runtime_launch", (p2,)).unwrap();
    let t2 = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (timer,))
            .unwrap(),
        1
    );
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (t2, 0))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_cancel_task", (t1,))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(), i64>("rut_runtime_next_deadline", ()).unwrap(),
        10
    );
    assert_eq!(h.call::<(), i32>("rut_runtime_ready", ()).unwrap(), t1);
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (t1, 3))
        .unwrap();
    // the child timer still settles the remaining waiter
    assert_eq!(
        h.call::<(i64,), i32>("rut_runtime_advance", (10,)).unwrap(),
        1
    );
    assert_eq!(h.call::<(), i32>("rut_runtime_ready", ()).unwrap(), t2);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (timer,))
            .unwrap(),
        0
    );
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (t2, 1))
        .unwrap();
    assert_eq!(
        h.call::<(), i64>("rut_runtime_next_deadline", ()).unwrap(),
        -1
    );
    h.call::<(i32,), ()>("rut_runtime_future_release", (p1,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (p2,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (timer,))
        .unwrap();
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        0
    );
}

#[test]
fn race_settle_cancels_losers_drops_child_refs_and_clears_source() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);
    let a = h.call::<(), i32>("rut_runtime_completer", ()).unwrap();
    let b = h.call::<(), i32>("rut_runtime_completer", ()).unwrap();
    let race = h
        .call::<(i32, i32), i32>("rut_runtime_race2", (a, b))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_launch", (race,))
            .unwrap(),
        0
    );
    assert_eq!(
        h.call::<(i32, i64, i32), i32>("rut_runtime_resolve", (b, 7, 0))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_future_take", (race, 0))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (a,))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (b,))
            .unwrap(),
        0
    );

    let used_after_settle = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (a,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (b,))
        .unwrap();
    let used_after_children = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    assert!(
        used_after_children < used_after_settle,
        "race settle must drop the child refs"
    );
    // cleared source: dropping the race cell never touches the children again
    h.call::<(i32,), ()>("rut_runtime_future_release", (race,))
        .unwrap();
    let used_after_race = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    assert!(used_after_race < used_after_children);
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        0
    );
}

#[test]
fn abort_cold_race_cancels_externally_held_children() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);
    let a = h.call::<(), i32>("rut_runtime_completer", ()).unwrap();
    let b = h.call::<(), i32>("rut_runtime_completer", ()).unwrap();
    let race = h
        .call::<(i32, i32), i32>("rut_runtime_race2", (a, b))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_abort", (race,)).unwrap(),
        1
    );
    for f in [race, a, b] {
        assert_eq!(
            h.call::<(i32,), i32>("rut_runtime_future_cancelled", (f,))
                .unwrap(),
            1
        );
    }
    let used_before = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (a,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (b,))
        .unwrap();
    assert!(h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap() < used_before);
    h.call::<(i32,), ()>("rut_runtime_future_release", (race,))
        .unwrap();
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        0
    );
}

#[test]
fn cancel_future_tears_down_timer_host_and_race_sources() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);
    // Timer source: cancel detaches the armed entry.
    let timer = h.call::<(i64,), i32>("rut_runtime_sleep", (10,)).unwrap();
    assert_eq!(
        h.call::<(), i64>("rut_runtime_next_deadline", ()).unwrap(),
        10
    );
    h.call::<(i32,), ()>("rut_runtime_future_cancel", (timer,))
        .unwrap();
    assert_eq!(
        h.call::<(), i64>("rut_runtime_next_deadline", ()).unwrap(),
        -1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (timer,))
            .unwrap(),
        1
    );
    h.call::<(i32,), ()>("rut_runtime_future_release", (timer,))
        .unwrap();

    // Host source: cancel calls cancel+release once and removes the map row.
    {
        let mut g = h.hooks();
        g.host_future_status = 0;
        g.host_future_len = -1;
        g.host_future_packet = Vec::new();
    }
    let hf = h
        .call::<(i32, i32), i32>("rut_runtime_future_from_host", (88, 7))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_cancel", (hf,))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (hf,))
            .unwrap(),
        1
    );
    {
        let g = h.hooks();
        assert_eq!(g.host_future_cancel, vec![88]);
        assert_eq!(g.host_future_release, vec![88]);
    }
    h.call::<(i32,), ()>("rut_runtime_future_release", (hf,))
        .unwrap();
    assert_eq!(h.hooks().host_future_release, vec![88]);

    // Race source: cancel cancels children, drops child refs and clears source.
    let a = h.call::<(), i32>("rut_runtime_completer", ()).unwrap();
    let b = h.call::<(), i32>("rut_runtime_completer", ()).unwrap();
    let race = h
        .call::<(i32, i32), i32>("rut_runtime_race2", (a, b))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_launch", (race,))
            .unwrap(),
        0
    );
    h.call::<(i32,), ()>("rut_runtime_future_cancel", (race,))
        .unwrap();
    for f in [race, a, b] {
        assert_eq!(
            h.call::<(i32,), i32>("rut_runtime_future_cancelled", (f,))
                .unwrap(),
            1
        );
    }
    let used_before = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (a,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (b,))
        .unwrap();
    assert!(h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap() < used_before);
    h.call::<(i32,), ()>("rut_runtime_future_release", (race,))
        .unwrap();
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        0
    );
}

#[test]
fn parent_cancel_recursively_cancels_retained_cold_child() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);
    let calls = Arc::new(Mutex::new(Vec::<i32>::new()));
    let calls2 = calls.clone();
    h.set_table_fn1(1, move |arg| calls2.lock().unwrap().push(arg));

    let (pfut, _pstate) = new_guest_future(&mut h, 5, 0, 30);
    h.call::<(i32,), i32>("rut_runtime_launch", (pfut,))
        .unwrap();
    let ptask = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    // Parent is running: the minted child is owned by the parent task.
    let (cfut, cstate) = new_guest_future(&mut h, 6, 1, 30);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (cfut,))
            .unwrap(),
        4
    );
    // An extra retained reference must still observe Cancelled.
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_retain", (cfut,))
            .unwrap(),
        cfut
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_abort", (pfut,)).unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (cfut,))
            .unwrap(),
        1
    );
    assert_eq!(
        *calls.lock().unwrap(),
        vec![cstate],
        "the cold child's release thunk runs exactly once"
    );
    // The unstarted child task was removed from the ready queue.
    assert_eq!(h.call::<(), i32>("rut_runtime_ready", ()).unwrap(), 0);
    assert_eq!(h.call::<(), i32>("rut_runtime_pending", ()).unwrap(), 1);
    h.call::<(i32,), ()>("rut_runtime_future_release", (cfut,))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (cfut,))
            .unwrap(),
        1
    );
    h.call::<(i32,), ()>("rut_runtime_future_release", (cfut,))
        .unwrap();
    assert_eq!(*calls.lock().unwrap(), vec![cstate]);
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ptask, 3))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (pfut,))
        .unwrap();
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        0
    );
}

#[test]
fn parent_cancel_recursively_cancels_grandchild() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);
    let calls = Arc::new(Mutex::new(Vec::<i32>::new()));
    let calls2 = calls.clone();
    h.set_table_fn1(1, move |arg| calls2.lock().unwrap().push(arg));

    let (pfut, _) = new_guest_future(&mut h, 5, 0, 30);
    h.call::<(i32,), i32>("rut_runtime_launch", (pfut,))
        .unwrap();
    let ptask = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    let (cfut, cstate) = new_guest_future(&mut h, 6, 1, 30);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (cfut,))
            .unwrap(),
        4
    );
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ptask, 0))
        .unwrap();
    // Drive the child: it mints and awaits a grandchild of its own.
    let ctask = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_task_fut", (ctask,))
            .unwrap(),
        cfut
    );
    let (gfut, gstate) = new_guest_future(&mut h, 7, 1, 30);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (gfut,))
            .unwrap(),
        4
    );
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ctask, 0))
        .unwrap();
    assert_eq!(h.call::<(), i32>("rut_runtime_pending", ()).unwrap(), 3);

    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_abort", (pfut,)).unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (cfut,))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (gfut,))
            .unwrap(),
        1
    );
    // The cold grandchild task released its state through the thunk once.
    assert_eq!(*calls.lock().unwrap(), vec![gstate]);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_cancel_task", (ctask,))
            .unwrap(),
        0
    );
    // The cancelled child task was requeued on the priority deque; since it
    // is mid-await, completing Pending requeues it again after the priority
    // wake.
    let next = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(next, ctask);
    h.call::<(i32, i32), ()>("rut_runtime_release_state", (1, cstate))
        .unwrap();
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ctask, 3))
        .unwrap();
    assert_eq!(*calls.lock().unwrap(), vec![gstate, cstate]);
    let pnext = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(pnext, ptask);
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ptask, 3))
        .unwrap();
    for f in [pfut, cfut, gfut] {
        h.call::<(i32,), ()>("rut_runtime_future_release", (f,))
            .unwrap();
    }
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        0
    );
}

#[test]
fn launched_child_is_detached_and_survives_parent_cancel() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);
    let calls = Arc::new(Mutex::new(Vec::<i32>::new()));
    let calls2 = calls.clone();
    h.set_table_fn1(1, move |arg| calls2.lock().unwrap().push(arg));

    let (pfut, _) = new_guest_future(&mut h, 5, 0, 30);
    h.call::<(i32,), i32>("rut_runtime_launch", (pfut,))
        .unwrap();
    let ptask = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    let (cfut, cstate) = new_guest_future(&mut h, 6, 1, 30);
    // launch_future detaches the child from its owning parent task.
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_launch", (cfut,))
            .unwrap(),
        0
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_abort", (pfut,)).unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (cfut,))
            .unwrap(),
        0
    );
    assert!(calls.lock().unwrap().is_empty());
    assert_eq!(h.call::<(), i32>("rut_runtime_pending", ()).unwrap(), 2);

    let ctask = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_task_fut", (ctask,))
            .unwrap(),
        cfut
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_cancel_task", (ctask,))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (cfut,))
            .unwrap(),
        1
    );
    h.call::<(i32, i32), ()>("rut_runtime_release_state", (1, cstate))
        .unwrap();
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ctask, 3))
        .unwrap();
    assert_eq!(*calls.lock().unwrap(), vec![cstate]);
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ptask, 3))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (pfut,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (cfut,))
        .unwrap();
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        0
    );
}

#[test]
fn externally_minted_child_is_a_join_and_stays_resolvable() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);
    // Minted with no current task: unowned, so awaiting it is a join.
    let child = h.call::<(), i32>("rut_runtime_completer", ()).unwrap();
    let (pfut, _) = new_guest_future(&mut h, 5, 0, 30);
    h.call::<(i32,), i32>("rut_runtime_launch", (pfut,))
        .unwrap();
    let ptask = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_await", (child,))
            .unwrap(),
        1
    );
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ptask, 0))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_abort", (pfut,)).unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (child,))
            .unwrap(),
        0
    );
    assert_eq!(
        h.call::<(i32, i64, i32), i32>("rut_runtime_resolve", (child, 123, TY_I32.0 as i32))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_future_take", (child, TY_I32.0 as i32))
            .unwrap(),
        123
    );
    let pnext = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(pnext, ptask);
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ptask, 3))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (pfut,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (child,))
        .unwrap();
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        0
    );
}

#[test]
fn task_answer_future_transfers_ownership_and_is_not_cancelled() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);
    let (pfut, _) = new_guest_future(&mut h, 5, 0, 30);
    h.call::<(i32,), i32>("rut_runtime_launch", (pfut,))
        .unwrap();
    let ptask = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    let child = h.call::<(), i32>("rut_runtime_completer", ()).unwrap();
    // The parent task settles its own answer with the child future.
    h.call::<(i32, i64, i32), ()>(
        "rut_runtime_future_resolve",
        (pfut, child as i64, TY_STR.0 as i32),
    )
    .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_abort", (pfut,)).unwrap(),
        0
    );
    // Cancelling the parent task must not cancel the transferred answer.
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_cancel_task", (ptask,))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (child,))
            .unwrap(),
        0
    );
    assert_eq!(
        h.call::<(i32, i64, i32), i32>("rut_runtime_resolve", (child, 9, TY_I32.0 as i32))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_future_take", (child, TY_I32.0 as i32))
            .unwrap(),
        9
    );
    // pfut owns the moved answer reference; releasing it frees the answer.
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ptask, 1))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_future_release", (pfut,))
        .unwrap();
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        0
    );
}

#[test]
fn abort_is_one_shot_on_repeat_and_after_settle() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);
    let calls = Arc::new(Mutex::new(Vec::<i32>::new()));
    let calls2 = calls.clone();
    h.set_table_fn1(1, move |arg| calls2.lock().unwrap().push(arg));

    // Cold guest future: first abort initiates, repeat is false, state is
    // released through the thunk exactly once.
    let (cfut, cstate) = new_guest_future(&mut h, 6, 1, 30);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_abort", (cfut,)).unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_abort", (cfut,)).unwrap(),
        0
    );
    assert_eq!(*calls.lock().unwrap(), vec![cstate]);
    h.call::<(i32,), ()>("rut_runtime_future_release", (cfut,))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_abort", (cfut,)).unwrap(),
        0
    );

    // Settled future: abort is false and leaves the answer intact.
    let f = h.call::<(), i32>("rut_runtime_completer", ()).unwrap();
    assert_eq!(
        h.call::<(i32, i64, i32), i32>("rut_runtime_resolve", (f, 42, TY_I32.0 as i32))
            .unwrap(),
        1
    );
    assert_eq!(h.call::<(i32,), i32>("rut_runtime_abort", (f,)).unwrap(), 0);
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_future_take", (f, TY_I32.0 as i32))
            .unwrap(),
        42
    );
    h.call::<(i32,), ()>("rut_runtime_future_release", (f,))
        .unwrap();

    // Running guest task: immediate repeat abort is false with no duplicate
    // side effects; the poll cancel check releases the state once.
    let (pfut, pstate) = new_guest_future(&mut h, 5, 1, 30);
    h.call::<(i32,), i32>("rut_runtime_launch", (pfut,))
        .unwrap();
    let ptask = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_abort", (pfut,)).unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_abort", (pfut,)).unwrap(),
        0
    );
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ptask, 0))
        .unwrap();
    let pnext = h.call::<(), i32>("rut_runtime_ready", ()).unwrap();
    assert_eq!(pnext, ptask);
    h.call::<(i32, i32), ()>("rut_runtime_release_state", (1, pstate))
        .unwrap();
    h.call::<(i32, i32), ()>("rut_runtime_complete_poll", (ptask, 3))
        .unwrap();
    assert_eq!(*calls.lock().unwrap(), vec![cstate, pstate]);
    h.call::<(i32,), ()>("rut_runtime_future_release", (pfut,))
        .unwrap();
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        0
    );
}

#[test]
fn resolve_borrows_caller_value_and_owns_answer_copy() {
    let sd = descs().build();
    let mut h = Harness::new(&sd, None);
    let baseline = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    h.write_bytes(0x200000, b"owned-answer");
    let s = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200000, 12))
        .unwrap();
    let f = h.call::<(), i32>("rut_runtime_completer", ()).unwrap();
    assert_eq!(
        h.call::<(i32, i64, i32), i32>("rut_runtime_resolve", (f, s as i64, TY_STR.0 as i32))
            .unwrap(),
        1
    );
    // The borrow door acquired its own answer copy; releasing the caller's
    // handle leaves the answer alive inside the future.
    h.call::<(i32,), ()>("rut_runtime_value_release", (s,))
        .unwrap();
    let c1 = h
        .call::<(i32, i32), i64>("rut_runtime_future_take", (f, TY_STR.0 as i32))
        .unwrap() as i32;
    let c2 = h
        .call::<(i32, i32), i64>("rut_runtime_future_take", (f, TY_STR.0 as i32))
        .unwrap() as i32;
    assert!(c1 > 0 && c2 > 0 && c1 != c2);
    for c in [c1, c2] {
        let len = h
            .call::<(i32,), i32>("rut_runtime_str_byte_len", (c,))
            .unwrap();
        let ptr = h.call::<(i32,), i32>("rut_runtime_str_ptr", (c,)).unwrap();
        assert_eq!(h.read_bytes(ptr as u32, len as usize), b"owned-answer");
        h.call::<(i32,), ()>("rut_runtime_value_release", (c,))
            .unwrap();
    }
    h.call::<(i32,), ()>("rut_runtime_future_release", (f,))
        .unwrap();
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
    assert_eq!(
        h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap(),
        baseline,
        "releasing the taken handles, the future and its answer returns to baseline heap"
    );
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        0
    );
}
