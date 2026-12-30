mod common;

use common::{Harness, StaticBuilder};
use rut_abi::packet::{TrapKind, RUT_PKT_MAGIC};
use rut_abi::shape::*;

fn heap_used(h: &mut Harness) -> i64 {
    h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap()
}

fn heap_peak(h: &mut Harness) -> i64 {
    h.call::<(), i64>("rut_runtime_heap_peak", ()).unwrap()
}

#[test]
fn temp_and_packet_alloc_semantics_and_terminal_oom() {
    let sd = StaticBuilder::new().build();
    let mut h = Harness::new(&sd, None);
    let base = heap_used(&mut h);
    assert!(base >= 0);

    // Positive temp allocation returns nonzero and is usable memory.
    let p = h
        .call::<(i32,), i32>("rut_runtime_temp_alloc", (16,))
        .unwrap();
    assert!(p > 0, "positive temp_alloc must never return 0");
    h.write_bytes(p as u32, b"heap-ok!");
    assert_eq!(h.read_bytes(p as u32, 8), b"heap-ok!");
    let used = heap_used(&mut h);
    assert!(used > base);
    assert!(heap_peak(&mut h) >= used);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_temp_free", (p,))
            .unwrap(),
        0
    );
    assert_eq!(heap_used(&mut h), base);

    // Non-positive lengths are the semantic empty-buffer convention.
    for len in [0, -1, -16, i32::MIN] {
        assert_eq!(
            h.call::<(i32,), i32>("rut_runtime_temp_alloc", (len,))
                .unwrap(),
            0
        );
        assert_eq!(
            h.call::<(i32,), i32>("rut_runtime_packet_alloc", (len,))
                .unwrap(),
            0
        );
    }
    assert_eq!(heap_used(&mut h), base);

    // Allocation beyond a low heap_limit_bytes traps terminal OutOfMemory
    // through the engine hook, never returning a null allocation.
    let limit = 128 * 1024;
    let mut h = Harness::new(&sd, Some(limit));
    let base = heap_used(&mut h);
    let small = h
        .call::<(i32,), i32>("rut_runtime_temp_alloc", (32,))
        .unwrap();
    assert!(small > 0);
    assert!(heap_used(&mut h) > base);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_temp_free", (small,))
            .unwrap(),
        0
    );
    assert_eq!(heap_used(&mut h), base);
    let r = h.call::<(i32,), i32>("rut_runtime_temp_alloc", (256 * 1024,));
    assert!(r.is_err(), "temp_alloc beyond heap_limit must trap");
    assert_eq!(
        h.hooks().fatal_kinds.last().copied(),
        Some(TrapKind::OutOfMemory.as_u32() as i32)
    );

    let mut h = Harness::new(&sd, Some(limit));
    let r = h.call::<(i32,), i32>("rut_runtime_packet_alloc", (256 * 1024,));
    assert!(r.is_err(), "packet_alloc beyond heap_limit must trap");
    assert_eq!(
        h.hooks().fatal_kinds.last().copied(),
        Some(TrapKind::OutOfMemory.as_u32() as i32)
    );
}

