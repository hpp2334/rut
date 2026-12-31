mod common;

use std::time::{Duration, Instant};

use common::{Harness, StaticBuilder};
use rut_abi::packet::{TrapKind, TrapPacket};
use rut_abi::shape::*;

struct Descs {
    arr_i32: u32,
    arr_str: u32,
    arr_pair: u32,
    point: u32,
    map_i32_i32: u32,
    map_i64_i32: u32,
    map_bool_i32: u32,
    map_str_i32: u32,
    map_bytes_i32: u32,
    map_str_str: u32,
    map_str_arr_str: u32,
    map_str_nil: u32,
    map_i32_nil: u32,
    map_str_point: u32,
    opt_i32: u32,
    opt2_i32: u32,
    opt3_i32: u32,
    opt_str: u32,
}

fn descriptors() -> (StaticBuilder, Descs) {
    let mut b = StaticBuilder::new();
    let arr_i32 = b.add_array("ArrI32", TY_INT32.0);
    let arr_str = b.add_array("ArrStr", TY_STRING.0);
    let point = b.add_record("Point", &[("x", TY_INT32.0), ("y", TY_INT32.0)]);
    let value_ty = b.add_record("Value", &[("h", TY_OPAQUE.0)]);
    let pair_ty = b.add_record("Tuple", &[("0", value_ty), ("1", value_ty)]);
    let arr_pair = b.add_array("ArrPair", pair_ty);
    let map_i32_i32 = b.add_map("MapI32I32", TY_INT32.0, TY_INT32.0);
    let map_i64_i32 = b.add_map("MapI64I32", TY_INT64.0, TY_INT32.0);
    let map_bool_i32 = b.add_map("MapBoolI32", TY_BOOLEAN.0, TY_INT32.0);
    let map_str_i32 = b.add_map("MapStrI32", TY_STRING.0, TY_INT32.0);
    let map_bytes_i32 = b.add_map("MapBytesI32", TY_BYTES.0, TY_INT32.0);
    let map_str_str = b.add_map("MapStrStr", TY_STRING.0, TY_STRING.0);
    let map_str_arr_str = b.add_map("MapStrArrStr", TY_STRING.0, arr_str);
    let map_str_nil = b.add_map("MapStrNil", TY_STRING.0, TY_NIL.0);
    let map_i32_nil = b.add_map("MapI32Nil", TY_INT32.0, TY_NIL.0);
    let map_str_point = b.add_map("MapStrPoint", TY_STRING.0, point);
    let opt_i32 = b.add_opt("OptI32", TY_INT32.0);
    let opt2_i32 = b.add_opt("Opt2I32", opt_i32);
    let opt3_i32 = b.add_opt("Opt3I32", opt2_i32);
    let opt_str = b.add_opt("OptStr", TY_STRING.0);
    (
        b,
        Descs {
            arr_i32,
            arr_str,
            arr_pair,
            point,
            map_i32_i32,
            map_i64_i32,
            map_bool_i32,
            map_str_i32,
            map_bytes_i32,
            map_str_str,
            map_str_arr_str,
            map_str_nil,
            map_i32_nil,
            map_str_point,
            opt_i32,
            opt2_i32,
            opt3_i32,
            opt_str,
        },
    )
}

fn heap_used(h: &mut Harness) -> i64 {
    h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap()
}

fn new_map(h: &mut Harness, desc: u32, cap: i32) -> i32 {
    h.call::<(i32, i32), i32>("rut_runtime_value_map_new", (desc as i32, cap))
        .unwrap()
}

fn map_put(h: &mut Harness, map: i32, key: i64, val: i64) -> i32 {
    h.call::<(i32, i64, i64), i32>("rut_runtime_value_map_put", (map, key, val))
        .unwrap()
}

fn map_get(h: &mut Harness, map: i32, key: i64, out: i32) -> i32 {
    h.call::<(i32, i64, i32), i32>("rut_runtime_value_map_get", (map, key, out))
        .unwrap()
}

fn map_has(h: &mut Harness, map: i32, key: i64) -> i32 {
    h.call::<(i32, i64), i32>("rut_runtime_value_map_has", (map, key))
        .unwrap()
}

fn map_remove(h: &mut Harness, map: i32, key: i64) -> i32 {
    h.call::<(i32, i64), i32>("rut_runtime_value_map_remove", (map, key))
        .unwrap()
}

