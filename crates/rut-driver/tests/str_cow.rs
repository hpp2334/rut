//! The block law for `str`: a slice is an ordinary `str` cell sharing its
//! parent's refcounted block. A write copies the shared block out first,
//! so a slice never observes the parent change; slicing is O(1) until a
//! write.

mod common;
use common as rut_vm;
use std::rc::Rc;

/// One source pkg over the auto core — the chain's graph. Parse/check
/// refusals come back as one span-0 diagnostic.
fn compile(src: &str) -> common::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

fn make_vm_limit(src: &str, heap_limit: u64) -> rut_vm::interp::Vm {
    let out = compile(src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(50_000_000),
        heap_limit_bytes: Some(heap_limit),
    };
    rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
}

fn make_vm(src: &str) -> rut_vm::interp::Vm {
    make_vm_limit(src, 64 * 1024 * 1024)
}

fn run_main(src: &str) -> i32 {
    make_vm(src).call::<_, i32>("main", ()).expect("run")
}

#[test]
fn append_after_a_slice_leaves_the_slice_alone() {
    let src = r#"
offer function main() -> int32 {
    let a = "ab";
    let s = f"{a}{a}";
    let w = s.slice(0, 2);
    s = f"{s}c";
    let w2 = s.slice(1, 3);
    s = f"{s}d";
    if (w != "ab") { return -1; }
    if (w2 != "ba") { return -2; }
    if (s != "ababcd") { return -3; }
    if (w.length() != 2) { return -4; }
    if (w2.length() != 2) { return -5; }
    return 1;
}
"#;
    assert_eq!(run_main(src), 1);
}

#[test]
fn a_slice_outlives_its_parent() {
    let src = r#"
offer function main() -> int32 {
    let a = "xy";
    let s = f"{a}{a}";
    let w = s.slice(2, 4);
    s = "other";
    if (w != "xy") { return -1; }
    return w.length();
}
"#;
    assert_eq!(run_main(src), 2);
}

fn doubling_program(extra: &str) -> String {
    let mut src = String::from("offer function main() -> int32 {\n    let s = \"x\";\n");
    for _ in 0..20 {
        src.push_str("    s = f\"{s}{s}\";\n");
    }
    src.push_str(extra);
    src.push_str("    return s.length();\n}\n");
    src
}

#[test]
fn slices_stay_independent_after_a_write() {
    let control = doubling_program("");
    assert_eq!(run_main(&control), 1_048_576);

    let slicing = doubling_program(
        r#"
    let parts: [string] = [];
    for (let i = 0; i < 1000; i += 1) {
        parts.push(s.slice(i * 1000, i * 1000 + 500));
    }
    if (parts.length() != 1000) { return -1; }
    if (parts[0] != s.slice(0, 500)) { return -2; }
    if (parts[999] != s.slice(999000, 999500)) { return -3; }
"#,
    );
    assert_eq!(run_main(&slicing), 1_048_576);

    let writing = doubling_program(
        r#"
    let parts: [string] = [];
    for (let i = 0; i < 1000; i += 1) {
        parts.push(s.slice(i * 1000, i * 1000 + 500));
    }
    if (parts.length() != 1000) { return -1; }
    s = f"{s}!";
    if (s.length() != 1048577) { return -2; }
    if (parts[0] != s.slice(0, 500)) { return -3; }
    if (parts[999] != s.slice(999000, 999500)) { return -4; }
"#,
    );
    assert_eq!(run_main(&writing), 1_048_577);
}
