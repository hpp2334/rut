mod common;

use common::{Harness, StaticBuilder};
use rut_abi::hash::fnv1a64;
use rut_abi::layout::*;
use rut_abi::packet::*;
use rut_abi::shape::*;
use rut_abi::static_data::*;

fn build() -> (StaticBuilder, u32) {
    let mut b = StaticBuilder::new();
    let _arr_i32 = b.add_array("ArrI32", TY_INT32.0);
    let _map_ty = b.add_map("MapStrI32", TY_STRING.0, TY_INT32.0);
    let point = b.add_record("Point", &[("x", TY_INT32.0), ("y", TY_INT32.0)]);
    let _color = b.add_enum("Color", &[("Red", 0), ("Green", 1)]);
    let _opt_point = b.add_opt("OptPoint", point);
    let value_ty = b.add_record("Value", &[("h", TY_OPAQUE.0)]);
    let _arr_value = b.add_array("ArrValue", value_ty);
    (b, 0)
}

#[test]
fn boot_init_heap_and_value_ops() {
    let (b, _) = build();
    let sd = b.build();
    let mut h = Harness::new(&sd, None);
    let used0 = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    assert!(used0 >= 0);

    // strings
    let text = "hello wörld".as_bytes();
    h.write_bytes(0x200000, text);
    let s = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200000, text.len() as i32))
        .unwrap();
    assert!(s > 0);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_str_byte_len", (s,))
            .unwrap(),
        text.len() as i32
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_str_len", (s,))
            .unwrap(),
        11
    );
    let sptr = h.call::<(i32,), i32>("rut_runtime_str_ptr", (s,)).unwrap();
    assert_eq!(h.read_bytes(sptr as u32, text.len()), text);
    assert_eq!(
        h.call::<(i32, i32), i32>("rut_runtime_value_str_code_at", (s, 6))
            .unwrap(),
        'w' as i32
    );
    // slice "wörld" (codepoints 6..11)
    let sl = h
        .call::<(i32, i32, i32), i32>("rut_runtime_value_str_slice", (s, 6, 11))
        .unwrap();
    let sl_ptr = h.call::<(i32,), i32>("rut_runtime_str_ptr", (sl,)).unwrap();
    let sl_len = h
        .call::<(i32,), i32>("rut_runtime_str_byte_len", (sl,))
        .unwrap();
    assert_eq!(
        h.read_bytes(sl_ptr as u32, sl_len as usize),
        "wörld".as_bytes()
    );
    assert_eq!(
        h.call::<(i32, i32), i32>("rut_runtime_value_str_starts_with", (s, s))
            .unwrap(),
        1
    );
    let code = h
        .call::<(i32,), i32>("rut_runtime_value_str_from_code", (0x1f600,))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_str_len", (code,))
            .unwrap(),
        1
    );
    // concat parts in guest memory
    h.write_u32(0x200100, s as u32);
    h.write_u32(0x200104, sl as u32);
    let cat = h
        .call::<(i32, i32, i32), i32>("rut_runtime_value_str_concat", (0, 0x200100, 2))
        .unwrap();
    let cptr = h
        .call::<(i32,), i32>("rut_runtime_str_ptr", (cat,))
        .unwrap();
    let clen = h
        .call::<(i32,), i32>("rut_runtime_str_byte_len", (cat,))
        .unwrap();
    assert_eq!(
        h.read_bytes(cptr as u32, clen as usize),
        "hello wörldwörld".as_bytes()
    );

    // bytes + codec
    let by = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_bytes", (0x200000, 5))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_bytes_len", (by,))
            .unwrap(),
        5
    );
    let hex = h
        .call::<(i32,), i32>("rut_runtime_codec_hex_encode", (by,))
        .unwrap();
    let hp = h
        .call::<(i32,), i32>("rut_runtime_value_bytes_ptr", (hex,))
        .unwrap();
    assert_eq!(h.read_bytes(hp as u32, 10), b"68656c6c6f");
    let back = h
        .call::<(i32,), i32>("rut_runtime_codec_hex_decode", (hex,))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_bytes_len", (back,))
            .unwrap(),
        5
    );
    let enc8 = h
        .call::<(i32,), i32>("rut_runtime_codec_encode_utf8", (s,))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_bytes_len", (enc8,))
            .unwrap(),
        text.len() as i32
    );
    let dec = h
        .call::<(i32,), i64>("rut_runtime_codec_decode_utf8", (enc8,))
        .unwrap();
    let ok = (dec as u64 & 0xffff_ffff) as i32;
    let err = ((dec as u64 >> 32) & 0xffff_ffff) as i32;
    assert!(ok > 0 && err == 0);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_str_len", (ok,))
            .unwrap(),
        11
    );
    let lossy = h
        .call::<(i32,), i32>("rut_runtime_codec_decode_utf8_lossy", (by,))
        .unwrap();
    assert!(lossy > 0);
    let b64 = h
        .call::<(i32,), i32>("rut_runtime_codec_base64_encode", (by,))
        .unwrap();
    let bp = h
        .call::<(i32,), i32>("rut_runtime_value_bytes_ptr", (b64,))
        .unwrap();
    assert_eq!(h.read_bytes(bp as u32, 8), b"aGVsbG8=");
    let b64d = h
        .call::<(i32,), i32>("rut_runtime_codec_base64_decode", (b64,))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_bytes_len", (b64d,))
            .unwrap(),
        5
    );

    // arrays (custom desc 30)
    let arr = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_array", (30, 2))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (arr, 7))
            .unwrap(),
        0
    );
    assert_eq!(
        h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (arr, 9))
            .unwrap(),
        0
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_array_len", (arr,))
            .unwrap(),
        2
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_value_array_get", (arr, 1))
            .unwrap(),
        9
    );
    let slc = h
        .call::<(i32, i32, i32), i32>("rut_runtime_value_array_slice", (arr, 1, 2))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_array_len", (slc,))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32,), i64>("rut_runtime_value_array_pop", (arr,))
            .unwrap(),
        9
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_array_len", (arr,))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32, i32, i64), ()>("rut_runtime_value_array_set", (arr, 0, 11))
            .unwrap(),
        ()
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_value_array_get", (arr, 0))
            .unwrap(),
        11
    );

    // maps str -> i32 (desc 31)
    let map = h
        .call::<(i32, i32), i32>("rut_runtime_value_map_new", (31, 0))
        .unwrap();
    let k1 = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200000, 2))
        .unwrap(); // "he"
    let k2 = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200002, 2))
        .unwrap(); // "ll"
    assert_eq!(
        h.call::<(i32, i64, i64), i32>("rut_runtime_value_map_put", (map, k1 as i64, 5))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32, i64, i64), i32>("rut_runtime_value_map_put", (map, k2 as i64, 6))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_map_len", (map,))
            .unwrap(),
        2
    );
    assert_eq!(
        h.call::<(i32, i64), i32>("rut_runtime_value_map_has", (map, k1 as i64))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32, i64, i32), i32>("rut_runtime_value_map_get", (map, k2 as i64, 0x200200))
            .unwrap(),
        1
    );
    assert_eq!(h.read_i64(0x200200), 6);
    assert_eq!(
        h.call::<(i32, i64), i32>("rut_runtime_value_map_remove", (map, k1 as i64))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_map_len", (map,))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32, i64), i32>("rut_runtime_value_map_has", (map, k1 as i64))
            .unwrap(),
        0
    );

    // record + opt + enum + clone
    let rec = h
        .call::<(i32,), i32>("rut_runtime_value_new", (32,))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (rec, 0, 3, 0))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (rec, 1, 4, 0))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_value_field_get", (rec, 1))
            .unwrap(),
        4
    );
    let cloned = h
        .call::<(i64, i32), i64>("rut_runtime_value_clone", (rec as i64, 32))
        .unwrap();
    assert_ne!(cloned as i32, rec);
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_value_field_get", (cloned as i32, 0))
            .unwrap(),
        3
    );
    assert_eq!(
        h.call::<(i64, i64, i32), i32>("rut_runtime_value_equal", (3, 3, TY_INT32.0 as i32))
            .unwrap(),
        1
    );
    let opt = h
        .call::<(i32, i64), i32>("rut_runtime_value_new_opt", (25, 42))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_opt_tag", (opt,))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_opt_tag", (0,)).unwrap(),
        0
    );
    assert_eq!(
        h.call::<(i32,), i64>("rut_runtime_value_opt_inner", (opt,))
            .unwrap(),
        42
    );
    let color = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_enum", (33, 1))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_enum_member", (color,))
            .unwrap(),
        1
    );
    let to_str = h
        .call::<(i64, i32), i32>("rut_runtime_value_to_str", (color as i64, 33))
        .unwrap();
    let tsp = h
        .call::<(i32,), i32>("rut_runtime_str_ptr", (to_str,))
        .unwrap();
    let tsl = h
        .call::<(i32,), i32>("rut_runtime_str_byte_len", (to_str,))
        .unwrap();
    assert_eq!(h.read_bytes(tsp as u32, tsl as usize), b"Green");
    let nstr = h
        .call::<(i64, i32), i32>("rut_runtime_value_to_str", (123, TY_INT32.0 as i32))
        .unwrap();
    let np = h
        .call::<(i32,), i32>("rut_runtime_str_ptr", (nstr,))
        .unwrap();
    let nl = h
        .call::<(i32,), i32>("rut_runtime_str_byte_len", (nstr,))
        .unwrap();
    assert_eq!(h.read_bytes(np as u32, nl as usize), b"123");

    // opaque box + provider handle
    let boxed = h
        .call::<(i64, i32), i32>("rut_runtime_value_opaque_box", (7i64, TY_INT32.0 as i32))
        .unwrap();
    let down = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_downcast",
            (boxed, TY_INT32.0 as i32),
        )
        .unwrap();
    assert!(down > 0);
    assert_eq!(
        h.call::<(i32,), i64>("rut_runtime_value_opt_inner", (down,))
            .unwrap(),
        7
    );
    let bad = h
        .call::<(i32,), i32>("rut_runtime_opaque_handle", (boxed,))
        .unwrap();
    assert_eq!(bad, -1);
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        1
    );
    let f = h.call::<(), i32>("rut_runtime_fault_take", ()).unwrap();
    assert!(f > 0);
    h.call::<(i32,), ()>("rut_runtime_trap_free", (f,)).unwrap();
    let prov = h
        .call::<(i32, i32), i32>("rut_runtime_value_opaque_new_provider", (55, 0))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_opaque_handle", (prov,))
            .unwrap(),
        55
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (prov,))
        .unwrap();
    assert_eq!(h.hooks().opaque_drops, vec![55]);

    // release everything; teardown is inline and heap used shrinks immediately
    let used_before = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    for x in [
        s,
        sl,
        cat,
        by,
        hex,
        back,
        enc8,
        lossy,
        b64,
        b64d,
        arr,
        slc,
        map,
        rec,
        cloned as i32,
        opt,
        color,
        boxed,
        down,
        to_str,
        nstr,
    ] {
        h.call::<(i32,), ()>("rut_runtime_value_release", (x,))
            .unwrap();
    }
    let used1 = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    assert!(used1 < used_before);
    assert!(used1 < used0 + 1_000_000);
}

#[test]
fn weak_and_stacktrace_and_reflect_rows() {
    let mut b = StaticBuilder::new();
    let point = b.add_record("Point", &[("x", TY_INT32.0), ("y", TY_INT32.0)]);
    let value_ty = b.add_record("Value", &[("h", TY_OPAQUE.0)]);
    let arr_value = b.add_array("ArrValue", value_ty);
    let opt_point = b.add_opt("OptPoint", point);
    let f0 = b.add_trace_fn("main", 10, 1);
    let f1 = b.add_trace_fn("tiny", 20, 5);
    let site = b.add_trace_site(12, 7, f0, 3);
    b.add_trace_site(22, 9, f1, 4);
    let sd = b.build();
    let mut h = Harness::new(&sd, None);

    // weak
    let text = "weak".as_bytes();
    h.write_bytes(0x200000, text);
    let s = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200000, 4))
        .unwrap();
    let weak = h
        .call::<(i32, i32), i32>("rut_runtime_weak_new", (s, TY_STRING.0 as i32))
        .unwrap();
    assert!(weak > 0);
    let up = h
        .call::<(i32,), i32>("rut_runtime_weak_upgrade", (weak,))
        .unwrap();
    assert_eq!(up, s);
    h.call::<(i32,), ()>("rut_runtime_value_release", (up,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_value_release", (s,))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_weak_upgrade", (weak,))
            .unwrap(),
        0
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (weak,))
        .unwrap();

    // stacktrace
    h.call::<(i32,), ()>("rut_runtime_trace_push", (0,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_trace_site", (3,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_trace_push", (1,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_trace_site", (4,))
        .unwrap();
    let tr = h
        .call::<(), i32>("rut_runtime_stack_trace_capture", ())
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_stack_trace_length", (tr,))
            .unwrap(),
        2
    );
    let name0 = h
        .call::<(i32, i32), i32>("rut_runtime_stack_trace_name", (tr, 0))
        .unwrap();
    let np = h
        .call::<(i32,), i32>("rut_runtime_str_ptr", (name0,))
        .unwrap();
    let nl = h
        .call::<(i32,), i32>("rut_runtime_str_byte_len", (name0,))
        .unwrap();
    assert_eq!(h.read_bytes(np as u32, nl as usize), b"tiny");
    assert_eq!(
        h.call::<(i32, i32), i32>("rut_runtime_stack_trace_line", (tr, 0))
            .unwrap(),
        22
    );
    assert_eq!(
        h.call::<(i32, i32), i32>("rut_runtime_stack_trace_column", (tr, 0))
            .unwrap(),
        9
    );
    assert_eq!(
        h.call::<(i32, i32), i32>("rut_runtime_stack_trace_line", (tr, 1))
            .unwrap(),
        12
    );
    let rendered = h
        .call::<(i32,), i32>("rut_runtime_stack_trace_render", (tr,))
        .unwrap();
    let rp = h
        .call::<(i32,), i32>("rut_runtime_str_ptr", (rendered,))
        .unwrap();
    let rl = h
        .call::<(i32,), i32>("rut_runtime_str_byte_len", (rendered,))
        .unwrap();
    let rtext = String::from_utf8(h.read_bytes(rp as u32, rl as usize)).unwrap();
    assert!(rtext.contains("at tiny (app:22:9)"), "{rtext}");
    assert!(rtext.contains("at main (app:12:7)"), "{rtext}");
    h.call::<(), ()>("rut_runtime_trace_pop", ()).unwrap();
    h.call::<(), ()>("rut_runtime_trace_pop", ()).unwrap();

    // reflect type rows
    let pname = h
        .call::<(i32,), i32>("rut_runtime_reflect_type_name", (point as i32,))
        .unwrap();
    let pp = h
        .call::<(i32,), i32>("rut_runtime_str_ptr", (pname,))
        .unwrap();
    let pl = h
        .call::<(i32,), i32>("rut_runtime_str_byte_len", (pname,))
        .unwrap();
    assert_eq!(h.read_bytes(pp as u32, pl as usize), b"Point");
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_reflect_type_field_count", (point as i32,))
            .unwrap(),
        2
    );
    assert_eq!(
        h.call::<(i32, i32), i32>("rut_runtime_reflect_type_field_visible", (point as i32, 0))
            .unwrap(),
        1
    );
    let fname = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_type_field_name", (point as i32, 1))
        .unwrap();
    let fp = h
        .call::<(i32,), i32>("rut_runtime_str_ptr", (fname,))
        .unwrap();
    let fl = h
        .call::<(i32,), i32>("rut_runtime_str_byte_len", (fname,))
        .unwrap();
    assert_eq!(h.read_bytes(fp as u32, fl as usize), b"y");
    let fty = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_type_field_type", (point as i32, 0))
        .unwrap();
    assert!(fty > 0);
    let fbox = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_downcast",
            (fty, TY_UINT32.0 as i32),
        )
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i64>("rut_runtime_value_opt_inner", (fbox,))
            .unwrap(),
        TY_INT32.0 as i64
    );

    // reflect value views: record x=3,y=4 wrapped in opaque
    let rec = h
        .call::<(i32,), i32>("rut_runtime_value_new", (point as i32,))
        .unwrap();
    h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (rec, 0, 3, 0))
        .unwrap();
    h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (rec, 1, 4, 0))
        .unwrap();
    let boxed = h
        .call::<(i64, i32), i32>(
            "rut_runtime_value_opaque_box",
            (rec as i64 as u64 as i64, point as i32),
        )
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_reflect_value_type", (boxed,))
            .unwrap() as u32,
        point
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_reflect_value_kind", (boxed,))
            .unwrap(),
        TypeKind::Struct as i32
    );
    let fld = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_value_field", (boxed, 0))
        .unwrap();
    assert!(fld > 0);
    let val = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_downcast",
            (fld, TY_INT32.0 as i32),
        )
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i64>("rut_runtime_value_opt_inner", (val,))
            .unwrap(),
        3
    );
    // reflect build from [Value] array
    let arr = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_array", (arr_value as i32, 2))
        .unwrap();
    let b3 = h
        .call::<(i64, i32), i32>("rut_runtime_value_opaque_box", (3i64, TY_INT32.0 as i32))
        .unwrap();
    let b4 = h
        .call::<(i64, i32), i32>("rut_runtime_value_opaque_box", (4i64, TY_INT32.0 as i32))
        .unwrap();
    let v1 = h
        .call::<(i32,), i32>("rut_runtime_value_new", (value_ty as i32,))
        .unwrap();
    h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (v1, 0, b3 as i64, 0))
        .unwrap();
    let v2 = h
        .call::<(i32,), i32>("rut_runtime_value_new", (value_ty as i32,))
        .unwrap();
    h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (v2, 0, b4 as i64, 0))
        .unwrap();
    h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (arr, v1 as i64))
        .unwrap();
    h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (arr, v2 as i64))
        .unwrap();
    let arrbox = h
        .call::<(i64, i32), i32>(
            "rut_runtime_value_opaque_box",
            (arr as i64, arr_value as i32),
        )
        .unwrap();
    let built = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_build", (point as i32, arrbox))
        .unwrap();
    assert!(built > 0);
    let bf = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_value_field", (built, 1))
        .unwrap();
    let bv = h
        .call::<(i32, i32), i32>("rut_runtime_value_opaque_downcast", (bf, TY_INT32.0 as i32))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i64>("rut_runtime_value_opt_inner", (bv,))
            .unwrap(),
        4
    );
    // opt + enum rows
    let optbox = h
        .call::<(i32, i32, i32), i32>("rut_runtime_reflect_option", (opt_point as i32, 0, 0))
        .unwrap();
    assert!(optbox > 0);
    let _ = site;
}

