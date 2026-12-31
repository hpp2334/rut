//! Profile-scaled user-journey tripwires.
//!
//! The healed compiler/engine paths have separate compile-only (`emit_wasm`)
//! and full engine-run budgets. Compile-shaped fixtures are timed through the
//! public compiler compile+link+emit door only (never an engine); run-shaped
//! fixtures are timed from compile through engine boot and `main` execution.
//! Caps are generous (well above the healed times) so host-load jitter never
//! turns a tripwire into a flake, while the old quadratic/exhausted shapes
//! still miss them by a wide margin.

mod common;

use std::time::{Duration, Instant};

use rut_compiler::{Compilation, Compiler, EmitError, Emitted};
use rut_host::{HostEngine as _, ProviderPolicy};

/// Fuel/heap limits are only a safety rail for the deterministic fixtures.
const RUN_FUEL: u64 = 10_000_000;
const RUN_HEAP: u64 = 8 * 1024 * 1024;

/// Debug test builds are unoptimized; release builds run the same fixtures
/// several times faster. Measured cold-cache nextest wall times on this
/// host: debug all-seven-parallel max ~5.3 s, release max ~0.35 s (the
/// compile-only `many_funcs_10000` test was ~4.2 s debug / ~0.31 s release,
/// already including process startup). Caps are profile-scaled and stay at
/// least 4x above the expected healed timer values.
fn compile_budget() -> Duration {
    if cfg!(debug_assertions) {
        Duration::from_secs(8)
    } else {
        Duration::from_secs(2)
    }
}

fn run_budget() -> Duration {
    if cfg!(debug_assertions) {
        Duration::from_secs(15)
    } else {
        Duration::from_secs(5)
    }
}

/// Compile and emit one in-memory package through the public compiler door.
fn compile_only(src: &str) -> Compilation {
    let pkg = rut_driver::Pkg::builder("perf", src).build();
    let spec = pkg.spec().clone();
    Compiler::compile(&[pkg], &spec)
}

/// Render the compiler's structured diagnostics against the fixture source
/// (the compiler returns data only; the driver owns presentation).
fn render_compilation(out: &Compilation, src: &str) -> String {
    let normalized = rut_ast::lexer::lexer::canonical(src);
    let mut sources = std::collections::BTreeMap::new();
    sources.insert("perf".to_string(), normalized.as_ref());
    let diags: Vec<rut_ast::lexer::diag::Diag> = out
        .diags()
        .iter()
        .map(|d| {
            let diag = rut_ast::lexer::diag::Diag::new(
                rut_ast::lexer::span::Span::new(d.start, d.end),
                d.message.clone(),
            );
            if d.file.is_empty() {
                diag
            } else {
                diag.in_file(d.file.clone())
            }
        })
        .collect();
    rut_ast::lexer::diag::render_diags_grouped(&diags, &sources, None)
}

fn timed_compile_emit(src: &str) -> (Compilation, Result<Emitted, EmitError>, Duration) {
    let start = Instant::now();
    let out = compile_only(src);
    let emitted = out.emit_wasm();
    (out, emitted, start.elapsed())
}

/// Compile one in-memory source through the driver's public session door.
fn compile_driver(src: &str) -> rut_driver::CompiledRun {
    rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("perf", src).build())
        .build()
        .compile()
        .expect("the perf fixture composes")
}

fn assert_no_internal_error_text(text: &str, what: &str) {
    let lower = text.to_ascii_lowercase();
    for needle in ["scratch pool exhausted", "capture cell"] {
        assert!(
            !lower.contains(needle),
            "{what}: internal error text `{needle}` appeared:\n{text}"
        );
    }
}

fn assert_compiled_clean(compiled: &rut_driver::CompiledRun, what: &str) {
    assert!(
        compiled.diags().is_empty(),
        "{what}: unexpected diagnostics:\n{}",
        compiled.render_diags()
    );
    assert!(
        compiled.emitted().is_some(),
        "{what}: compile produced no wasm artifact"
    );
    assert_no_internal_error_text(&compiled.render_diags(), what);
    assert_no_internal_error_text(compiled.dump(), what);
}

