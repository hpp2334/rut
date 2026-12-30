//! Compiler depth guards and the Linker label boundary: over-cap trees
//! return one `nesting too deep` diagnostic (never a host stack
//! overflow), in-cap deep types compile/link without the old label-pass
//! hang, and flat programs do not pay quadratic body lookups.

use std::time::{Duration, Instant};

use rut_ast::lexer::MAX_DEPTH;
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

fn timed<T>(f: impl FnOnce() -> T) -> (T, Duration) {
    let start = Instant::now();
    let out = f();
    (out, start.elapsed())
}

fn assert_one_depth_diag(out: &Compilation) {
    let deep: Vec<_> = out
        .diags()
        .iter()
        .filter(|d| d.msg == "nesting too deep")
        .collect();
    assert_eq!(
        deep.len(),
        1,
        "want one `nesting too deep`, got: {:?}",
        out.diags()
    );
}

fn assert_only_depth_diag(out: &Compilation) {
    assert_one_depth_diag(out);
    assert_eq!(
        out.diags().len(),
        1,
        "no cascade behind the depth row: {:?}",
        out.diags()
    );
}

fn nested_maps(n: usize) -> String {
    format!(
        "function take(m: {}i32{}) {{}}\n",
        "map<str, ".repeat(n),
        ">".repeat(n)
    )
}

fn generic_field(n: usize) -> String {
    format!(
        "struct B<T> {{ x: T; }}\nstruct H {{ v: B<{}i32{}>; }}\noffer function main() {{}}\n",
        "B<".repeat(n),
        ">".repeat(n)
    )
}

fn nullable(n: usize) -> String {
    format!(
        "offer function main() {{ let x: {}i32 = nil; }}\n",
        "?".repeat(n)
    )
}

/// A deep type annotation over the shared cap produces exactly one
/// `nesting too deep` diagnostic through the compiler door (never a
/// resolver stack overflow or a second cascade row).
#[test]
fn deep_type_annotations_are_one_nesting_diag() {
    let deep_types = [
        format!("const x: {}i32 = 0;\n", "?".repeat(MAX_DEPTH as usize + 20)),
        format!(
            "const x: {}i32{} = 0;\n",
            "Vec<".repeat(MAX_DEPTH as usize + 20),
            ">".repeat(MAX_DEPTH as usize + 20)
        ),
        format!(
            "const x: {}i32, i32{} = 0;\n",
            "map<".repeat(MAX_DEPTH as usize + 20),
            ">".repeat(MAX_DEPTH as usize + 20)
        ),
        format!(
            "const x: {}i32{} = 0;\n",
            "(".repeat(MAX_DEPTH as usize + 20),
            ")".repeat(MAX_DEPTH as usize + 20)
        ),
    ];
    for src in &deep_types {
        let out = compile(src);
        assert_one_depth_diag(&out);
        assert!(
            out.emit_wasm().is_err(),
            "an over-depth type refuses emission"
        );
    }
}

/// Deep expression and statement trees compile/emit to the ordinary
/// depth error, never aborting the host stack.
#[test]
fn deep_expression_and_statement_compile_emit_cleanly_fail() {
    let nested_if = format!(
        "function main() {{ {}let x = 1;{} }}\n",
        "if (true) { ".repeat(MAX_DEPTH as usize + 30),
        "} ".repeat(MAX_DEPTH as usize + 30)
    );
    let nested_while = format!(
        "function main() {{ {}let x = 1;{} }}\n",
        "while (true) { ".repeat(MAX_DEPTH as usize + 30),
        "} ".repeat(MAX_DEPTH as usize + 30)
    );
    let binary = format!(
        "function main() {{ let x = {}1; }}\n",
        "1 + ".repeat(MAX_DEPTH as usize * 4)
    );
    let field = format!(
        "function main() {{ let x = a{}; }}\n",
        ".b".repeat(MAX_DEPTH as usize * 4)
    );
    for src in [&nested_if, &nested_while, &binary, &field] {
        let out = compile(src);
        assert_only_depth_diag(&out);
        assert!(out.emit_wasm().is_err(), "over-depth refuses emission");
        assert!(out.wasm_dump().is_empty(), "no dump for a refused compile");
    }
}

/// The deep-type fixtures fail fast at the shared parser cap and stay
/// inside a strict budget (no O(n^4) label scan ever runs).
#[test]
fn over_cap_deep_type_fixtures_are_fast() {
    for src in [generic_field(250), nested_maps(300), nullable(400)] {
        let (out, dt) = timed(|| compile(&src));
        assert_one_depth_diag(&out);
        assert!(
            dt < Duration::from_secs(3),
            "over-cap deep type compile took {dt:?}"
        );
    }
}

/// Deep-but-in-cap types compile, link and emit quickly; doubling the
/// depth stays within a linear-ish budget (the Linker label pass is
/// memoized and never rescans every package/type per child).
#[test]
fn in_cap_deep_types_compile_and_scale() {
    type Make = fn(usize) -> String;
    let shapes: [(&str, Make); 3] = [
        ("generic_field", generic_field),
        ("maps_type", nested_maps),
        ("nullable", nullable),
    ];
    for (name, make) in shapes {
        let (d1, t1) = timed(|| compile(&make(30)));
        assert!(d1.diags().is_empty(), "{name} depth 30: {:?}", d1.diags());
        assert!(d1.emit_wasm().is_ok(), "{name} depth 30 emits");
        let (d2, t2) = timed(|| compile(&make(60)));
        assert!(d2.diags().is_empty(), "{name} depth 60: {:?}", d2.diags());
        assert!(d2.emit_wasm().is_ok(), "{name} depth 60 emits");
        assert!(
            t1 < Duration::from_secs(3) && t2 < Duration::from_secs(3),
            "{name} in-cap timing: d30={t1:?} d60={t2:?}"
        );
        assert!(
            t2 <= t1 * 8 + Duration::from_millis(500),
            "{name} scaling: d30={t1:?} d60={t2:?}"
        );
    }
}

/// A parse-clean tree at the shared cap still compiles and emits: the
/// downstream guard matches the parser's AST-depth metric and does not
/// over-count wrapper frames.
#[test]
fn near_cap_nested_statements_compile_and_emit() {
    let cap = (MAX_DEPTH as usize - 2) / 2;
    let src = format!(
        "function main() {{ {}let x = 1;{} }}\n",
        "if (true) { ".repeat(cap),
        "} ".repeat(cap)
    );
    let out = compile(&src);
    assert!(out.diags().is_empty(), "{:?}", out.diags());
    assert!(out.emit_wasm().is_ok(), "the near-cap program emits");
}

/// A flat 10k-function program compiles without the Linker's old
/// quadratic body lookup (`debug_assert_eq!(data.body(..))` linear scan).
#[test]
fn many_funcs_10000_compiles_without_quadratic_body_lookup() {
    let mut src = String::new();
    for i in 0..10_000 {
        src.push_str(&format!("function f{i}() {{}}\n"));
    }
    let (out, dt) = timed(|| compile(&src));
    assert!(out.diags().is_empty(), "{:?}", out.diags());
    assert!(dt < Duration::from_secs(30), "many_funcs_10000 took {dt:?}");
}