#[test]
fn trace_site_ids_widen_to_full_u32() {
    let mut b = StaticBuilder::new();
    let f0 = b.add_trace_fn("main", 10, 1);
    let f1 = b.add_trace_fn("tiny", 20, 5);
    // Descriptor 0 carries a call-site id above u16::MAX; the fast-path
    // 1-based index lookup does not apply, so resolution walks the table
    // matching the full 32-bit fields.
    let _wide = b.add_trace_site(44, 11, f0, 70_000);
    let _second = b.add_trace_site(22, 9, f1, 4);
    let sd = b.build();
    let mut h = Harness::new(&sd, None);

    h.call::<(i32,), ()>("rut_runtime_trace_push", (f0 as i32,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_trace_site", (70_000,))
        .unwrap();
    let tr = h
        .call::<(), i32>("rut_runtime_stack_trace_capture", ())
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32), i32>("rut_runtime_stack_trace_line", (tr, 0))
            .unwrap(),
        44
    );
    assert_eq!(
        h.call::<(i32, i32), i32>("rut_runtime_stack_trace_column", (tr, 0))
            .unwrap(),
        11
    );
    h.call::<(), ()>("rut_runtime_trace_pop", ()).unwrap();

    // fault_new trace_meta 1 looks up descriptor 0 via trace_site_meta and
    // resolves (fn_id, call_site_id) = (f0, 70000) to its site position.
    let t = h
        .call::<(i32, i32, i32, i32, i32, i32), i32>(
            "rut_runtime_fault_new",
            (TrapKind::Panic.as_u32() as i32, 0, 0, 1, 2, 1),
        )
        .unwrap();
    let len = h.call::<(i32,), i32>("rut_runtime_trap_len", (t,)).unwrap();
    let dst = h
        .call::<(i32,), i32>("rut_runtime_temp_alloc", (1024,))
        .unwrap();
    h.call::<(i32, i32, i32), i32>("rut_runtime_trap_read", (t, dst, 1024))
        .unwrap();
    let bytes = h.read_bytes(dst as u32, len as usize);
    let tp = TrapPacket::decode(&bytes).unwrap();
    let site = tp.site().expect("trace_meta site");
    assert_eq!((site.line, site.column), (44, 11));
}

#[test]
fn faults_and_terminal_trap_packets() {
    let sd = StaticBuilder::new().build();
    let mut h = Harness::new(&sd, None);
    h.write_bytes(0x200000, b"boom");
    let trap = h
        .call::<(i32, i32, i32, i32, i32, i32), i32>(
            "rut_runtime_fault_new",
            (TrapKind::Panic.as_u32() as i32, 0x200000, 4, 10, 20, 0),
        )
        .unwrap();
    assert!(trap > 0);
    let len = h
        .call::<(i32,), i32>("rut_runtime_trap_len", (trap,))
        .unwrap();
    assert!(len > 24);
    let dst = h
        .call::<(i32,), i32>("rut_runtime_temp_alloc", (1024,))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32, i32), i32>("rut_runtime_trap_read", (trap, dst, 1024))
            .unwrap(),
        0
    );
    let bytes = h.read_bytes(dst as u32, len as usize);
    let tp = TrapPacket::decode(&bytes).unwrap();
    assert_eq!(tp.kind(), TrapKind::Panic);
    assert_eq!(tp.message(), b"boom");
    let site = tp.site().expect("primary site");
    assert_eq!(site.module, b"");
    assert_eq!(site.span_start, 10);
    assert_eq!(site.span_end, 20);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_temp_free", (dst,))
            .unwrap(),
        0
    );
    h.call::<(i32,), ()>("rut_runtime_fault_raise", (trap,))
        .unwrap();
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        1
    );
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_take", ()).unwrap(),
        trap
    );
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        0
    );
    // terminal trap stores scratch+slot before fatal_trap+unreachable
    let r = h.call::<(i32,), ()>("rut_runtime_terminal_trap", (trap,));
    assert!(r.is_err(), "terminal_trap must trap");
    assert_eq!(h.hooks().fatal_kinds, vec![TrapKind::Panic.as_u32() as i32]);
    let scratch = h
        .call::<(), i32>("rut_runtime_terminal_trap_take", ())
        .unwrap();
    let tlen = h
        .call::<(), i32>("rut_runtime_terminal_trap_len", ())
        .unwrap();
    assert_eq!(scratch as u32, TRAP_SCRATCH_BASE);
    let tbytes = h.read_bytes(scratch as u32, tlen as usize);
    let decoded = TrapPacket::decode(&tbytes).unwrap();
    assert_eq!(decoded.kind(), TrapKind::Panic);
    assert_eq!(decoded.message(), b"boom");
    // invalid trap handle -> Invalid kind
    let r = h.call::<(i32,), ()>("rut_runtime_terminal_trap", (0,));
    assert!(r.is_err());
    assert_eq!(
        h.hooks().fatal_kinds.last(),
        Some(&(TrapKind::Invalid.as_u32() as i32))
    );
    // terminal_fault(kind) kind-only
    let r = h.call::<(i32,), ()>(
        "rut_runtime_terminal_fault",
        (TrapKind::ShadowStackOverflow.as_u32() as i32,),
    );
    assert!(r.is_err());
    assert_eq!(
        h.hooks().fatal_kinds.last(),
        Some(&(TrapKind::ShadowStackOverflow.as_u32() as i32))
    );
}

#[test]
fn fuel_globals_exhaustion_and_saturation() {
    let sd = StaticBuilder::new().build();
    let mut h = Harness::new(&sd, None);
    assert_eq!(h.global_i64("__fuel"), -1);
    assert_eq!(h.global_i64("__fuel_used"), 0);
    // saturation at i64::MAX under uncapped sentinel
    h.set_global_i64("__fuel_used", i64::MAX - 1);
    h.write_bytes(0x200000, &[1, 2, 3, 4]);
    let by = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_bytes", (0x200000, 4))
        .unwrap();
    let _hex = h
        .call::<(i32,), i32>("rut_runtime_codec_hex_encode", (by,))
        .unwrap();
    assert_eq!(h.global_i64("__fuel_used"), i64::MAX);
    // capped fuel exhaustion traps through the engine hook
    h.set_global_i64("__fuel", 0);
    let r = h.call::<(i32,), i32>("rut_runtime_codec_hex_encode", (by,));
    assert!(r.is_err(), "fuel exhaustion must trap");
    assert_eq!(h.hooks().fuel_exhausted, 1);
    // fresh instance starts at -1/0 again
    let mut h2 = Harness::new(&sd, None);
    assert_eq!(h2.global_i64("__fuel"), -1);
    assert_eq!(h2.global_i64("__fuel_used"), 0);
    h2.set_global_i64("__fuel", 16);
    let b = h2
        .call::<(i32, i32), i32>("rut_runtime_value_new_bytes", (0x200000, 2))
        .unwrap();
    let _ = h2
        .call::<(i32,), i32>("rut_runtime_codec_hex_encode", (b,))
        .unwrap();
    assert!(h2.global_i64("__fuel") < 16);
}

#[test]
fn boot_export_call_families_are_present_and_callable() {
    let sd = StaticBuilder::new().build();
    let mut h = Harness::new(&sd, None);
    // every launcher / future primitive tolerates benign handles
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (0,))
            .unwrap(),
        -1
    );
    assert_eq!(h.call::<(i32,), i32>("rut_runtime_abort", (0,)).unwrap(), 0);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_launch", (0,)).unwrap(),
        -1
    );
    assert_eq!(h.call::<(), i32>("rut_runtime_pending", ()).unwrap(), 0);
    assert_eq!(
        h.call::<(), i64>("rut_runtime_next_deadline", ()).unwrap(),
        -1
    );
    let f = h.call::<(), i32>("rut_runtime_completer", ()).unwrap();
    assert!(f > 0);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (f,))
            .unwrap(),
        0
    );
    assert_eq!(
        h.call::<(i32, i64, i32), i32>("rut_runtime_resolve", (f, 42, TY_INT32.0 as i32))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32, i64, i32), i32>("rut_runtime_resolve", (f, 99, TY_INT32.0 as i32))
            .unwrap(),
        0
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_future_take", (f, TY_INT32.0 as i32))
            .unwrap(),
        42
    );
    assert_eq!(h.call::<(i32,), i32>("rut_runtime_abort", (f,)).unwrap(), 0);
    // sleep/advance/next_deadline
    let s = h.call::<(i64,), i32>("rut_runtime_sleep", (5,)).unwrap();
    assert!(s > 0);
    assert_eq!(
        h.call::<(), i64>("rut_runtime_next_deadline", ()).unwrap(),
        5
    );
    assert_eq!(
        h.call::<(i64,), i32>("rut_runtime_advance", (4,)).unwrap(),
        0
    );
    assert_eq!(
        h.call::<(i64,), i32>("rut_runtime_advance", (5,)).unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_future_cancelled", (s,))
            .unwrap(),
        0
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_future_take", (s, 0))
            .unwrap(),
        0
    );
    // race with manual children
    let a = h.call::<(), i32>("rut_runtime_completer", ()).unwrap();
    let b = h.call::<(), i32>("rut_runtime_completer", ()).unwrap();
    let race = h
        .call::<(i32, i32), i32>("rut_runtime_race2", (a, b))
        .unwrap();
    assert!(race > 0);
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
    // empty race faults EmptyRace
    let mut sb = StaticBuilder::new();
    let arr_ty = sb.add_array("ArrFut", 0);
    let sd2 = sb.build();
    let mut h2 = Harness::new(&sd2, None);
    let arr = h2
        .call::<(i32, i32), i32>("rut_runtime_value_new_array", (arr_ty as i32, 0))
        .unwrap();
    assert_eq!(
        h2.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        0
    );
    assert_eq!(
        h2.call::<(i32,), i32>("rut_runtime_race_all", (arr,))
            .unwrap(),
        0
    );
    assert_eq!(
        h2.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        1
    );
    let t = h2.call::<(), i32>("rut_runtime_fault_take", ()).unwrap();
    let l = h2
        .call::<(i32,), i32>("rut_runtime_trap_len", (t,))
        .unwrap();
    let d = h2
        .call::<(i32,), i32>("rut_runtime_temp_alloc", (1024,))
        .unwrap();
    h2.call::<(i32, i32, i32), i32>("rut_runtime_trap_read", (t, d, 1024))
        .unwrap();
    let bytes = h2.read_bytes(d as u32, l as usize);
    assert_eq!(
        TrapPacket::decode(&bytes).unwrap().kind(),
        TrapKind::EmptyRace
    );
}

#[test]
fn float_rows_are_callable_and_accurate_enough() {
    let sd = StaticBuilder::new().build();
    let mut h = Harness::new(&sd, None);
    let close = |got: f64, want: f64| {
        assert!(
            (got - want).abs() <= 1e-6 + want.abs() * 1e-9,
            "got {got}, want {want}"
        );
    };
    macro_rules! u64 {
        ($name:literal, $x:expr, $want:expr) => {
            close(h.call::<(f64,), f64>($name, ($x,)).unwrap(), $want);
        };
    }
    macro_rules! b64 {
        ($name:literal, $x:expr, $y:expr, $want:expr) => {
            close(h.call::<(f64, f64), f64>($name, ($x, $y)).unwrap(), $want);
        };
    }
    macro_rules! t64 {
        ($name:literal, $x:expr, $y:expr, $z:expr, $want:expr) => {
            close(
                h.call::<(f64, f64, f64), f64>($name, ($x, $y, $z)).unwrap(),
                $want,
            );
        };
    }
    u64!("rut_runtime_float_f64_sqrt", 9.0, 3.0);
    u64!("rut_runtime_float_f64_floor", 2.7, 2.0);
    u64!("rut_runtime_float_f64_ceil", 2.1, 3.0);
    u64!("rut_runtime_float_f64_round", 2.5, 3.0);
    u64!("rut_runtime_float_f64_trunc", -2.7, -2.0);
    u64!("rut_runtime_float_f64_exp", 1.0, std::f64::consts::E);
    u64!("rut_runtime_float_f64_ln", std::f64::consts::E, 1.0);
    u64!("rut_runtime_float_f64_log2", 8.0, 3.0);
    u64!("rut_runtime_float_f64_log10", 1000.0, 3.0);
    u64!(
        "rut_runtime_float_f64_sin",
        std::f64::consts::FRAC_PI_2,
        1.0
    );
    u64!("rut_runtime_float_f64_cos", 0.0, 1.0);
    u64!(
        "rut_runtime_float_f64_tan",
        std::f64::consts::FRAC_PI_4,
        1.0
    );
    u64!(
        "rut_runtime_float_f64_asin",
        0.5,
        std::f64::consts::FRAC_PI_6
    );
    u64!(
        "rut_runtime_float_f64_acos",
        0.5,
        std::f64::consts::FRAC_PI_3
    );
    u64!(
        "rut_runtime_float_f64_atan",
        1.0,
        std::f64::consts::FRAC_PI_4
    );
    u64!("rut_runtime_float_f64_sinh", 0.0, 0.0);
    u64!("rut_runtime_float_f64_cosh", 0.0, 1.0);
    u64!("rut_runtime_float_f64_tanh", 0.0, 0.0);
    b64!("rut_runtime_float_f64_pow", 2.0, 10.0, 1024.0);
    b64!(
        "rut_runtime_float_f64_atan2",
        1.0,
        1.0,
        std::f64::consts::FRAC_PI_4
    );
    b64!("rut_runtime_float_f64_hypot", 3.0, 4.0, 5.0);
    b64!("rut_runtime_float_f64_copysign", 2.0, -1.0, -2.0);
    t64!("rut_runtime_float_f64_fma", 2.0, 3.0, 4.0, 10.0);
    u64!("rut_runtime_float_f64_abs", -5.0, 5.0);
    b64!("rut_runtime_float_f64_min", 2.0, 3.0, 2.0);
    b64!("rut_runtime_float_f64_max", 2.0, 3.0, 3.0);
    u64!("rut_runtime_float_f64_signum", -4.0, -1.0);

    let close32 = |got: f32, want: f32| {
        assert!(
            (got - want).abs() <= 1e-4 + want.abs() * 1e-5,
            "got {got}, want {want}"
        );
    };
    macro_rules! u32f {
        ($name:literal, $x:expr, $want:expr) => {
            close32(h.call::<(f32,), f32>($name, ($x,)).unwrap(), $want);
        };
    }
    macro_rules! b32f {
        ($name:literal, $x:expr, $y:expr, $want:expr) => {
            close32(h.call::<(f32, f32), f32>($name, ($x, $y)).unwrap(), $want);
        };
    }
    macro_rules! t32f {
        ($name:literal, $x:expr, $y:expr, $z:expr, $want:expr) => {
            close32(
                h.call::<(f32, f32, f32), f32>($name, ($x, $y, $z)).unwrap(),
                $want,
            );
        };
    }
    u32f!("rut_runtime_float_f32_sqrt", 9.0, 3.0);
    u32f!("rut_runtime_float_f32_floor", 2.7, 2.0);
    u32f!("rut_runtime_float_f32_ceil", 2.1, 3.0);
    u32f!("rut_runtime_float_f32_round", 2.5, 3.0);
    u32f!("rut_runtime_float_f32_trunc", -2.7, -2.0);
    u32f!("rut_runtime_float_f32_exp", 1.0, std::f32::consts::E);
    u32f!("rut_runtime_float_f32_ln", std::f32::consts::E, 1.0);
    u32f!("rut_runtime_float_f32_log2", 8.0, 3.0);
    u32f!("rut_runtime_float_f32_log10", 1000.0, 3.0);
    u32f!(
        "rut_runtime_float_f32_sin",
        std::f32::consts::FRAC_PI_2,
        1.0
    );
    u32f!("rut_runtime_float_f32_cos", 0.0, 1.0);
    u32f!(
        "rut_runtime_float_f32_tan",
        std::f32::consts::FRAC_PI_4,
        1.0
    );
    u32f!(
        "rut_runtime_float_f32_asin",
        0.5,
        std::f32::consts::FRAC_PI_6
    );
    u32f!(
        "rut_runtime_float_f32_acos",
        0.5,
        std::f32::consts::FRAC_PI_3
    );
    u32f!(
        "rut_runtime_float_f32_atan",
        1.0,
        std::f32::consts::FRAC_PI_4
    );
    u32f!("rut_runtime_float_f32_sinh", 0.0, 0.0);
    u32f!("rut_runtime_float_f32_cosh", 0.0, 1.0);
    u32f!("rut_runtime_float_f32_tanh", 0.0, 0.0);
    b32f!("rut_runtime_float_f32_pow", 2.0, 10.0, 1024.0);
    b32f!(
        "rut_runtime_float_f32_atan2",
        1.0,
        1.0,
        std::f32::consts::FRAC_PI_4
    );
    b32f!("rut_runtime_float_f32_hypot", 3.0, 4.0, 5.0);
    b32f!("rut_runtime_float_f32_copysign", 2.0, -1.0, -2.0);
    t32f!("rut_runtime_float_f32_fma", 2.0, 3.0, 4.0, 10.0);
    u32f!("rut_runtime_float_f32_abs", -5.0, 5.0);
    b32f!("rut_runtime_float_f32_min", 2.0, 3.0, 2.0);
    b32f!("rut_runtime_float_f32_max", 2.0, 3.0, 3.0);
    u32f!("rut_runtime_float_f32_signum", -4.0, -1.0);
}

