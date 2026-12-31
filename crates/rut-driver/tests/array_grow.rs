//! The one-sequence law, phase 1: `[T]` grows in place. `push(v)`
//! appends (retaining a ref element, charging growth), `pop()` removes
//! the last element (transferring a ref, trapping on empty), `len()` is
//! the live count, a slice is an ordinary `[T]` sharing a block (a copy
//! paid on first write), and `for (x of a)` snapshots the length at loop
//! entry.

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

fn make_vm(src: &str) -> rut_vm::interp::Vm {
    let out = compile(src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("program");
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

/// Run `main` expecting a trap; the trap is the result.
fn run_main_trap(src: &str) -> rut_vm::Trap {
    match make_vm(src).call::<_, i32>("main", ()) {
        Ok(_) => panic!("expected a trap:\n{src}"),
        Err(t) => t,
    }
}

#[test]
fn push_pop_len_grows() {
    let src = "\
offer function main() -> int32 {
    let a: [int32] = [1, 2];
    a.push(3);
    let before = a.length();
    let x = a.pop();
    let after = a.length();
    return before * 100 + x * 10 + after;
}
";
    // 3 * 100 + 3 * 10 + 2
    assert_eq!(run_main(src), 332);
}

#[test]
fn push_grows_past_capacity() {
    let src = "\
offer function main() -> int32 {
    let a: [int32] = [];
    for (let i = 0; i < 1000; i += 1) {
        a.push(i);
    }
    if (a.length() != 1000) { return -1; }
    for (let i = 0; i < 1000; i += 1) {
        if (a[i] != i) { return -2; }
    }
    return a.length();
}
";
    assert_eq!(run_main(src), 1000);
}

#[test]
fn pop_empty_traps() {
    let src = "\
offer function main() -> int32 {
    let a: [int32] = [];
    return a.pop();
}
";
    let t = run_main_trap(src);
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert_eq!(t.message, "array.pop: empty array (len 0)", "{}", t.message);
}

#[test]
fn slice_push_pop_grow_the_slice_only() {
    let src = "\
offer function main() -> int32 {
    let a: [int32] = [1, 2, 3];
    let w = a.slice(0, 2);
    w.push(9);
    if (w.length() != 3) { return -1; }
    if (a.length() != 3) { return -2; }
    let x = w.pop();
    if (x != 9) { return -3; }
    if (w.length() != 2) { return -4; }
    if (a[2] != 3) { return -5; }
    return 1;
}
";
    assert_eq!(run_main(src), 1);
}

#[test]
fn parent_growth_leaves_the_slice_alone() {
    let src = "\
offer function main() -> int32 {
    let a: [int32] = [1, 2];
    let w = a.slice(0, 2);
    a.push(9);
    if (w[0] != 1) { return -1; }
    if (w.length() != 2) { return -2; }
    if (a.length() != 3) { return -3; }
    w[0] = 40;
    if (a[0] != 1) { return -4; }
    return 1;
}
";
    assert_eq!(run_main(src), 1);
}

#[test]
fn for_snapshots_length() {
    let src = "\
offer function main() -> int32 {
    let a: [int32] = [1, 2];
    let n = 0;
    let sum = 0;
    for (let x of a) {
        a.push(x);
        n += 1;
        sum += x;
    }
    if (n != 2) { return -1; }
    if (a.length() != 4) { return -2; }
    if (sum != 3) { return -3; }
    return n;
}
";
    assert_eq!(run_main(src), 2);
}

