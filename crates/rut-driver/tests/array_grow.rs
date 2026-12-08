//! The one-sequence law, phase 1: `[T]` grows in place. `push(v)`
//! appends (retaining a ref element, charging growth), `pop()` removes
//! the last element (transferring a ref, trapping on empty), `len()` is
//! the live count, windows stay attached to the parent cell but reject
//! push/pop, and `for (x of a)` snapshots the length at loop entry.

use std::cell::RefCell;
use std::rc::Rc;

use rut_ast::parser::Mode;

/// One source pkg over the auto core — the chain's graph. Parse/check
/// refusals come back as one span-0 diagnostic.
fn compile(src: &str) -> rut_driver::GraphOutput {
    match rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src, Mode::Impl).build())
        .build()
        .compile()
    {
        Ok(c) => c.graph,
        Err(e) => rut_driver::GraphOutput {
            diags: vec![rut_lexer::diag::Diag::new(
                rut_lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

fn make_vm(src: &str) -> rut_vm::interp::Vm {
    let out = compile(src);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = rut_core::link::flatten(out.program.expect("program"));
    rut_vm::verify::verify(&prog).expect("verify");
    let limits = rut_vm::interp::Limits {
        fuel: Some(50_000_000),
        heap_limit_bytes: Some(64 * 1024 * 1024),
        interrupt_every: 1024,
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

const VIEW_TRAP: &str = "an array view is fixed-length — copy the elements out to grow or shrink";

#[test]
fn push_pop_len_grows() {
    let src = "\
entry fn main() -> i32 {
    let a: [i32] = [1, 2];
    a.push(3);
    let before = a.len();
    let x = a.pop();
    let after = a.len();
    return before * 100 + x * 10 + after;
}
";
    // 3 * 100 + 3 * 10 + 2
    assert_eq!(run_main(src), 332);
}

#[test]
fn push_grows_past_capacity() {
    let src = "\
entry fn main() -> i32 {
    let a: [i32] = [];
    for (let i = 0; i < 1000; i += 1) {
        a.push(i);
    }
    if (a.len() != 1000) { return -1; }
    for (let i = 0; i < 1000; i += 1) {
        if (a[i] != i) { return -2; }
    }
    return a.len();
}
";
    assert_eq!(run_main(src), 1000);
}

#[test]
fn pop_empty_traps() {
    let src = "\
entry fn main() -> i32 {
    let a: [i32] = [];
    return a.pop();
}
";
    let t = run_main_trap(src);
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert_eq!(t.msg, "pop on an empty array", "{}", t.msg);
}

#[test]
fn view_push_pop_traps() {
    let push = "\
entry fn main() -> i32 {
    let a: [i32] = [1, 2, 3];
    let w = a.slice(0, 2)!;
    w.push(9);
    return 0;
}
";
    let t = run_main_trap(push);
    assert_eq!(t.kind, rut_vm::TrapKind::Invalid);
    assert_eq!(t.msg, VIEW_TRAP, "{}", t.msg);

    let pop = "\
entry fn main() -> i32 {
    let a: [i32] = [1, 2, 3];
    let w = a.slice(0, 2)!;
    return w.pop();
}
";
    let t = run_main_trap(pop);
    assert_eq!(t.kind, rut_vm::TrapKind::Invalid);
    assert_eq!(t.msg, VIEW_TRAP, "{}", t.msg);
}

#[test]
fn parent_growth_keeps_view_attached() {
    let src = "\
entry fn main() -> i32 {
    let a: [i32] = [1, 2];
    let w = a.slice(0, 2)!;
    a.push(9);
    if (w[0] != 1) { return -1; }
    if (w.len() != 2) { return -2; }
    if (a.len() != 3) { return -3; }
    w[0] = 40;
    if (a[0] != 40) { return -4; }
    return 1;
}
";
    assert_eq!(run_main(src), 1);
}

#[test]
fn for_snapshots_length() {
    let src = "\
entry fn main() -> i32 {
    let a: [i32] = [1, 2];
    let n = 0;
    let sum = 0;
    for (let x of a) {
        a.push(x);
        n += 1;
        sum += x;
    }
    if (n != 2) { return -1; }
    if (a.len() != 4) { return -2; }
    if (sum != 3) { return -3; }
    return n;
}
";
    assert_eq!(run_main(src), 2);
}