#[test]
fn reflect_construction_map_array_enum_opt_and_type_queries() {
    let mut b = StaticBuilder::new();
    let point = b.add_record("Point", &[("x", TY_INT32.0), ("y", TY_INT32.0)]);
    let color = b.add_enum("Color", &[("Red", 0), ("Green", 1)]);
    let arr_i32 = b.add_array("ArrI32", TY_INT32.0);
    let map_ty = b.add_map("MapStrI32", TY_STRING.0, TY_INT32.0);
    let opt_point = b.add_opt("OptPoint", point);
    let value_ty = b.add_record("Value", &[("h", TY_OPAQUE.0)]);
    let pair_ty = b.add_record("Tuple", &[("0", value_ty), ("1", value_ty)]);
    let arr_value = b.add_array("ArrValue", value_ty);
    let arr_pair = b.add_array("ArrPair", pair_ty);
    let map_str_ty = b.add_map("MapStrStr", TY_STRING.0, TY_STRING.0);
    let map_point_ty = b.add_map("MapStrPoint", TY_STRING.0, point);
    let map_arr_ty = b.add_map("MapStrArrI32", TY_STRING.0, arr_i32);
    let sd = b.build();
    let mut h = Harness::new(&sd, None);

    // helpers: make Value record wrapping an opaque box handle
    let make_value = |h: &mut Harness, bits: i64, desc: i32| -> i32 {
        let bx = h
            .call::<(i64, i32), i32>("rut_runtime_value_opaque_box", (bits, desc))
            .unwrap();
        let v = h
            .call::<(i32,), i32>("rut_runtime_value_new", (value_ty as i32,))
            .unwrap();
        h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (v, 0, bx as i64, 0))
            .unwrap();
        v
    };

    // reflect_array from boxed [Value]
    let vals = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_array", (arr_value as i32, 2))
        .unwrap();
    let v1 = make_value(&mut h, 5, TY_INT32.0 as i32);
    let v2 = make_value(&mut h, 6, TY_INT32.0 as i32);
    h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (vals, v1 as i64))
        .unwrap();
    h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (vals, v2 as i64))
        .unwrap();
    let vals_box = h
        .call::<(i64, i32), i32>(
            "rut_runtime_value_opaque_box",
            (vals as i64, arr_value as i32),
        )
        .unwrap();
    let arr_box = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_array", (arr_i32 as i32, vals_box))
        .unwrap();
    assert!(arr_box > 0);
    let arr_opt = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_downcast",
            (arr_box, arr_i32 as i32),
        )
        .unwrap();
    let arr = h
        .call::<(i32,), i64>("rut_runtime_value_opt_inner", (arr_opt,))
        .unwrap() as i32;
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_array_len", (arr,))
            .unwrap(),
        2
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_value_array_get", (arr, 1))
            .unwrap(),
        6
    );

    // reflect_enum_member + type member queries
    let enum_box = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_enum_member", (color as i32, 1))
        .unwrap();
    let enum_opt = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_downcast",
            (enum_box, color as i32),
        )
        .unwrap();
    let enum_cell = h
        .call::<(i32,), i64>("rut_runtime_value_opt_inner", (enum_opt,))
        .unwrap() as i32;
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_enum_member", (enum_cell,))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_reflect_type_member_count", (color as i32,))
            .unwrap(),
        2
    );
    let mn = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_type_member_name", (color as i32, 1))
        .unwrap();
    let mnp = h.call::<(i32,), i32>("rut_runtime_str_ptr", (mn,)).unwrap();
    let mnl = h
        .call::<(i32,), i32>("rut_runtime_str_byte_len", (mn,))
        .unwrap();
    assert_eq!(h.read_bytes(mnp as u32, mnl as usize), b"Green");

    // type elem/key/val rows box a u32 type id
    let elem_box = h
        .call::<(i32,), i32>("rut_runtime_reflect_type_element", (opt_point as i32,))
        .unwrap();
    let elem_opt = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_downcast",
            (elem_box, TY_UINT32.0 as i32),
        )
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i64>("rut_runtime_value_opt_inner", (elem_opt,))
            .unwrap(),
        point as i64
    );
    let key_box = h
        .call::<(i32,), i32>("rut_runtime_reflect_type_key_type", (map_ty as i32,))
        .unwrap();
    let key_opt = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_downcast",
            (key_box, TY_UINT32.0 as i32),
        )
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i64>("rut_runtime_value_opt_inner", (key_opt,))
            .unwrap(),
        TY_STRING.0 as i64
    );
    let val_box = h
        .call::<(i32,), i32>("rut_runtime_reflect_type_value_type", (map_ty as i32,))
        .unwrap();
    let val_opt = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_downcast",
            (val_box, TY_UINT32.0 as i32),
        )
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i64>("rut_runtime_value_opt_inner", (val_opt,))
            .unwrap(),
        TY_INT32.0 as i64
    );

    // reflect_map from boxed [(Value, Value)]
    let map_pairs = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_array", (arr_pair as i32, 1))
        .unwrap();
    let key_str = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200000, 3))
        .unwrap();
    let kv = make_value(&mut h, key_str as i64, TY_STRING.0 as i32);
    let vv = make_value(&mut h, 9, TY_INT32.0 as i32);
    let pair = h
        .call::<(i32,), i32>("rut_runtime_value_new", (pair_ty as i32,))
        .unwrap();
    h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (pair, 0, kv as i64, 0))
        .unwrap();
    h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (pair, 1, vv as i64, 0))
        .unwrap();
    h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (map_pairs, pair as i64))
        .unwrap();
    let pairs_box = h
        .call::<(i64, i32), i32>(
            "rut_runtime_value_opaque_box",
            (map_pairs as i64, arr_pair as i32),
        )
        .unwrap();
    let map_box = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_map", (map_ty as i32, pairs_box))
        .unwrap();
    assert!(map_box > 0);
    let map_opt = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_downcast",
            (map_box, map_ty as i32),
        )
        .unwrap();
    let map = h
        .call::<(i32,), i64>("rut_runtime_value_opt_inner", (map_opt,))
        .unwrap() as i32;
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_map_len", (map,))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32, i64, i32), i32>(
            "rut_runtime_value_map_get",
            (map, key_str as i64, 0x200200)
        )
        .unwrap(),
        1
    );
    assert_eq!(h.read_i64(0x200200), 9);

    // reflect_option has/false and Some of a point
    let none_box = h
        .call::<(i32, i32, i32), i32>("rut_runtime_reflect_option", (opt_point as i32, 0, 0))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_reflect_value_is_nil", (none_box,))
            .unwrap(),
        1
    );
    let rec = h
        .call::<(i32,), i32>("rut_runtime_value_new", (point as i32,))
        .unwrap();
    let rec_box = h
        .call::<(i64, i32), i32>("rut_runtime_value_opaque_box", (rec as i64, point as i32))
        .unwrap();
    let some_box = h
        .call::<(i32, i32, i32), i32>("rut_runtime_reflect_option", (opt_point as i32, 1, rec_box))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_reflect_value_is_nil", (some_box,))
            .unwrap(),
        0
    );
    let unwrapped = h
        .call::<(i32,), i32>("rut_runtime_reflect_value_unwrap", (some_box,))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_reflect_value_type", (unwrapped,))
            .unwrap() as u32,
        point
    );

    // value_get re-seals the same payload under the same type
    let got = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_value_get", (rec_box, point as i32))
        .unwrap();
    assert!(got > 0);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_reflect_value_type", (got,))
            .unwrap() as u32,
        point
    );

    // value_entries returns a boxed [(Value, Value)] array
    let entries_box = h
        .call::<(i32,), i32>("rut_runtime_reflect_value_entries", (map_box,))
        .unwrap();
    assert!(entries_box > 0);
    let entries_opt = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_downcast",
            (entries_box, arr_pair as i32),
        )
        .unwrap();
    let entries = h
        .call::<(i32,), i64>("rut_runtime_value_opt_inner", (entries_opt,))
        .unwrap() as i32;
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_array_len", (entries,))
            .unwrap(),
        1
    );
    // Release the returned optional/array/box snapshot. The map's stored value
    // must remain readable: the snapshot owns retained refs, never steals the
    // map's refs.
    h.call::<(i32,), ()>("rut_runtime_value_release", (entries_opt,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_value_release", (entries_box,))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i64, i32), i32>(
            "rut_runtime_value_map_get",
            (map, key_str as i64, 0x200208)
        )
        .unwrap(),
        1
    );
    assert_eq!(h.read_i64(0x200208), 9);

    // str-valued map snapshot: releasing the entries must leave the map's
    // value cell alive (the old seal_take path stole and freed it).
    h.write_bytes(0x200300, b"snapk");
    h.write_bytes(0x200310, b"snapv");
    h.write_bytes(0x200320, b"zzzzzzzz");
    let snap_key = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200300, 5))
        .unwrap();
    let snap_val = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200310, 5))
        .unwrap();
    let snap_map = h
        .call::<(i32, i32), i32>("rut_runtime_value_map_new", (map_str_ty as i32, 0))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i64, i64), i32>(
            "rut_runtime_value_map_put",
            (snap_map, snap_key as i64, snap_val as i64)
        )
        .unwrap(),
        1
    );
    let snap_map_box = h
        .call::<(i64, i32), i32>(
            "rut_runtime_value_opaque_box",
            (snap_map as i64, map_str_ty as i32),
        )
        .unwrap();
    let snap_entries_box = h
        .call::<(i32,), i32>("rut_runtime_reflect_value_entries", (snap_map_box,))
        .unwrap();
    let snap_entries_opt = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_downcast",
            (snap_entries_box, arr_pair as i32),
        )
        .unwrap();
    let snap_entries = h
        .call::<(i32,), i64>("rut_runtime_value_opt_inner", (snap_entries_opt,))
        .unwrap() as i32;
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_array_len", (snap_entries,))
            .unwrap(),
        1
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (snap_entries_opt,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_value_release", (snap_entries_box,))
        .unwrap();
    let mut churn = Vec::new();
    for _ in 0..64 {
        let c = h
            .call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200320, 8))
            .unwrap();
        churn.push(c);
    }
    let snap_lookup = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200300, 5))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i64, i32), i32>(
            "rut_runtime_value_map_get",
            (snap_map, snap_lookup as i64, 0x200210)
        )
        .unwrap(),
        1
    );
    let snap_got = h.read_i64(0x200210) as i32;
    assert!(snap_got > 0);
    let snap_ptr = h
        .call::<(i32,), i32>("rut_runtime_str_ptr", (snap_got,))
        .unwrap();
    let snap_len = h
        .call::<(i32,), i32>("rut_runtime_str_byte_len", (snap_got,))
        .unwrap();
    assert_eq!(h.read_bytes(snap_ptr as u32, snap_len as usize), b"snapv");
    h.call::<(i32,), ()>("rut_runtime_value_release", (snap_lookup,))
        .unwrap();
    for c in churn {
        h.call::<(i32,), ()>("rut_runtime_value_release", (c,))
            .unwrap();
    }
    h.call::<(i32,), ()>("rut_runtime_value_release", (snap_map_box,))
        .unwrap();

    // struct-valued map snapshot: post-release record churn must not corrupt
    // the map's stored struct cell.
    h.write_bytes(0x200330, b"ptkey");
    let pt_key = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200330, 5))
        .unwrap();
    let pt_val = h
        .call::<(i32,), i32>("rut_runtime_value_new", (point as i32,))
        .unwrap();
    h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (pt_val, 0, 11, 0))
        .unwrap();
    h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (pt_val, 1, 22, 0))
        .unwrap();
    let pt_map = h
        .call::<(i32, i32), i32>("rut_runtime_value_map_new", (map_point_ty as i32, 0))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i64, i64), i32>(
            "rut_runtime_value_map_put",
            (pt_map, pt_key as i64, pt_val as i64)
        )
        .unwrap(),
        1
    );
    let pt_map_box = h
        .call::<(i64, i32), i32>(
            "rut_runtime_value_opaque_box",
            (pt_map as i64, map_point_ty as i32),
        )
        .unwrap();
    let pt_entries_box = h
        .call::<(i32,), i32>("rut_runtime_reflect_value_entries", (pt_map_box,))
        .unwrap();
    let pt_entries_opt = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_downcast",
            (pt_entries_box, arr_pair as i32),
        )
        .unwrap();
    let pt_entries = h
        .call::<(i32,), i64>("rut_runtime_value_opt_inner", (pt_entries_opt,))
        .unwrap() as i32;
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_array_len", (pt_entries,))
            .unwrap(),
        1
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (pt_entries_opt,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_value_release", (pt_entries_box,))
        .unwrap();
    let mut churn_pts = Vec::new();
    for _ in 0..64 {
        let p = h
            .call::<(i32,), i32>("rut_runtime_value_new", (point as i32,))
            .unwrap();
        h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (p, 0, 999, 0))
            .unwrap();
        h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (p, 1, 888, 0))
            .unwrap();
        churn_pts.push(p);
    }
    let pt_lookup = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200330, 5))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i64, i32), i32>(
            "rut_runtime_value_map_get",
            (pt_map, pt_lookup as i64, 0x200218)
        )
        .unwrap(),
        1
    );
    let pt_got = h.read_i64(0x200218) as i32;
    assert!(pt_got > 0);
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_value_field_get", (pt_got, 0))
            .unwrap(),
        11
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_value_field_get", (pt_got, 1))
            .unwrap(),
        22
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (pt_lookup,))
        .unwrap();
    for p in churn_pts {
        h.call::<(i32,), ()>("rut_runtime_value_release", (p,))
            .unwrap();
    }
    h.call::<(i32,), ()>("rut_runtime_value_release", (pt_map_box,))
        .unwrap();

    // array-valued map snapshot: releasing entries keeps the array value and
    // its elements intact through post-free allocation churn.
    h.write_bytes(0x200340, b"arrkey");
    let arr_key = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200340, 6))
        .unwrap();
    let arr_val = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_array", (arr_i32 as i32, 0))
        .unwrap();
    h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (arr_val, 5))
        .unwrap();
    h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (arr_val, 7))
        .unwrap();
    let arr_map = h
        .call::<(i32, i32), i32>("rut_runtime_value_map_new", (map_arr_ty as i32, 0))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i64, i64), i32>(
            "rut_runtime_value_map_put",
            (arr_map, arr_key as i64, arr_val as i64)
        )
        .unwrap(),
        1
    );
    let arr_map_box = h
        .call::<(i64, i32), i32>(
            "rut_runtime_value_opaque_box",
            (arr_map as i64, map_arr_ty as i32),
        )
        .unwrap();
    let arr_entries_box = h
        .call::<(i32,), i32>("rut_runtime_reflect_value_entries", (arr_map_box,))
        .unwrap();
    let arr_entries_opt = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_downcast",
            (arr_entries_box, arr_pair as i32),
        )
        .unwrap();
    let arr_entries = h
        .call::<(i32,), i64>("rut_runtime_value_opt_inner", (arr_entries_opt,))
        .unwrap() as i32;
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_array_len", (arr_entries,))
            .unwrap(),
        1
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (arr_entries_opt,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_value_release", (arr_entries_box,))
        .unwrap();
    let mut churn_arrs = Vec::new();
    for _ in 0..64 {
        let a = h
            .call::<(i32, i32), i32>("rut_runtime_value_new_array", (arr_i32 as i32, 0))
            .unwrap();
        h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (a, 111))
            .unwrap();
        churn_arrs.push(a);
    }
    let arr_lookup = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200340, 6))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i64, i32), i32>(
            "rut_runtime_value_map_get",
            (arr_map, arr_lookup as i64, 0x200220)
        )
        .unwrap(),
        1
    );
    let arr_got = h.read_i64(0x200220) as i32;
    assert!(arr_got > 0);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_array_len", (arr_got,))
            .unwrap(),
        2
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_value_array_get", (arr_got, 0))
            .unwrap(),
        5
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_value_array_get", (arr_got, 1))
            .unwrap(),
        7
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (arr_lookup,))
        .unwrap();
    for a in churn_arrs {
        h.call::<(i32,), ()>("rut_runtime_value_release", (a,))
            .unwrap();
    }
    h.call::<(i32,), ()>("rut_runtime_value_release", (arr_map_box,))
        .unwrap();

    // weak clear / downgrade
    let w = h
        .call::<(i32, i32), i32>("rut_runtime_weak_downgrade", (rec, point as i32))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_weak_upgrade", (w,))
            .unwrap(),
        rec
    );
    h.call::<(i32,), ()>("rut_runtime_weak_clear", (w,))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_weak_upgrade", (w,))
            .unwrap(),
        0
    );
}

