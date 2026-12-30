//! Indexed-row and body-IR store performance pins: compiling and
//! emitting a flat 10k-function program stays inside a generous wall
//! budget (no quadratic body-IR lookup), and a small duplicate-declaration
//! fixture keeps its diagnostics unchanged.

use std::time::{Duration, Instant};

use rut_compiler::{Compilation, Compiler, Manifest, ModuleSource, Spec, StagedPkg};

fn compile(src: &str) -> Compilation {
    let spec = Spec::of("test", 0).expect("a package name");
    let mut compiler = Compiler::new();
    compiler.add_pkg(StagedPkg {
        spec: spec.clone(),
        files: vec![ModuleSource::root(src.to_string())],
        manifest: Manifest::lib("test", &[]),
        declared_by: None,
        engine_builtin: false,
    });
    compiler.compile(&spec)
}

#[test]
fn many_funcs_10000_compile_and_emit_within_budget() {
    let mut src = String::new();
    for i in 0..10_000 {
        src.push_str(&format!("function f{i}() {{}}\n"));
    }
    let start = Instant::now();
    let out = compile(&src);
    let emitted = out.emit_wasm();
    let dt = start.elapsed();
    assert!(out.diags().is_empty(), "{:?}", out.diags());
    assert!(emitted.is_ok(), "the flat program emits: {emitted:?}");
    let budget = if cfg!(debug_assertions) {
        Duration::from_secs(8)
    } else {
        Duration::from_secs(2)
    };
    assert!(
        dt < budget,
        "10k empty functions compile+emit took {dt:?}, budget {budget:?}"
    );
}

#[test]
fn small_program_diagnostics_and_duplicate_keys_are_unchanged() {
    let clean = compile(
        "struct Pair { public x: i32; }\noffer function main() -> i32 { let p = Pair { x: 1 }; return p.x; }\n",
    );
    assert!(clean.diags().is_empty(), "{:?}", clean.diags());
    assert!(clean.emit_wasm().is_ok(), "the clean fixture emits");

    let out = compile(
        "function dup() {}\nfunction dup() {}\noffer function main() -> i32 { return 0; }\n",
    );
    let msgs: Vec<String> = out.diags().iter().map(|d| d.msg.clone()).collect();
    assert_eq!(
        msgs,
        ["duplicate name `dup` — the function already declares it in this file"]
    );
    assert!(
        out.emit_wasm().is_err(),
        "the duplicate fixture refuses to emit"
    );
}