fn map_len(h: &mut Harness, map: i32) -> i32 {
    h.call::<(i32,), i32>("rut_runtime_value_map_len", (map,))
        .unwrap()
}

fn release(h: &mut Harness, handle: i32) {
    h.call::<(i32,), ()>("rut_runtime_value_release", (handle,))
        .unwrap();
}

fn new_str(h: &mut Harness, addr: i32, len: i32) -> i32 {
    h.call::<(i32, i32), i32>("rut_runtime_value_new_str", (addr, len))
        .unwrap()
}

fn new_bytes(h: &mut Harness, addr: i32, len: i32) -> i32 {
    h.call::<(i32, i32), i32>("rut_runtime_value_new_bytes", (addr, len))
        .unwrap()
}

fn new_array(h: &mut Harness, desc: u32, cap: i32) -> i32 {
    h.call::<(i32, i32), i32>("rut_runtime_value_new_array", (desc as i32, cap))
        .unwrap()
}

fn array_push(h: &mut Harness, arr: i32, bits: i64) {
    assert_eq!(
        h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (arr, bits))
            .unwrap(),
        0
    );
}

fn array_len(h: &mut Harness, arr: i32) -> i32 {
    h.call::<(i32,), i32>("rut_runtime_value_array_len", (arr,))
        .unwrap()
}

fn new_opt(h: &mut Harness, desc: u32, bits: i64) -> i32 {
    h.call::<(i32, i64), i32>("rut_runtime_value_new_opt", (desc as i32, bits))
        .unwrap()
}

fn value_equal(h: &mut Harness, a: i64, b: i64, desc: u32) -> i32 {
    h.call::<(i64, i64, i32), i32>("rut_runtime_value_equal", (a, b, desc as i32))
        .unwrap()
}

fn field_set(h: &mut Harness, rec: i32, idx: i32, bits: i64) {
    assert_eq!(
        h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (rec, idx, bits, 0))
            .unwrap(),
        1
    );
}

fn field_get(h: &mut Harness, rec: i32, idx: i32) -> i64 {
    h.call::<(i32, i32), i64>("rut_runtime_value_field_get", (rec, idx))
        .unwrap()
}

fn str_bytes(h: &mut Harness, handle: i32) -> Vec<u8> {
    let p = h
        .call::<(i32,), i32>("rut_runtime_str_ptr", (handle,))
        .unwrap();
    let l = h
        .call::<(i32,), i32>("rut_runtime_str_byte_len", (handle,))
        .unwrap();
    h.read_bytes(p as u32, l as usize)
}

#[test]
fn map_100k_operations_complete_with_constant_average_time() {
    let (b, d) = descriptors();
    let sd = b.build();
    let mut h = Harness::new(&sd, None);
    const N: i64 = 100_000;
    let val = |i: i64| -> i64 { i.wrapping_mul(3).wrapping_add(7) };

    let mut expected_sum = 0i64;
    let mut expected_gets = 0i64;
    let mut expected_removed = 0i64;
    for i in 0..N {
        match i % 3 {
            0 => {}
            1 => {
                expected_sum = expected_sum.wrapping_add(val(i));
                expected_gets += 1;
            }
            _ => expected_removed += 1,
        }
    }

    let map = new_map(&mut h, d.map_i32_i32, 0);
    let started = Instant::now();
    for i in 0..N {
        assert_eq!(map_put(&mut h, map, i, val(i)), 1, "insert key {i}");
    }
    assert_eq!(map_len(&mut h, map), N as i32);
    let mut got_sum = 0i64;
    let mut got_gets = 0i64;
    for i in 0..N {
        match i % 3 {
            0 => assert_eq!(map_has(&mut h, map, i), 1, "has key {i}"),
            1 => {
                assert_eq!(map_get(&mut h, map, i, 0x200400), 1, "get key {i}");
                assert_eq!(h.read_i64(0x200400), val(i), "value at key {i}");
                got_sum = got_sum.wrapping_add(val(i));
                got_gets += 1;
            }
            _ => assert_eq!(map_remove(&mut h, map, i), 1, "remove key {i}"),
        }
    }
    let elapsed = started.elapsed();
    assert_eq!(map_len(&mut h, map), N as i32 - expected_removed as i32);
    assert_eq!(got_sum, expected_sum);
    assert_eq!(got_gets, expected_gets);
    assert!(
        elapsed < Duration::from_secs(60),
        "100k map operations took {elapsed:?}; expected O(1)-average bounds"
    );
    // Removed keys are gone, surviving keys remain present.
    assert_eq!(map_has(&mut h, map, 2), 0);
    assert_eq!(map_has(&mut h, map, 0), 1);
    assert_eq!(map_has(&mut h, map, 3), 1);
    release(&mut h, map);
}

