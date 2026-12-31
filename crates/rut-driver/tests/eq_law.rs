//! The `==` law: every type has a `==` — primitives by value,
//! `str`/`bytes` by content, every other type — records and tuples
//! included — by reference (cell identity: two values are equal
//! exactly when they name the same cell). An optional `?T` is exactly
//! `T | nil`: `nil` equals only `nil`, and two present values compare
//! as their `T` does. The pins here hold the unchanged rows, the
//! record/tuple/generic identity compares, and the identity kinds
//! staying legal.

mod common;
use common as rut_vm;
use std::rc::Rc;

/// Compile-only harness: keeps the diagnostics (the identity
/// kinds' run-time proof lives with the runtime's `same_ref`).
fn compile_program(src: &str) -> rut_driver::CompiledRun {
    rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
        .build()
        .compile()
        .expect("the module composes")
}

fn diags_of(src: &str) -> Vec<String> {
    compile_program(src)
        .diags()
        .iter()
        .map(|d| d.message.clone())
        .collect()
}

#[test]
fn the_identity_kinds_stay_legal() {
    let ds = diags_of(
        "enum Light { Green, Yellow, Red }\n\
         offer function main() -> boolean {\n\
             let g = Light::Green == Light::Green;\n\
             let m: ?int32 = nil;\n\
             let n = m == nil;\n\
             let a: ?int32 = 5;\n\
             let b: ?int32 = 5;\n\
             let both = a == b;\n\
             let o = opaque(1);\n\
             let o2 = o;\n\
             return g && n && both && (o == o2);\n\
         }\n",
    );
    assert!(
        ds.is_empty(),
        "the identity kinds ride the cell compare legally: {ds:?}"
    );
}

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compiled(spec: &str, src: &str) -> common::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src).build())
            .build()
            .compile(),
    )
}

fn graph_of(c: Result<rut_driver::CompiledRun, rut_driver::RunError>) -> common::GraphOutput {
    match c {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

/// Compile, verify, and run `main` — the i64 return.
fn run_main(src: &str) -> i64 {
    let out = compiled("app_main", src);
    assert!(
        out.diags.is_empty(),
        "{}",
        out.diags
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let prog = out.program.expect("linked program");
    let flat = prog;
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    rut_vm::interp::Vm::builder()
        .program(Rc::new(flat))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
        .call::<_, i64>("main", ())
        .expect("run")
}

#[test]
fn the_unchanged_rows_compare_as_today() {
    let src = "\
enum Light { Green, Yellow, Red }

function bare() -> int64 {
    let r: int64 = 0;
    if (5 == 5) { r = r.wrapping_add(1); }
    if (!(5 == 6)) { r = r.wrapping_add(2); }
    if (-0.0 == 0.0) { r = r.wrapping_add(4); }
    if (\"x\" == \"x\") { r = r.wrapping_add(8); }
    if (!(\"x\" == \"y\")) { r = r.wrapping_add(16); }
    if (bytes::from([1, 2]) == bytes::from([1, 2])) { r = r.wrapping_add(32); }
    let arr: [int64] = [1];
    let arr2 = arr;
    if (arr == arr2) { r = r.wrapping_add(64); }
    if (!([1] == [1])) { r = r.wrapping_add(128); }
    if (Light::Green == Light::Green) { r = r.wrapping_add(256); }
    if (Light::Green != Light::Red) { r = r.wrapping_add(512); }
    let o = opaque(1);
    let o2 = o;
    if (o == o2) { r = r.wrapping_add(1024); }
    if (opaque(1) != opaque(1)) { r = r.wrapping_add(2048); }
    if (nil == nil) { r = r.wrapping_add(4096); }
    return r;
}

offer function main() -> int64 { return bare(); }
";
    assert_eq!(run_main(src), 8191);
}

#[test]
fn records_compare_by_reference() {
    let src = "\
struct P {
    public x: int32;
}

offer function main() -> int64 {
    let a = P { x: 1 };
    let b = P { x: 1 };
    let c = a;
    let r: int64 = 0;
    if (!(a == b)) { r = r.wrapping_add(1); }
    if (a == c) { r = r.wrapping_add(2); }
    if (a != b) { r = r.wrapping_add(4); }
    if (!(a != c)) { r = r.wrapping_add(8); }
    return r;
}
";
    assert_eq!(run_main(src), 15);
}

#[test]
fn tuples_compare_by_reference() {
    let src = "\
offer function main() -> int64 {
    let t = (1, 2);
    let u = t;
    let r: int64 = 0;
    if (!((1, 2) == (1, 2))) { r = r.wrapping_add(1); }
    if (t == u) { r = r.wrapping_add(2); }
    return r;
}
";
    assert_eq!(run_main(src), 3);
}

#[test]
fn a_generic_compare_asks_each_t() {
    let src = "\
struct P {
    public x: int32;
}

function same<T>(a: T, b: T) -> boolean {
    return a == b;
}

offer function main() -> int64 {
    let a = P { x: 1 };
    let b = P { x: 1 };
    let r: int64 = 0;
    if (!(same::<P>(a, b))) { r = r.wrapping_add(1); }
    if (same::<P>(a, a)) { r = r.wrapping_add(2); }
    if (same::<int64>(5, 5)) { r = r.wrapping_add(4); }
    if (!(same::<int64>(5, 6))) { r = r.wrapping_add(8); }
    return r;
}
";
    assert_eq!(run_main(src), 15);
}
