//! The struct call form — the NEWTYPE mint (`Name(v)`) and its gates.
//! v31 retired the `[constructor]` designation (the braced struct's
//! `Type(..)` call form is gone: a braced struct constructs through a
//! struct method or a visible record literal — `[disposal]` is the one
//! bracket marker left). The pins here:
//!
//! - the mint: `JsonI64(64)` mints the wrapper (the one call form the
//!   language keeps), locally, generically (the wrapped argument binds
//!   the binder), and at a distance over a used surface;
//! - the refusal: a braced struct's `Type(..)` names the fix — the
//!   struct-method and record-literal surfaces — locally, through a
//!   module path, and across a used surface;
//! - the closed marker set: `[constructor]` itself (and any other
//!   word) is no longer a designated surface — the checker names the
//!   one marker left;
//! - resolution: a free fn named like the struct is a duplicate-name
//!   refusal (the one-name law, per file) — the mint never competes
//!   with a fn.

use rut_ast::parser::Mode;
use rut_vm::interp::{HostRegistry, Limits, Vm};

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic. These tests
/// exercise construction, not use discipline.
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

fn diags_of(src: &str) -> Vec<String> {
    compile(src).diags.iter().map(|d| d.msg.clone()).collect()
}

/// compile + run: the entry fn hands an i32 back through the typed
/// host boundary.
fn run_returns(src: &str) -> Result<i64, String> {
    let out = compile(src);
    if !out.diags.is_empty() {
        return Err(out
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("; "));
    }
    let prog = rut_core::link::flatten(out.program.expect("linked program"));
    rut_vm::verify::verify(&prog).expect("verify");
    let limits = Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
        interrupt_every: 1024,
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

/// The chain's graph: closure and shape refusals come back as one
/// span-0 diagnostic.
fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_driver::GraphOutput {
    match c {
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

/// A multi-pkg graph (the last module is the root).
fn graph(modules: &[(&str, &str)]) -> rut_driver::GraphOutput {
    // the hand world declares loosely: every pkg names every other
    // (the law bounds uses by declarations, never declarations by
    // uses — a suite-wide loose table is this helper's deliberate
    // shape; the negative closure shapes mount nothing)
    let mut program = rut_driver::Bundle::builder();
    for (spec, src) in modules {
        let heads: Vec<&str> = modules
            .iter()
            .map(|(s, _)| *s)
            .filter(|s| *s != *spec)
            .collect();
        program = program.pkg(
            rut_driver::Pkg::builder(spec, src, Mode::Impl)
                .manifest(rut_driver::Manifest::lib(spec, &heads))
                .build(),
        );
    }
    let (root, _) = modules.last().expect("root module");
    graph_of(
        rut_driver::Session::builder()
            .bundle(program.build())
            .entrypoint(root)
            .build()
            .compile(),
    )
}

/// run a linked graph's `main` (i64 through the typed boundary).
fn run_graph(g: &rut_driver::GraphOutput) -> Result<i64, String> {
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
        interrupt_every: 1024,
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

    pub fn from_xy(x: f32, y: f32) -> Self {
        return Self { x: x, y: y };
    }
    pub fn manhattan(self) -> f32 { return self.x + self.y; }
}
";

// ---- the mint ------------------------------------------------------------

#[test]
fn the_newtype_mint_runs() {
    // the ONE construction call form left: the positional wrapper's
    // compiler-provided mint — beside the braced struct's ordinary
    // member construction
    let v = run_returns(&format!(
        "{POINT}\n\
         struct Meters(f32);\n\
         entry fn main() -> i32 {{\n\
             let p = Point::from_xy(1.0, 2.0);\n\
             if (p.manhattan() != 3.0) {{ return 1; }}\n\
             let m = Meters(2.0);\n\
             if (m.inner != 2.0) {{ return 2; }}\n\
             return 0;\n\
         }}\n"
    ))
    .expect("runs");
    assert_eq!(v, 0);
}

#[test]
fn generic_newtype_mint_binds_the_binder_from_the_argument() {
    // the wrapped argument determines the binder — the wrapper infers
    // `Box<i32>` from `Box(3)`, no annotation needed; an undetermined
    // binder demands its spelling
    let v = run_returns(
        "use core::{ encode_utf8, panic };         struct Box<T>(T) {             pub fn get(self) -> T { return self.inner; }         }         entry fn main() -> i32 {             let b = Box(3);             if (b.get() != 3) { return 1; }             let e = Box(encode_utf8(\"x\"));             if (e.get().len() != 1) { return 2; }             return 0;         }\n",
    )
    .expect("runs");
    assert_eq!(v, 0);
}

#[test]
fn the_mint_takes_exactly_one_wrapped_value() {
    // the mint's arity refusal — its own voice
    let ds =
        diags_of("struct Meters(f32);\n         entry fn main() { let m = Meters(1.0, 2.0); }\n");
    assert!(
        ds.iter()
            .any(|d| d == "`Meters`(..) takes exactly one wrapped value"),
        "the mint's arity refusal: {ds:?}"
    );
}

// ---- the braced-struct refusal -------------------------------------------

#[test]
fn the_call_form_miss_names_the_fix() {
    let ds = diags_of(
        "struct Point { x: i32; y: i32; }\
         entry fn main() { let p = Point(1, 2); }\n",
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
    let ds = diags_of("struct P { pub x: i32; }         entry fn main() { let p = P(1); }\n");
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
        "{POINT}\nentry fn main() {{ let p = Point::from_xy(1.0); }}\n"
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
        let ds = diags_of(&format!(
            "struct P {{ pub x: i32; \n             [{word}] pub fn m(self) -> i32 {{ return self.x; }}         }}                  entry fn main() {{ }}\n"
        ));
        let want =
            format!("`[{word}]` is not a designated surface — the only marker is `[disposal]`");
        assert!(
            ds.iter().any(|d| *d == want),
            "`[{word}]` must be refused naming the one marker: {ds:?}"
        );
    }
}

#[test]
fn markers_outside_body_members_stay_parse_rejects() {
    // parse_member_marker only runs in a type body — an interface
    // member's marker dies at the parser
    let p = rut_ast::parser::parse_with_recover(
        "interface I { [disposal] fn make() -> i32; }".to_string(),
        Mode::Impl,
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
        Mode::Impl,
    );
    assert!(
        !p.ast().is_clean(),
        "a free-fn marker must diagnose: {:?}",
        p.ast().errors()
    );
    // the trait-impl spelling is gone entirely — the marker never
    // reaches a `for` body
    let p = rut_ast::parser::parse_with_recover(
        "struct C { }\ninterface I { fn m(self); }\nimpl I for C { [disposal] fn m(self) { } }"
            .to_string(),
        Mode::Impl,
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
// fn/struct pair in one file refuses (the test below), so the mint
// answers only for a name the file binds to the struct.

#[test]
fn a_free_fn_named_like_the_struct_refuses() {
    // the one-name law (per file): a struct and a free fn share ONE
    // file-scope name — the second spelling refuses, citing the
    // struct. The mint never competes with a fn, because the pairing
    // can no longer spell.
    let ds = diags_of(&format!(
        "{POINT}\n\
         fn Point(tag: i32) -> i32 {{ return tag; }}\n\
         entry fn main() -> i32 {{\n\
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
pub struct Point {
    x: f32;
    y: f32;

    pub fn from_xy(x: f32, y: f32) -> Self {
        return Self { x: x, y: y };
    }
    pub fn manhattan(self) -> f32 { return self.x + self.y; }
}
";

#[test]
fn a_used_newtype_mints_at_a_distance() {
    // the surface row's newtype flag arms the mint cross-package: the
    // consumer manufactures the wrapper over the foreign value
    let v = run_graph(&graph(&[
        (
            "geometry",
            "pub struct Meters(f32) {\n    pub fn get(self) -> f32 { return self.inner; }\n}\n",
        ),
        (
            "app",
            "use geometry::{Meters};\
             entry fn main() -> i32 {\
                 let m = Meters(2.5);\
                 if (m.get() != 2.5) { return 1; }\
                 return 0;\
             }\n",
        ),
    ]))
    .expect("runs");
    assert_eq!(v, 0);
}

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
            "use geometry::{Point};\
          entry fn main() -> i32 { let p = Point(1.0, 2.0); return 0; }\n",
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
            "use geometry::{Point};\
             entry fn main() -> i32 {\
                 let p = Point::from_xy(1.0, 2.0);\
                 if (p.manhattan() != 3.0) { return 1; }\
                 return 0;\
             }\n",
        ),
    ]))
    .expect("runs");
    assert_eq!(v, 0);
}