#[test]
fn with_capacity_reserves_once_rejects_negative_and_zero_works() {
    let (b, d) = descriptors();
    let sd = b.build();
    let mut h = Harness::new(&sd, None);
    let base = heap_used(&mut h);

    let map = new_map(&mut h, d.map_i32_i32, 100);
    assert!(map > 0);
    let used_after_new = heap_used(&mut h);
    assert!(used_after_new > base);
    for i in 0..100i64 {
        assert_eq!(map_put(&mut h, map, i, i + 5), 1);
        assert_eq!(
            heap_used(&mut h),
            used_after_new,
            "insert {i} must not reallocate a with_capacity(100) table"
        );
    }
    assert_eq!(map_len(&mut h, map), 100);
    release(&mut h, map);
    assert_eq!(heap_used(&mut h), base);

    // Negative capacity is a catchable semantic Invalid fault, returns 0,
    // and allocates nothing.
    let fatal_before = h.hooks().fatal_kinds.len();
    let bad = h
        .call::<(i32, i32), i32>("rut_runtime_value_map_new", (d.map_i32_i32 as i32, -1))
        .unwrap();
    assert_eq!(bad, 0);
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        1
    );
    assert_eq!(
        h.hooks().fatal_kinds.len(),
        fatal_before,
        "negative capacity must be catchable, not terminal"
    );
    let trap = h.call::<(), i32>("rut_runtime_fault_take", ()).unwrap();
    assert!(trap > 0);
    let trap_len = h
        .call::<(i32,), i32>("rut_runtime_trap_len", (trap,))
        .unwrap();
    let scratch = h
        .call::<(i32,), i32>("rut_runtime_temp_alloc", (1024,))
        .unwrap();
    assert!(scratch > 0);
    assert_eq!(
        h.call::<(i32, i32, i32), i32>("rut_runtime_trap_read", (trap, scratch, 1024))
            .unwrap(),
        0
    );
    let bytes = h.read_bytes(scratch as u32, trap_len as usize);
    let tp = TrapPacket::decode(&bytes).unwrap();
    assert_eq!(tp.kind(), TrapKind::Invalid);
    assert_eq!(tp.message(), b"map::with_capacity: negative capacity");
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_temp_free", (scratch,))
            .unwrap(),
        0
    );
    h.call::<(i32,), ()>("rut_runtime_trap_free", (trap,))
        .unwrap();
    assert_eq!(
        heap_used(&mut h),
        base,
        "negative capacity must not allocate a map; clearing the fault frees its trap"
    );

    // Zero capacity works and grows on demand.
    let zero = new_map(&mut h, d.map_i32_i32, 0);
    assert!(zero > 0);
    assert_eq!(map_len(&mut h, zero), 0);
    assert_eq!(map_put(&mut h, zero, 123, 456), 1);
    assert_eq!(map_get(&mut h, zero, 123, 0x200400), 1);
    assert_eq!(h.read_i64(0x200400), 456);
    release(&mut h, zero);
    assert_eq!(heap_used(&mut h), base);
}

#[test]
fn map_capacity_overflow_and_tight_limit_trap_terminal_oom() {
    let (b, d) = descriptors();
    let sd = b.build();

    let mut h = Harness::new(&sd, None);
    let r = h.call::<(i32, i32), i32>(
        "rut_runtime_value_map_new",
        (d.map_i32_i32 as i32, i32::MAX),
    );
    assert!(
        r.is_err(),
        "impossible capacity must trap terminal OOM before overflow panic"
    );
    assert_eq!(
        h.hooks().fatal_kinds.last().copied(),
        Some(TrapKind::OutOfMemory.as_u32() as i32)
    );

    let mut h = Harness::new(&sd, Some(1024));
    let r = h.call::<(i32, i32), i32>("rut_runtime_value_map_new", (d.map_i32_i32 as i32, 1024));
    assert!(
        r.is_err(),
        "map capacity beyond heap_limit must trap terminal OOM"
    );
    assert_eq!(
        h.hooks().fatal_kinds.last().copied(),
        Some(TrapKind::OutOfMemory.as_u32() as i32)
    );
}