#[test]
fn fault_new_trace_meta_root_frame_and_invalid_kind() {
    let mut b = StaticBuilder::new();
    let _f0 = b.add_trace_fn("main", 1, 1);
    let _site = b.add_trace_site(44, 11, 0, 2);
    let sd = b.build();
    let mut h = Harness::new(&sd, None);
    // valid trace_meta index 0 becomes the root frame
    let t = h
        .call::<(i32, i32, i32, i32, i32, i32), i32>(
            "rut_runtime_fault_new",
            (TrapKind::Panic.as_u32() as i32, 0, 0, 1, 2, 0),
        )
        .unwrap();
    let t2 = h
        .call::<(i32, i32, i32, i32, i32, i32), i32>(
            "rut_runtime_fault_new",
            (TrapKind::Panic.as_u32() as i32, 0, 0, 1, 2, 1),
        )
        .unwrap();
    assert!(t > 0 && t2 > 0);
    let l2 = h
        .call::<(i32,), i32>("rut_runtime_trap_len", (t2,))
        .unwrap();
    let d = h
        .call::<(i32,), i32>("rut_runtime_temp_alloc", (1024,))
        .unwrap();
    h.call::<(i32, i32, i32), i32>("rut_runtime_trap_read", (t2, d, 1024))
        .unwrap();
    let bytes = h.read_bytes(d as u32, l2 as usize);
    let tp = TrapPacket::decode(&bytes).unwrap();
    let site = tp.site().expect("primary site from trace_meta");
    assert_eq!((site.line, site.column), (44, 11));
    assert_eq!((site.span_start, site.span_end), (1, 2));
    assert_eq!(tp.frame_count(), 0);
    // invalid trace_meta index -> Invalid trap kind
    let bad_meta = h
        .call::<(i32, i32, i32, i32, i32, i32), i32>(
            "rut_runtime_fault_new",
            (TrapKind::Panic.as_u32() as i32, 0, 0, 1, 2, 99),
        )
        .unwrap();
    let l = h
        .call::<(i32,), i32>("rut_runtime_trap_len", (bad_meta,))
        .unwrap();
    h.call::<(i32, i32, i32), i32>("rut_runtime_trap_read", (bad_meta, d, 1024))
        .unwrap();
    let bytes = h.read_bytes(d as u32, l as usize);
    assert_eq!(
        TrapPacket::decode(&bytes).unwrap().kind(),
        TrapKind::Invalid
    );
    // unknown kind -> Invalid
    let bad_kind = h
        .call::<(i32, i32, i32, i32, i32, i32), i32>("rut_runtime_fault_new", (500, 0, 0, 0, 0, 0))
        .unwrap();
    let l = h
        .call::<(i32,), i32>("rut_runtime_trap_len", (bad_kind,))
        .unwrap();
    h.call::<(i32, i32, i32), i32>("rut_runtime_trap_read", (bad_kind, d, 1024))
        .unwrap();
    let bytes = h.read_bytes(d as u32, l as usize);
    assert_eq!(
        TrapPacket::decode(&bytes).unwrap().kind(),
        TrapKind::Invalid
    );
}

#[test]
fn site_set_and_raise_fault_carry_site_and_shadow_frames() {
    let mut b = StaticBuilder::new();
    let f0 = b.add_trace_fn("main", 10, 1);
    let f1 = b.add_trace_fn("helper", 20, 5);
    let _s0 = b.add_trace_site(12, 7, f0, 3);
    let _s1 = b.add_trace_site(22, 9, f1, 4);
    let sd = b.build();
    let mut h = Harness::new(&sd, None);
    h.call::<(i32,), ()>("rut_runtime_trace_push", (f0 as i32,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_trace_site", (3,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_trace_push", (f1 as i32,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_trace_site", (4,))
        .unwrap();
    h.call::<(i32, i32, i32), ()>("rut_runtime_site_set", (100, 200, 1))
        .unwrap();
    h.call::<(i32, i32), i32>("rut_runtime_check_length", (1, -1))
        .unwrap();
    let trap = h.call::<(), i32>("rut_runtime_fault_take", ()).unwrap();
    let len = h
        .call::<(i32,), i32>("rut_runtime_trap_len", (trap,))
        .unwrap();
    let dst = h
        .call::<(i32,), i32>("rut_runtime_temp_alloc", (1024,))
        .unwrap();
    h.call::<(i32, i32, i32), i32>("rut_runtime_trap_read", (trap, dst, 1024))
        .unwrap();
    let bytes = h.read_bytes(dst as u32, len as usize);
    let tp = TrapPacket::decode(&bytes).unwrap();
    assert_eq!(tp.kind(), TrapKind::Invalid);
    let site = tp.site().expect("site register became primary site");
    assert_eq!(site.module, b"");
    assert_eq!((site.span_start, site.span_end), (100, 200));
    assert_eq!((site.line, site.column), (12, 7));
    assert_eq!(tp.frame_count(), 2);
    let f_inner = tp.frame(0).unwrap();
    assert_eq!((f_inner.line, f_inner.column), (22, 9));
    let f_outer = tp.frame(1).unwrap();
    assert_eq!((f_outer.line, f_outer.column), (12, 7));
    h.call::<(i32,), i32>("rut_runtime_temp_free", (dst,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_trap_free", (trap,))
        .unwrap();
}

#[test]
fn remaining_value_and_reflect_rows_are_callable() {
    let mut b = StaticBuilder::new();
    let arr_i32 = b.add_array("ArrI32", TY_INT32.0);
    let point = b.add_record("Point", &[("x", TY_INT32.0), ("y", TY_INT32.0)]);
    let color = b.add_enum("Color", &[("Red", 0), ("Green", 1)]);
    let sd = b.build();
    let mut h = Harness::new(&sd, None);

    // value_move moves an 8-byte slot and zeroes the source
    h.write_bytes(0x200000, &42i64.to_le_bytes());
    h.call::<(i32, i32, i32), ()>("rut_runtime_value_move", (0x200000, 0x200008, 0))
        .unwrap();
    assert_eq!(h.read_i64(0x200008), 42);
    assert_eq!(h.read_i64(0x200000), 0);
    // hash / equal / tuple / field_count
    let h1 = h
        .call::<(i64, i32), i64>("rut_runtime_value_hash", (5, TY_INT32.0 as i32))
        .unwrap();
    let h2 = h
        .call::<(i64, i32), i64>("rut_runtime_value_hash", (5, TY_INT32.0 as i32))
        .unwrap();
    assert_eq!(h1, h2);
    let tup = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_tuple", (point as i32, 2))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_field_count", (tup,))
            .unwrap(),
        2
    );
    let nil_box = h
        .call::<(i64, i32), i32>("rut_runtime_value_opaque_box", (0, TY_NIL.0 as i32))
        .unwrap();
    assert_ne!(nil_box, 0);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_reflect_value_kind", (nil_box,))
            .unwrap(),
        TypeKind::Nil as i32
    );
    assert_eq!(
        h.call::<(i32, i32), i32>("rut_runtime_value_opaque_new_provider", (0, 0))
            .unwrap(),
        0
    );

    // reflect rows: len/at/set_field/enum_member/type_of/is_same_type/dispatch
    let arr = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_array", (arr_i32 as i32, 0))
        .unwrap();
    h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (arr, 11))
        .unwrap();
    h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (arr, 12))
        .unwrap();
    let arr_box = h
        .call::<(i64, i32), i32>("rut_runtime_value_opaque_box", (arr as i64, arr_i32 as i32))
        .unwrap();
    let len_box = h
        .call::<(i32,), i32>("rut_runtime_reflect_value_length", (arr_box,))
        .unwrap();
    let len_opt = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_downcast",
            (len_box, TY_INT32.0 as i32),
        )
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i64>("rut_runtime_value_opt_inner", (len_opt,))
            .unwrap(),
        2
    );
    let at_box = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_value_at", (arr_box, 1))
        .unwrap();
    let at_opt = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_downcast",
            (at_box, TY_INT32.0 as i32),
        )
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i64>("rut_runtime_value_opt_inner", (at_opt,))
            .unwrap(),
        12
    );
    let rec = h
        .call::<(i32,), i32>("rut_runtime_value_new", (point as i32,))
        .unwrap();
    let rec_box = h
        .call::<(i64, i32), i32>("rut_runtime_value_opaque_box", (rec as i64, point as i32))
        .unwrap();
    let x_box = h
        .call::<(i64, i32), i32>("rut_runtime_value_opaque_box", (99, TY_INT32.0 as i32))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32, i32), i32>("rut_runtime_reflect_value_set_field", (rec_box, 0, x_box))
            .unwrap(),
        1
    );
    let got_x = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_value_field", (rec_box, 0))
        .unwrap();
    let got_opt = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_downcast",
            (got_x, TY_INT32.0 as i32),
        )
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i64>("rut_runtime_value_opt_inner", (got_opt,))
            .unwrap(),
        99
    );
    let enum_box = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_enum_member", (color as i32, 1))
        .unwrap();
    let enum_opt = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_downcast",
            (enum_box, color as i32),
        )
        .unwrap();
    let enum_cell = h
        .call::<(i32,), i64>("rut_runtime_value_opt_inner", (enum_opt,))
        .unwrap() as i32;
    let enum_cell_box = h
        .call::<(i64, i32), i32>(
            "rut_runtime_value_opaque_box",
            (enum_cell as i64, color as i32),
        )
        .unwrap();
    let name = h
        .call::<(i32,), i32>("rut_runtime_reflect_value_enum_member", (enum_cell_box,))
        .unwrap();
    let np = h
        .call::<(i32,), i32>("rut_runtime_str_ptr", (name,))
        .unwrap();
    let nl = h
        .call::<(i32,), i32>("rut_runtime_str_byte_len", (name,))
        .unwrap();
    assert_eq!(h.read_bytes(np as u32, nl as usize), b"Green");
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_reflect_type_kind", (point as i32,))
            .unwrap(),
        TypeKind::Struct as i32
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_reflect_type_field_count", (point as i32,))
            .unwrap(),
        2
    );
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_reflect_type_of", (11,))
            .unwrap(),
        11
    );
    assert_eq!(
        h.call::<(i32, i32), i32>("rut_runtime_reflect_is_same_type", (5, 5))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32, i32, i32, i32), i32>("rut_runtime_reflect_dispatch", (0, 0, -1, 0))
            .unwrap(),
        0
    );
}

#[test]
fn enum_clone_and_array_push_retain_ref_payloads() {
    let mut b = StaticBuilder::new();
    let color = b.add_enum("Color", &[("Red", 0), ("Green", 1)]);
    let arr_ty = b.add_array("ArrColor", color);
    let sd = b.build();
    let mut h = Harness::new(&sd, None);

    // clone retains the dynamic Enum cell; dropping the source leaves the
    // clone valid until its own release.
    let e = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_enum", (color as i32, 1))
        .unwrap();
    let clone = h
        .call::<(i64, i32), i64>("rut_runtime_value_clone", (e as i64, color as i32))
        .unwrap() as i32;
    h.call::<(i32,), ()>("rut_runtime_value_release", (e,))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_enum_member", (clone,))
            .unwrap(),
        1
    );
    let used_before = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    h.call::<(i32,), ()>("rut_runtime_value_release", (clone,))
        .unwrap();
    assert!(h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap() < used_before);

    // ArrPush retains a ref element: dropping the caller's enum keeps the
    // array's element alive until the array itself dies.
    let arr = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_array", (arr_ty as i32, 0))
        .unwrap();
    let elem = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_enum", (color as i32, 0))
        .unwrap();
    h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (arr, elem as i64))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_value_release", (elem,))
        .unwrap();
    let got = h
        .call::<(i32, i32), i64>("rut_runtime_value_array_get", (arr, 0))
        .unwrap() as i32;
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_enum_member", (got,))
            .unwrap(),
        0
    );
    let used_before_arr = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    h.call::<(i32,), ()>("rut_runtime_value_release", (arr,))
        .unwrap();
    assert!(h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap() < used_before_arr);
}

#[test]
fn reflect_dispatch_uses_explicit_vtable_entry_table_and_stages_args() {
    let mut b = StaticBuilder::new();
    let value_ty = b.add_record("Value", &[("h", TY_OPAQUE.0)]);
    let arr_value = b.add_array("ArrValue", value_ty);
    let vt = b.add_vtable(0, &[(2, TY_INT32.0)]);
    assert_eq!(vt, 0);
    let sd = b.build();
    let mut h = Harness::new(&sd, None);
    h.set_table_iface(2);

    let vbox = h
        .call::<(i64, i32), i32>("rut_runtime_value_opaque_box", (7, TY_INT32.0 as i32))
        .unwrap();
    let vrec = h
        .call::<(i32,), i32>("rut_runtime_value_new", (value_ty as i32,))
        .unwrap();
    h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (vrec, 0, vbox as i64, 0))
        .unwrap();
    let arr = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_array", (arr_value as i32, 1))
        .unwrap();
    h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (arr, vrec as i64))
        .unwrap();
    let args = h
        .call::<(i64, i32), i32>(
            "rut_runtime_value_opaque_box",
            (arr as i64, arr_value as i32),
        )
        .unwrap();
    let out = h
        .call::<(i32, i32, i32, i32), i32>("rut_runtime_reflect_dispatch", (0, 0, 0, args))
        .unwrap();
    assert_eq!(out, 0);
    let call = {
        let g = h.hooks();
        g.iface_calls.first().cloned().expect("iface thunk invoked")
    };
    assert!(call.0 > 0);
    let bytes = call.1;
    let hdr = PacketHeader::decode(&bytes).unwrap();
    assert_eq!(hdr.status, RutPacketStatus::Ok as u32);
    assert_eq!(hdr.opaque_ref_count, 0);
    assert_eq!(hdr.payload_len, 4);
    assert_eq!(&bytes[PACKET_HEADER_BYTES..], &7i32.to_le_bytes());
}

#[test]
fn byte_copy_equality_and_hash_charge_chunked_fuel() {
    let sd = StaticBuilder::new().build();
    let mut h = Harness::new(&sd, None);
    h.write_bytes(0x200000, &[7u8; 512]);
    let used0 = h.global_i64("__fuel_used");
    let b = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_bytes", (0x200000, 512))
        .unwrap();
    let used1 = h.global_i64("__fuel_used");
    assert!(
        used1 >= used0 + 8,
        "512-byte copy must charge 8 chunks: {used0} -> {used1}"
    );
    assert_eq!(
        h.call::<(i64, i64, i32), i32>(
            "rut_runtime_value_equal",
            (b as i64, b as i64, TY_BYTES.0 as i32)
        )
        .unwrap(),
        1
    );
    let used2 = h.global_i64("__fuel_used");
    assert!(
        used2 >= used1 + 8,
        "512-byte equality must charge 8 chunks: {used1} -> {used2}"
    );
    let _ = h
        .call::<(i64, i32), i64>("rut_runtime_value_hash", (b as i64, TY_BYTES.0 as i32))
        .unwrap();
    let used3 = h.global_i64("__fuel_used");
    assert!(
        used3 >= used2 + 8,
        "512-byte hash must charge 8 chunks: {used2} -> {used3}"
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (b,))
        .unwrap();
}