#[test]
fn heap_accounting_rounding_peak_kind_and_packet_magic() {
    let sd = StaticBuilder::new().build();
    let mut h = Harness::new(&sd, None);
    let base = heap_used(&mut h);
    assert!(heap_peak(&mut h) >= base);

    // Size patterns across 16-byte alignment boundaries: each allocation has
    // an exact delta, returns to baseline on free, and never reports zero.
    let sizes = [
        1, 2, 7, 8, 15, 16, 17, 31, 32, 33, 47, 48, 49, 63, 64, 65, 100, 127, 128, 255, 256, 511,
        512, 1023, 1024, 4096,
    ];
    for sz in sizes {
        let p = h
            .call::<(i32,), i32>("rut_runtime_temp_alloc", (sz,))
            .unwrap();
        assert!(p > 0, "positive temp_alloc returned 0 for size {sz}");
        let used = heap_used(&mut h);
        let delta = used - base;
        assert!(
            delta >= sz as i64,
            "charged {delta} bytes for requested {sz}"
        );
        assert!(heap_peak(&mut h) >= used);
        assert_eq!(
            h.call::<(i32,), i32>("rut_runtime_temp_free", (p,))
                .unwrap(),
            0
        );
        assert_eq!(heap_used(&mut h), base);
    }

    // Charged size grows by exactly 16 when the request crosses one 16-byte
    // bucket (exact accounting formula).
    for n in [1i32, 16, 17, 33, 64, 100] {
        let p1 = h
            .call::<(i32,), i32>("rut_runtime_temp_alloc", (n,))
            .unwrap();
        let d1 = heap_used(&mut h) - base;
        assert_eq!(
            h.call::<(i32,), i32>("rut_runtime_temp_free", (p1,))
                .unwrap(),
            0
        );
        let p2 = h
            .call::<(i32,), i32>("rut_runtime_temp_alloc", (n + 16,))
            .unwrap();
        let d2 = heap_used(&mut h) - base;
        assert_eq!(
            h.call::<(i32,), i32>("rut_runtime_temp_free", (p2,))
                .unwrap(),
            0
        );
        assert_eq!(
            d2,
            d1 + 16,
            "request {n}->{} must charge {d1}->{}",
            n + 16,
            d1 + 16
        );
        assert_eq!(heap_used(&mut h), base);
    }

    // Exact additivity across temp and packet kinds.
    let p_temp = h
        .call::<(i32,), i32>("rut_runtime_temp_alloc", (100,))
        .unwrap();
    let used_temp = heap_used(&mut h);
    let d_temp = used_temp - base;
    let p_pkt = h
        .call::<(i32,), i32>("rut_runtime_packet_alloc", (100,))
        .unwrap();
    let used_both = heap_used(&mut h);
    let d_pkt = used_both - used_temp;
    assert!(d_temp >= 100 && d_pkt >= 100);
    assert_eq!(used_both - base, d_temp + d_pkt);

    // Wrong-kind frees return -1 without freeing or corrupting payloads.
    h.write_bytes(p_temp as u32, &[0xA5; 8]);
    h.write_u32(p_pkt as u32, RUT_PKT_MAGIC);
    h.write_bytes(p_pkt as u32 + 4, &[0x5A; 8]);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_packet_free", (p_temp,))
            .unwrap(),
        -1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_temp_free", (p_pkt,))
            .unwrap(),
        -1
    );
    assert_eq!(
        heap_used(&mut h),
        used_both,
        "wrong-kind free must not release the allocation"
    );
    assert_eq!(h.read_bytes(p_temp as u32, 8), vec![0xA5; 8]);
    assert_eq!(h.read_bytes(p_pkt as u32 + 4, 8), vec![0x5A; 8]);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_temp_free", (p_temp,))
            .unwrap(),
        0
    );
    assert_eq!(heap_used(&mut h), base + d_pkt);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_packet_free", (p_pkt,))
            .unwrap(),
        0
    );
    assert_eq!(heap_used(&mut h), base);

    // Packet magic is verified before freeing.
    let pkt = h
        .call::<(i32,), i32>("rut_runtime_packet_alloc", (32,))
        .unwrap();
    assert!(pkt > 0);
    let used_pkt = heap_used(&mut h);
    h.write_u32(pkt as u32, 0);
    h.write_bytes(pkt as u32 + 4, &[0x3C; 8]);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_packet_free", (pkt,))
            .unwrap(),
        -1,
        "bad packet magic must refuse the free"
    );
    assert_eq!(heap_used(&mut h), used_pkt);
    assert_eq!(h.read_bytes(pkt as u32 + 4, 8), vec![0x3C; 8]);
    h.write_u32(pkt as u32, RUT_PKT_MAGIC);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_packet_free", (pkt,))
            .unwrap(),
        0
    );
    assert_eq!(heap_used(&mut h), base);

    // Null pointers and garbage handles fail cleanly.
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_temp_free", (0,))
            .unwrap(),
        -1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_packet_free", (0,))
            .unwrap(),
        -1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_temp_free", (16,))
            .unwrap(),
        -1
    );

    // Peak is the high-water mark and never decreases after frees.
    let peak_before = heap_peak(&mut h);
    let a = h
        .call::<(i32,), i32>("rut_runtime_temp_alloc", (1024,))
        .unwrap();
    let b = h
        .call::<(i32,), i32>("rut_runtime_temp_alloc", (2048,))
        .unwrap();
    let high = heap_used(&mut h);
    assert!(high > base);
    let peak_high = heap_peak(&mut h);
    assert!(peak_high >= high);
    assert!(peak_high >= peak_before);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_temp_free", (a,))
            .unwrap(),
        0
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_temp_free", (b,))
            .unwrap(),
        0
    );
    assert_eq!(heap_used(&mut h), base);
    assert_eq!(
        heap_peak(&mut h),
        peak_high,
        "heap peak must retain the high-water mark"
    );
}