#[test]
fn map_key_equality_is_content_for_str_bytes_and_bits_for_scalars() {
    let (b, d) = descriptors();
    let sd = b.build();
    let mut h = Harness::new(&sd, None);
    let base = heap_used(&mut h);

    // str keys: content equality, duplicate content replaces value and
    // releases the incoming duplicate key cell.
    h.write_bytes(0x200000, b"alpha");
    h.write_bytes(0x200010, b"beta");
    let map = new_map(&mut h, d.map_str_i32, 0);
    let k1 = new_str(&mut h, 0x200000, 5);
    let k2 = new_str(&mut h, 0x200000, 5);
    assert_ne!(k1, k2);
    assert_eq!(map_put(&mut h, map, k1 as i64, 10), 1);
    let used_before_dup = heap_used(&mut h);
    assert_eq!(map_put(&mut h, map, k2 as i64, 20), 0);
    assert!(
        heap_used(&mut h) < used_before_dup,
        "duplicate str key cell must be released"
    );
    assert_eq!(map_len(&mut h, map), 1);
    let lookup = new_str(&mut h, 0x200000, 5);
    assert_eq!(map_has(&mut h, map, lookup as i64), 1);
    assert_eq!(map_get(&mut h, map, lookup as i64, 0x200400), 1);
    assert_eq!(h.read_i64(0x200400), 20);
    release(&mut h, lookup);

    let kb = new_str(&mut h, 0x200010, 4);
    assert_eq!(map_put(&mut h, map, kb as i64, 30), 1);
    assert_eq!(map_len(&mut h, map), 2);
    let lookup_b = new_str(&mut h, 0x200010, 4);
    assert_eq!(map_get(&mut h, map, lookup_b as i64, 0x200400), 1);
    assert_eq!(h.read_i64(0x200400), 30);
    release(&mut h, lookup_b);

    let rem = new_str(&mut h, 0x200000, 5);
    assert_eq!(map_remove(&mut h, map, rem as i64), 1);
    release(&mut h, rem);
    assert_eq!(map_len(&mut h, map), 1);
    let gone = new_str(&mut h, 0x200000, 5);
    assert_eq!(map_has(&mut h, map, gone as i64), 0);
    release(&mut h, gone);
    release(&mut h, map);
    assert_eq!(heap_used(&mut h), base);

    // bytes keys: content equality, not cell identity.
    h.write_bytes(0x200020, b"data");
    let bmap = new_map(&mut h, d.map_bytes_i32, 0);
    let b1 = new_bytes(&mut h, 0x200020, 4);
    let b2 = new_bytes(&mut h, 0x200020, 4);
    assert_ne!(b1, b2);
    assert_eq!(map_put(&mut h, bmap, b1 as i64, 7), 1);
    let used_before_dup = heap_used(&mut h);
    assert_eq!(map_put(&mut h, bmap, b2 as i64, 8), 0);
    assert!(heap_used(&mut h) < used_before_dup);
    assert_eq!(map_len(&mut h, bmap), 1);
    let blookup = new_bytes(&mut h, 0x200020, 4);
    assert_eq!(map_has(&mut h, bmap, blookup as i64), 1);
    assert_eq!(map_get(&mut h, bmap, blookup as i64, 0x200400), 1);
    assert_eq!(h.read_i64(0x200400), 8);
    assert_eq!(map_remove(&mut h, bmap, blookup as i64), 1);
    release(&mut h, blookup);
    release(&mut h, bmap);
    assert_eq!(heap_used(&mut h), base);

    // scalar keys: bits equality for i32, i64 (high bits distinct), and bool.
    let smap = new_map(&mut h, d.map_i32_i32, 0);
    assert_eq!(map_put(&mut h, smap, 5, 10), 1);
    assert_eq!(map_put(&mut h, smap, 5, 20), 0);
    assert_eq!(map_len(&mut h, smap), 1);
    assert_eq!(map_get(&mut h, smap, 5, 0x200400), 1);
    assert_eq!(h.read_i64(0x200400), 20);
    assert_eq!(map_put(&mut h, smap, 6, 30), 1);
    assert_eq!(map_remove(&mut h, smap, 5), 1);
    assert_eq!(map_get(&mut h, smap, 5, 0x200400), 0);
    assert_eq!(map_remove(&mut h, smap, 5), 0);
    assert_eq!(map_has(&mut h, smap, 6), 1);
    release(&mut h, smap);

    let lmap = new_map(&mut h, d.map_i64_i32, 0);
    let high = 0x1_0000_0005i64;
    assert_eq!(map_put(&mut h, lmap, high, 7), 1);
    assert_eq!(map_get(&mut h, lmap, 5, 0x200400), 0);
    assert_eq!(map_get(&mut h, lmap, high, 0x200400), 1);
    assert_eq!(h.read_i64(0x200400), 7);
    assert_eq!(map_remove(&mut h, lmap, 5), 0);
    assert_eq!(map_remove(&mut h, lmap, high), 1);
    release(&mut h, lmap);

    let bmap = new_map(&mut h, d.map_bool_i32, 0);
    assert_eq!(map_put(&mut h, bmap, 1, 11), 1);
    assert_eq!(map_put(&mut h, bmap, 1, 12), 0);
    assert_eq!(map_get(&mut h, bmap, 1, 0x200400), 1);
    assert_eq!(h.read_i64(0x200400), 12);
    assert_eq!(map_put(&mut h, bmap, 0, 21), 1);
    assert_eq!(map_len(&mut h, bmap), 2);
    assert_eq!(map_get(&mut h, bmap, 0, 0x200400), 1);
    assert_eq!(h.read_i64(0x200400), 21);
    assert_eq!(map_remove(&mut h, bmap, 1), 1);
    release(&mut h, bmap);
    assert_eq!(heap_used(&mut h), base);
}