#[test]
fn field_zeroing_array_slice_and_map_remove_charge_fuel() {
    let mut b = StaticBuilder::new();
    let point = b.add_record("Point", &[("x", TY_INT32.0), ("y", TY_INT32.0)]);
    let arr_ty = b.add_array("ArrI32", TY_INT32.0);
    let map_ty = b.add_map("MapI32I32", TY_INT32.0, TY_INT32.0);
    let sd = b.build();
    let mut h = Harness::new(&sd, None);

    // zeroing a guest-sized tuple charges one checkpoint per field
    let used0 = h.global_i64("__fuel_used");
    let rec = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_tuple", (point as i32, 128))
        .unwrap();
    let used1 = h.global_i64("__fuel_used");
    assert!(
        used1 >= used0 + 128,
        "tuple zeroing charged {used0}->{used1}"
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (rec,))
        .unwrap();

    // slicing a 64-element array must charge only the 2-element window, not
    // the whole backing vector.
    let arr = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_array", (arr_ty as i32, 64))
        .unwrap();
    for i in 0..64i64 {
        h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (arr, i))
            .unwrap();
    }
    let used2 = h.global_i64("__fuel_used");
    let slice = h
        .call::<(i32, i32, i32), i32>("rut_runtime_value_array_slice", (arr, 10, 12))
        .unwrap();
    let used3 = h.global_i64("__fuel_used");
    assert!(
        (2..=8).contains(&(used3 - used2)),
        "2-element slice charged {} (backing length 64)",
        used3 - used2
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (slice,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_value_release", (arr,))
        .unwrap();

    // scalar-key map lookup/remove charge deterministic FNV hash/probe fuel,
    // not a linear per-entry scan over a larger table.
    let map = h
        .call::<(i32, i32), i32>("rut_runtime_value_map_new", (map_ty as i32, 0))
        .unwrap();
    let n: i64 = 4096;
    for i in 0..n {
        assert_eq!(
            h.call::<(i32, i64, i64), i32>("rut_runtime_value_map_put", (map, i, i + 1))
                .unwrap(),
            1
        );
    }
    // deterministic FNV-1a over the little-endian scalar bits
    let probe = n + 12345;
    assert_eq!(
        h.call::<(i64, i32), i64>("rut_runtime_value_hash", (probe, TY_INT64.0 as i32))
            .unwrap(),
        fnv1a64(&probe.to_le_bytes()) as i64
    );
    let used4 = h.global_i64("__fuel_used");
    assert_eq!(
        h.call::<(i32, i64), i32>("rut_runtime_value_map_has", (map, probe))
            .unwrap(),
        0
    );
    let used5 = h.global_i64("__fuel_used");
    let has_fuel = used5 - used4;
    assert!(
        has_fuel > 0,
        "absent map lookup must charge hash/probe fuel"
    );
    assert!(
        has_fuel < n,
        "absent lookup on a {n}-entry map charged {has_fuel} fuel; \
         expected O(1) hash/probe, not a linear scan"
    );
    let used6 = h.global_i64("__fuel_used");
    assert_eq!(
        h.call::<(i32, i64), i32>("rut_runtime_value_map_remove", (map, probe))
            .unwrap(),
        0
    );
    let used7 = h.global_i64("__fuel_used");
    let remove_fuel = used7 - used6;
    assert!(
        remove_fuel > 0,
        "absent map remove must charge hash/probe fuel"
    );
    assert!(
        remove_fuel < n,
        "absent remove on a {n}-entry map charged {remove_fuel} fuel; \
         expected O(1) hash/probe, not a linear scan"
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (map,))
        .unwrap();
}

#[test]
fn host_packet_copy_fault_bound_and_codec_scan_charge_fuel() {
    let sd = StaticBuilder::new().build();
    let mut h = Harness::new(&sd, None);
    // host future immediate packet copy: 512-byte Bytes payload is copied and
    // decoded with chunked charges.
    let payload_len = 4 + 512usize;
    let hdr = PacketHeader::new(RutPacketStatus::Ok, payload_len as u32, 0);
    let mut pkt = vec![0u8; PACKET_HEADER_BYTES + payload_len];
    hdr.encode(&mut pkt).unwrap();
    pkt[PACKET_HEADER_BYTES..PACKET_HEADER_BYTES + 4].copy_from_slice(&512u32.to_le_bytes());
    for b in &mut pkt[PACKET_HEADER_BYTES + 4..] {
        *b = 3;
    }
    {
        let mut g = h.hooks();
        g.host_future_status = 1;
        g.host_future_len = pkt.len() as i64;
        g.host_future_packet = pkt;
    }
    let used0 = h.global_i64("__fuel_used");
    let f = h
        .call::<(i32, i32), i32>("rut_runtime_future_from_host", (21, TY_BYTES.0 as i32))
        .unwrap();
    let used1 = h.global_i64("__fuel_used");
    assert!(
        used1 >= used0 + 10,
        "host packet copy charged {used0}->{used1}"
    );
    h.call::<(i32,), ()>("rut_runtime_future_release", (f,))
        .unwrap();

    // fault_new pre-bounds and charges only the 16 KiB message window even for
    // a much larger guest slice.
    let big = vec![b'a'; 100_000];
    h.write_bytes(0x200000, &big);
    let used2 = h.global_i64("__fuel_used");
    let trap = h
        .call::<(i32, i32, i32, i32, i32, i32), i32>(
            "rut_runtime_fault_new",
            (TrapKind::Panic.as_u32() as i32, 0x200000, 100_000, 0, 0, 0),
        )
        .unwrap();
    let used3 = h.global_i64("__fuel_used");
    let delta = used3 - used2;
    assert!(
        (200..=300).contains(&delta),
        "bounded fault message charge was {delta}"
    );
    h.call::<(i32,), ()>("rut_runtime_trap_free", (trap,))
        .unwrap();

    // codec utf8 decode scan and re-copy are charged
    h.write_bytes(0x200000, &[b'x'; 512]);
    let by = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_bytes", (0x200000, 512))
        .unwrap();
    let used4 = h.global_i64("__fuel_used");
    let _s = h
        .call::<(i32,), i64>("rut_runtime_codec_decode_utf8", (by,))
        .unwrap();
    let used5 = h.global_i64("__fuel_used");
    assert!(
        used5 >= used4 + 16,
        "codec scan/copy charged {used4}->{used5}"
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (by,))
        .unwrap();
}

#[test]
fn resolve_carries_full_u64_value_bits() {
    let sd = StaticBuilder::new().build();
    let mut h = Harness::new(&sd, None);
    let f = h.call::<(), i32>("rut_runtime_completer", ()).unwrap();
    let bits = 0xfedc_ba98_7654_3210u64 as i64;
    assert_eq!(
        h.call::<(i32, i64, i32), i32>("rut_runtime_resolve", (f, bits, TY_INT64.0 as i32))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_future_take", (f, TY_INT64.0 as i32))
            .unwrap(),
        bits
    );
    h.call::<(i32,), ()>("rut_runtime_future_release", (f,))
        .unwrap();

    let f2 = h.call::<(), i32>("rut_runtime_completer", ()).unwrap();
    let pattern = 0x7ff8_0000_0000_0001u64 as i64;
    assert_eq!(
        h.call::<(i32, i64, i32), i32>("rut_runtime_resolve", (f2, pattern, TY_FLOAT64.0 as i32))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_future_take", (f2, TY_FLOAT64.0 as i32))
            .unwrap(),
        pattern
    );
    h.call::<(i32,), ()>("rut_runtime_future_release", (f2,))
        .unwrap();
}

fn take_fault(h: &mut Harness) -> (TrapKind, String) {
    assert_eq!(
        h.call::<(), i32>("rut_runtime_fault_pending", ()).unwrap(),
        1
    );
    let f = h.call::<(), i32>("rut_runtime_fault_take", ()).unwrap();
    let len = h.call::<(i32,), i32>("rut_runtime_trap_len", (f,)).unwrap();
    let dst = h
        .call::<(i32,), i32>("rut_runtime_temp_alloc", (4096,))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32, i32), i32>("rut_runtime_trap_read", (f, dst, 4096))
            .unwrap(),
        0
    );
    let bytes = h.read_bytes(dst as u32, len as usize);
    h.call::<(i32,), i32>("rut_runtime_temp_free", (dst,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_trap_free", (f,)).unwrap();
    let tp = TrapPacket::decode(&bytes).unwrap();
    (tp.kind(), String::from_utf8(tp.message().to_vec()).unwrap())
}

#[test]
fn length_text_weak_and_unbox_laws() {
    let sd = StaticBuilder::new().build();
    let mut h = Harness::new(&sd, None);

    // check_length: only ops 1 and 3, returns n on non-negative input.
    assert_eq!(
        h.call::<(i32, i32), i32>("rut_runtime_check_length", (1, 0))
            .unwrap(),
        0
    );
    assert_eq!(
        h.call::<(i32, i32), i32>("rut_runtime_check_length", (3, 7))
            .unwrap(),
        7
    );
    assert_eq!(
        h.call::<(i32, i32), i32>("rut_runtime_check_length", (1, -2))
            .unwrap(),
        0
    );
    let (kind, msg) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::Invalid);
    assert_eq!(msg, "array repeat: negative count (-2)");
    assert_eq!(
        h.call::<(i32, i32), i32>("rut_runtime_check_length", (3, -5))
            .unwrap(),
        0
    );
    let (kind, msg) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::Invalid);
    assert_eq!(msg, "bytes.zeroed: negative length (-5)");
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_bytes_zeroed", (-1,))
            .unwrap(),
        0
    );
    let (kind, msg) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::Invalid);
    assert_eq!(msg, "bytes.zeroed: negative length (-1)");

    // string::from_code accepts scalar boundaries and faults on non-scalars.
    for code in [0u32, 0xD7FF, 0xE000, 0x10FFFF] {
        let s = h
            .call::<(i32,), i32>("rut_runtime_value_str_from_code", (code as i32,))
            .unwrap();
        assert!(s > 0, "valid scalar {code:#x} must succeed");
    }
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_str_from_code", (0xD800,))
            .unwrap(),
        0
    );
    let (kind, msg) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::Invalid);
    assert_eq!(msg, "string::from_code: not a Unicode scalar value: 0xd800");
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_str_from_code", (0x110000,))
            .unwrap(),
        0
    );
    let (kind, msg) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::Invalid);
    assert_eq!(
        msg,
        "string::from_code: not a Unicode scalar value: 0x110000"
    );

    // decode_utf8 exact message.
    h.write_bytes(0x200000, &[104, 255, 108]);
    let by = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_bytes", (0x200000, 3))
        .unwrap();
    let dec = h
        .call::<(i32,), i64>("rut_runtime_codec_decode_utf8", (by,))
        .unwrap();
    let err = ((dec as u64 >> 32) & 0xffff_ffff) as i32;
    assert!(err > 0);
    let ep = h
        .call::<(i32,), i32>("rut_runtime_str_ptr", (err,))
        .unwrap();
    let el = h
        .call::<(i32,), i32>("rut_runtime_str_byte_len", (err,))
        .unwrap();
    assert_eq!(
        h.read_bytes(ep as u32, el as usize),
        b"invalid UTF-8 at octet 1"
    );

    // weak_new validates descriptor before handle.
    for (value, desc, want) in [
        (0, 0, "Weak::new: nil has no cell to watch"),
        (5, 0, "Weak::new: invalid value handle"),
        (
            0,
            TY_INT32.0,
            "Weak::new needs a reference type — `int32` is not one",
        ),
        (
            5,
            TY_INT32.0,
            "Weak::new needs a reference type — `int32` is not one",
        ),
        (0, TY_STRING.0, "Weak::new: nil has no cell to watch"),
        (0x200000, TY_STRING.0, "Weak::new: invalid value handle"),
    ] {
        assert_eq!(
            h.call::<(i32, i32), i32>("rut_runtime_weak_new", (value, desc as i32))
                .unwrap(),
            0
        );
        let (kind, msg) = take_fault(&mut h);
        assert_eq!(kind, TrapKind::Invalid, "{value}/{desc}: {msg}");
        assert_eq!(msg, want);
    }

    // opaque unbox: match returns retained payload bits; mismatch names both
    // requested and actual types; provider-hosted boxes name that case.
    h.write_bytes(0x200010, b"held");
    let s = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200010, 4))
        .unwrap();
    let boxed = h
        .call::<(i64, i32), i32>(
            "rut_runtime_value_opaque_box",
            (s as i64, TY_STRING.0 as i32),
        )
        .unwrap();
    let got = h
        .call::<(i32, i32), i64>(
            "rut_runtime_value_opaque_unbox",
            (boxed, TY_STRING.0 as i32),
        )
        .unwrap();
    assert_eq!(got as i32, s);
    // One retained ref from unbox + one from the box: dropping the source and
    // box keeps the returned handle alive.
    h.call::<(i32,), ()>("rut_runtime_value_release", (s,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_value_release", (boxed,))
        .unwrap();
    let gp = h
        .call::<(i32,), i32>("rut_runtime_str_ptr", (got as i32,))
        .unwrap();
    let gl = h
        .call::<(i32,), i32>("rut_runtime_str_byte_len", (got as i32,))
        .unwrap();
    assert_eq!(h.read_bytes(gp as u32, gl as usize), b"held");
    h.call::<(i32,), ()>("rut_runtime_value_release", (got as i32,))
        .unwrap();

    let ibox = h
        .call::<(i64, i32), i32>("rut_runtime_value_opaque_box", (7, TY_INT32.0 as i32))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32), i64>(
            "rut_runtime_value_opaque_unbox",
            (ibox, TY_FLOAT64.0 as i32)
        )
        .unwrap(),
        0
    );
    let (kind, msg) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::BadUnbox);
    assert_eq!(
        msg,
        "BadUnbox: cannot recover `float64` from erased box holding `int32`"
    );
    let prov = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_new_provider",
            (55, TY_OPAQUE.0 as i32),
        )
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_value_opaque_unbox", (prov, TY_STRING.0 as i32))
            .unwrap(),
        0
    );
    let (kind, msg) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::BadUnbox);
    assert_eq!(
        msg,
        "BadUnbox: cannot recover `string` from erased box holding `provider handle`"
    );
}

fn rt_new_str(h: &mut Harness, bytes: &[u8]) -> i32 {
    h.write_bytes(0x200000, bytes);
    h.call::<(i32, i32), i32>("rut_runtime_value_new_str", (0x200000, bytes.len() as i32))
        .unwrap()
}

fn rt_str_bytes(h: &mut Harness, handle: i32) -> Vec<u8> {
    let p = h
        .call::<(i32,), i32>("rut_runtime_value_str_ptr", (handle,))
        .unwrap();
    let l = h
        .call::<(i32,), i32>("rut_runtime_value_str_byte_len", (handle,))
        .unwrap();
    h.read_bytes(p as u32, l as usize)
}

fn rt_packet_encode(h: &mut Harness, desc: u32, bits: i64) -> i32 {
    let enc = h
        .call::<(), i32>("rut_runtime_reflect_packet_new", ())
        .unwrap();
    assert!(enc > 0);
    h.call::<(i32, i32, i64), ()>("rut_runtime_reflect_packet_push", (enc, desc as i32, bits))
        .unwrap();
    let pkt = h
        .call::<(i32,), i32>("rut_runtime_reflect_packet_finish", (enc,))
        .unwrap();
    assert!(pkt > 0);
    pkt
}

fn rt_packet_free(h: &mut Harness, pkt: i32) {
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_packet_free", (pkt,))
            .unwrap(),
        0
    );
}

fn rt_write_packet(h: &mut Harness, addr: u32, payload: &[u8], refs: &[u32]) -> i32 {
    let hdr = PacketHeader::new(RutPacketStatus::Ok, payload.len() as u32, refs.len() as u32);
    let mut bytes = vec![0u8; PACKET_HEADER_BYTES + refs.len() * 4 + payload.len()];
    hdr.encode(&mut bytes).unwrap();
    for (i, r) in refs.iter().enumerate() {
        let at = PACKET_HEADER_BYTES + i * 4;
        bytes[at..at + 4].copy_from_slice(&r.to_le_bytes());
    }
    let base = PACKET_HEADER_BYTES + refs.len() * 4;
    bytes[base..].copy_from_slice(payload);
    h.write_bytes(addr, &bytes);
    bytes.len() as i32
}

