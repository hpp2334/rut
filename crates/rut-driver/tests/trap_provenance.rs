//! Trap provenance law: every trap names its primary source site (module,
//! span, line/column) and its call stack. Compiler guards install the runtime
//! site register; runtime helper faults read it; every body/poll/release
//! pushes a trace frame carrying the body's module path.

mod common;
use common as rut_vm;
use std::collections::BTreeMap;
use std::rc::Rc;

use rut_driver::bundle::ModuleText;

fn vm_with_limits(src: &str, fuel: u64) -> rut_vm::interp::Vm {
    let out = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src).build())
        .build()
        .compile();
    let out = match out {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    };
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("linked program");
    let limits = rut_vm::interp::Limits {
        fuel: Some(fuel),
        heap_limit_bytes: Some(32 * 1024 * 1024),
    };
    rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
}

fn run_trap(src: &str) -> rut_vm::Trap {
    vm_with_limits(src, 20_000_000)
        .call::<_, i32>("main", ())
        .expect_err("expected a trap")
}

fn assert_site<'a>(
    t: &'a rut_vm::Trap,
    module: &str,
    line: u32,
    col: u32,
) -> &'a rut_host::TrapSite {
    let site = t.site.as_ref().unwrap_or_else(|| panic!("no site: {t:?}"));
    assert_eq!(site.module, module, "{t:?}");
    assert_eq!(site.line, line, "{t:?}");
    assert_eq!(site.column, col, "{t:?}");
    assert!(
        site.span_start < site.span_end,
        "span must be non-empty: {t:?}"
    );
    assert!(!t.frames.is_empty(), "no frames: {t:?}");
    let top = &t.frames[0];
    assert_eq!(
        (top.module.as_str(), top.line, top.column),
        (module, line, col),
        "{t:?}"
    );
    site
}

#[test]
fn nil_deref_carries_module_span_line_col_and_frame() {
    let t = run_trap(
        "offer function main() -> int32 {\n    let x: ?int32 = nil;\n    let y = x!;\n    return y;\n}\n",
    );
    assert_eq!(t.kind, rut_vm::TrapKind::NilDeref);
    assert_eq!(t.message, "nil dereference");
    let site = assert_site(&t, "app", 3, 13);
    assert_eq!((site.span_start, site.span_end), (70, 72));
}

#[test]
fn div_by_zero_carries_site_and_frame() {
    let t = run_trap("offer function main() -> int32 {\n    let z = 0;\n    return 10 / z;\n}\n");
    assert_eq!(t.kind, rut_vm::TrapKind::DivByZero);
    assert_eq!(t.message, "division by zero");
    assert_site(&t, "app", 3, 12);
}

#[test]
fn panic_carries_site_and_frame() {
    let t = run_trap(
        "import { panic } from \"builtin\";\noffer function main() -> int32 {\n    panic(\"boom\");\n    return 0;\n}\n",
    );
    assert_eq!(t.kind, rut_vm::TrapKind::Panic);
    assert_eq!(t.message, "boom");
    assert_site(&t, "app", 3, 5);
}

#[test]
fn bytes_index_bounds_carries_site_and_frame() {
    let t = run_trap(
        "offer function main() -> int32 {\n    let b = bytes::from([1uint8, 2uint8]);\n    return b[5] as int32;\n}\n",
    );
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert_eq!(t.message, "bytes index 5 out of bounds (len 2)");
    assert_site(&t, "app", 3, 12);
}

#[test]
fn runtime_helper_unbox_fault_reads_the_site_register() {
    let t = run_trap(
        "offer function main() -> int32 {\n    let b = opaque(7);\n    let v: string = unopaque::<string>(b);\n    return v.length();\n}\n",
    );
    assert_eq!(t.kind, rut_vm::TrapKind::BadUnbox);
    assert_eq!(
        t.message,
        "BadUnbox: cannot recover `string` from erased box holding `int32`"
    );
    assert_site(&t, "app", 3, 21);
}

#[test]
fn runtime_helper_bounds_fault_reads_the_site_register() {
    let t = run_trap(
        "offer function main() -> int32 {\n    let a: [int32] = [1, 2];\n    return a[5];\n}\n",
    );
    assert_eq!(t.kind, rut_vm::TrapKind::IndexOutOfBounds);
    assert_eq!(t.message, "array.get: index 5 out of bounds (len 2)");
    assert_site(&t, "app", 3, 12);
}

