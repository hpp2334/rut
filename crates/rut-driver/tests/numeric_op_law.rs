//! The numeric operator law: `%`/`%=` are integer-only, binary
//! mismatches name the cause (comparison, arithmetic, bitwise) instead
//! of offering width advice for non-numeric operands, and module
//! constants store their values in the declared type's bit width.

mod common;
use common as rut_vm;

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

fn assert_one_diag(src: &str, needles: &[&str]) {
    let ds = diags_of(src);
    let ms: Vec<String> = ds.iter().map(|d| d.msg.clone()).collect();
    assert_eq!(ds.len(), 1, "want exactly one diagnostic: {ms:?}");
    for needle in needles {
        assert!(
            ds[0].msg.contains(needle),
            "want {needle:?} in {:?}",
            ds[0].msg
        );
    }
    assert!(
        ds[0].end > ds[0].start,
        "the diagnostic carries a source span: {:?}",
        ds[0]
    );
    assert!(
        !ds[0].msg.contains("emit:"),
        "no emitter text on the diagnostic: {:?}",
        ds[0].msg
    );
}

fn run_main(src: &str) -> i64 {
    let compiled = compile_program(src);
    let ms: Vec<String> = compiled.diags().iter().map(|d| d.msg.clone()).collect();
    assert!(ms.is_empty(), "unexpected diags: {ms:?}");
    let program = common::GraphOutput::from_compiled(compiled)
        .program
        .expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    rut_vm::interp::Vm::builder()
        .program(program)
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
        .call::<_, i64>("main", ())
        .expect("run")
}

#[test]
fn float_mod_and_mod_assign_are_rejected_at_typecheck() {
    let cases = [
        ("offer function main() -> f32 { return 5.5 % 2.0; }", "f32"),
        (
            "offer function main() -> f64 { return 5.5f64 % 2.0f64; }",
            "f64",
        ),
        (
            "offer function main() -> f32 { return 5.5f32 % 2.0f32; }",
            "f32",
        ),
        (
            "offer function main() -> nil { let x = 5.5; x %= 2.0; }",
            "f32",
        ),
        (
            "function dead() -> f32 { return 5.5 % 2.0; }\n\
             offer function main() -> i32 { return 0; }",
            "f32",
        ),
    ];
    for (src, ty) in cases {
        assert_one_diag(src, &["`%` needs integers", ty]);
    }
}

#[test]
fn generic_mod_instantiated_with_float_is_rejected_at_typecheck() {
    let cases = [
        (
            "function g<T>(a: T, b: T) -> T { return a % b; }\n\
             offer function main() -> i32 { let _ = g::<f32>(1.0, 2.0); return 0; }",
            "f32",
        ),
        (
            "function g<T>(a: T, b: T) -> T { return a % b; }\n\
             offer function main() -> i32 { let _ = g::<f64>(1.0, 2.0); return 0; }",
            "f64",
        ),
        (
            "function h<T>(a: T) -> T { let b = a; b %= a; return b; }\n\
             offer function main() -> i32 { let _ = h::<f32>(1.0); return 0; }",
            "f32",
        ),
        (
            "function h<T>(a: T) -> T { let b = a; b %= a; return b; }\n\
             offer function main() -> i32 { let _ = h::<f64>(1.0); return 0; }",
            "f64",
        ),
    ];
    for (src, ty) in cases {
        assert_one_diag(src, &["`%` needs integers", ty]);
    }
}

#[test]
fn generic_mod_mixed_width_is_rejected_at_typecheck() {
    let src = "function g<T>(a: T) -> i64 { return a % 1i64; }\n\
               offer function main() -> i32 { let _ = g::<i32>(1); return 0; }";
    assert_one_diag(src, &["`%` needs integers", "i32", "i64"]);
}

#[test]
fn generic_mod_assign_with_non_int_value_is_rejected_at_typecheck() {
    let cases = [
        (
            "function h<T>(a: T) -> i32 { let b: i32 = 1; b %= a; return b; }\n\
             offer function main() -> i32 { let _ = h::<f64>(2.0); return 0; }",
            "f64",
        ),
        (
            "function h<T>(a: T) -> i32 { let b: i32 = 1; b %= a; return b; }\n\
             offer function main() -> i32 { let _ = h::<bool>(true); return 0; }",
            "bool",
        ),
    ];
    for (src, ty) in cases {
        assert_one_diag(src, &["assignment type mismatch", "i32", ty]);
    }
}