fn rt_patch_type_kind(sd: &mut common::StaticData, ty: u32, kind: TypeKind) {
    let at = STATIC_DATA_HEADER_BYTES + ty as usize * TYPE_DESC_BYTES + type_desc_offset::KIND;
    let v = kind as u32;
    sd.bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn rt_host_decode_packet(h: &mut Harness, desc: u32, packet: &[u8]) {
    {
        let mut g = h.hooks();
        g.host_future_status = 1; // HostFutureStatus::Done
        g.host_future_len = packet.len() as i64;
        g.host_future_packet = packet.to_vec();
    }
    let f = h
        .call::<(i32, i32), i32>("rut_runtime_future_from_host", (31, desc as i32))
        .unwrap();
    assert_eq!(f, 0, "malformed host packet must not settle a future");
    let (kind, _) = take_fault(h);
    assert_eq!(kind, TrapKind::InvalidPacket);
}

#[test]
fn reflect_packet_codec_round_trips_containers_and_dispatch() {
    let mut b = StaticBuilder::new();
    let color = b.add_enum("Color", &[("Red", 0), ("Green", 1), ("Blue", 2)]);
    let arr_i32 = b.add_array("ArrI32", TY_INT32.0);
    let map_ty = b.add_map("MapStrI32", TY_STRING.0, TY_INT32.0);
    let opt_i32 = b.add_opt("OptI32", TY_INT32.0);
    let inner = b.add_record("Inner", &[("a", TY_INT32.0), ("b", TY_STRING.0)]);
    let big = b.add_record(
        "Big",
        &[
            ("arr", arr_i32),
            ("map", map_ty),
            ("col", color),
            ("opt", opt_i32),
            ("label", TY_STRING.0),
            ("inner", inner),
        ],
    );
    let value_ty = b.add_record("Value", &[("h", TY_OPAQUE.0)]);
    let arr_value = b.add_array("ArrValue", value_ty);
    let vt = b.add_vtable(0, &[(2, big)]);
    assert_eq!(vt, 0);
    let sd = b.build();
    let mut h = Harness::new(&sd, None);
    h.set_table_iface(2);

    let build_big = |h: &mut Harness| -> i32 {
        let arr = h
            .call::<(i32, i32), i32>("rut_runtime_value_new_array", (arr_i32 as i32, 0))
            .unwrap();
        for v in [3i64, 5] {
            assert_eq!(
                h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (arr, v))
                    .unwrap(),
                0
            );
        }
        let map = h
            .call::<(i32, i32), i32>("rut_runtime_value_map_new", (map_ty as i32, 2))
            .unwrap();
        let ka = rt_new_str(h, b"a");
        let kb = rt_new_str(h, b"b");
        assert_eq!(
            h.call::<(i32, i64, i64), i32>("rut_runtime_value_map_put", (map, ka as i64, 10))
                .unwrap(),
            1
        );
        assert_eq!(
            h.call::<(i32, i64, i64), i32>("rut_runtime_value_map_put", (map, kb as i64, 20))
                .unwrap(),
            1
        );
        let col = h
            .call::<(i32, i32), i32>("rut_runtime_value_new_enum", (color as i32, 1))
            .unwrap();
        let opt = h
            .call::<(i32, i64), i32>("rut_runtime_value_new_opt", (opt_i32 as i32, 42))
            .unwrap();
        let label = rt_new_str(h, b"hello");
        let inrec = h
            .call::<(i32,), i32>("rut_runtime_value_new", (inner as i32,))
            .unwrap();
        assert_eq!(
            h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (inrec, 0, 7, 0))
                .unwrap(),
            1
        );
        let bstr = rt_new_str(h, b"nested");
        assert_eq!(
            h.call::<(i32, i32, i64, i32), i32>(
                "rut_runtime_value_field_set",
                (inrec, 1, bstr as i64, 0)
            )
            .unwrap(),
            1
        );
        let rec = h
            .call::<(i32,), i32>("rut_runtime_value_new", (big as i32,))
            .unwrap();
        for (i, bits) in [
            arr as i64,
            map as i64,
            col as i64,
            opt as i64,
            label as i64,
            inrec as i64,
        ]
        .iter()
        .enumerate()
        {
            assert_eq!(
                h.call::<(i32, i32, i64, i32), i32>(
                    "rut_runtime_value_field_set",
                    (rec, i as i32, *bits, 0)
                )
                .unwrap(),
                1
            );
        }
        rec
    };

    let check_big = |h: &mut Harness, rec: i32| {
        let field = |h: &mut Harness, idx: i32| -> i32 {
            h.call::<(i32, i32), i64>("rut_runtime_value_field_get", (rec, idx))
                .unwrap() as i32
        };
        let arr = field(h, 0);
        assert_eq!(
            h.call::<(i32,), i32>("rut_runtime_value_array_len", (arr,))
                .unwrap(),
            2
        );
        assert_eq!(
            h.call::<(i32, i32), i64>("rut_runtime_value_array_get", (arr, 0))
                .unwrap(),
            3
        );
        assert_eq!(
            h.call::<(i32, i32), i64>("rut_runtime_value_array_get", (arr, 1))
                .unwrap(),
            5
        );
        let map = field(h, 1);
        assert_eq!(
            h.call::<(i32,), i32>("rut_runtime_value_map_len", (map,))
                .unwrap(),
            2
        );
        for (key, want) in [(b"a".as_slice(), 10i64), (b"b".as_slice(), 20i64)] {
            let lookup = rt_new_str(h, key);
            assert_eq!(
                h.call::<(i32, i64), i32>("rut_runtime_value_map_has", (map, lookup as i64))
                    .unwrap(),
                1
            );
            assert_eq!(
                h.call::<(i32, i64, i32), i32>(
                    "rut_runtime_value_map_get",
                    (map, lookup as i64, 0x200100)
                )
                .unwrap(),
                1
            );
            assert_eq!(h.read_i64(0x200100), want);
            h.call::<(i32,), ()>("rut_runtime_value_release", (lookup,))
                .unwrap();
        }
        let col = field(h, 2);
        assert_eq!(
            h.call::<(i32,), i32>("rut_runtime_value_enum_member", (col,))
                .unwrap(),
            1
        );
        let opt = field(h, 3);
        assert_eq!(
            h.call::<(i32,), i32>("rut_runtime_value_opt_tag", (opt,))
                .unwrap(),
            1
        );
        assert_eq!(
            h.call::<(i32,), i64>("rut_runtime_value_opt_inner", (opt,))
                .unwrap(),
            42
        );
        let label = field(h, 4);
        assert_eq!(rt_str_bytes(h, label), b"hello");
        let inrec = field(h, 5);
        assert_eq!(
            h.call::<(i32, i32), i64>("rut_runtime_value_field_get", (inrec, 0))
                .unwrap(),
            7
        );
        let b = h
            .call::<(i32, i32), i64>("rut_runtime_value_field_get", (inrec, 1))
            .unwrap() as i32;
        assert_eq!(rt_str_bytes(h, b), b"nested");
    };

    let base_used = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    let original = build_big(&mut h);
    let pkt = rt_packet_encode(&mut h, big, original as i64);
    let total = h
        .call::<(i32,), i32>("rut_runtime_reflect_packet_len", (pkt,))
        .unwrap();
    let hdr = PacketHeader::decode(&h.read_bytes(pkt as u32, PACKET_HEADER_BYTES)).unwrap();
    assert_eq!(hdr.total_len(), Some(total as usize));
    let cur = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_packet_decode_new", (pkt, total))
        .unwrap();
    assert!(cur > 0);
    let decoded = h
        .call::<(i32, i32), i64>("rut_runtime_reflect_packet_take", (cur, big as i32))
        .unwrap() as i32;
    assert!(decoded > 0);
    h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur,))
        .unwrap();
    rt_packet_free(&mut h, pkt);
    check_big(&mut h, decoded);
    h.call::<(i32,), ()>("rut_runtime_value_release", (decoded,))
        .unwrap();

    // Reflect dispatch: stage the Big argument through the same codec, decode
    // the staged packet adapter-side, and decode a packet-shaped return.
    let arg_big = build_big(&mut h);
    let vbox = h
        .call::<(i64, i32), i32>("rut_runtime_value_opaque_box", (arg_big as i64, big as i32))
        .unwrap();
    let vrec = h
        .call::<(i32,), i32>("rut_runtime_value_new", (value_ty as i32,))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32, i64, i32), i32>(
            "rut_runtime_value_field_set",
            (vrec, 0, vbox as i64, 0)
        )
        .unwrap(),
        1
    );
    let args_arr = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_array", (arr_value as i32, 0))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (args_arr, vrec as i64))
            .unwrap(),
        0
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (vrec,))
        .unwrap();
    let args_box = h
        .call::<(i64, i32), i32>(
            "rut_runtime_value_opaque_box",
            (args_arr as i64, arr_value as i32),
        )
        .unwrap();

    let ret_big = build_big(&mut h);
    let ret_pkt = rt_packet_encode(&mut h, big, ret_big as i64);
    h.hooks().iface_ret = ret_pkt;
    let out_box = h
        .call::<(i32, i32, i32, i32), i32>("rut_runtime_reflect_dispatch", (0, 0, 0, args_box))
        .unwrap();
    assert!(out_box > 0);
    let call_bytes = {
        let g = h.hooks();
        g.iface_calls
            .first()
            .cloned()
            .expect("iface adapter invoked")
            .1
    };
    h.write_bytes(0x210000, &call_bytes);
    let cur2 = h
        .call::<(i32, i32), i32>(
            "rut_runtime_reflect_packet_decode_new",
            (0x210000, call_bytes.len() as i32),
        )
        .unwrap();
    assert!(cur2 > 0);
    let staged = h
        .call::<(i32, i32), i64>("rut_runtime_reflect_packet_take", (cur2, big as i32))
        .unwrap() as i32;
    assert!(staged > 0);
    h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur2,))
        .unwrap();
    check_big(&mut h, staged);
    h.call::<(i32,), ()>("rut_runtime_value_release", (staged,))
        .unwrap();
    let out_opt = h
        .call::<(i32, i32), i32>("rut_runtime_value_opaque_downcast", (out_box, big as i32))
        .unwrap();
    assert!(out_opt > 0);
    let out_rec = h
        .call::<(i32,), i64>("rut_runtime_value_opt_inner", (out_opt,))
        .unwrap() as i32;
    check_big(&mut h, out_rec);
    h.call::<(i32,), ()>("rut_runtime_value_release", (out_opt,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_value_release", (out_box,))
        .unwrap();

    for v in [original, args_box, ret_big] {
        h.call::<(i32,), ()>("rut_runtime_value_release", (v,))
            .unwrap();
    }
    assert_eq!(
        h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap(),
        base_used,
        "packet codec and dispatch round trip must return heap to baseline"
    );
}

#[test]
fn reflect_packet_codec_grammar_rows_and_cursor_round_trip() {
    let mut b = StaticBuilder::new();
    let color = b.add_enum("Color", &[("Red", 0), ("Green", 1), ("Blue", 2)]);
    let arr_i32 = b.add_array("ArrI32", TY_INT32.0);
    let opt_i32 = b.add_opt("OptI32", TY_INT32.0);
    let map_str_i32 = b.add_map("MapStrI32", TY_STRING.0, TY_INT32.0);
    let map_str_nil = b.add_map("MapStrNil", TY_STRING.0, TY_NIL.0);
    let point = b.add_record("Point", &[("x", TY_INT32.0), ("y", TY_INT32.0)]);
    let sd = b.build();
    let mut h = Harness::new(&sd, None);

    let s = rt_new_str(&mut h, b"hi");
    h.write_bytes(0x200010, &[1, 2, 3]);
    let bytes = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_bytes", (0x200010, 3))
        .unwrap();
    let opt_some = h
        .call::<(i32, i64), i32>("rut_runtime_value_new_opt", (opt_i32 as i32, 42))
        .unwrap();
    let en = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_enum", (color as i32, 2))
        .unwrap();
    let arr = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_array", (arr_i32 as i32, 0))
        .unwrap();
    for v in [7i64, 8] {
        assert_eq!(
            h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (arr, v))
                .unwrap(),
            0
        );
    }
    let map = h
        .call::<(i32, i32), i32>("rut_runtime_value_map_new", (map_str_i32 as i32, 0))
        .unwrap();
    let k1 = rt_new_str(&mut h, b"one");
    let k2 = rt_new_str(&mut h, b"two");
    assert_eq!(
        h.call::<(i32, i64, i64), i32>("rut_runtime_value_map_put", (map, k1 as i64, 1))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32, i64, i64), i32>("rut_runtime_value_map_put", (map, k2 as i64, 2))
            .unwrap(),
        1
    );
    let umap = h
        .call::<(i32, i32), i32>("rut_runtime_value_map_new", (map_str_nil as i32, 0))
        .unwrap();
    let uk = rt_new_str(&mut h, b"u");
    assert_eq!(
        h.call::<(i32, i64, i64), i32>("rut_runtime_value_map_put", (umap, uk as i64, 0))
            .unwrap(),
        1
    );
    let rec = h
        .call::<(i32,), i32>("rut_runtime_value_new", (point as i32,))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (rec, 0, 3, 0))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (rec, 1, 4, 0))
            .unwrap(),
        1
    );

    let f32_bits = 1.5f32.to_bits() as u64;
    let f64_bits = (-2.25f64).to_bits();
    let pushes: [(u32, i64); 21] = [
        (TY_NIL.0, 0),
        (TY_BOOLEAN.0, 1),
        (TY_INT8.0, -5),
        (TY_UINT8.0, 250),
        (TY_INT16.0, -1234),
        (TY_UINT16.0, 60000),
        (TY_INT32.0, -99999),
        (TY_UINT32.0, 4_000_000_000),
        (TY_FLOAT32.0, f32_bits as i64),
        (TY_INT64.0, -1_234_567_890_123),
        (TY_UINT64.0, 0xdead_beef_0123_4567u64 as i64),
        (TY_FLOAT64.0, f64_bits as i64),
        (TY_STRING.0, s as i64),
        (TY_BYTES.0, bytes as i64),
        (opt_i32, 0),
        (opt_i32, opt_some as i64),
        (color, en as i64),
        (arr_i32, arr as i64),
        (map_str_i32, map as i64),
        (map_str_nil, umap as i64),
        (point, rec as i64),
    ];
    let enc = h
        .call::<(), i32>("rut_runtime_reflect_packet_new", ())
        .unwrap();
    assert!(enc > 0);
    for (desc, bits) in pushes {
        h.call::<(i32, i32, i64), ()>("rut_runtime_reflect_packet_push", (enc, desc as i32, bits))
            .unwrap();
    }
    let pkt = h
        .call::<(i32,), i32>("rut_runtime_reflect_packet_finish", (enc,))
        .unwrap();
    assert!(pkt > 0);
    let total = h
        .call::<(i32,), i32>("rut_runtime_reflect_packet_len", (pkt,))
        .unwrap();
    let cur = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_packet_decode_new", (pkt, total))
        .unwrap();
    assert!(cur > 0);
    let take = |h: &mut Harness, desc: u32| -> i64 {
        h.call::<(i32, i32), i64>("rut_runtime_reflect_packet_take", (cur, desc as i32))
            .unwrap()
    };
    assert_eq!(take(&mut h, TY_NIL.0), 0);
    assert_eq!(take(&mut h, TY_BOOLEAN.0), 1);
    assert_eq!(take(&mut h, TY_INT8.0), -5);
    assert_eq!(take(&mut h, TY_UINT8.0), 250);
    assert_eq!(take(&mut h, TY_INT16.0), -1234);
    assert_eq!(take(&mut h, TY_UINT16.0), 60000);
    assert_eq!(take(&mut h, TY_INT32.0), -99999);
    assert_eq!(take(&mut h, TY_UINT32.0), 4_000_000_000);
    assert_eq!(take(&mut h, TY_FLOAT32.0) as u64, f32_bits);
    assert_eq!(take(&mut h, TY_INT64.0), -1_234_567_890_123);
    assert_eq!(take(&mut h, TY_UINT64.0) as u64, 0xdead_beef_0123_4567u64);
    assert_eq!(take(&mut h, TY_FLOAT64.0) as u64, f64_bits);
    let sd_str = take(&mut h, TY_STRING.0) as i32;
    assert_eq!(rt_str_bytes(&mut h, sd_str), b"hi");
    h.call::<(i32,), ()>("rut_runtime_value_release", (sd_str,))
        .unwrap();
    let sd_bytes = take(&mut h, TY_BYTES.0) as i32;
    let bp = h
        .call::<(i32,), i32>("rut_runtime_value_bytes_ptr", (sd_bytes,))
        .unwrap();
    let bl = h
        .call::<(i32,), i32>("rut_runtime_value_bytes_len", (sd_bytes,))
        .unwrap();
    assert_eq!(h.read_bytes(bp as u32, bl as usize), vec![1, 2, 3]);
    h.call::<(i32,), ()>("rut_runtime_value_release", (sd_bytes,))
        .unwrap();
    assert_eq!(take(&mut h, opt_i32), 0);
    let sd_opt = take(&mut h, opt_i32) as i32;
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_opt_tag", (sd_opt,))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32,), i64>("rut_runtime_value_opt_inner", (sd_opt,))
            .unwrap(),
        42
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (sd_opt,))
        .unwrap();
    let sd_en = take(&mut h, color) as i32;
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_enum_member", (sd_en,))
            .unwrap(),
        2
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (sd_en,))
        .unwrap();
    let sd_arr = take(&mut h, arr_i32) as i32;
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_array_len", (sd_arr,))
            .unwrap(),
        2
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_value_array_get", (sd_arr, 0))
            .unwrap(),
        7
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_value_array_get", (sd_arr, 1))
            .unwrap(),
        8
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (sd_arr,))
        .unwrap();
    let sd_map = take(&mut h, map_str_i32) as i32;
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_map_len", (sd_map,))
            .unwrap(),
        2
    );
    for (key, want) in [(b"one".as_slice(), 1i64), (b"two".as_slice(), 2i64)] {
        let lookup = rt_new_str(&mut h, key);
        assert_eq!(
            h.call::<(i32, i64, i32), i32>(
                "rut_runtime_value_map_get",
                (sd_map, lookup as i64, 0x200110)
            )
            .unwrap(),
            1
        );
        assert_eq!(h.read_i64(0x200110), want);
        h.call::<(i32,), ()>("rut_runtime_value_release", (lookup,))
            .unwrap();
    }
    h.call::<(i32,), ()>("rut_runtime_value_release", (sd_map,))
        .unwrap();
    let sd_umap = take(&mut h, map_str_nil) as i32;
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_map_len", (sd_umap,))
            .unwrap(),
        1
    );
    let ulookup = rt_new_str(&mut h, b"u");
    assert_eq!(
        h.call::<(i32, i64, i32), i32>(
            "rut_runtime_value_map_get",
            (sd_umap, ulookup as i64, 0x200118)
        )
        .unwrap(),
        1
    );
    assert_eq!(h.read_i64(0x200118), 0);
    h.call::<(i32,), ()>("rut_runtime_value_release", (ulookup,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_value_release", (sd_umap,))
        .unwrap();
    let sd_rec = take(&mut h, point) as i32;
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_value_field_get", (sd_rec, 0))
            .unwrap(),
        3
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_value_field_get", (sd_rec, 1))
            .unwrap(),
        4
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (sd_rec,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur,))
        .unwrap();
    rt_packet_free(&mut h, pkt);
    for v in [s, bytes, opt_some, en, arr, rec, map, umap] {
        h.call::<(i32,), ()>("rut_runtime_value_release", (v,))
            .unwrap();
    }
}