#[test]
fn cross_module_frames_report_each_bodies_module_path() {
    let child = ModuleText {
        text: "export function boom() -> int32 {\n    let x: ?int32 = nil;\n    return x!;\n}\n"
            .into(),
        module_path: "util.rut".into(),
    };
    let root = rut_driver::Pkg::builder(
        "app",
        "import { boom } from \"@/util\";\noffer function main() -> int32 {\n    return boom();\n}\n",
    )
    .children(BTreeMap::from([("util.rut".to_string(), child)]))
    .build();
    let bundle = rut_driver::Bundle::builder().pkg(root).root("app").build();
    let compiled = rut_driver::Session::builder()
        .bundle(bundle)
        .build()
        .compile()
        .expect("compiles");
    assert!(compiled.diags().is_empty(), "{}", compiled.render_diags());
    let prog = common::GraphOutput::from_compiled(compiled)
        .program
        .expect("program");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(rut_vm::interp::Limits {
            fuel: Some(20_000_000),
            heap_limit_bytes: Some(32 * 1024 * 1024),
        })
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    let t = vm.call::<_, i32>("main", ()).expect_err("trap");
    assert_eq!(t.kind, rut_vm::TrapKind::NilDeref);
    let site = assert_site(&t, "app/util", 3, 12);
    assert_eq!((site.span_start, site.span_end), (70, 72));
    assert_eq!(t.frames.len(), 2, "{t:?}");
    assert_eq!(
        (
            t.frames[0].module.as_str(),
            t.frames[0].line,
            t.frames[0].column
        ),
        ("app/util", 3, 12)
    );
    assert_eq!(
        (
            t.frames[1].module.as_str(),
            t.frames[1].line,
            t.frames[1].column
        ),
        ("app", 3, 12),
        "the caller frame names its own call site"
    );
}

#[test]
fn terminal_out_of_fuel_carries_site_and_frames() {
    let src =
        "offer function main() -> int32 {\n    let b = bytes::zeroed(100000);\n    return b.length();\n}\n";
    let t = vm_with_limits(src, 50)
        .call::<_, i32>("main", ())
        .expect_err("fuel trap");
    assert_eq!(t.kind, rut_vm::TrapKind::OutOfFuel);
    assert_eq!(t.message, "out of fuel");
    assert_site(&t, "app", 2, 13);
}

#[test]
fn terminal_shadow_stack_overflow_carries_site_and_frames() {
    let src = "function rec(n: int32) -> int32 {\n    if (n == 1000000) { return n; }\n    return rec(n + 1);\n}\noffer function main() -> int32 {\n    return rec(0);\n}\n";
    let t = vm_with_limits(src, 50_000_000)
        .call::<_, i32>("main", ())
        .expect_err("stack trap");
    assert_eq!(t.kind, rut_vm::TrapKind::ShadowStackOverflow);
    let site = t.site.as_ref().expect("site");
    assert_eq!(site.module, "app");
    assert!(site.line > 0 && site.column > 0, "{t:?}");
    assert_eq!(t.frames.len(), 64, "the first 64 frames are kept: {t:?}");
    assert!(t.frames.iter().all(|f| f.module == "app"), "{t:?}");
    assert!(
        t.truncated,
        "dropping >64 frames sets the truncation flag: {t:?}"
    );
}

#[test]
fn render_trap_keeps_unknown_site_and_frames_with_placeholder() {
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", "offer function main() {}\n").build())
        .build()
        .compile()
        .expect("compiles");
    let mut trap = rut_host::Trap::new(rut_host::TrapKind::Invalid, "mystery");
    trap.site = Some(rut_host::TrapSite {
        module: "ghost".into(),
        span_start: 1,
        span_end: 2,
        line: 4,
        column: 7,
    });
    trap.frames = vec![
        rut_host::TrapFrame {
            module: "ghost".into(),
            line: 4,
            column: 7,
        },
        rut_host::TrapFrame {
            module: String::new(),
            line: 9,
            column: 2,
        },
    ];
    assert_eq!(
        compiled.render_trap(&trap),
        "trap: Invalid — mystery\n  --> ?:4:7\n  at ?:4:7\n  at ?:9:2"
    );
}

#[test]
fn async_poll_trap_carries_site_and_frame() {
    let src = "import { launch_future } from \"builtin\";\nasync function boom() -> int32 {\n    let x: ?int32 = nil;\n    return x!;\n}\noffer function main() -> nil {\n    launch_future(boom());\n}\n";
    let out = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("app", src).build())
        .build()
        .compile();
    let out = match out {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    };
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let prog = out.program.expect("program");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(Rc::new(prog))
        .limits(rut_vm::interp::Limits {
            fuel: Some(20_000_000),
            heap_limit_bytes: Some(32 * 1024 * 1024),
        })
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, ()>("main", ()).expect("main");
    let trap = vm.run_ready().expect_err("async trap");
    assert_eq!(trap.kind, rut_vm::TrapKind::NilDeref);
    assert_site(&trap, "app", 4, 12);
}

#[test]
fn loop_tick_out_of_fuel_carries_site_and_frame() {
    let src = "offer function main() -> int32 {\n    let i = 0;\n    while (i < 1000000) {\n        i += 1;\n    }\n    return i;\n}\n";
    let t = vm_with_limits(src, 50)
        .call::<_, i32>("main", ())
        .expect_err("fuel trap");
    assert_eq!(t.kind, rut_vm::TrapKind::OutOfFuel);
    assert_eq!(t.message, "out of fuel");
    assert_site(&t, "app", 3, 25);
}
