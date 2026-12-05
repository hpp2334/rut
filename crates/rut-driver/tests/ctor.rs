//! The `[constructor]` designation — the third designated surface beside
//! `[disposal]`/`[iterable]`. The call form `Type(..)` binds to the ONE
//! `[constructor]`-marked body member of the struct: a call-site consumer
//! (the lowering is byte-identical to `Type.ctor(..)`), never an engine
//! row. The pins here:
//!
//! - the sugar: `Point(..)` runs and lowers exactly like
//!   `Point::from_xy(..)` (the IR dumps are byte-identical);
//! - the seal: visibility rides the member's `pub`, the designation
//!   rides the bracket — the call IS the struct-method call;
//! - `?Self`: the marked member's try-construction makes `Type(..)`
//!   yield `?Type`;
//! - the gates: one per struct (the duplicate names both members), no
//!   receiver, `Self`/`?Self` return, struct targets only, generics
//!   ride the ordinary unification path (explicit args or the expected
//!   type — never the argument's shape);
//! - resolution: a free fn named like the struct is a duplicate-name
//!   refusal (the one-name law, per file); the no-ctor miss
//!   names the fix;
//! - cross-module: the marker byte crosses the surface row, a used
//!   struct's `Point(..)` mints at a distance.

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

/// The IR dump of a module's `main` — the lowering-evidence text the
/// byte-identity pin compares. The record's own door over the linked
/// program.
fn ir_of_main(src: &str) -> String {
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::BundleBuilder::module("test", src, Mode::Impl).build())
        .build()
        .compile()
        .expect("compose");
    assert!(
        compiled.graph.diags.is_empty(),
        "{:?}",
        compiled.graph.diags
    );
    compiled.ir_dump()
}

const POINT: &str = "\
struct Point {
    x: f32;
    y: f32;

    [constructor] pub fn from_xy(x: f32, y: f32) -> Self {
        return Self { x: x, y: y };
    }
    pub fn manhattan(self) -> f32 { return self.x + self.y; }
}
";

// ---- the sugar ---------------------------------------------------------

#[test]
fn the_call_form_runs_like_the_designated_member() {
    // the plan's own example, through both spellings — the sugar and
    // the member call answer identically
    let v = run_returns(&format!(
        "{POINT}\n\
         entry fn main() -> i32 {{\n\
             let p = Point(1.0, 2.0);\n\
             let q = Point::from_xy(1.0, 2.0);\n\
             if (p.manhattan() != q.manhattan()) {{ return 1; }}\n\
             if (p.manhattan() != 3.0) {{ return 2; }}\n\
             return 0;\n\
         }}\n"
    ))
    .expect("runs");
    assert_eq!(v, 0);
}

#[test]
fn the_lowering_is_byte_identical_to_the_member_call() {
    // `Point(..)` IS `Point::from_xy(..)` — the compiled `main` bodies
    // dump identically (same inst, same ops; the spelling is sugar)
    let sugar = ir_of_main(&format!(
        "{POINT}\nentry fn main() -> f32 {{ let p = Point(1.0, 2.0); return p.manhattan(); }}\n"
    ));
    let explicit = ir_of_main(&format!(
        "{POINT}\nentry fn main() -> f32 {{ let p = Point::from_xy(1.0, 2.0); return p.manhattan(); }}\n"
    ));
    assert_eq!(sugar, explicit, "the sugar must lower byte-identically");
}

// ---- the ?Self try-construction ----------------------------------------

#[test]
fn try_ctor_yields_the_nullable() {
    // `?Self` makes `Type(..)` a try-construction: nil on the refusal,
    // the record on the success
    let v = run_returns(
        "use core::{ panic };         struct Port { n: i32; \n             [constructor] pub fn open(n: i32) -> ?Self {                 if (n <= 0) { return nil; }                 return Self { n: n };             }         }                  entry fn main() -> i32 {             let p = Port(41);             if (p == nil) { return 1; }             let none = Port(-1);             if (none != nil) { return 2; }             return 0;         }\n",
    )
    .expect("runs");
    assert_eq!(v, 0);
}

// ---- the signature gates -----------------------------------------------