#[test]
fn generic_push_pop() {
    let src = "\
function grow<T>(xs: [T], v: T) -> int32 {
    xs.push(v);
    return xs.length();
}
offer function main() -> int32 {
    let a: [int32] = [1, 2];
    let n = grow::<int32>(a, 3);
    let b: [string] = [\"x\"];
    let m = grow::<string>(b, \"y\");
    let popped = b.pop();
    if (a.length() != 3) { return -1; }
    if (n != 3) { return -2; }
    if (m != 2) { return -3; }
    if (popped != \"y\") { return -4; }
    return n + m;
}
";
    assert_eq!(run_main(src), 5);
}

#[test]
fn ref_retain_and_transfer() {
    // The array's retain keeps the pushed value alive after the local
    // rebinds and `pop` transfers ownership out; the last strong handle
    // dropping makes the weak's upgrade answer nil.
    let src = r#"
import { Weak } from "builtin";
struct A {
    n: int32 = 0;
}
function alive(w: Weak<A>) -> boolean {
    let b = w.upgrade();
    return b != nil;
}
offer function main() -> int32 {
    let a: [A] = [];
    let x = A { n: 1 };
    let w = Weak::new(x);
    a.push(x);
    x = A { n: 2 };
    if (!alive(w)) { return -1; }
    let y = a.pop();
    if (y.n != 1) { return -2; }
    if (a.length() != 0) { return -3; }
    y = A { n: 3 };
    if (alive(w)) { return -4; }
    return 0;
}
"#;
    assert_eq!(run_main(src), 0);
}

#[test]
fn opt_prim_round_trip() {
    let src = "\
offer function main() -> int32 {
    let a: [?int64] = [];
    a.push(5);
    a.push(nil);
    if (a.length() != 2) { return -1; }
    let x = a[0];
    let y = a[1];
    if (x == nil) { return -2; }
    if (y != nil) { return -3; }
    let p = a.pop();
    let q = a.pop();
    if (p != nil) { return -4; }
    if (q == nil) { return -5; }
    if (q! != 5) { return -6; }
    if (a.length() != 0) { return -7; }
    return 1;
}
";
    assert_eq!(run_main(src), 1);
}

#[test]
fn bytes_from_array_copies_live_length() {
    // bytes::from is a share of the live window (the array's first write
    // copies, leaving the bytes unchanged).
    let src = "\
offer function main() -> int32 {
    let a: [uint8] = [];
    for (let i = 0; i < 10; i += 1) {
        a.push(i as uint8);
    }
    let b = bytes::from(a);
    if (b.length() != 10) { return -1; }
    if (b[0] != 0uint8) { return -2; }
    if (b[9] != 9uint8) { return -3; }
    return b.length();
}
";
    assert_eq!(run_main(src), 10);
}

#[test]
fn push_wrong_arity_and_type_diagnose() {
    let arity = "\
offer function main() -> int32 {
    let a: [int32] = [];
    a.push();
    return 0;
}
";
    let out = compile(arity);
    assert!(
        out.diags
            .iter()
            .any(|d| d.message.contains("`push` takes one argument") && d.message.contains("got 0")),
        "wrong arity names the arity: {:?}",
        out.diags
    );

    let ty = "\
offer function main() -> int32 {
    let a: [int32] = [];
    a.push(\"x\");
    return 0;
}
";
    let out = compile(ty);
    assert!(
        out.diags.iter().any(|d| d
            .message
            .contains("argument 1 is `string`, `int32` expected")),
        "wrong element type is diagnosed: {:?}",
        out.diags
    );
}

#[test]
fn str_bytes_reject_push() {
    let str_src = "\
offer function main() -> int32 {
    \"x\".push(1);
    return 0;
}
";
    let out = compile(str_src);
    assert!(
        out.diags
            .iter()
            .any(|d| d.message.contains("`string` has no method `push`")),
        "str keeps its no-member message: {:?}",
        out.diags
    );

    let bytes_src = "\
offer function main() -> int32 {
    let b = bytes::from([1uint8]);
    b.push(1);
    return 0;
}
";
    let out = compile(bytes_src);
    assert!(
        out.diags
            .iter()
            .any(|d| d.message.contains("`bytes` has no method `push`")),
        "bytes keeps its no-member message: {:?}",
        out.diags
    );
}
