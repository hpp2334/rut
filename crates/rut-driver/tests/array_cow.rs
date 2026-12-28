//! The block law for arrays through the public door: a `[T]` slice is an
//! ordinary `[T]` sharing the receiver's block; the first write on either
//! side copies that side's window out, so neither observes the other.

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
            diags: vec![common::test_diag(e.msg)],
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

/// Compile, flatten, verify, and run a single-module `main` returning i32.
fn run_main(src: &str) -> i32 {
    make_vm(src).call::<_, i32>("main", ()).expect("run")
}

#[test]
fn str_join_over_a_slice() {
    let src = r#"
offer function main() -> i32 {
    let v: [str] = ["a", "b", "c"];
    let w = v.slice(0, 2);
    if (str::join(w) != "ab") { return -1; }
    v.push("d");
    if (str::join(w) != "ab") { return -2; }
    if (str::join(v) != "abcd") { return -3; }
    return 1;
}
"#;
    assert_eq!(run_main(src), 1);
}

#[test]
fn opt_slice_set_is_independent() {
    let src = r#"
offer function main() -> i32 {
    let a: [?i32] = [1, nil, 3];
    let w = a.slice(0, 3);
    w[1] = 7;
    let got_a = a[1];
    if (got_a != nil) { return -1; }
    let got_w = w[1];
    if (got_w == nil) { return -2; }
    if (got_w! != 7) { return -3; }
    return 1;
}
"#;
    assert_eq!(run_main(src), 1);
}

#[test]
fn bytes_from_is_a_share_the_array_pays_for() {
    let src = r#"
offer function main() -> i32 {
    let a: [u8] = [1, 2, 3];
    let b = bytes::from(a);
    a.push(4);
    a[0] = 9;
    if (b.len() != 3) { return -1; }
    if (b[0] != 1u8) { return -2; }
    if (a.len() != 4) { return -3; }
    if (a[0] != 9u8) { return -4; }
    return 1;
}
"#;
    assert_eq!(run_main(src), 1);
}

#[test]
fn slice_writes_stay_independent_of_the_parent() {
    let control = r#"
offer function main() -> i32 {
    let v: [u8] = [0u8; 1048576];
    if (v.len() != 1048576) { return -1; }
    return 0;
}
"#;
    assert_eq!(run_main(control), 0);

    let writing = r#"
offer function main() -> i32 {
    let v: [u8] = [0u8; 65536];
    let parts: [[u8]] = [];
    for (let i = 0; i < 64; i += 1) {
        parts.push(v.slice(i * 1024, i * 1024 + 1024));
    }
    for (let i = 0; i < 64; i += 1) {
        parts[i][0] = 1u8;
    }
    if (parts.len() != 64) { return -1; }
    if (parts[63][0] != 1u8) { return -2; }
    if (v[0] != 0u8) { return -3; }
    if (v[63 * 1024] != 0u8) { return -4; }
    return 0;
}
"#;
    assert_eq!(run_main(writing), 0);
}