#[test]
fn arity_mismatch_is_the_one_voice() {
    // the sugar's arity refusal is the member call's — the dominant
    // "call arity: N args for M params" form (byte-identical
    // diagnostics, like lowering)
    let ds = diags_of(&format!(
        "{POINT}\nentry fn main() {{ let p = Point(1.0); }}\n"
    ));
    assert!(
        ds.iter().any(|d| d == "call arity: 1 args for 2 params"),
        "the sugar's arity refusal is the one voice: {ds:?}"
    );
    let ds = diags_of(&format!(
        "{POINT}\nentry fn main() {{ let p = Point::from_xy(1.0); }}\n"
    ));
    assert!(
        ds.iter().any(|d| d == "call arity: 1 args for 2 params"),
        "the explicit spelling answers identically: {ds:?}"
    );
}

#[test]
fn duplicate_constructor_names_both_members() {
    let ds = diags_of(
        "struct Point { x: f32; y: f32; \n             [constructor] pub fn from_xy(x: f32, y: f32) -> Self { return Self { x: x, y: y }; }             [constructor] pub fn origin() -> Self { return Self { x: 0.0, y: 0.0 }; }         }                  entry fn main() { }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`from_xy` and `origin` both designate the construction surface")),
        "the duplicate names both spellings: {ds:?}"
    );
    // an earlier body member counts too (the decl carries it)
    let ds = diags_of(
        "struct Point { x: f32; y: f32; \n             [constructor] pub fn from_xy(x: f32, y: f32) -> Self { return Self { x: x, y: y }; }         \n             [constructor] pub fn origin() -> Self { return Self { x: 0.0, y: 0.0 }; }         }                           entry fn main() { }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("`from_xy` and `origin` both designate the construction surface")),
        "the second body member names the first: {ds:?}"
    );
}

#[test]
fn a_receiver_is_refused() {
    // Law: struct method only, NO self — the call spells the struct, not
    // a value
    let ds = diags_of(
        "struct Point { x: f32; y: f32; \n             [constructor] pub fn from_self(self) -> Self { return Self { x: 0.0, y: 0.0 }; }         }                  entry fn main() { }\n",
    );
    assert!(
        ds.iter().any(|d| d == "a `[constructor]` member takes no receiver — `fn <free>(..) -> Self` (the call `Type(..)` spells the struct, not a value)"),
        "the receiver refusal names the shape: {ds:?}"
    );
}

#[test]
fn the_return_must_be_self_shaped() {
    let ds = diags_of(
        "struct Point { x: f32; y: f32; \n             [constructor] pub fn from_xy(x: f32, y: f32) -> f32 { return x; }         }                  entry fn main() { }\n",
    );
    assert!(
        ds.iter().any(|d| d == "a `[constructor]` member returns `Self` (or `?Self` — the try-construction: `Type(..)` then yields `?Type`)"),
        "the return refusal names the law: {ds:?}"
    );
}

// ---- the target gates ---------------------------------------------------

#[test]
fn constructor_marker_is_legal_on_any_class() {
    // openness and the marker are orthogonal: an open struct may carry
    // both the literal and the designated call form
    let ds = diags_of(
        "struct P { pub x: i32; \n             [constructor] pub fn new(x: i32) -> Self { return Self { x: x }; }         }                  entry fn main() { }\n",
    );
    assert!(ds.is_empty(), "an open struct may carry the marker: {ds:?}");
    // with no marker the type-call names both construction surfaces
    let ds = diags_of("struct P { pub x: i32; }         entry fn main() { let p = P(1); }\n");
    assert!(
        ds.iter().any(|d| d == "`P` has no `[constructor]` — construct through a struct method (`P::new(..)`) or a record literal (`P { .. }`) where every field is visible"),
        "the type-call miss names both surfaces: {ds:?}"
    );
}

#[test]
fn marker_on_a_one_field_struct_compiles_and_calls() {
    // the RELAXATION (the one-construction law): a one-field braced
    // struct carries `[constructor]` like any struct — the pairing
    // compiles, and the call form constructs through it
    let v = run_returns(
        "struct JsonI64 {             inner: i64;             [constructor] pub fn make(v: i64) -> Self { return Self { inner: v }; }         }         entry fn main() -> i32 {             let j = JsonI64(64);             if (j.inner != 64) { return 1; }             return 0;         }\n",
    )
    .expect("runs");
    assert_eq!(v, 0, "the designated call constructs the one-field struct");
}