#[test]
fn reflect_packet_codec_opaque_ref_retain_transfer_and_failure_release() {
    let mut b = StaticBuilder::new();
    let bad = b.add_record("Bad", &[]);
    let pair = b.add_record("OpaquePair", &[("o", TY_OPAQUE.0), ("n", TY_INT32.0)]);
    let bad_pair = b.add_record("BadPair", &[("o", TY_OPAQUE.0), ("bad", bad)]);
    let mut sd = b.build();
    rt_patch_type_kind(&mut sd, bad, TypeKind::Interface);
    let mut h = Harness::new(&sd, None);

    // Successful encode retains the provider handle; decoded cell owns the
    // transferred pin; each owner drops exactly once.
    let prov = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_new_provider",
            (77, TY_OPAQUE.0 as i32),
        )
        .unwrap();
    assert!(prov > 0);
    let pkt = rt_packet_encode(&mut h, TY_OPAQUE.0, prov as i64);
    assert_eq!(h.hooks().opaque_refs.get(&77), Some(&1));
    let total = h
        .call::<(i32,), i32>("rut_runtime_reflect_packet_len", (pkt,))
        .unwrap();
    let cur = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_packet_decode_new", (pkt, total))
        .unwrap();
    let dec = h
        .call::<(i32, i32), i64>("rut_runtime_reflect_packet_take", (cur, TY_OPAQUE.0 as i32))
        .unwrap() as i32;
    assert!(dec > 0);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_opaque_handle", (dec,))
            .unwrap(),
        77
    );
    h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur,))
        .unwrap();
    rt_packet_free(&mut h, pkt);
    assert!(h.hooks().opaque_drops.is_empty());
    h.call::<(i32,), ()>("rut_runtime_value_release", (prov,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_value_release", (dec,))
        .unwrap();
    assert_eq!(h.hooks().opaque_drops, vec![77, 77]);

    // A failed push releases the pins it retained and leaves the encoder
    // unchanged for the next value.
    let prov2 = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_new_provider",
            (88, TY_OPAQUE.0 as i32),
        )
        .unwrap();
    let bp = h
        .call::<(i32,), i32>("rut_runtime_value_new", (bad_pair as i32,))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32, i64, i32), i32>(
            "rut_runtime_value_field_set",
            (bp, 0, prov2 as i64, 0)
        )
        .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (bp, 1, 0, 0))
            .unwrap(),
        1
    );
    let enc = h
        .call::<(), i32>("rut_runtime_reflect_packet_new", ())
        .unwrap();
    h.call::<(i32, i32, i64), ()>(
        "rut_runtime_reflect_packet_push",
        (enc, bad_pair as i32, bp as i64),
    )
    .unwrap();
    let (kind, _) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::InvalidPacket);
    assert_eq!(
        h.hooks().opaque_drops.iter().filter(|&&x| x == 88).count(),
        1
    );
    h.call::<(i32, i32, i64), ()>(
        "rut_runtime_reflect_packet_push",
        (enc, TY_INT32.0 as i32, 9),
    )
    .unwrap();
    let pkt2 = h
        .call::<(i32,), i32>("rut_runtime_reflect_packet_finish", (enc,))
        .unwrap();
    let total2 = h
        .call::<(i32,), i32>("rut_runtime_reflect_packet_len", (pkt2,))
        .unwrap();
    let cur2 = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_packet_decode_new", (pkt2, total2))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_reflect_packet_take", (cur2, TY_INT32.0 as i32))
            .unwrap(),
        9
    );
    h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur2,))
        .unwrap();
    rt_packet_free(&mut h, pkt2);
    h.call::<(i32,), ()>("rut_runtime_value_release", (bp,))
        .unwrap();
    assert_eq!(
        h.hooks().opaque_drops.iter().filter(|&&x| x == 88).count(),
        2
    );

    // A failed decode releases the pins consumed by that take exactly once.
    let mut payload = Vec::new();
    payload.extend_from_slice(&2u32.to_le_bytes());
    let len = rt_write_packet(&mut h, 0x210000, &payload, &[99]);
    let cur3 = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_packet_decode_new", (0x210000, len))
        .unwrap();
    assert!(cur3 > 0);
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_reflect_packet_take", (cur3, pair as i32))
            .unwrap(),
        0
    );
    let (kind, _) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::InvalidPacket);
    assert_eq!(
        h.hooks().opaque_drops.iter().filter(|&&x| x == 99).count(),
        1
    );
    h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur3,))
        .unwrap();
    assert_eq!(
        h.hooks().opaque_drops.iter().filter(|&&x| x == 99).count(),
        1
    );

    // decode_new rejects non-OK status and releases the readable refs.
    let hdr = PacketHeader::new(RutPacketStatus::Failed, 0, 1);
    let mut bytes = vec![0u8; PACKET_HEADER_BYTES + 4];
    hdr.encode(&mut bytes).unwrap();
    bytes[PACKET_HEADER_BYTES..PACKET_HEADER_BYTES + 4].copy_from_slice(&111u32.to_le_bytes());
    h.write_bytes(0x210100, &bytes);
    let cur4 = h
        .call::<(i32, i32), i32>(
            "rut_runtime_reflect_packet_decode_new",
            (0x210100, bytes.len() as i32),
        )
        .unwrap();
    assert_eq!(cur4, 0);
    let (kind, _) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::InvalidPacket);
    assert_eq!(
        h.hooks().opaque_drops.iter().filter(|&&x| x == 111).count(),
        1
    );

    // decode_end rejects unconsumed refs and releases their pins.
    let prov5 = h
        .call::<(i32, i32), i32>(
            "rut_runtime_value_opaque_new_provider",
            (122, TY_OPAQUE.0 as i32),
        )
        .unwrap();
    let pkt5 = rt_packet_encode(&mut h, TY_OPAQUE.0, prov5 as i64);
    let total5 = h
        .call::<(i32,), i32>("rut_runtime_reflect_packet_len", (pkt5,))
        .unwrap();
    let cur5 = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_packet_decode_new", (pkt5, total5))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur5,))
        .unwrap();
    let (kind, _) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::InvalidPacket);
    assert_eq!(
        h.hooks().opaque_drops.iter().filter(|&&x| x == 122).count(),
        1
    );
    rt_packet_free(&mut h, pkt5);
    h.call::<(i32,), ()>("rut_runtime_value_release", (prov5,))
        .unwrap();
    assert_eq!(
        h.hooks().opaque_drops.iter().filter(|&&x| x == 122).count(),
        2
    );
}

#[test]
fn reflect_packet_codec_rejects_malformed_and_unsupported() {
    let mut b = StaticBuilder::new();
    let color = b.add_enum("Color", &[("Red", 0), ("Green", 1)]);
    let point = b.add_record("Point", &[("x", TY_INT32.0), ("y", TY_INT32.0)]);
    let map_ty = b.add_map("MapI32I32", TY_INT32.0, TY_INT32.0);
    let iface_ty = b.add_record("Iface", &[]);
    let fn_ty = b.add_record("FnTy", &[]);
    let fut_ty = b.add_record("FutTy", &[]);
    let value_ty = b.add_record("Value", &[("h", TY_OPAQUE.0)]);
    let arr_value = b.add_array("ArrValue", value_ty);
    let _vt = b.add_vtable(0, &[(2, TY_INT32.0)]);
    let mut sd = b.build();
    rt_patch_type_kind(&mut sd, iface_ty, TypeKind::Interface);
    rt_patch_type_kind(&mut sd, fn_ty, TypeKind::Fn);
    rt_patch_type_kind(&mut sd, fut_ty, TypeKind::Future);
    let mut h = Harness::new(&sd, None);
    h.set_table_iface(2);

    // Unsupported descriptors are refused by the encoder, never silent.
    for bad_desc in [iface_ty, fn_ty, fut_ty] {
        let enc = h
            .call::<(), i32>("rut_runtime_reflect_packet_new", ())
            .unwrap();
        h.call::<(i32, i32, i64), ()>("rut_runtime_reflect_packet_push", (enc, bad_desc as i32, 0))
            .unwrap();
        let (kind, _) = take_fault(&mut h);
        assert_eq!(kind, TrapKind::InvalidPacket);
        h.call::<(i32, i32, i64), ()>(
            "rut_runtime_reflect_packet_push",
            (enc, TY_INT32.0 as i32, 5),
        )
        .unwrap();
        let pkt = h
            .call::<(i32,), i32>("rut_runtime_reflect_packet_finish", (enc,))
            .unwrap();
        let total = h
            .call::<(i32,), i32>("rut_runtime_reflect_packet_len", (pkt,))
            .unwrap();
        let cur = h
            .call::<(i32, i32), i32>("rut_runtime_reflect_packet_decode_new", (pkt, total))
            .unwrap();
        assert_eq!(
            h.call::<(i32, i32), i64>("rut_runtime_reflect_packet_take", (cur, TY_INT32.0 as i32))
                .unwrap(),
            5
        );
        h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur,))
            .unwrap();
        rt_packet_free(&mut h, pkt);
    }

    // Unsupported descriptors are refused by the decoder.
    let len = rt_write_packet(&mut h, 0x210000, &[], &[]);
    for bad_desc in [iface_ty, fn_ty, fut_ty] {
        let cur = h
            .call::<(i32, i32), i32>("rut_runtime_reflect_packet_decode_new", (0x210000, len))
            .unwrap();
        assert_eq!(
            h.call::<(i32, i32), i64>("rut_runtime_reflect_packet_take", (cur, bad_desc as i32))
                .unwrap(),
            0
        );
        let (kind, _) = take_fault(&mut h);
        assert_eq!(kind, TrapKind::InvalidPacket);
        h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur,))
            .unwrap();
    }

    // Enum member out of bounds is malformed on both the cursor and the full
    // packet-validation path.
    let bad_enum_payload = 9u32.to_le_bytes();
    let len = rt_write_packet(&mut h, 0x210010, &bad_enum_payload, &[]);
    let cur = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_packet_decode_new", (0x210010, len))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_reflect_packet_take", (cur, color as i32))
            .unwrap(),
        0
    );
    let (kind, _) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::InvalidPacket);
    h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur,))
        .unwrap();
    let mut bad_enum_pkt = vec![0u8; PACKET_HEADER_BYTES + 4];
    PacketHeader::new(RutPacketStatus::Ok, 4, 0)
        .encode(&mut bad_enum_pkt)
        .unwrap();
    bad_enum_pkt[PACKET_HEADER_BYTES..].copy_from_slice(&bad_enum_payload);
    rt_host_decode_packet(&mut h, color, &bad_enum_pkt);

    // Struct field count mismatch.
    let bad_struct_payload = 1u32.to_le_bytes();
    let len = rt_write_packet(&mut h, 0x210020, &bad_struct_payload, &[]);
    let cur = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_packet_decode_new", (0x210020, len))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_reflect_packet_take", (cur, point as i32))
            .unwrap(),
        0
    );
    let (kind, _) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::InvalidPacket);
    h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur,))
        .unwrap();
    let mut bad_struct_pkt = vec![0u8; PACKET_HEADER_BYTES + 4];
    PacketHeader::new(RutPacketStatus::Ok, 4, 0)
        .encode(&mut bad_struct_pkt)
        .unwrap();
    bad_struct_pkt[PACKET_HEADER_BYTES..].copy_from_slice(&bad_struct_payload);
    rt_host_decode_packet(&mut h, point, &bad_struct_pkt);

    // Map count over the decode cap.
    let cap_payload = 1_000_001u32.to_le_bytes();
    let len = rt_write_packet(&mut h, 0x210030, &cap_payload, &[]);
    let cur = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_packet_decode_new", (0x210030, len))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_reflect_packet_take", (cur, map_ty as i32))
            .unwrap(),
        0
    );
    let (kind, _) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::InvalidPacket);
    h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur,))
        .unwrap();
    let mut cap_pkt = vec![0u8; PACKET_HEADER_BYTES + 4];
    PacketHeader::new(RutPacketStatus::Ok, 4, 0)
        .encode(&mut cap_pkt)
        .unwrap();
    cap_pkt[PACKET_HEADER_BYTES..].copy_from_slice(&cap_payload);
    rt_host_decode_packet(&mut h, map_ty, &cap_pkt);

    // Truncated map entries.
    let mut trunc_payload = Vec::new();
    trunc_payload.extend_from_slice(&2u32.to_le_bytes());
    trunc_payload.extend_from_slice(&5u32.to_le_bytes());
    let len = rt_write_packet(&mut h, 0x210040, &trunc_payload, &[]);
    let cur = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_packet_decode_new", (0x210040, len))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_reflect_packet_take", (cur, map_ty as i32))
            .unwrap(),
        0
    );
    let (kind, _) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::InvalidPacket);
    h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur,))
        .unwrap();

    // reflect_dispatch with an unsupported argument shape raises
    // InvalidPacket instead of returning 0 with no fault.
    let vbox = h
        .call::<(i64, i32), i32>("rut_runtime_value_opaque_box", (0, iface_ty as i32))
        .unwrap();
    let vrec = h
        .call::<(i32,), i32>("rut_runtime_value_new", (value_ty as i32,))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32, i64, i32), i32>(
            "rut_runtime_value_field_set",
            (vrec, 0, vbox as i64, 0)
        )
        .unwrap(),
        1
    );
    let args_arr = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_array", (arr_value as i32, 0))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (args_arr, vrec as i64))
            .unwrap(),
        0
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (vrec,))
        .unwrap();
    let args_box = h
        .call::<(i64, i32), i32>(
            "rut_runtime_value_opaque_box",
            (args_arr as i64, arr_value as i32),
        )
        .unwrap();
    let out = h
        .call::<(i32, i32, i32, i32), i32>("rut_runtime_reflect_dispatch", (0, 0, 0, args_box))
        .unwrap();
    assert_eq!(out, 0);
    let (kind, _) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::InvalidPacket);
    h.call::<(i32,), ()>("rut_runtime_value_release", (args_box,))
        .unwrap();

    // packet_len rejects invalid pointers and malformed headers.
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_reflect_packet_len", (0,))
            .unwrap(),
        0
    );
    let (kind, _) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::InvalidPacket);
}

#[test]
fn reflect_dispatch_aliases_top_level_struct_args() {
    let mut b = StaticBuilder::new();
    let counter = b.add_record("Counter", &[("n", TY_INT32.0)]);
    let other = b.add_record("Other", &[("n", TY_INT32.0)]);
    let value_ty = b.add_record("Value", &[("h", TY_OPAQUE.0)]);
    let arr_value = b.add_array("ArrValue", value_ty);
    let _vt = b.add_vtable(0, &[(2, counter)]);
    let sd = b.build();
    let mut h = Harness::new(&sd, None);
    h.set_table_iface(2);

    let base = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    let rec = h
        .call::<(i32,), i32>("rut_runtime_value_new", (counter as i32,))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (rec, 0, 7, 0))
            .unwrap(),
        1
    );
    let refs0 = h.read_u32(rec as u32 + 4);

    let vbox = h
        .call::<(i64, i32), i32>("rut_runtime_value_opaque_box", (rec as i64, counter as i32))
        .unwrap();
    let vrec = h
        .call::<(i32,), i32>("rut_runtime_value_new", (value_ty as i32,))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32, i64, i32), i32>(
            "rut_runtime_value_field_set",
            (vrec, 0, vbox as i64, 0)
        )
        .unwrap(),
        1
    );
    let args_arr = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_array", (arr_value as i32, 0))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (args_arr, vrec as i64))
            .unwrap(),
        0
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (vrec,))
        .unwrap();
    let args_box = h
        .call::<(i64, i32), i32>(
            "rut_runtime_value_opaque_box",
            (args_arr as i64, arr_value as i32),
        )
        .unwrap();

    // Guest reflection dispatch flags the packet and aliases the top-level
    // Struct argument to its original cell handle.
    let out = h
        .call::<(i32, i32, i32, i32), i32>("rut_runtime_reflect_dispatch", (0, 0, 0, args_box))
        .unwrap();
    assert_eq!(out, 0);
    let bytes = {
        let g = h.hooks();
        g.iface_calls
            .first()
            .cloned()
            .expect("iface adapter invoked")
            .1
    };
    assert!(PacketHeader::decode(&bytes).is_none());
    let hdr = PacketHeader::decode_dispatch(&bytes).unwrap();
    assert_eq!(hdr.reserved, PACKET_RESERVED_DISPATCH_ALIASES);
    assert_eq!(hdr.payload_len, 8);
    assert_eq!(hdr.opaque_ref_count, 0);
    let sentinel = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]);
    let handle = u32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]);
    assert_eq!(sentinel, PACKET_STRUCT_ALIAS_SENTINEL);
    assert_eq!(handle, rec as u32);

    // Host-result decoding stays strict: the dispatch-flag packet is refused.
    rt_host_decode_packet(&mut h, counter, &bytes);

    // The adapter-side cursor path accepts the alias, retains the cell, and
    // mutations through the alias reach the caller's original record.
    h.write_bytes(0x210000, &bytes);
    let cur = h
        .call::<(i32, i32), i32>(
            "rut_runtime_reflect_packet_decode_new",
            (0x210000, bytes.len() as i32),
        )
        .unwrap();
    assert!(cur > 0);
    let alias = h
        .call::<(i32, i32), i64>("rut_runtime_reflect_packet_take", (cur, counter as i32))
        .unwrap() as i32;
    assert_eq!(alias, rec);
    assert_eq!(h.read_u32(rec as u32 + 4), refs0 + 1);
    h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur,))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32, i64, i32), i32>("rut_runtime_value_field_set", (alias, 0, 42, 0))
            .unwrap(),
        1
    );
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_value_field_get", (rec, 0))
            .unwrap(),
        42
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (alias,))
        .unwrap();
    assert_eq!(h.read_u32(rec as u32 + 4), refs0);

    // A dispatch-flag alias marker carrying the wrong record descriptor is
    // malformed and never retains or mutates the cell.
    let mut wrong = vec![0u8; PACKET_HEADER_BYTES + 8];
    let mut wh = PacketHeader::new(RutPacketStatus::Ok, 8, 0);
    wh.reserved = PACKET_RESERVED_DISPATCH_ALIASES;
    wh.encode(&mut wrong).unwrap();
    wrong[24..28].copy_from_slice(&PACKET_STRUCT_ALIAS_SENTINEL.to_le_bytes());
    wrong[28..32].copy_from_slice(&(rec as u32).to_le_bytes());
    h.write_bytes(0x210010, &wrong);
    let cur_bad = h
        .call::<(i32, i32), i32>(
            "rut_runtime_reflect_packet_decode_new",
            (0x210010, wrong.len() as i32),
        )
        .unwrap();
    assert!(cur_bad > 0);
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_reflect_packet_take", (cur_bad, other as i32))
            .unwrap(),
        0
    );
    let (kind, _) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::InvalidPacket);
    h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur_bad,))
        .unwrap();
    assert_eq!(h.read_u32(rec as u32 + 4), refs0);

    // An alias marker in a non-flag (host/offer) packet is rejected too.
    let mut unflagged = wrong.clone();
    unflagged[20..24].copy_from_slice(&0u32.to_le_bytes());
    h.write_bytes(0x210020, &unflagged);
    let cur_sn = h
        .call::<(i32, i32), i32>(
            "rut_runtime_reflect_packet_decode_new",
            (0x210020, unflagged.len() as i32),
        )
        .unwrap();
    assert!(cur_sn > 0);
    assert_eq!(
        h.call::<(i32, i32), i64>("rut_runtime_reflect_packet_take", (cur_sn, counter as i32))
            .unwrap(),
        0
    );
    let (kind, _) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::InvalidPacket);
    h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur_sn,))
        .unwrap();
    let (kind, _) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::InvalidPacket);
    assert_eq!(h.read_u32(rec as u32 + 4), refs0);

    h.call::<(i32,), ()>("rut_runtime_value_release", (args_box,))
        .unwrap();
    assert_eq!(
        h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap(),
        base
    );
}

