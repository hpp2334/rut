//! The struct call form — REFUSED everywhere. No call form survives
//! the law chain: the newtype mint died with the positional grammar
//! (the one-construction law), and v31's marker cut retired the
//! `[constructor]` designation — `[disposal]` is the one marker left.
//! A struct constructs through a struct method or a visible record
//! literal, never `Type(..)`. The pins here:
//!
//! - the refusal: `Type(..)` names the fix — the struct-method and
//!   record-literal surfaces — locally, through a module path, and
//!   across a used surface;
//! - the marker set: `[constructor]`/`[iterable]`/any word but
//!   `[disposal]` is not a designated surface (the checker names the
//!   one marker);
//! - resolution: a free fn named like the struct is a duplicate-name
//!   refusal (the one-name law, per file) — no call form competes;
//! - cross-module: the construction surface that crosses is the `pub`
//!   member (`Point::from_xy(..)`), never a call form.

mod common;
use common as rut_vm;
use rut_vm::interp::{HostRegistry, Limits, Vm};

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic. These tests
/// exercise construction, not use discipline.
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

fn diags_of(src: &str) -> Vec<String> {
    compile(src).diags.iter().map(|d| d.msg.clone()).collect()
}

/// The chain's graph: closure and shape refusals come back as one
/// span-0 diagnostic.
fn graph_of(c: Result<rut_driver::CompiledRun, rut_driver::RunError>) -> common::GraphOutput {
    match c {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.msg)],
            program: None,
        },
    }
}

/// A multi-pkg graph (the last module is the root).
fn graph(modules: &[(&str, &str)]) -> common::GraphOutput {
    // the hand world declares loosely: every pkg names every other
    // (the law bounds uses by declarations, never declarations by
    // uses — a suite-wide loose table is this helper's deliberate
    // shape; the negative closure shapes mount nothing)
    let mut program = rut_driver::Bundle::builder();
    for (spec, src) in modules {
        let is_root = modules.last().map(|(s, _)| *s) == Some(*spec);
        let heads: Vec<&str> = if is_root {
            modules
                .iter()
                .map(|(s, _)| *s)
                .filter(|s| *s != *spec)
                .collect()
        } else {
            Vec::new()
        };
        program = program.pkg(
            rut_driver::Pkg::builder(spec, src)
                .manifest(rut_driver::Manifest::lib(spec, &heads))
                .build(),
        );
    }
    let (root, _) = modules.last().expect("root module");
    program = program.root(root);
    graph_of(
        rut_driver::Session::builder()
            .bundle(program.build())
            .build()
            .compile(),
    )
}

/// run a linked graph's `main` (i64 through the typed boundary).
fn run_graph(g: &common::GraphOutput) -> Result<i64, String> {
    if !g.diags.is_empty() {
        return Err(g
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("; "));
    }
    let prog = g.program.as_ref().expect("linked program").clone();
    let limits = Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
    };
    let mut vm = Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(HostRegistry::new())
        .build()
        .map_err(|e| format!("{e:?}"))?;
    vm.call::<_, i32>("main", ())
        .map(|v| v as i64)
        .map_err(|e| format!("{e:?}"))
}

const POINT: &str = "\
struct Point {
    x: f32;
    y: f32;

    public function from_xy(x: f32, y: f32) -> Self {
        return Self { x: x, y: y };
    }
    public function manhattan(self) -> f32 { return self.x + self.y; }
}
";

// ---- the braced-struct refusal -------------------------------------------

#[test]
fn the_call_form_miss_names_the_fix() {
    let ds = diags_of(
        "struct Point { x: i32; y: i32; }\
         offer function main() { let p = Point(1, 2); }\n",
    );
    assert!(
        ds.iter().any(|d| d == "`Point` is not callable — construct through a struct method (`Point::new(..)`) or a record literal (`Point { .. }`) where every field is visible"),
        "the miss names the fix: {ds:?}"
    );
}

#[test]
fn an_open_struct_has_no_call_form_either() {
    // openness buys the literal, never the call form — the two
    // construction surfaces stay what they were
    let ds =
        diags_of("struct P { public x: i32; }         offer function main() { let p = P(1); }\n");
    assert!(
        ds.iter().any(|d| d == "`P` is not callable — construct through a struct method (`P::new(..)`) or a record literal (`P { .. }`) where every field is visible"),
        "the open struct's call form is the same miss: {ds:?}"
    );
}

#[test]
fn the_arity_voice_is_the_member_calls() {
    // the construction contract is whatever the struct's methods say —
    // the member call's arity refusal is the one voice (there is no
    // second spelling to agree with)
    let ds = diags_of(&format!(
        "{POINT}\noffer function main() {{ let p = Point::from_xy(1.0); }}\n"
    ));
    assert!(
        ds.iter().any(|d| d == "call arity: 1 args for 2 params"),
        "the member call's arity refusal: {ds:?}"
    );
}

// ---- the closed marker set -----------------------------------------------

#[test]
fn the_retired_marker_words_name_the_one_left() {
    // v31: `[constructor]` (and any word but `disposal`) is no longer
    // a designated surface — the checker names the one marker left
    for word in ["constructor", "iterable", "fragile"] {
        let src = format!(
            "struct P {{ public x: i32; \n             [{word}] public function m(self) -> i32 {{ return self.x; }}         }}                  offer function main() {{ }}\n"
        );
        let g = compile(&src);
        let ds: Vec<String> = g.diags.iter().map(|d| d.msg.clone()).collect();
        let want =
            format!("`[{word}]` is not a designated surface — the only marker is `[disposal]`");
        let d =
            g.diags.iter().find(|d| d.msg == want).unwrap_or_else(|| {
                panic!("`[{word}]` must be refused naming the one marker: {ds:?}")
            });
        let needle = format!("[{word}]");
        let at = src.find(&needle).expect("marker in source") as u32;
        assert_eq!(
            (d.start, d.end),
            (at, at + needle.len() as u32),
            "`[{word}]` diagnostic must anchor the bracket-inclusive marker span"
        );
        if word == "fragile" {
            assert_eq!(d.end - d.start, 9, "`[fragile]` spans exactly 9 bytes");
        }
    }
}