/// Full engine journey: compile → engine boot (with the shared module cache)
/// → call `main` → drive idle. Returns `main`'s value and the elapsed time.
fn run_main(src: &str, what: &str) -> (i32, Duration) {
    let start = Instant::now();
    let compiled = compile_driver(src);
    assert_compiled_clean(&compiled, what);
    let cache = common::test_module_cache();
    let mut engine = common::build_engine(
        &cache,
        compiled,
        ProviderPolicy::new(),
        RUN_FUEL,
        Some(RUN_HEAP),
    );
    let value: i32 = engine.call_offer("main", ()).unwrap_or_else(|trap| {
        assert_no_internal_error_text(&trap.message, what);
        panic!("{what}: main trapped: {}", trap.message)
    });
    common::drive_idle(&mut engine).unwrap_or_else(|trap| {
        assert_no_internal_error_text(&trap.message, what);
        panic!("{what}: drive trapped: {}", trap.message)
    });
    (value, start.elapsed())
}

fn assert_within(what: &str, elapsed: Duration, budget: Duration) {
    assert!(
        elapsed <= budget,
        "{what}: took {elapsed:?}, exceeding profile budget {budget:?}"
    );
}

// ---- deterministic fixture generators (single-threaded, no seeds) ----

fn locals_200_source() -> String {
    const N: usize = 200;
    let mut src = String::from("offer function main() -> int32 {\n");
    for i in 0..N {
        src.push_str(&format!("    let l{i}: int32 = {i};\n"));
    }
    src.push_str("    let sum = 0;\n");
    for i in 0..N {
        src.push_str(&format!("    sum += l{i};\n"));
    }
    src.push_str("    return sum;\n}\n");
    src
}

fn fields_65_source() -> String {
    const N: usize = 65;
    let mut src = String::from("struct Big {\n");
    for i in 0..N {
        src.push_str(&format!("    public f{i}: int32;\n"));
    }
    src.push_str("}\noffer function main() -> int32 {\n    let b = Big {\n");
    for i in 0..N {
        src.push_str(&format!("        f{i}: {i},\n"));
    }
    src.push_str("    };\n    let sum = 0;\n");
    for i in 0..N {
        src.push_str(&format!("    sum += b.f{i};\n"));
    }
    src.push_str("    return sum;\n}\n");
    src
}

fn many_funcs_10000_source() -> String {
    let mut src = String::new();
    for i in 0..10_000 {
        src.push_str(&format!("function f{i}() {{}}\n"));
    }
    src
}

fn many_stmts_2000_source() -> String {
    let mut src = String::from("offer function main() -> int32 {\n    let acc = 0;\n");
    for i in 0..2_000 {
        src.push_str(&format!("    acc += {i};\n"));
    }
    src.push_str("    return acc;\n}\n");
    src
}

fn many_bindings_1000_source() -> String {
    let mut src = String::from("offer function main() -> int32 {\n");
    for i in 0..1_000 {
        src.push_str(&format!("    let b{i}: int32 = {i};\n"));
    }
    src.push_str("    let sum = 0;\n");
    for i in 0..1_000 {
        src.push_str(&format!("    sum += b{i};\n"));
    }
    src.push_str("    return sum;\n}\n");
    src
}

/// A 10,000-element array allocation; the repeat form keeps the runtime
/// array huge without turning the debug-host JIT of a 10k-element inline
/// literal into the measured shape.
fn huge_array_10000_source() -> String {
    "offer function main() -> int32 {\n    let a: [int32] = [7; 10_000];\n    return a.length() + a[0] + a[9_999];\n}\n"
        .to_string()
}

fn maps_type_400_source() -> String {
    format!(
        "function take(m: {}int32{}) {{}}\n",
        "map<string, ".repeat(400),
        ">".repeat(400)
    )
}

fn range_sum(n: i32) -> i32 {
    n * (n + 1) / 2
}

// ---- compile-only budgets ----