#[test]
fn unit_map_stores_keys_only_and_lookup_answers_val_zero() {
    let (b, d) = descriptors();
    let sd = b.build();
    let mut h = Harness::new(&sd, None);
    let base = heap_used(&mut h);

    h.write_bytes(0x200030, b"unit");
    let map = new_map(&mut h, d.map_str_nil, 0);
    let k = new_str(&mut h, 0x200030, 4);
    assert_eq!(map_put(&mut h, map, k as i64, 0x1234), 1);
    assert_eq!(map_len(&mut h, map), 1);
    assert_eq!(map_get(&mut h, map, k as i64, 0x200400), 1);
    assert_eq!(
        h.read_i64(0x200400),
        0,
        "unit map stores value bits as 0 regardless of put input"
    );
    assert_eq!(map_has(&mut h, map, k as i64), 1);

    let k2 = new_str(&mut h, 0x200030, 4);
    assert_eq!(map_put(&mut h, map, k2 as i64, 0x9999), 0);
    assert_eq!(map_len(&mut h, map), 1);
    let lk = new_str(&mut h, 0x200030, 4);
    assert_eq!(map_get(&mut h, map, lk as i64, 0x200400), 1);
    assert_eq!(h.read_i64(0x200400), 0);
    release(&mut h, lk);

    let rk = new_str(&mut h, 0x200030, 4);
    assert_eq!(map_remove(&mut h, map, rk as i64), 1);
    release(&mut h, rk);
    assert_eq!(map_len(&mut h, map), 0);
    let miss = new_str(&mut h, 0x200030, 4);
    assert_eq!(map_get(&mut h, map, miss as i64, 0x200400), 0);
    assert_eq!(map_has(&mut h, map, miss as i64), 0);
    release(&mut h, miss);
    release(&mut h, map);
    assert_eq!(heap_used(&mut h), base);

    // Scalar-key unit map also answers 0 on hit.
    let imap = new_map(&mut h, d.map_i32_nil, 0);
    assert_eq!(map_put(&mut h, imap, 7, 42), 1);
    assert_eq!(map_get(&mut h, imap, 7, 0x200400), 1);
    assert_eq!(h.read_i64(0x200400), 0);
    assert_eq!(map_has(&mut h, imap, 7), 1);
    assert_eq!(map_remove(&mut h, imap, 7), 1);
    release(&mut h, imap);
    assert_eq!(heap_used(&mut h), base);
}