#[test]
fn disposal_signature_rows_anchor_the_marker_span() {
    // every `[disposal]` signature refusal anchors the marker modifier,
    // never the enclosing method declaration
    let src = "struct P { public x: i32; \n      [disposal] public function close(self) -> i32 { return self.x; } }\n      offer function main() { }\n";
    let g = compile(src);
    let needle = "[disposal]";
    let at = src.find(needle).expect("marker in source") as u32;
    let marker = (at, at + needle.len() as u32);
    let sig: Vec<_> = g
        .diags
        .iter()
        .filter(|d| d.msg.contains("[disposal]"))
        .collect();
    assert!(
        sig.len() >= 2,
        "the second parameter and return refusals both fire: {:?}",
        g.diags
    );
    for d in sig {
        assert_eq!(
            (d.start, d.end),
            marker,
            "`[disposal]` signature row must anchor the marker span: {}",
            d.msg
        );
    }
}

#[test]
fn markers_outside_body_members_stay_parse_rejects() {
    // parse_member_marker only runs in a type body — an interface
    // member's marker dies at the parser
    let p = rut_ast::parser::parse_with_recover(
        "interface I { [disposal] function make() -> i32; }".to_string(),
        &mut rut_ast::Interner::new(),
    );
    let diags = p.ast().errors().to_vec();
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("marks an inherent member")),
        "an interface-body marker must diagnose: {diags:?}"
    );
    // a free fn's marker never parses either (the top level takes no
    // bracket groups)
    let p = rut_ast::parser::parse_with_recover(
        "[disposal] fn make() -> i32 { return 0; }".to_string(),
        &mut rut_ast::Interner::new(),
    );
    assert!(
        !p.ast().is_clean(),
        "a free-fn marker must diagnose: {:?}",
        p.ast().errors()
    );
    // the trait-impl spelling is gone entirely — the marker never
    // reaches a `for` body
    let p = rut_ast::parser::parse_with_recover(
        "struct C { }\ninterface I { function m(self); }\nimpl I for C { [disposal] function m(self) { } }"
            .to_string(),
        &mut rut_ast::Interner::new(),
    );
    assert!(
        p.ast()
            .errors()
            .iter()
            .any(|d| d.msg.contains("expected a declaration, found `impl`")),
        "the trait-impl spelling dies at the parser: {:?}",
        p.ast().errors()
    );
}

// ---- resolution order ----------------------------------------------------

// the one-name law retired the free-fn-wins precedence: a same-named
// fn/struct pair in one file refuses (the test below) — and no call
// form exists to compete anyway.

#[test]
fn a_free_fn_named_like_the_struct_refuses() {
    // the one-name law (per file): a struct and a free fn share ONE
    // file-scope name — the second spelling refuses, citing the
    // struct. The mint never competes with a fn, because the pairing
    // can no longer spell.
    let ds = diags_of(&format!(
        "{POINT}\n\
         function Point(tag: i32) -> i32 {{ return tag; }}\n\
         offer function main() -> i32 {{\n\
             let v = Point(7);\n\
             return 0;\n\
         }}\n"
    ));
    assert!(
        ds.iter().any(|d| d.contains("duplicate name `Point`")
            && d.contains("the struct already declares it in this file")),
        "the fn second-spelling refuses citing the struct: {ds:?}"
    );
}

// ---- cross-module --------------------------------------------------------

const POINT_PKG: &str = "\
export struct Point {
    x: f32;
    y: f32;

    public function from_xy(x: f32, y: f32) -> Self {
        return Self { x: x, y: y };
    }
    public function manhattan(self) -> f32 { return self.x + self.y; }
}
";

#[test]
fn a_used_braced_struct_call_form_refuses() {
    // the used braced struct constructs through its member — the call
    // form is refused at a distance with the same fix-naming miss
    // (openness and `pub` change nothing: the call form is not a
    // surface, it never crosses)
    let g = graph(&[
        ("geometry", POINT_PKG),
        (
            "app",
            "import { Point } from \"geometry\";\
          offer function main() -> i32 { let p = Point(1.0, 2.0); return 0; }\n",
        ),
    ]);
    let ds = g.diags.iter().map(|d| d.msg.clone()).collect::<Vec<_>>();
    assert!(
        ds.iter().any(|d| d == "`Point` is not callable — construct through a struct method (`Point::new(..)`) or a record literal (`Point { .. }`) where every field is visible"),
        "the used struct's call form refuses: {ds:?}"
    );
    assert!(g.program.is_none(), "the consumer must refuse");
}

#[test]
fn a_used_struct_member_construction_crosses() {
    // the construction surface that DOES cross: the `pub` member —
    // `Point::from_xy(..)` mints at a distance
    let v = run_graph(&graph(&[
        ("geometry", POINT_PKG),
        (
            "app",
            "import { Point } from \"geometry\";\
             offer function main() -> i32 {\
                 let p = Point::from_xy(1.0, 2.0);\
                 if (p.manhattan() != 3.0) { return 1; }\
                 return 0;\
             }\n",
        ),
    ]))
    .expect("runs");
    assert_eq!(v, 0);
}
