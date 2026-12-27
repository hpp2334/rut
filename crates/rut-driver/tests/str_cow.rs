//! The block law for `str`: a slice is an ordinary `str` cell sharing its
//! parent's refcounted block. A write copies the shared block out first,
//! so a slice never observes the parent change; slicing is O(1) until a
//! write.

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

/// Compile, flatten, verify, and run a single-module `main` returning i32,
/// returning its answer and the VM-heap high-water mark.
fn run_main_peak(src: &str) -> (i32, u64) {
    let mut vm = make_vm(src);
    let answer = vm.call::<_, i32>("main", ()).expect("run");
    (answer, vm.heap_peak())
}

#[test]
fn append_after_a_slice_leaves_the_slice_alone() {
    let src = r#"
offer function main() -> i32 {
    let a = "ab";
    let s = f"{a}{a}";
    let w = s.slice(0, 2);
    s = f"{s}c";
    let w2 = s.slice(1, 3);
    s = f"{s}d";
    if (w != "ab") { return -1; }
    if (w2 != "ba") { return -2; }
    if (s != "ababcd") { return -3; }
    if (w.len() != 2) { return -4; }
    if (w2.len() != 2) { return -5; }
    return 1;
}
"#;
    let (answer, _) = run_main_peak(src);
    assert_eq!(answer, 1);
}

#[test]
fn a_slice_outlives_its_parent() {
    let src = r#"
offer function main() -> i32 {
    let a = "xy";
    let s = f"{a}{a}";
    let w = s.slice(2, 4);
    s = "other";
    if (w != "xy") { return -1; }
    return w.len();
}
"#;
    let (answer, _) = run_main_peak(src);
    assert_eq!(answer, 2);
}

fn doubling_program(extra: &str) -> String {
    let mut src = String::from("offer function main() -> i32 {\n    let s = \"x\";\n");
    for _ in 0..20 {
        src.push_str("    s = f\"{s}{s}\";\n");
    }
    src.push_str(extra);
    src.push_str("    return s.len();\n}\n");
    src
}

/// A VM over an inline host pkg whose `catch_write` row nested-calls the
/// app's `attempt_write` offer and catches an `OutOfMemory` trap.
fn vm_with_catch_write(src: &str, heap_limit_bytes: u64) -> rut_vm::interp::Vm {
    let program = rut_driver::Bundle::builder()
        .pkg(
            rut_driver::Pkg::builder("probe", "export host function catch_write() -> i64;\n")
                .build(),
        )
        .pkg(
            rut_driver::Pkg::builder("app", src)
                .manifest(rut_driver::Manifest::lib("app", &["probe"]))
                .build(),
        )
        .root("app")
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .unwrap();
    assert!(
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled.graph.diags
    );
    let plan = compiled.host_plan().clone();
    let prog = compiled.graph.program.expect("program");
    let mut hosts = rut_vm::interp::HostRegistry::new();
    plan.install_engine(&mut hosts);
    rut_vm::register!(
        hosts,
        plan.binding_id("probe", "index.rut", "catch_write")
            .expect("probe catch_write"),
        () -> i64,
        |vm: &mut rut_vm::interp::Vm| -> Result<i64, rut_vm::Trap> {
            match vm.call::<_, i64>("attempt_write", ()) {
                Ok(_) => Ok(0),
                Err(t) if t.kind == rut_vm::TrapKind::OutOfMemory => Ok(-7),
                Err(t) => Err(t),
            }
        }
    );
    let limits = rut_vm::interp::Limits {
        fuel: Some(50_000_000),
        heap_limit_bytes: Some(heap_limit_bytes),
    };
    rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm")
}

#[test]
fn a_failed_growth_leaves_the_visible_strs_intact_and_the_heap_at_baseline() {
    let src = r#"
import { catch_write } from "probe";

offer function attempt_write() -> i64 {
    let s = "x";
    let i = 0;
    while (i < 24) {
        s = f"{s}{s}";
        i += 1;
    }
    return s.len() as i64;
}

offer function main() -> i64 {
    let a = "ab";
    let s = f"{a}{a}";
    let w = s.slice(0, 2);
    let got = catch_write();
    if (got != -7) { return -1; }
    if (w != "ab") { return -2; }
    if (s != "abab") { return -3; }
    return 1;
}
"#;
    let mut vm = vm_with_catch_write(src, 64 * 1024);
    let base = vm.heap_usage();
    let answer: i64 = vm.call("main", ()).expect("run");
    assert_eq!(answer, 1);
    assert_eq!(
        vm.heap_usage(),
        base,
        "the failed growth and its caught frame refund to baseline"
    );
    assert!(
        vm.heap_peak() > base,
        "the run really allocated before the budget tripped"
    );
}

#[test]
fn slices_are_o1_until_a_write() {
    let control = doubling_program("");
    let (control_answer, p0) = run_main_peak(&control);
    assert_eq!(control_answer, 1_048_576);

    let slicing = doubling_program(
        r#"
    let parts: [str] = [];
    for (let i = 0; i < 1000; i += 1) {
        parts.push(s.slice(i * 1000, i * 1000 + 500));
    }
    if (parts.len() != 1000) { return -1; }
"#,
    );
    let (slicing_answer, p1) = run_main_peak(&slicing);
    assert_eq!(slicing_answer, 1_048_576);
    assert!(
        p1.saturating_sub(p0) < 60_000,
        "1000 slices share the block: peak delta {}, control {p0}, slicing {p1}",
        p1.saturating_sub(p0)
    );

    let writing = doubling_program(
        r#"
    let parts: [str] = [];
    for (let i = 0; i < 1000; i += 1) {
        parts.push(s.slice(i * 1000, i * 1000 + 500));
    }
    if (parts.len() != 1000) { return -1; }
    s = f"{s}!";
"#,
    );
    let (writing_answer, p2) = run_main_peak(&writing);
    assert_eq!(writing_answer, 1_048_577);
    assert!(
        p2.saturating_sub(p0) > 900_000,
        "the first append copies the shared block out: peak delta {}, control {p0}, writing {p2}",
        p2.saturating_sub(p0)
    );
}