#[test]
fn map_teardown_releases_keys_values_and_nested_refs() {
    let (b, d) = descriptors();
    let sd = b.build();
    let mut h = Harness::new(&sd, None);
    let base = heap_used(&mut h);
    h.write_bytes(0x200040, b"tk");
    h.write_bytes(0x200050, b"tv");

    // str -> str
    let map = new_map(&mut h, d.map_str_str, 0);
    let k = new_str(&mut h, 0x200040, 2);
    let v = new_str(&mut h, 0x200050, 2);
    assert_eq!(map_put(&mut h, map, k as i64, v as i64), 1);
    assert!(heap_used(&mut h) > base);
    release(&mut h, map);
    assert_eq!(
        heap_used(&mut h),
        base,
        "map teardown must release key and value refs"
    );

    // str -> array<str>: nested refs released through array teardown.
    let map = new_map(&mut h, d.map_str_arr_str, 0);
    let k = new_str(&mut h, 0x200040, 2);
    let arr = new_array(&mut h, d.arr_str, 0);
    let e = new_str(&mut h, 0x200050, 2);
    array_push(&mut h, arr, e as i64);
    release(&mut h, e); // array retains its element
    assert_eq!(map_put(&mut h, map, k as i64, arr as i64), 1);
    assert!(heap_used(&mut h) > base);
    release(&mut h, map);
    assert_eq!(
        heap_used(&mut h),
        base,
        "map teardown must release array-valued refs recursively"
    );
}

#[test]
fn map_snapshot_preserves_str_and_struct_values_after_release_and_churn() {
    let (b, d) = descriptors();
    let sd = b.build();
    let mut h = Harness::new(&sd, None);
    let base = heap_used(&mut h);

    // str-valued map snapshot.
    h.write_bytes(0x200060, b"snapkey");
    h.write_bytes(0x200070, b"snapval");
    h.write_bytes(0x200080, b"zzzzzzzz");
    let map = new_map(&mut h, d.map_str_str, 0);
    let k = new_str(&mut h, 0x200060, 7);
    let v = new_str(&mut h, 0x200070, 7);
    assert_eq!(map_put(&mut h, map, k as i64, v as i64), 1);
    let map_box = h
        .call::<(i64, i32), i32>(
            "rut_runtime_value_opaque_box",
            (map as i64, d.map_str_str as i32),
        )
        .unwrap();
    let entries_box = h
        .call::<(i32,), i32>("rut_runtime_reflect_value_entries", (map_box,))
        .unwrap();
    assert!(entries_box > 0);
    let entries_opt = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_downcast",
            (entries_box, d.arr_pair as i32),
        )
        .unwrap();
    assert!(entries_opt > 0);
    let entries = h
        .call::<(i32,), i64>("rut_runtime_value_opt_inner", (entries_opt,))
        .unwrap() as i32;
    assert_eq!(array_len(&mut h, entries), 1);
    release(&mut h, entries_opt);
    release(&mut h, entries_box);

    // Post-free allocation churn would overwrite a stolen map value cell.
    let mut churn = Vec::new();
    for _ in 0..128 {
        churn.push(new_str(&mut h, 0x200080, 8));
    }
    let lookup = new_str(&mut h, 0x200060, 7);
    assert_eq!(map_get(&mut h, map, lookup as i64, 0x200410), 1);
    let got = h.read_i64(0x200410) as i32;
    assert!(got > 0);
    assert_eq!(str_bytes(&mut h, got), b"snapval");
    release(&mut h, lookup);
    for c in churn {
        release(&mut h, c);
    }
    release(&mut h, map_box);
    assert_eq!(heap_used(&mut h), base);

    // struct-valued map snapshot.
    h.write_bytes(0x200090, b"ptkey");
    let map = new_map(&mut h, d.map_str_point, 0);
    let k = new_str(&mut h, 0x200090, 5);
    let pt = h
        .call::<(i32,), i32>("rut_runtime_value_new", (d.point as i32,))
        .unwrap();
    field_set(&mut h, pt, 0, 11);
    field_set(&mut h, pt, 1, 22);
    assert_eq!(map_put(&mut h, map, k as i64, pt as i64), 1);
    let map_box = h
        .call::<(i64, i32), i32>(
            "rut_runtime_value_opaque_box",
            (map as i64, d.map_str_point as i32),
        )
        .unwrap();
    let entries_box = h
        .call::<(i32,), i32>("rut_runtime_reflect_value_entries", (map_box,))
        .unwrap();
    assert!(entries_box > 0);
    let entries_opt = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_downcast",
            (entries_box, d.arr_pair as i32),
        )
        .unwrap();
    assert!(entries_opt > 0);
    let entries = h
        .call::<(i32,), i64>("rut_runtime_value_opt_inner", (entries_opt,))
        .unwrap() as i32;
    assert_eq!(array_len(&mut h, entries), 1);
    release(&mut h, entries_opt);
    release(&mut h, entries_box);

    let mut churn_pts = Vec::new();
    for _ in 0..128 {
        let p = h
            .call::<(i32,), i32>("rut_runtime_value_new", (d.point as i32,))
            .unwrap();
        field_set(&mut h, p, 0, 999);
        field_set(&mut h, p, 1, 888);
        churn_pts.push(p);
    }
    let lookup = new_str(&mut h, 0x200090, 5);
    assert_eq!(map_get(&mut h, map, lookup as i64, 0x200410), 1);
    let got = h.read_i64(0x200410) as i32;
    assert!(got > 0);
    assert_eq!(field_get(&mut h, got, 0), 11);
    assert_eq!(field_get(&mut h, got, 1), 22);
    release(&mut h, lookup);
    for p in churn_pts {
        release(&mut h, p);
    }
    release(&mut h, map_box);
    assert_eq!(heap_used(&mut h), base);
}