#[test]
fn a_one_field_ctor_sits_beside_another_structs_ctor() {
    // both structs' designated call forms answer — the one
    // construction surface never collides with itself
    let v = run_returns(
        "use core::{ panic };         struct Point { x: i32; y: i32; \n             [constructor] pub fn from_xy(x: i32, y: i32) -> Self { return Self { x: x, y: y }; }         }                  struct JsonI64 {             inner: i64;             [constructor] pub fn make(v: i64) -> Self { return Self { inner: v }; }         }         entry fn main() -> i32 {             let p = Point(1, 2);             if (p.x != 1) { return 1; }             let j = JsonI64(64);             if (j.inner != 64) { return 2; }             return 0;         }\n",
    )
    .expect("runs");
    assert_eq!(v, 0);
}

// ---- the closed set -----------------------------------------------------

#[test]
fn unknown_words_name_the_three_designated_surfaces() {
    let ds = diags_of(
        "struct P { pub x: i32; \n             [fragile] pub fn m(self) -> i32 { return self.x; }         }                  entry fn main() { }\n",
    );
    assert!(
        ds.iter().any(|d| d == "`[fragile]` is not a designated surface — the closed marker set is `[disposal]`, `[iterable]`, and `[constructor]`"),
        "the closed-set refusal names all three: {ds:?}"
    );
}

