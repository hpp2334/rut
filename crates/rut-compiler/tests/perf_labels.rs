//! Label-pass performance pins: deep structural type keys derive each
//! label once through the memo cache and O(1) stored-label maps, while
//! small fixtures keep their exact label spellings.
//!
//! The shared parser/type depth guard currently caps a single nested
//! annotation at `MAX_DEPTH - 1`; for deeper requested depths the fixture
//! builds the same nested type keys through transparent aliases, which
//! stay below the parser guard while exercising the deep label path.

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

fn budget() -> Duration {
    if cfg!(debug_assertions) {
        Duration::from_secs(2)
    } else {
        Duration::from_millis(500)
    }
}

#[derive(Clone, Copy, Debug)]
enum Shape {
    Map,
    Weak,
    Optional,
}

impl Shape {
    fn name(self) -> &'static str {
        match self {
            Shape::Map => "map",
            Shape::Weak => "Weak",
            Shape::Optional => "?",
        }
    }

    fn step(self, inner: &str) -> String {
        match self {
            Shape::Map => format!("map<str, {inner}>"),
            Shape::Weak => format!("Weak<{inner}>"),
            Shape::Optional => format!("?{inner}"),
        }
    }

    fn label(self, depth: usize) -> String {
        match self {
            Shape::Map => format!("{}i32{}", "map<str, ".repeat(depth), ">".repeat(depth)),
            Shape::Weak => format!("{}i32{}", "Weak<".repeat(depth), ">".repeat(depth)),
            Shape::Optional => format!("{}i32", "?".repeat(depth)),
        }
    }
}

/// A nested annotation directly when it is below the parser depth guard,
/// otherwise the same nested key built through transparent aliases so
/// each individual type annotation stays shallow.
fn deep_source(shape: Shape, depth: usize) -> String {
    let weak_decl = match shape {
        Shape::Weak => "struct Weak<T> { public value: T; }\n",
        _ => "",
    };
    if depth < MAX_DEPTH as usize {
        let mut nested = "i32".to_string();
        for _ in 0..depth {
            nested = shape.step(&nested);
        }
        return format!("{weak_decl}function take(m: {nested}) {{}}\noffer function main() {{}}\n");
    }
    let mut src = String::from(weak_decl);
    src.push_str("type A0 = i32;\n");
    for i in 1..=depth {
        src.push_str(&format!(
            "type A{i} = {};\n",
            shape.step(&format!("A{}", i - 1))
        ));
    }
    src.push_str(&format!(
        "function take(m: A{depth}) {{}}\noffer function main() {{}}\n"
    ));
    src
}

/// Deep-but-legal `map<str, ..>` / `Weak<..>` / `?..` type keys at
/// depths 100 and 200 compile and emit within the label-pass budget (a
/// return of the quartic stored-label scan misses it).
#[test]
fn nested_type_labels_at_depths_100_and_200_compile_within_budget() {
    let limit = budget();
    for shape in [Shape::Map, Shape::Weak, Shape::Optional] {
        for depth in [100usize, 200] {
            let src = deep_source(shape, depth);
            let ((out, emitted), dt) = timed(|| {
                let out = compile(&src);
                let emitted = out.emit_wasm();
                (out, emitted)
            });
            assert!(
                out.diags().is_empty(),
                "{} depth {depth}: {:?}",
                shape.name(),
                out.diags()
            );
            let emitted = emitted.expect("deep type fixture emits");
            assert!(
                dt < limit,
                "{} depth {depth} compile+emit took {dt:?}, budget {limit:?}",
                shape.name()
            );
            let label = shape.label(depth);
            assert!(
                emitted
                    .module
                    .windows(label.len())
                    .any(|w| w == label.as_bytes()),
                "{} depth {depth}: nested label is emitted",
                shape.name()
            );
        }
    }
}

/// The deepest direct annotation the parser guard admits still compiles
/// and emits within the same budget.
#[test]
fn deepest_direct_nested_annotations_compile_within_budget() {
    let limit = budget();
    let depth = (MAX_DEPTH as usize).saturating_sub(1);
    for shape in [Shape::Map, Shape::Weak, Shape::Optional] {
        let src = deep_source(shape, depth);
        let ((out, emitted), dt) = timed(|| {
            let out = compile(&src);
            let emitted = out.emit_wasm();
            (out, emitted)
        });
        assert!(
            out.diags().is_empty(),
            "{} depth {depth}: {:?}",
            shape.name(),
            out.diags()
        );
        assert!(emitted.is_ok(), "{} depth {depth} emits", shape.name());
        assert!(
            dt < limit,
            "{} depth {depth} compile+emit took {dt:?}, budget {limit:?}",
            shape.name()
        );
    }
}

/// Small fixture labels stay textually identical in the emitted module
/// and the dump summary keeps its offer line.
#[test]
fn small_fixture_labels_are_unchanged() {
    let src = r#"
struct Weak<T> { public value: T; }
struct Pair<A, B> { public a: A; public b: B; }
function take(m: map<str, Pair<i64, ?Weak<str>>>) {}
offer function main() -> i32 { return 0; }
"#;
    let out = compile(src);
    assert!(out.diags().is_empty(), "{:?}", out.diags());
    let emitted = out.emit_wasm().expect("small fixture emits");
    for label in [
        "map<str, Pair<i64, ?Weak<str>>>",
        "Pair<i64, ?Weak<str>>",
        "?Weak<str>",
        "Weak<str>",
        "i64",
        "str",
    ] {
        assert!(
            emitted
                .module
                .windows(label.len())
                .any(|w| w == label.as_bytes()),
            "small fixture label `{label}` is unchanged in the emitted module"
        );
    }
    let dump = out.wasm_dump();
    assert!(
        dump.starts_with("wasm: "),
        "dump keeps its wasm summary header: {dump:?}"
    );
    assert!(
        dump.contains("offer main -> rut_offer_0 (0 params)"),
        "dump keeps the offer row: {dump:?}"
    );
}