#[test]
fn nested_optional_equality_is_layer_by_layer_and_containers_remain_identity() {
    let (b, d) = descriptors();
    let sd = b.build();
    let mut h = Harness::new(&sd, None);
    let base = heap_used(&mut h);

    // Independent ??i32 boxes compare equal layer by layer.
    let a1 = new_opt(&mut h, d.opt_i32, 7);
    let wa2 = new_opt(&mut h, d.opt2_i32, a1 as i64);
    let b1 = new_opt(&mut h, d.opt_i32, 7);
    let wb2 = new_opt(&mut h, d.opt2_i32, b1 as i64);
    assert_eq!(value_equal(&mut h, wa2 as i64, wb2 as i64, d.opt2_i32), 1);

    // Unequal leaf false.
    let c1 = new_opt(&mut h, d.opt_i32, 8);
    let wc2 = new_opt(&mut h, d.opt2_i32, c1 as i64);
    assert_eq!(value_equal(&mut h, wa2 as i64, wc2 as i64, d.opt2_i32), 0);

    // Nil layers follow the optional law.
    assert_eq!(value_equal(&mut h, 0, 0, d.opt2_i32), 1);
    assert_eq!(value_equal(&mut h, wa2 as i64, 0, d.opt2_i32), 0);
    assert_eq!(value_equal(&mut h, 0, wa2 as i64, d.opt2_i32), 0);
    let sn1 = new_opt(&mut h, d.opt2_i32, 0); // Some(None) at ??i32
    let sn2 = new_opt(&mut h, d.opt2_i32, 0);
    assert_eq!(value_equal(&mut h, sn1 as i64, sn2 as i64, d.opt2_i32), 1);
    assert_eq!(value_equal(&mut h, sn1 as i64, wa2 as i64, d.opt2_i32), 0);
    // ?i32 Some(0) is present, not nil.
    let z1 = new_opt(&mut h, d.opt_i32, 0);
    let z2 = new_opt(&mut h, d.opt_i32, 0);
    assert_eq!(value_equal(&mut h, z1 as i64, z2 as i64, d.opt_i32), 1);
    assert_eq!(value_equal(&mut h, z1 as i64, 0, d.opt_i32), 0);

    // Independent ???i32 chains.
    let a_inner = new_opt(&mut h, d.opt_i32, 5);
    let a_mid = new_opt(&mut h, d.opt2_i32, a_inner as i64);
    let a_out = new_opt(&mut h, d.opt3_i32, a_mid as i64);
    let b_inner = new_opt(&mut h, d.opt_i32, 5);
    let b_mid = new_opt(&mut h, d.opt2_i32, b_inner as i64);
    let b_out = new_opt(&mut h, d.opt3_i32, b_mid as i64);
    assert_eq!(
        value_equal(&mut h, a_out as i64, b_out as i64, d.opt3_i32),
        1
    );
    let c_inner = new_opt(&mut h, d.opt_i32, 6);
    let c_mid = new_opt(&mut h, d.opt2_i32, c_inner as i64);
    let c_out = new_opt(&mut h, d.opt3_i32, c_mid as i64);
    assert_eq!(
        value_equal(&mut h, a_out as i64, c_out as i64, d.opt3_i32),
        0
    );
    // Nested nil middle layer: Some(Some(None)) independent boxes equal.
    let m1 = new_opt(&mut h, d.opt2_i32, 0);
    let o1 = new_opt(&mut h, d.opt3_i32, m1 as i64);
    let m2 = new_opt(&mut h, d.opt2_i32, 0);
    let o2 = new_opt(&mut h, d.opt3_i32, m2 as i64);
    assert_eq!(value_equal(&mut h, o1 as i64, o2 as i64, d.opt3_i32), 1);
    assert_eq!(value_equal(&mut h, o1 as i64, a_out as i64, d.opt3_i32), 0);
    assert_eq!(value_equal(&mut h, o1 as i64, 0, d.opt3_i32), 0);
    assert_eq!(value_equal(&mut h, 0, 0, d.opt3_i32), 1);

    // Optional str compares content through the optional layer.
    h.write_bytes(0x2000A0, b"abc");
    h.write_bytes(0x2000B0, b"abc");
    h.write_bytes(0x2000C0, b"abd");
    let s1 = new_str(&mut h, 0x2000A0, 3);
    let s2 = new_str(&mut h, 0x2000B0, 3);
    let s3 = new_str(&mut h, 0x2000C0, 3);
    let os1 = new_opt(&mut h, d.opt_str, s1 as i64);
    let os2 = new_opt(&mut h, d.opt_str, s2 as i64);
    let os3 = new_opt(&mut h, d.opt_str, s3 as i64);
    assert_eq!(value_equal(&mut h, os1 as i64, os2 as i64, d.opt_str), 1);
    assert_eq!(value_equal(&mut h, os1 as i64, os3 as i64, d.opt_str), 0);

    // Non-optional containers stay identity, never deep equality.
    let arr1 = new_array(&mut h, d.arr_i32, 0);
    array_push(&mut h, arr1, 1);
    array_push(&mut h, arr1, 2);
    let arr2 = new_array(&mut h, d.arr_i32, 0);
    array_push(&mut h, arr2, 1);
    array_push(&mut h, arr2, 2);
    assert_eq!(value_equal(&mut h, arr1 as i64, arr1 as i64, d.arr_i32), 1);
    assert_eq!(value_equal(&mut h, arr1 as i64, arr2 as i64, d.arr_i32), 0);

    let p1 = h
        .call::<(i32,), i32>("rut_runtime_value_new", (d.point as i32,))
        .unwrap();
    field_set(&mut h, p1, 0, 3);
    field_set(&mut h, p1, 1, 4);
    let p2 = h
        .call::<(i32,), i32>("rut_runtime_value_new", (d.point as i32,))
        .unwrap();
    field_set(&mut h, p2, 0, 3);
    field_set(&mut h, p2, 1, 4);
    assert_eq!(value_equal(&mut h, p1 as i64, p1 as i64, d.point), 1);
    assert_eq!(value_equal(&mut h, p1 as i64, p2 as i64, d.point), 0);

    let m1 = new_map(&mut h, d.map_i32_i32, 0);
    assert_eq!(map_put(&mut h, m1, 1, 2), 1);
    let m2 = new_map(&mut h, d.map_i32_i32, 0);
    assert_eq!(map_put(&mut h, m2, 1, 2), 1);
    assert_eq!(value_equal(&mut h, m1 as i64, m1 as i64, d.map_i32_i32), 1);
    assert_eq!(value_equal(&mut h, m1 as i64, m2 as i64, d.map_i32_i32), 0);

    // Release roots (nested chains release their inner boxes; arrays/maps/
    // records release their contents).
    for h_root in [
        wa2, wb2, wc2, sn1, sn2, z1, z2, a_out, b_out, c_out, o1, o2, os1, os2, os3, arr1, arr2,
        p1, p2, m1, m2,
    ] {
        release(&mut h, h_root);
    }
    assert_eq!(heap_used(&mut h), base);
}