#[test]
fn integer_mod_and_mod_assign_compile_and_run() {
    let src = "offer function main() -> i64 {\n\
               \x20   let r: i64 = 0;\n\
               \x20   if (-7 % 2 == -1) { r += 1; }\n\
               \x20   if (7 % -2 == 1) { r += 2; }\n\
               \x20   let x = 5;\n\
               \x20   x %= 2;\n\
               \x20   if (x == 1) { r += 4; }\n\
               \x20   return r;\n\
               }\n";
    assert_eq!(run_main(src), 7);
}

#[test]
fn binary_mismatch_diagnostics_name_the_cause() {
    let arithmetic = "offer function main() -> nil { let x = 1 + true; }";
    assert_one_diag(arithmetic, &["arithmetic needs numbers — found `bool`"]);
    let ds = diags_of(arithmetic);
    assert!(
        !ds.iter()
            .any(|d| d.msg.contains("equal width") || d.msg.contains("convert first")),
        "no width advice for non-numeric operands: {:?}",
        ds.iter().map(|d| d.msg.clone()).collect::<Vec<_>>()
    );

    let comparison_cases = [
        (
            "offer function main() -> nil { let x = 1 == \"1\"; }",
            "cannot compare `i32` with `str` — operands must have the same type",
        ),
        (
            "offer function main() -> nil { let x = 1 == true; }",
            "cannot compare `i32` with `bool` — operands must have the same type",
        ),
        (
            "offer function main() -> nil { let x = 1 < 2.0; }",
            "cannot compare `i32` with `f32` — operands must have the same type",
        ),
        (
            "offer function main() -> nil { let x = 5; let ok = x == nil; }",
            "`nil` compares only with a nullable — `i32` is not `?T`",
        ),
    ];
    for (src, want) in comparison_cases {
        assert_one_diag(src, &[want]);
        let ds = diags_of(src);
        assert!(
            !ds.iter()
                .any(|d| d.msg.contains("equal width") || d.msg.contains("convert")),
            "no width/convert advice for comparison mismatches: {:?}",
            ds.iter().map(|d| d.msg.clone()).collect::<Vec<_>>()
        );
    }
    assert_one_diag(
        "offer function main() -> nil { let x = true + false; }",
        &["arithmetic needs numbers — found `bool`"],
    );
    assert_one_diag(
        "offer function main() -> nil { let x: i32 = 1; let y: u8 = 2; let z = x + y; }",
        &["operands must have equal width: `i32` vs `u8` — convert first"],
    );
    assert_one_diag(
        "offer function main() -> nil { let x = true < false; }",
        &["ordering comparisons need numbers — `bool` has none"],
    );
}

#[test]
fn valid_comparisons_compile_and_run() {
    let src = "offer function main() -> i64 {\n\
               \x20   let r: i64 = 0;\n\
               \x20   if (1 < 2) { r += 1; }\n\
               \x20   if (1 == 1) { r += 2; }\n\
               \x20   let m: ?i32 = nil;\n\
               \x20   if (m == nil) { r += 4; }\n\
               \x20   let a: ?i32 = 5;\n\
               \x20   let b: ?i32 = 5;\n\
               \x20   if (a == b) { r += 8; }\n\
               \x20   if (\"x\" == \"x\") { r += 16; }\n\
               \x20   if (bytes::from([1, 2]) == bytes::from([1, 2])) { r += 32; }\n\
               \x20   return r;\n\
               }\n";
    assert_eq!(run_main(src), 63);
}

#[test]
fn module_consts_store_declared_width_bits() {
    let src = "const PI: f32 = 3.14159f32;\n\
               const INTF: f32 = 1;\n\
               const NEG: f32 = -0.5f32;\n\
               const D: f64 = 2.5;\n\
               offer function main() -> i64 {\n\
               \x20   let r: i64 = 0;\n\
               \x20   if (PI > 3.14f32 && PI < 3.15f32) { r += 1; }\n\
               \x20   if (PI + 1.0f32 > 4.14f32 && PI + 1.0f32 < 4.15f32) { r += 2; }\n\
               \x20   if (INTF == 1.0f32) { r += 4; }\n\
               \x20   if (NEG == -0.5f32) { r += 8; }\n\
               \x20   if (D == 2.5f64) { r += 16; }\n\
               \x20   return r;\n\
               }\n";
    assert_eq!(run_main(src), 31);
}
