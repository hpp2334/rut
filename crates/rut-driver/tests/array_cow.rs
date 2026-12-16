//! The block law for arrays through the public door: a `[T]` slice is an
//! ordinary `[T]` sharing the receiver's block; the first write on either
//! side copies that side's window out, so neither observes the other.

use std::rc::Rc;

/// One source pkg over the auto core — the chain's graph. Parse/check
/// refusals come back as one span-0 diagnostic.
fn compile(src: &str) -> rut_compiler::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src).build())
        .build()
        .compile()
    {
        Ok(c) => c.graph,
        Err(e) => rut_compiler::GraphOutput {
            diags: vec![rut_ast::lexer::diag::Diag::new(
                rut_ast::lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

fn make_vm(src: &str) -> rut_vm::interp::Vm {
    let out = compile(src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = rut_compiler::link::flatten(out.program.expect("program"));
    let limits = rut_vm::interp::Limits {
        fuel: Some(50_000_000),
        heap_limit_bytes: Some(64 * 1024 * 1024),
    };
    rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
}

/// Compile, flatten, verify, and run a single-module `main` returning i32.
fn run_main(src: &str) -> i32 {
    make_vm(src).call::<_, i32>("main", ()).expect("run")
}

/// Run `main` returning its answer and the VM-heap high-water mark.
fn run_main_peak(src: &str) -> (i32, u64) {
    let mut vm = make_vm(src);
    let answer = vm.call::<_, i32>("main", ()).expect("run");
    (answer, vm.heap_peak())
}

#[test]
fn str_join_over_a_slice() {
    let src = r#"
offer fn main() -> i32 {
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
offer fn main() -> i32 {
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
offer fn main() -> i32 {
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
fn slices_are_o1_until_a_write() {
    let control = r#"
offer fn main() -> i32 {
    let v: [u8] = [0u8; 1048576];
    if (v.len() != 1048576) { return -1; }
    return 0;
}
"#;
    let (control_answer, p0) = run_main_peak(control);
    assert_eq!(control_answer, 0);

    let slicing = r#"
offer fn main() -> i32 {
    let v: [u8] = [0u8; 1048576];
    let parts: [[u8]] = [];
    for (let i = 0; i < 64; i += 1) {
        parts.push(v.slice(i * 16384, i * 16384 + 16384));
    }
    if (parts.len() != 64) { return -1; }
    return 0;
}
"#;
    let (slicing_answer, p1) = run_main_peak(slicing);
    assert_eq!(slicing_answer, 0);
    assert!(
        p1.saturating_sub(p0) < 40_000,
        "64 slices share the block: peak delta {}, control {p0}, slicing {p1}",
        p1.saturating_sub(p0)
    );

    let writing = r#"
offer fn main() -> i32 {
    let v: [u8] = [0u8; 1048576];
    let parts: [[u8]] = [];
    for (let i = 0; i < 64; i += 1) {
        parts.push(v.slice(i * 16384, i * 16384 + 16384));
    }
    for (let i = 0; i < 64; i += 1) {
        parts[i][0] = 1u8;
    }
    if (parts.len() != 64) { return -1; }
    return 0;
}
"#;
    let (writing_answer, p2) = run_main_peak(writing);
    assert_eq!(writing_answer, 0);
    assert!(
        p2.saturating_sub(p0) > 1_000_000,
        "the first write on each slice copies its 16 KiB window: peak delta {}, control {p0}, writing {p2}",
        p2.saturating_sub(p0)
    );
}