#[test]
fn generic_push_pop() {
    let src = "\
fn grow<T>(xs: [T], v: T) -> i32 {
    xs.push(v);
    return xs.len();
}
entry fn main() -> i32 {
    let a: [i32] = [1, 2];
    let n = grow<i32>(a, 3);
    let b: [str] = [\"x\"];
    let m = grow<str>(b, \"y\");
    let popped = b.pop();
    if (a.len() != 3) { return -1; }
    if (n != 3) { return -2; }
    if (m != 2) { return -3; }
    if (popped != \"y\") { return -4; }
    return n + m;
}
";
    assert_eq!(run_main(src), 5);
}

/// The `[disposal]` struct logs its death through ink; the array's retain
/// keeps the pushed value alive after the local rebinds, `pop` transfers
/// it out, and each value disposes exactly once at the frame end.
fn run_logged(src: &str) -> (rut_vm::interp::Vm, Vec<String>) {
    let combined = format!("{src}\nuse ink::{{Logger}};\n");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ink = rut_native::dir_pkgs(&root.join("rut/ink")).expect("mount ink (+rt)");
    let world: Vec<rut_driver::Pkg> = ink
        .pkgs()
        .iter()
        .chain(std::iter::once(
            &rut_native::tree_pkg("strbuild_host").expect("the toolchain tree's rut/strbuild_host"),
        ))
        .cloned()
        .collect();
    let program = world
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p))
        .pkg(
            rut_driver::Pkg::builder("app_main", &combined, Mode::Impl)
                .manifest(rut_driver::Manifest::lib("app_main", &["ink"]))
                .build(),
        )
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .entrypoint("app_main")
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "diags: {:?}",
        compiled.graph.diags
    );
    let prog = compiled.graph.program.expect("linked program");
    rut_vm::verify::verify(&prog).expect("verify");
    let lines: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = lines.clone();
    let ctx = world
        .iter()
        .cloned()
        .fold(rut_driver::Bundle::builder(), |b, p| b.pkg(p))
        .build()
        .host_pkg_ctx();
    let mut hosts = rut_vm::interp::HostRegistry::new();
    hosts.install_host_pkg(
        &ctx,
        rut_std::logger::pkg(move |msg| {
            sink.borrow_mut().push(msg.to_string());
        }),
    );
    // the mounted host surface's rows must be bound (the mount =
    // declare = install law; the surface is inert here, the bodies
    // bind anyway)
    hosts.install_host_pkg(&ctx, rut_std::strbuild::pkg());
    hosts.verify_against(&ctx.flatten());
    let limits = rut_vm::interp::Limits {
        fuel: Some(2_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    vm.call::<_, i32>("main", ()).expect("run");
    let out_lines = lines.borrow().clone();
    (vm, out_lines)
}

#[test]
fn ref_retain_and_transfer() {
    let src = r#"
use builtin::{ DisposalContext };
struct A {
    n: i32 = 0;
    [disposal] fn release(self, cx: DisposalContext) {
        Logger::new("t").info(f"gone {self.n}");
    }
}
entry fn main() -> i32 {
    let a: [A] = [];
    let x = A { n: 1 };
    a.push(x);
    x = A { n: 2 };
    let y = a.pop();
    if (y.n != 1) { return -1; }
    if (a.len() != 0) { return -2; }
    return 0;
}
"#;
    let (_vm, lines) = run_logged(src);
    assert_eq!(lines.len(), 2, "each value disposes once: {lines:?}");
    assert_eq!(
        lines.iter().filter(|l| *l == "gone 1").count(),
        1,
        "the pushed value survives the local rebind and disposes once: {lines:?}"
    );
    assert_eq!(
        lines.iter().filter(|l| *l == "gone 2").count(),
        1,
        "the rebound local disposes once: {lines:?}"
    );
}

#[test]
fn opt_prim_round_trip() {
    let src = "\
entry fn main() -> i32 {
    let a: [?i64] = [];
    a.push(5);
    a.push(nil);
    if (a.len() != 2) { return -1; }
    let x = a[0];
    let y = a[1];
    if (x == nil) { return -2; }
    if (y != nil) { return -3; }
    let p = a.pop();
    let q = a.pop();
    if (p != nil) { return -4; }
    if (q == nil) { return -5; }
    if (q! != 5) { return -6; }
    if (a.len() != 0) { return -7; }
    return 1;
}
";
    assert_eq!(run_main(src), 1);
}

#[test]
fn bytes_from_array_copies_live_length() {
    let src = "\
entry fn main() -> i32 {
    let a: [u8] = [];
    for (let i = 0; i < 10; i += 1) {
        a.push(i as u8);
    }
    let b = bytes::from(a);
    if (b.len() != 10) { return -1; }
    if (b[0] != 0u8) { return -2; }
    if (b[9] != 9u8) { return -3; }
    return b.len();
}
";
    assert_eq!(run_main(src), 10);
}

#[test]
fn push_wrong_arity_and_type_diagnose() {
    let arity = "\
entry fn main() -> i32 {
    let a: [i32] = [];
    a.push();
    return 0;
}
";
    let out = compile(arity);
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("`push` takes one argument") && d.msg.contains("got 0")),
        "wrong arity names the arity: {:?}",
        out.diags
    );

    let ty = "\
entry fn main() -> i32 {
    let a: [i32] = [];
    a.push(\"x\");
    return 0;
}
";
    let out = compile(ty);
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("argument 1 is `str`, `i32` expected")),
        "wrong element type is diagnosed: {:?}",
        out.diags
    );
}

#[test]
fn str_bytes_reject_push() {
    let str_src = "\
entry fn main() -> i32 {
    \"x\".push(1);
    return 0;
}
";
    let out = compile(str_src);
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("`str` has no method `push`")),
        "str keeps its no-member message: {:?}",
        out.diags
    );

    let bytes_src = "\
entry fn main() -> i32 {
    let b = bytes::from([1u8]);
    b.push(1);
    return 0;
}
";
    let out = compile(bytes_src);
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("`bytes` has no method `push`")),
        "bytes keeps its no-member message: {:?}",
        out.diags
    );
}
