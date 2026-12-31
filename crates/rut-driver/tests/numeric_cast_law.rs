//! The numeric cast and literal law: `as` is the sole converter between
//! numeric primitives (source and target both checked at typecheck),
//! int→float casts convert directly at the target width, and a numeric
//! literal is one typed value whose sign is folded and range-checked in
//! the resolved type.

mod common;
use common as rut_vm;
use rut_vm::interp::Vm;

fn compile_program(src: &str) -> rut_driver::CompiledRun {
    rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
        .build()
        .compile()
        .expect("the module composes")
}

fn diags_of(src: &str) -> Vec<rut_driver::Diag> {
    compile_program(src).diags().to_vec()
}

fn assert_one_cast_diag(src: &str, needle: &str) {
    let ds = diags_of(src);
    let ms: Vec<String> = ds.iter().map(|d| d.message.clone()).collect();
    assert_eq!(ds.len(), 1, "want exactly one diagnostic: {ms:?}");
    assert!(
        ds[0]
            .message
            .contains("`as` converts between numeric primitives")
            && ds[0].message.contains(needle),
        "want the cast diagnostic naming {needle:?}: {:?}",
        ds[0].message
    );
    assert!(
        ds[0].end > ds[0].start,
        "the cast diagnostic carries a source span: {:?}",
        ds[0]
    );
    assert!(
        !ds[0].message.contains("expected"),
        "no parser cascade on the cast diagnostic: {:?}",
        ds[0].message
    );
}

fn vm_of(src: &str) -> Vm {
    let compiled = compile_program(src);
    let ms: Vec<String> = compiled.diags().iter().map(|d| d.message.clone()).collect();
    assert!(ms.is_empty(), "unexpected diags: {ms:?}");
    let program = common::GraphOutput::from_compiled(compiled)
        .program
        .expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    Vm::builder()
        .program(program)
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
}

#[test]
fn int_to_float_casts_round_at_target_width() {
    let src = r#"
offer function c_three() -> float32 { return 3 as float32; }
offer function c_neg_three() -> float32 { return -3 as float32; }
offer function c_u32() -> float32 { return 300uint32 as float32; }
offer function c_2_24() -> float32 { return 16777216 as float32; }
offer function c_2_24_plus1() -> float32 { return 16777217 as float32; }
offer function c_2_24_minus1() -> float32 { return 16777215 as float32; }
offer function c_million() -> float32 { return 1000000int64 as float32; }
offer function c_u64max() -> float32 { return 18446744073709551615uint64 as float32; }
offer function c_i8() -> float32 { return (-5int8) as float32; }
offer function c_i16() -> float32 { return (-5int16) as float32; }
offer function c_i16_300() -> float32 { return (-300int16) as float32; }
offer function c_u8() -> float32 { return 255uint8 as float32; }
offer function c_u16() -> float32 { return 65535uint16 as float32; }
offer function d_2_24_plus1() -> float64 { return 16777217 as float64; }
offer function d_neg_three() -> float64 { return -3 as float64; }
offer function d_u64max() -> float64 { return 18446744073709551615uint64 as float64; }
"#;
    let mut vm = vm_of(src);
    assert_eq!(vm.call::<_, f32>("c_three", ()).expect("run"), 3.0f32);
    assert_eq!(vm.call::<_, f32>("c_neg_three", ()).expect("run"), -3.0f32);
    assert_eq!(vm.call::<_, f32>("c_u32", ()).expect("run"), 300.0f32);
    assert_eq!(vm.call::<_, f32>("c_2_24", ()).expect("run"), 16777216.0f32);
    assert_eq!(
        vm.call::<_, f32>("c_2_24_plus1", ()).expect("run"),
        16777216.0f32
    );
    assert_eq!(
        vm.call::<_, f32>("c_2_24_minus1", ()).expect("run"),
        16777215.0f32
    );
    assert_eq!(
        vm.call::<_, f32>("c_million", ()).expect("run"),
        1000000.0f32
    );
    assert_eq!(
        vm.call::<_, f32>("c_u64max", ()).expect("run"),
        u64::MAX as f32
    );
    // narrow signed widths sign-extend to the i64 conversion operand
    assert_eq!(vm.call::<_, f32>("c_i8", ()).expect("run"), -5.0f32);
    assert_eq!(vm.call::<_, f32>("c_i16", ()).expect("run"), -5.0f32);
    assert_eq!(vm.call::<_, f32>("c_i16_300", ()).expect("run"), -300.0f32);
    // narrow unsigned widths zero-extend
    assert_eq!(vm.call::<_, f32>("c_u8", ()).expect("run"), 255.0f32);
    assert_eq!(vm.call::<_, f32>("c_u16", ()).expect("run"), 65535.0f32);
    // int→f64 controls
    assert_eq!(
        vm.call::<_, f64>("d_2_24_plus1", ()).expect("run"),
        16777217.0f64
    );
    assert_eq!(vm.call::<_, f64>("d_neg_three", ()).expect("run"), -3.0f64);
    assert_eq!(
        vm.call::<_, f64>("d_u64max", ()).expect("run"),
        u64::MAX as f64
    );
}

