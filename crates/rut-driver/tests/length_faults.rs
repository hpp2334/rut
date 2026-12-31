//! Length-domain law: array repeat counts and `bytes::zeroed` lengths are
//! non-negative — a negative count/length faults `Invalid` naming the
//! operation and value, never silently runs zero times; zero stays legal
//! empty. The compiler's bytes index bounds message names the failing
//! index and the byte length.

mod common;
use common as rut_vm;
use std::rc::Rc;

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

fn make_vm(src: &str) -> rut_vm::interp::Vm {
    let out = compile(src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(5_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
}

fn run_main(src: &str) -> i32 {
    make_vm(src).call::<_, i32>("main", ()).expect("run")
}

fn run_main_trap(src: &str) -> rut_vm::Trap {
    match make_vm(src).call::<_, i32>("main", ()) {
        Ok(_) => panic!("expected a trap:\n{src}"),
        Err(t) => t,
    }
}

#[test]
fn negative_array_repeat_literal_traps_invalid() {
    let src = "\
offer function main() -> int32 {
    let a: [int32] = [7; -1];
    return a.length();
}
";
    let t = run_main_trap(src);
    assert_eq!(t.kind, rut_vm::TrapKind::Invalid);
    assert_eq!(t.message, "array repeat: negative count (-1)");
}

#[test]
fn negative_array_repeat_runtime_count_traps_invalid() {
    let src = "\
offer function main() -> int32 {
    let n = -3;
    let a: [int32] = [7; n];
    return a.length();
}
";
    let t = run_main_trap(src);
    assert_eq!(t.kind, rut_vm::TrapKind::Invalid);
    assert_eq!(t.message, "array repeat: negative count (-3)");
}

#[test]
fn zero_array_repeat_is_a_legal_empty_array() {
    let src = "\
offer function main() -> int32 {
    let a: [int32] = [7; 0];
    if (a.length() != 0) { return 1; }
    return 0;
}
";
    assert_eq!(run_main(src), 0);
}

#[test]
fn negative_bytes_zeroed_traps_invalid_and_zero_is_empty() {
    let bad = "\
offer function main() -> int32 {
    let b = bytes::zeroed(-2);
    return b.length();
}
";
    let t = run_main_trap(bad);
    assert_eq!(t.kind, rut_vm::TrapKind::Invalid);
    assert_eq!(t.message, "bytes.zeroed: negative length (-2)");

    let ok = "\
offer function main() -> int32 {
    let b = bytes::zeroed(0);
    return b.length();
}
";
    assert_eq!(run_main(ok), 0);
}

#[test]
fn bytes_index_bounds_message_names_index_and_len() {
    let cases = [
        (
            "offer function main() -> int32 { let b = bytes::from([1uint8, 2uint8]); return b[3] as int32; }",
            "bytes index 3 out of bounds (len 2)",
        ),
        (
            "offer function main() -> int32 { let b = bytes::from([1uint8, 2uint8]); return b[-1] as int32; }",
            "bytes index -1 out of bounds (len 2)",
        ),
    ];
    for (src, want) in cases {
        let t = run_main_trap(src);
        assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds, "{src}");
        assert_eq!(t.message, want, "{src}");
    }
}