#[test]
fn reflect_packet_failed_export_builds_canonical_failed_packet() {
    let sd = StaticBuilder::new().build();
    let mut h = Harness::new(&sd, None);
    let base = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    let msg = b"boom";
    h.write_bytes(0x200000, msg);
    let trap = h
        .call::<(i32, i32, i32, i32, i32, i32), i32>(
            "rut_runtime_fault_new",
            (
                TrapKind::Invalid.as_u32() as i32,
                0x200000,
                msg.len() as i32,
                0,
                0,
                0,
            ),
        )
        .unwrap();
    assert!(trap > 0);
    let tlen = h
        .call::<(i32,), i32>("rut_runtime_trap_len", (trap,))
        .unwrap();
    let scratch = h
        .call::<(i32,), i32>("rut_runtime_temp_alloc", (4096,))
        .unwrap();
    assert_eq!(
        h.call::<(i32, i32, i32), i32>("rut_runtime_trap_read", (trap, scratch, 4096))
            .unwrap(),
        0
    );
    let trap_bytes = h.read_bytes(scratch as u32, tlen as usize);
    h.call::<(i32,), i32>("rut_runtime_temp_free", (scratch,))
        .unwrap();

    let pkt = h
        .call::<(i32,), i32>("rut_runtime_reflect_packet_failed", (trap,))
        .unwrap();
    assert!(pkt > 0);
    let hdr_bytes = h.read_bytes(pkt as u32, PACKET_HEADER_BYTES);
    let hdr = PacketHeader::decode(&hdr_bytes).unwrap();
    assert_eq!(hdr.status, RutPacketStatus::Failed.as_u32());
    assert_eq!(hdr.payload_len as i32, tlen);
    assert_eq!(hdr.opaque_ref_count, 0);
    assert_eq!(hdr.reserved, 0);
    let payload = h.read_bytes(pkt as u32 + PACKET_HEADER_BYTES as u32, tlen as usize);
    assert_eq!(payload, trap_bytes);
    let tp = TrapPacket::decode(&payload).unwrap();
    assert_eq!(tp.kind(), TrapKind::Invalid);
    assert_eq!(tp.message(), msg.as_slice());
    rt_packet_free(&mut h, pkt);
    assert_eq!(
        h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap(),
        base,
        "failed packet export consumes the trap and releases its packet on free"
    );

    // Invalid trap handles are refused explicitly.
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_reflect_packet_failed", (0,))
            .unwrap(),
        0
    );
    let (kind, _) = take_fault(&mut h);
    assert_eq!(kind, TrapKind::InvalidPacket);
}

#[test]
fn reflect_packet_codec_duplicate_map_key_last_wins_and_unit_map_nil() {
    let mut b = StaticBuilder::new();
    let map_str_i32 = b.add_map("MapStrI32", TY_STRING.0, TY_INT32.0);
    let map_str_nil = b.add_map("MapStrNil", TY_STRING.0, TY_NIL.0);
    let sd = b.build();
    let mut h = Harness::new(&sd, None);

    // Decoded duplicate keys keep the later value (last-wins).
    let mut payload = Vec::new();
    payload.extend_from_slice(&2u32.to_le_bytes());
    for val in [1u32, 2u32] {
        payload.extend_from_slice(&1u32.to_le_bytes());
        payload.push(b'k');
        payload.extend_from_slice(&val.to_le_bytes());
    }
    let len = rt_write_packet(&mut h, 0x210000, &payload, &[]);
    let cur = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_packet_decode_new", (0x210000, len))
        .unwrap();
    let map = h
        .call::<(i32, i32), i64>("rut_runtime_reflect_packet_take", (cur, map_str_i32 as i32))
        .unwrap() as i32;
    assert!(map > 0);
    h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur,))
        .unwrap();
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_map_len", (map,))
            .unwrap(),
        1
    );
    let lookup = rt_new_str(&mut h, b"k");
    assert_eq!(
        h.call::<(i32, i64, i32), i32>("rut_runtime_value_map_get", (map, lookup as i64, 0x200120))
            .unwrap(),
        1
    );
    assert_eq!(h.read_i64(0x200120), 2);
    h.call::<(i32,), ()>("rut_runtime_value_release", (lookup,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_value_release", (map,))
        .unwrap();

    // Unit map values encode as zero bytes and decode back to nil bits.
    let umap = h
        .call::<(i32, i32), i32>("rut_runtime_value_map_new", (map_str_nil as i32, 0))
        .unwrap();
    for key in [b"a".as_slice(), b"b".as_slice()] {
        let k = rt_new_str(&mut h, key);
        assert_eq!(
            h.call::<(i32, i64, i64), i32>("rut_runtime_value_map_put", (umap, k as i64, 999))
                .unwrap(),
            1
        );
    }
    let pkt = rt_packet_encode(&mut h, map_str_nil, umap as i64);
    let hdr = PacketHeader::decode(&h.read_bytes(pkt as u32, PACKET_HEADER_BYTES)).unwrap();
    assert_eq!(hdr.payload_len, 4 + (4 + 1) * 2);
    let total = h
        .call::<(i32,), i32>("rut_runtime_reflect_packet_len", (pkt,))
        .unwrap();
    let cur = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_packet_decode_new", (pkt, total))
        .unwrap();
    let back = h
        .call::<(i32, i32), i64>("rut_runtime_reflect_packet_take", (cur, map_str_nil as i32))
        .unwrap() as i32;
    assert!(back > 0);
    h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur,))
        .unwrap();
    rt_packet_free(&mut h, pkt);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_map_len", (back,))
            .unwrap(),
        2
    );
    for key in [b"a".as_slice(), b"b".as_slice()] {
        let lookup = rt_new_str(&mut h, key);
        assert_eq!(
            h.call::<(i32, i64), i32>("rut_runtime_value_map_has", (back, lookup as i64))
                .unwrap(),
            1
        );
        assert_eq!(
            h.call::<(i32, i64, i32), i32>(
                "rut_runtime_value_map_get",
                (back, lookup as i64, 0x200128)
            )
            .unwrap(),
            1
        );
        assert_eq!(h.read_i64(0x200128), 0);
        h.call::<(i32,), ()>("rut_runtime_value_release", (lookup,))
            .unwrap();
    }
    h.call::<(i32,), ()>("rut_runtime_value_release", (back,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_value_release", (umap,))
        .unwrap();
}

#[test]
fn reflect_packet_codec_heap_accounting_and_terminal_oom() {
    let mut b = StaticBuilder::new();
    let arr_i32 = b.add_array("ArrI32", TY_INT32.0);
    let sd = b.build();
    let mut h = Harness::new(&sd, None);
    let base = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    let arr = h
        .call::<(i32, i32), i32>("rut_runtime_value_new_array", (arr_i32 as i32, 0))
        .unwrap();
    for i in 0..8i64 {
        h.call::<(i32, i64), i32>("rut_runtime_value_array_push", (arr, i))
            .unwrap();
    }
    let base_with_arr = h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap();
    for _ in 0..32 {
        let pkt = rt_packet_encode(&mut h, arr_i32, arr as i64);
        let total = h
            .call::<(i32,), i32>("rut_runtime_reflect_packet_len", (pkt,))
            .unwrap();
        let cur = h
            .call::<(i32, i32), i32>("rut_runtime_reflect_packet_decode_new", (pkt, total))
            .unwrap();
        let decoded = h
            .call::<(i32, i32), i64>("rut_runtime_reflect_packet_take", (cur, arr_i32 as i32))
            .unwrap() as i32;
        assert_eq!(
            h.call::<(i32,), i32>("rut_runtime_value_array_len", (decoded,))
                .unwrap(),
            8
        );
        h.call::<(i32,), ()>("rut_runtime_value_release", (decoded,))
            .unwrap();
        h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur,))
            .unwrap();
        rt_packet_free(&mut h, pkt);
        assert_eq!(
            h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap(),
            base_with_arr,
            "packet encode/decode churn must return heap to baseline"
        );
    }
    h.call::<(i32,), ()>("rut_runtime_value_release", (arr,))
        .unwrap();
    assert_eq!(
        h.call::<(), i64>("rut_runtime_heap_used", ()).unwrap(),
        base
    );

    // Growing an encoder payload past the heap limit is terminal OOM, never a
    // null handle or fallible allocation return.
    let mut h = Harness::new(&sd, Some(64 * 1024));
    let enc = h
        .call::<(), i32>("rut_runtime_reflect_packet_new", ())
        .unwrap();
    let mut hit_oom = false;
    for _ in 0..40_000 {
        if h.call::<(i32, i32, i64), ()>(
            "rut_runtime_reflect_packet_push",
            (enc, TY_INT64.0 as i32, 7),
        )
        .is_err()
        {
            hit_oom = true;
            break;
        }
    }
    assert!(hit_oom, "encoder payload growth past heap limit must trap");
    assert_eq!(
        h.hooks().fatal_kinds.last().copied(),
        Some(TrapKind::OutOfMemory.as_u32() as i32)
    );
}

#[test]
fn reflect_packet_codec_duplicate_map_key_drops_overwritten_opaque_pin() {
    let mut b = StaticBuilder::new();
    let map_str_opaque = b.add_map("MapStrOpaque", TY_STRING.0, TY_OPAQUE.0);
    let holder = b.add_record("OptHolder", &[("o", TY_OPAQUE.0)]);
    let map_str_holder = b.add_map("MapStrHolder", TY_STRING.0, holder);
    let sd = b.build();
    let mut h = Harness::new(&sd, None);

    let drops = |h: &Harness, handle: i32| -> usize {
        h.hooks()
            .opaque_drops
            .iter()
            .filter(|&&x| x == handle)
            .count()
    };

    // Direct Opaque value overwritten by a duplicate key.
    let mut payload = Vec::new();
    payload.extend_from_slice(&2u32.to_le_bytes());
    for _ in 0..2 {
        payload.extend_from_slice(&1u32.to_le_bytes());
        payload.push(b'k');
    }
    let len = rt_write_packet(&mut h, 0x210000, &payload, &[201, 202]);
    let cur = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_packet_decode_new", (0x210000, len))
        .unwrap();
    let map = h
        .call::<(i32, i32), i64>(
            "rut_runtime_reflect_packet_take",
            (cur, map_str_opaque as i32),
        )
        .unwrap() as i32;
    assert!(map > 0);
    assert_eq!(drops(&h, 201), 1, "overwritten opaque pin drops once");
    assert_eq!(drops(&h, 202), 0, "surviving opaque pin stays owned");
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_map_len", (map,))
            .unwrap(),
        1
    );
    let lookup = rt_new_str(&mut h, b"k");
    assert_eq!(
        h.call::<(i32, i64, i32), i32>("rut_runtime_value_map_get", (map, lookup as i64, 0x200130))
            .unwrap(),
        1
    );
    let got = h.read_i64(0x200130) as i32;
    assert!(got > 0);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_opaque_handle", (got,))
            .unwrap(),
        202
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (lookup,))
        .unwrap();
    assert_eq!(drops(&h, 202), 0);
    h.call::<(i32,), ()>("rut_runtime_value_release", (map,))
        .unwrap();
    assert_eq!(
        drops(&h, 202),
        1,
        "released map drops surviving opaque pin once"
    );
    h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur,))
        .unwrap();
    assert_eq!(drops(&h, 201), 1);
    assert_eq!(drops(&h, 202), 1);

    // Container-of-Opaque value overwritten by a duplicate key.
    let mut payload2 = Vec::new();
    payload2.extend_from_slice(&2u32.to_le_bytes());
    for _ in 0..2 {
        payload2.extend_from_slice(&1u32.to_le_bytes());
        payload2.push(b'k');
        payload2.extend_from_slice(&1u32.to_le_bytes());
    }
    let len2 = rt_write_packet(&mut h, 0x210100, &payload2, &[211, 212]);
    let cur2 = h
        .call::<(i32, i32), i32>("rut_runtime_reflect_packet_decode_new", (0x210100, len2))
        .unwrap();
    let map2 = h
        .call::<(i32, i32), i64>(
            "rut_runtime_reflect_packet_take",
            (cur2, map_str_holder as i32),
        )
        .unwrap() as i32;
    assert!(map2 > 0);
    assert_eq!(drops(&h, 211), 1);
    assert_eq!(drops(&h, 212), 0);
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_value_map_len", (map2,))
            .unwrap(),
        1
    );
    let lookup2 = rt_new_str(&mut h, b"k");
    assert_eq!(
        h.call::<(i32, i64, i32), i32>(
            "rut_runtime_value_map_get",
            (map2, lookup2 as i64, 0x200138)
        )
        .unwrap(),
        1
    );
    let holder_got = h.read_i64(0x200138) as i32;
    assert!(holder_got > 0);
    let opaque_got = h
        .call::<(i32, i32), i64>("rut_runtime_value_field_get", (holder_got, 0))
        .unwrap() as i32;
    assert_eq!(
        h.call::<(i32,), i32>("rut_runtime_opaque_handle", (opaque_got,))
            .unwrap(),
        212
    );
    h.call::<(i32,), ()>("rut_runtime_value_release", (lookup2,))
        .unwrap();
    h.call::<(i32,), ()>("rut_runtime_value_release", (map2,))
        .unwrap();
    assert_eq!(drops(&h, 212), 1);
    h.call::<(i32,), ()>("rut_runtime_reflect_packet_decode_end", (cur2,))
        .unwrap();
    assert_eq!(drops(&h, 211), 1);
    assert_eq!(drops(&h, 212), 1);

    // Full-packet decode path (host future settle) drops the overwritten pin
    // once and keeps the surviving pin owned by the decoded answer.
    let mut payload3 = Vec::new();
    payload3.extend_from_slice(&2u32.to_le_bytes());
    for _ in 0..2 {
        payload3.extend_from_slice(&1u32.to_le_bytes());
        payload3.push(b'k');
    }
    let len3 = rt_write_packet(&mut h, 0x210200, &payload3, &[221, 222]);
    let pkt_bytes = h.read_bytes(0x210200, len3 as usize);
    {
        let mut g = h.hooks();
        g.host_future_status = 1; // HostFutureStatus::Done
        g.host_future_len = pkt_bytes.len() as i64;
        g.host_future_packet = pkt_bytes;
    }
    let fut = h
        .call::<(i32, i32), i32>("rut_runtime_future_from_host", (42, map_str_opaque as i32))
        .unwrap();
    assert!(fut > 0);
    assert_eq!(drops(&h, 221), 1);
    assert_eq!(drops(&h, 222), 0);
    h.call::<(i32,), ()>("rut_runtime_future_release", (fut,))
        .unwrap();
    assert_eq!(drops(&h, 222), 1);
}