#[test]
fn casts_reject_non_numeric_sources_and_targets() {
    let cases = [
        (
            "offer function main() -> nil { let x = true as int32; }",
            "found `boolean`",
        ),
        (
            "offer function main() -> nil { let x = false as uint8; }",
            "found `boolean`",
        ),
        (
            "offer function main() -> nil { let x = true as float64; }",
            "found `boolean`",
        ),
        (
            "offer function main() -> nil { let x = 1 as boolean; }",
            "`boolean` is not one",
        ),
        (
            "offer function main() -> nil { let x = 3 as string; }",
            "`string` is not one",
        ),
        (
            "offer function main() -> nil { let b: bytes = bytes::from([1uint8, 2uint8]); let x = b as bytes; }",
            "`bytes` is not one",
        ),
        (
            "offer function main() -> nil { let s: string = \"hi\"; let x = s as int32; }",
            "found `string`",
        ),
        (
            "offer function main() -> nil { let x: int32 = 5; let y = x as string; }",
            "`string` is not one",
        ),
    ];
    for (src, needle) in cases {
        assert_one_cast_diag(src, needle);
    }
}

#[test]
fn negated_min_literals_fold_without_a_runtime_negate() {
    let src = r#"
offer function m_i8() -> int8 { return -128int8; }
offer function m_i16() -> int16 { return -32768int16; }
offer function m_i32() -> int32 { return -2147483648int32; }
offer function m_i64() -> int64 { return -9223372036854775808int64; }
offer function ctx() -> int32 {
    let a: int8 = -128;
    let b: int16 = -32768;
    let c: int32 = -2147483648;
    let d: int64 = -9223372036854775808int64;
    let e = -128int8;
    if (a != -128int8) { return 1; }
    if (b != -32768int16) { return 2; }
    if (c != -2147483648int32) { return 3; }
    if (d != -9223372036854775808int64) { return 4; }
    if (e != -128int8) { return 5; }
    return 0;
}
"#;
    let mut vm = vm_of(src);
    assert_eq!(vm.call::<_, i8>("m_i8", ()).expect("run"), i8::MIN);
    assert_eq!(vm.call::<_, i16>("m_i16", ()).expect("run"), i16::MIN);
    assert_eq!(vm.call::<_, i32>("m_i32", ()).expect("run"), i32::MIN);
    assert_eq!(vm.call::<_, i64>("m_i64", ()).expect("run"), i64::MIN);
    assert_eq!(vm.call::<_, i32>("ctx", ()).expect("run"), 0);
}

#[test]
fn negative_literals_are_rejected_for_unsigned_targets() {
    for (src, needle) in [
        (
            "offer function main() -> nil { let x: uint8 = -1; }",
            "does not fit `uint8`",
        ),
        (
            "offer function main() -> nil { let x: uint32 = -5; }",
            "does not fit `uint32`",
        ),
        (
            "import { sleep } from \"builtin\";\noffer function main() -> nil { let s = sleep(-5); }",
            "does not fit `uint32`",
        ),
    ] {
        let ds = diags_of(src);
        let ms: Vec<String> = ds.iter().map(|d| d.message.clone()).collect();
        assert!(
            ds.iter().any(|d| d.message.contains(needle)),
            "want {needle:?} in {src}: {ms:?}"
        );
    }
}