#[test]
fn many_funcs_10000_compiles_within_profile_budget() {
    let src = many_funcs_10000_source();
    let (out, emitted, elapsed) = timed_compile_emit(&src);
    assert!(
        out.diags().is_empty(),
        "many_funcs_10000 diagnostics: {:?}",
        out.diags()
    );
    assert_no_internal_error_text(&render_compilation(&out, &src), "many_funcs_10000");
    let emitted = emitted.unwrap_or_else(|e| panic!("many_funcs_10000 emits: {e}"));
    assert!(!emitted.module.is_empty(), "emitted module is empty");
    assert_within("many_funcs_10000 compile+emit", elapsed, compile_budget());
}

#[test]
fn maps_type_400_compiles_within_profile_budget_or_refuses_cleanly() {
    let src = maps_type_400_source();
    let (out, emitted, elapsed) = timed_compile_emit(&src);
    let rendered = render_compilation(&out, &src);
    assert_no_internal_error_text(&rendered, "maps_type_400");

    if let Some(depth) = out.diags().iter().find(|d| d.message == "nesting too deep") {
        // The shared parser-depth guard owns this refusal; never add a second
        // limit. It must stay one clean, source-located diagnostic and the
        // compile budget is skipped for this depth.
        assert_eq!(
            out.diags().len(),
            1,
            "maps_type_400: one nesting diagnostic, got: {:?}",
            out.diags()
        );
        assert!(!depth.file.is_empty(), "diagnostic carries a file key");
        assert!(
            depth.end > depth.start,
            "diagnostic carries a source span: {depth:?}"
        );
        assert!(
            rendered.contains("nesting too deep"),
            "rendered diagnostic names the nesting refusal:\n{rendered}"
        );
        assert!(
            rendered.contains(&format!("--> {}:1:", depth.file)) && rendered.contains("^^^"),
            "refusal is source-located with its line/caret:\n{rendered}"
        );
        assert!(emitted.is_err(), "an over-depth type refuses emission");
        assert!(
            out.emit_wasm().is_err(),
            "the depth refusal stays an error on repeated emit"
        );
    } else {
        assert!(
            out.diags().is_empty(),
            "maps_type_400 diagnostics: {:?}",
            out.diags()
        );
        let emitted = emitted.unwrap_or_else(|e| panic!("maps_type_400 emits: {e}"));
        assert!(!emitted.module.is_empty(), "emitted module is empty");
        assert_within("maps_type_400 compile+emit", elapsed, compile_budget());
    }
}

// ---- full engine-run budgets ----

#[test]
fn locals_200_runs_within_profile_budget() {
    let src = locals_200_source();
    let expected = range_sum(199);
    let (got, elapsed) = run_main(&src, "locals_200");
    assert_eq!(got, expected, "locals_200 sum");
    assert_within("locals_200 full run", elapsed, run_budget());
}

#[test]
fn fields_65_compiles_and_runs_within_profile_budget() {
    let src = fields_65_source();
    let expected = range_sum(64);
    let (got, elapsed) = run_main(&src, "fields_65");
    assert_eq!(got, expected, "fields_65 sum");
    assert_within("fields_65 full run", elapsed, run_budget());
}

#[test]
fn many_stmts_2000_runs_within_profile_budget() {
    let src = many_stmts_2000_source();
    let expected = range_sum(1999);
    let (got, elapsed) = run_main(&src, "many_stmts_2000");
    assert_eq!(got, expected, "many_stmts_2000 sum");
    assert_within("many_stmts_2000 full run", elapsed, run_budget());
}

#[test]
fn many_bindings_1000_runs_within_profile_budget() {
    let src = many_bindings_1000_source();
    let expected = range_sum(999);
    let (got, elapsed) = run_main(&src, "many_bindings_1000");
    assert_eq!(got, expected, "many_bindings_1000 sum");
    assert_within("many_bindings_1000 full run", elapsed, run_budget());
}

#[test]
fn huge_array_10000_runs_within_profile_budget() {
    let src = huge_array_10000_source();
    let (got, elapsed) = run_main(&src, "huge_array_10000");
    assert_eq!(got, 10_000 + 7 + 7, "huge_array_10000 length + items");
    assert_within("huge_array_10000 full run", elapsed, run_budget());
}