#[test]
fn container_churn_realloc_growth_and_state_accounting_return_to_baseline() {
    let mut b = StaticBuilder::new();
    let arr_ty = b.add_array("ArrI32", TY_I32.0);
    let map_ty = b.add_map("MapI32I32", TY_I32.0, TY_I32.0);
    let state_ty = b.add_record("State", &[("n", TY_I32.0)]);
    let sd = b.build();
    let mut h = Harness::new(&sd, None);
    let base = heap_used(&mut h);

    // Repeated raw temp alloc/free patterns preserve bytes across sizes.
    for sz in [
        1i32, 2, 3, 5, 7, 8, 15, 16, 17, 31, 32, 33, 63, 64, 65, 127, 128, 129, 255, 256, 513,
    ] {
        let p = h
            .call::<(i32,), i32>("rut_runtime_temp_alloc", (sz,))
            .unwrap();
        assert!(p > 0);
        let n = (sz as usize).min(16);
        let pat: Vec<u8> = (0..n)
            .map(|i| (i as u8).wrapping_mul(7).wrapping_add(3))
            .collect();
        h.write_bytes(p as u32, &pat);
        assert_eq!(h.read_bytes(p as u32, n), pat);
        assert_eq!(
            h.call::<(i32,), i32>("rut_runtime_temp_free", (p,))
                .unwrap(),
            0
        );
        assert_eq!(heap_used(&mut h), base);
    }

    // Churn string/bytes cells of many lengths; release returns to baseline.
    let text: Vec<u8> = (0..1024).map(|i| b'a' + (i % 26) as u8).collect();
    h.write_bytes(0x200000, &text);
    let raw: Vec<u8> = (0..1024).map(|i| (i % 251) as u8).collect();
    h.write_bytes(0x200800, &raw);
    for len in [1usize, 2, 7, 15, 16, 17, 63, 64, 65, 255, 256, 512] {
        let s = h
            .call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200000, len as i32))
            .unwrap();
        assert!(s > 0);
        let sp = h.call::<(i32,), i32>("rut_runtime_str_ptr", (s,)).unwrap();
        let sl = h
            .call::<(i32,), i32>("rut_runtime_str_byte_len", (s,))
            .unwrap();
        assert_eq!(sl as usize, len);
        assert_eq!(h.read_bytes(sp as u32, len), &text[..len]);
        assert!(heap_used(&mut h) > base);
        h.call::<(i32,), ()>("rut_runtime_value_release", (s,))
            .unwrap();
        assert_eq!(heap_used(&mut h), base);

        let by = h
            .call::<(i32, i32), i32>("rut_runtime_value_new_bytes", (0x200800, len as i32))
            .unwrap();
        assert!(by > 0);
        let bp = h
            .call::<(i32,), i32>("rut_runtime_value_bytes_ptr", (by,))
            .unwrap();
        let bl = h
            .call::<(i32,), i32>("rut_runtime_value_bytes_len", (by,))
            .unwrap();
        assert_eq!(bl as usize, len);
        assert_eq!(h.read_bytes(bp as u32, len), &raw[..len]);
        h.call::<(i32,), ()>("rut_runtime_value_release", (by,))
            .unwrap();
        assert_eq!(heap_used(&mut h), base);
    }

    // Array growth through many reallocations preserves every element.
    let arr = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_array", (arr_ty as i32, 0))
        .unwrap();
    for i in 0..512i64 {
        assert_eq!(
            h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (arr, i * 2 + 1))
                .unwrap(),
            0
        );
    }
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_array_len", (arr,))
            .unwrap(),
        512
    );
    for i in 0..512i64 {
        assert_eq!(
            h.call::<(i32, i32), i64>("rut_runtime_value_array_get", (arr, i as i32))
                .unwrap(),
            i * 2 + 1
        );
    }
    assert!(heap_used(&mut h) > base);
    assert!(heap_peak(&mut h) >= heap_used(&mut h));
    h.call::<(i32,), ()>("rut_runtime_value_release", (arr,))
        .unwrap();
    assert_eq!(heap_used(&mut h), base);

    // Map growth through many table reallocations preserves every entry.
    let map = h
        .call::<(i32, i32), i32>("rut_runtime_value_map_new", (map_ty as i32, 0))
        .unwrap();
    for i in 0..512i64 {
        assert_eq!(
            h.call::<(i32, i64, i64), i32>("rut_runtime_value_map_put", (map, i, i + 1000))
                .unwrap(),
            1
        );
    }
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_map_len", (map,))
            .unwrap(),
        512
    );
    for i in 0..512i64 {
        assert_eq!(
            h.call::<(i32, i64, i32), i32>("rut_runtime_value_map_get", (map, i, 0x200300))
                .unwrap(),
            1
        );
        assert_eq!(h.read_i64(0x200300), i + 1000);
    }
    h.call::<(i32,), ()>("rut_runtime_value_release", (map,))
        .unwrap();
    assert_eq!(heap_used(&mut h), base);

    // State allocation is zeroed; future teardown frees the state cell.
    let state = h
        .call::<(i32,), i32>("rut_runtime_state_alloc", (state_ty as i32,))
        .unwrap();
    assert!(state > 0);
    assert_eq!(
        h.read_i64(state as u32),
        0,
        "state allocation must be zeroed"
    );
    let fut = h
        .call::<(i32, i32, i32), i32>("rut_runtime_future_mint", (5, 0, state))
        .unwrap();
    assert!(fut > 0);
    h.call::<(i32,), ()>("rut_runtime_future_release", (fut,))
        .unwrap();
    h.call::<(), ()>("rut_runtime_drain", ()).unwrap();
    assert_eq!(heap_used(&mut h), base);
}

#[test]
fn state_alloc_oom_is_terminal_without_partial_state() {
    let mut b = StaticBuilder::new();
    let fields: Vec<(&str, u32)> = (0..512).map(|_| ("f", TY_I32.0)).collect();
    let big = b.add_record("BigState", &fields);
    let sd = b.build();
    let mut h = Harness::new(&sd, Some(1024));
    let base = heap_used(&mut h);

    let r = h.call::<(i32,), i32>("rut_runtime_state_alloc", (big as i32,));
    assert!(r.is_err(), "state_alloc beyond heap_limit must trap");
    assert_eq!(
        h.hooks().fatal_kinds.last().copied(),
        Some(TrapKind::OutOfMemory.as_u32() as i32)
    );
    // No partial allocation or catchable-fault cleanup path is observable.
    assert_eq!(heap_used(&mut h), base);
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        0
    );
}