#[test]
fn markers_outside_body_members_stay_parse_rejects() {
    // Law 4's pin: parse_member_marker only runs in a type body —
    // an interface member's marker dies at the parser
    let p = rut_ast::parser::parse_with_recover(
        "interface I { [constructor] fn make() -> i32; }".to_string(),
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
        "[constructor] fn make() -> i32 { return 0; }".to_string(),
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
        "struct C { }\ninterface I { fn m(self); }\nimpl I for C { [constructor] fn m(self) { } }"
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

// ---- resolution order ---------------------------------------------------

// the one-name law retired the free-fn-wins precedence: a same-named
// fn/struct pair in one file refuses (the test above), so the ctor
// fallback below answers only for a name the file binds to the struct.

#[test]
fn a_free_fn_named_like_the_struct_refuses() {
    // the one-name law (per file): a struct and a free fn share ONE
    // file-scope name — the second spelling refuses, citing the
    // struct. The old free-fn-wins precedence is gone; the ctor
    // fallback no longer competes with a fn, because the pairing
    // can no longer spell.
    let ds = diags_of(&format!(
        "{POINT}\n\
         fn Point(tag: i32) -> i32 {{ return tag; }}\n\
         entry fn main() -> i32 {{\n\
             let v = Point(7);\n\
             if (v != 7) {{ return 1; }}\n\
             return 0;\n\
         }}\n"
    ));
    assert!(
        ds.iter().any(|d| d.contains("duplicate name `Point`")
            && d.contains("the struct already declares it in this file")),
        "the fn second-spelling refuses citing the struct: {ds:?}"
    );
}

#[test]
fn the_no_ctor_miss_names_the_fix() {
    let ds = diags_of(
        "struct Point { x: i32; y: i32; }\
         entry fn main() { let p = Point(1, 2); }\n",
    );
    assert!(
        ds.iter().any(|d| d == "`Point` has no `[constructor]` — construct through a struct method (`Point::new(..)`) or a record literal (`Point { .. }`) where every field is visible"),
        "the miss names the fix: {ds:?}"
    );
}

// ---- the generic path ---------------------------------------------------

#[test]
fn generic_struct_ctor_rides_the_unification_path() {
    // `Box(3)` lowers exactly like `Box::of(3)` — the type arguments
    // infer from the expected type's instantiation (or refuse to,
    // identically)
    let v = run_returns(
        "use core::{ panic };         struct Box<T> { v: T; \n             [constructor] pub fn of(v: T) -> Self { return Self { v: v }; }             pub fn get(self) -> T { return self.v; }         }                  entry fn main() -> i32 {             let b: Box<i32> = Box(3);             if (b.get() != 3) { return 1; }             let b2 = Box<i32>::of(4);             if (b2.get() != 4) { return 2; }             return 0;         }\n",
    )
    .expect("runs");
    assert_eq!(v, 0);
    // and the inference miss is the member call's own — identical text
    let ds = diags_of(
        "struct Box<T> { v: T; \n             [constructor] pub fn of(v: T) -> Self { return Self { v: v }; }         }                  entry fn main() { let b = Box(3); }\n",
    );
    assert!(
        ds.iter().any(|d| d == "cannot infer the type arguments for `Box` — annotate the binding (`let c: Box<T> = Box::of(..)`)"),
        "the sugar rides the member call's inference: {ds:?}"
    );
}

// ---- cross-module -------------------------------------------------------

const POINT_PKG: &str = "\
pub struct Point {
    x: f32;
    y: f32;

    [constructor] pub fn from_xy(x: f32, y: f32) -> Self {
        return Self { x: x, y: y };
    }
    pub fn manhattan(self) -> f32 { return self.x + self.y; }
}
";

#[test]
fn a_used_struct_call_form_mints_at_a_distance() {
    // the marker byte crosses the surface row; the consumer's
    // `Point(..)` resolves through the registry and lowers like the
    // member call
    let v = run_graph(&graph(&[
        ("geometry", POINT_PKG),
        (
            "app",
            "use geometry::{Point};\
             entry fn main() -> i32 {\
                 let p = Point(1.0, 2.0);\
                 let q = Point::from_xy(1.0, 2.0);\
                 if (p.manhattan() != q.manhattan()) { return 1; }\
                 if (p.manhattan() != 3.0) { return 2; }\
                 return 0;\
             }\n",
        ),
    ]))
    .expect("runs");
    assert_eq!(v, 0);
}

#[test]
fn a_private_ctor_does_not_cross() {
    // the seal rides the member's `pub`: a private ctor is invisible
    // across the surface, the consumer's miss names the fix
    let g = graph(&[
        (
            "geometry",
            "pub struct Point { x: f32; y: f32; \n              [constructor] fn from_xy(x: f32, y: f32) -> Self { return Self { x: x, y: y }; }          }          ",
        ),
        (
            "app",
            "use geometry::{Point};\
          entry fn main() -> i32 { let p = Point(1.0, 2.0); return 0; }\n",
        ),
    ]);
    let ds = g.diags.iter().map(|d| d.msg.clone()).collect::<Vec<_>>();
    assert!(
        ds.iter().any(|d| d == "`Point` has no `[constructor]` — construct through a struct method (`Point::new(..)`) or a record literal (`Point { .. }`) where every field is visible"),
        "the private ctor never crosses: {ds:?}"
    );
    assert!(g.program.is_none(), "the consumer must refuse");
}

// ---- the ctor argument's own check --------------------------------------

#[test]
fn a_ctor_arg_widens_into_the_param_type() {
    // the wrapped-value widening pin (from the retired newtype suite):
    // the call argument widens into the parameter's type — the
    // unsuffixed integer literal rides the ctor parameter's hint (the
    // bidirectional literal law), so the `i64` field is built from the
    // untyped `7`
    let v = run_returns(
        "struct JsonI64 {             inner: i64;             [constructor] pub fn make(v: i64) -> Self { return Self { inner: v }; }         }         entry fn main() -> i32 {             let j = JsonI64(7);             if (j.inner != 7) { return 1; }             return 0;         }\n",
    )
    .expect("runs");
    assert_eq!(v, 0);
}

// ---- the cross-module wrapper (with impls) -------------------------------

#[test]
fn a_used_wrapper_with_impls_constructs_and_dispatches() {
    // the adapter shape: the dep declares a one-field wrapper with an
    // interface on its head; the consumer constructs it through the
    // marker byte crossed on the surface row and dispatches through the
    // declared interface — construction and capability at a distance
    let v = run_graph(&graph(&[
        (
            "theirjson",
            "pub interface Serializable { fn encode(self) -> str; }\n\
             pub struct JsonI64 impl Serializable {\n\
                 inner: i64;\n\
             \n\
                 [constructor] pub fn make(v: i64) -> Self { return Self { inner: v }; }\n\
                 pub fn get(self) -> i64 { return self.inner; }\n\
                 pub fn encode(self) -> str { return f\"{self.inner}\"; }\n\
             }\n",
        ),
        (
            "app",
            "use theirjson::{ JsonI64, Serializable };\
          fn dump(x: Serializable) -> str { return x.encode(); }\
          entry fn main() -> i32 {\
              let n = dump(JsonI64(-5)).len();\
              return n as i32;\
          }\n",
        ),
    ]))
    .expect("runs");
    assert_eq!(v, 2, "`-5` encodes to two chars through the wrapper");
}
