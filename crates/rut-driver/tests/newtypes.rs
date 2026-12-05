//! Newtype structs — `struct Name(Wrapped);` — end to end: the call
//! construction manufactures the wrapper (a real cell), the wrapper is
//! nameable and first-struct, the boundary crossing is the spelled
//! constructor (no auto-insertion, forever), the generic instantiation
//! law (binder from the wrapped argument, or explicit args —
//! all-or-nothing), and the third-party adapter crosses modules on the
//! surface row's flag.

use rut_ast::parser::Mode;
use rut_vm::interp::{HostRegistry, Limits, Vm};

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic.
fn compiled(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            .bundle(rut_driver::BundleBuilder::module(spec, src, Mode::Impl).build())
            .build()
            .compile(),
    )
}

/// [`compiled`] with calc offered: core auto-rides, `calc` is an
/// ordinary pkg).
#[allow(dead_code)]
fn compiled_std(spec: &str, src: &str) -> rut_driver::GraphOutput {
    graph_of(
        rut_driver::Session::builder()
            // the root DECLARES its calc use (the structural form; the
            // offer stays the walked tree pkg)
            .bundle(
                rut_driver::BundleBuilder::module(spec, src, Mode::Impl)
                    .manifest(rut_driver::Manifest::lib(spec, &["calc_host"]))
                    .pkg(
                        rut_native::tree_pkg("calc_host")
                            .expect("the toolchain tree's rut/calc_host"),
                    )
                    .build(),
            )
            .build()
            .compile(),
    )
}

#[allow(dead_code)]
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

/// One source pkg over the auto core — the chain's graph. Closure and
/// shape refusals come back as one span-0 diagnostic. These tests
/// exercise construction and widening, not use discipline.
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

/// One world: `root` plus its declared deps, each dep a source pkg —
/// the root's manifest names the heads it uses (the nameability law)
/// and the graph builds each dep's surface from its source, linking
/// internally.
fn world(root: &str, src: &str, deps: &[(&str, &str)]) -> rut_driver::GraphOutput {
    let names: Vec<&str> = deps.iter().map(|(n, _)| *n).collect();
    let mut program = rut_driver::BundleBuilder::module(root, src, Mode::Impl)
        .manifest(rut_driver::Manifest::lib(root, &names));
    for (name, dep_src) in deps {
        program = program.pkg(rut_driver::Pkg::builder(name, dep_src, Mode::Impl).build());
    }
    graph_of(
        rut_driver::Session::builder()
            .bundle(program.build())
            .build()
            .compile(),
    )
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

const WRAPPER: &str = "\
interface Serializable { fn encode(self) -> str; }
struct JsonI64(i64) impl Serializable {
    pub fn get(self) -> i64 { return self.inner; }
    pub fn encode(self) -> str { return f\"{self.inner}\"; }
}
struct JsonF64(f64) impl Serializable {
    pub fn encode(self) -> str { return f\"{self.inner}\"; }
}
fn dump(x: Serializable) -> str { return x.encode(); }
";

#[test]
fn construction_mints_a_usable_wrapper() {
    // the spelled constructor builds the wrapper; its members answer
    let v = run_returns(&format!(
        "{WRAPPER}\n\
         entry fn main() -> i32 {{\n\
             let x = JsonI64(64);\n\
             return x.get() as i32;\n\
         }}\n"
    ))
    .expect("runs");
    assert_eq!(v, 64);
}

#[test]
fn wrapper_crosses_the_boundary_and_plain_value_does_not() {
    // THE law: capability manufactured by a spelled constructor — a
    // fact about the nominal struct. The bare value never widens.
    let ds = diags_of(&format!(
        "{WRAPPER}\n\
         entry fn main() {{\n\
             let s = dump(JsonI64(64));\n\
         }}\n"
    ));
    assert!(
        ds.is_empty(),
        "the wrapper satisfies at the spelled constructor: {ds:?}"
    );
    let ds = diags_of(&format!(
        "{WRAPPER}\n\
         entry fn main() {{\n\
             let s = dump(64);\n\
         }}\n"
    ));
    assert!(
        ds.iter()
            .any(|d| d.contains("i32") && d.contains("Serializable")),
        "no auto-insertion, forever: {ds:?}"
    );
}

#[test]
fn wrapper_is_first_class() {
    // fields, lets — the wrapper is an ordinary struct value
    let v = run_returns(&format!(
        "{WRAPPER}\n\
         struct Holder {{ w: JsonI64; }}\n\
         entry fn main() -> i32 {{\n\
             let h = Holder {{ w: JsonI64(7) }};\n\
             let picked: JsonI64 = h.w;\n\
             if (typeid JsonI64 == typeid JsonI64) {{ return picked.get() as i32; }}\n\
             return 0;\n\
         }}\n"
    ))
    .expect("runs");
    assert_eq!(v, 7);
}

#[test]
fn generic_newtype_infers_from_the_wrapped_argument() {
    // the binder IN the wrapped arg → inferred (`Tail<T>([T])`)
    let v = run_returns(
        "struct Tail<T>([T]);\n\
         entry fn main() -> i32 {\n\
             let t = Tail([3, 1, 2]);\n\
             return t.inner.len();\n\
         }\n",
    )
    .expect("runs");
    assert_eq!(v, 3);
    // the blanket wrapper claims nothing about T — the arg names it
    let v = run_returns(
        "struct DebugWrap<T>(T);\n\
         entry fn main() -> i32 {\n\
             let d = DebugWrap(9);\n\
             return d.inner;\n\
         }\n",
    )
    .expect("runs");
    assert_eq!(v, 9);
}

#[test]
fn binder_not_in_the_wrapped_arg_demands_the_spelling() {
    // `Converter<T>(str)`: the wrapped `str` cannot name T — the
    // constructor demands it, naming the wrapped type
    let ds = diags_of(
        "struct Converter<T>(str);\n\
         entry fn main() {\n\
             let c = Converter(\"64\");\n\
         }\n",
    );
    assert!(
        ds.iter().any(
            |d| d.contains("`Converter`'s parameter `T` is not determined by `str`")
                && d.contains("spell it: `Converter<")
        ),
        "the undetermined binder names the fix: {ds:?}"
    );
    // ... and the explicit form compiles and runs
    let v = run_returns(
        "struct Converter<T>(str);\n\
         entry fn main() -> i32 {\n\
             let c = Converter<i32>(\"64\");\n\
             return c.inner.len();\n\
         }\n",
    )
    .expect("runs");
    assert_eq!(v, 2);
}

#[test]
fn explicit_args_are_all_or_nothing() {
    // two binders, one spelled — the call spells ALL binders or none
    let ds = diags_of(
        "struct Pair<A, B>(i32);\n\
         entry fn main() {\n\
             let p = Pair<i32>(7);\n\
         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("takes 2 type argument(s), 1 given")),
        "partial spelling diagnoses: {ds:?}"
    );
    // the full spelling compiles
    let out = compile(
        "struct Pair<A, B>(i32);\n\
         entry fn main() {\n\
             let p = Pair<i32, str>(7);\n\
         }\n",
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
}

#[test]
fn wrapped_value_checks_against_the_instantiated_field() {
    let ds = diags_of(
        "struct Tail<T>([T]);\n\
         entry fn main() {\n\
             let t = Tail<i32>([\"no\"]);\n\
         }\n",
    );
    assert!(
        ds.iter().any(|d| d.contains("the wrapped value is")),
        "an arg that contradicts the explicit binders diagnoses: {ds:?}"
    );
    let ds = diags_of(
        "struct DebugWrap<T>(T);\n\
         entry fn main() {\n\
             let d = DebugWrap(1.5);\n\
             let e: DebugWrap<i32> = d;\n\
         }\n",
    );
    assert!(!ds.is_empty(), "the inferred instance is the arg's: {ds:?}");
}

#[test]
fn braced_one_field_struct_has_no_constructor() {
    // the seal holds: the positional spelling is what arms the call —
    // a braced struct's type-call miss names the construction fix
    // instead (a struct method or a visible record literal)
    let ds = diags_of(
        "struct Plain { inner: i32; }\n\
         entry fn main() {\n\
             let p = Plain(7);\n\
         }\n",
    );
    assert!(
        ds.iter().any(|d| d == "`Plain` is not callable — construct through a struct method (`Plain::new(..)`) or a record literal (`Plain { .. }`) where every field is visible"),
        "a braced struct keeps the seal, the miss names the fix: {ds:?}"
    );
}

#[test]
fn wrapper_family_with_per_type_bodies() {
    // the naming law: wrappers named for what they wrap, one per
    // wrapped type, each with its own body — the JsonI64/JsonF64
    // family from the plan
    let v = run_returns(&format!(
        "{WRAPPER}\n\
         entry fn main() -> i32 {{\n\
             let a = dump(JsonI64(-5));\n\
             let b = dump(JsonF64(2.5));\n\
             return (a.len() + b.len()) as i32;\n\
         }}\n"
    ))
    .expect("runs");
    assert_eq!(v, 5);
}

// ---- the third-party adapter: the orphan case, dissolved ------------

const THEIRS: &str = "\
pub struct TheirVal { n: i32 = 0; 
    pub fn new(n: i32) -> Self { return Self { n: n }; }
}
pub struct TheirJson(TheirVal) {
    pub fn n(self) -> i32 { return self.inner.n; }
}
pub struct Wrap<T>(T) {
    pub fn peek(self) -> ?T { return self.inner; }
}
pub struct Blanket<T>(str);
";

#[test]
fn adapter_wrapper_constructs_across_modules() {
    // the adapter's package declares the wrapper; the CONSUMER
    // manufactures it — the newtype flag is the crossing paper, and the
    // construction running at a distance is its proof. The dep
    // compiles clean as its own root first.
    let dep = compiled("theirjson", THEIRS);
    assert!(dep.diags.is_empty(), "{:?}", dep.diags);

    let out = world(
        "app",
        "use theirjson::{ TheirJson, TheirVal };\n\
         entry fn main() -> i32 {\n\
             let w = TheirJson(TheirVal::new(7));\n\
             return w.n();\n\
         }\n",
        &[("theirjson", THEIRS)],
    );
    assert!(
        out.diags.is_empty(),
        "cross-module construction: {:?}",
        out.diags
    );
    // the manufactured wrapper is a real cell: `n()` reads through it
    let flat = rut_core::link::flatten(out.program.expect("linked program"));
    let mut vm = Vm::builder()
        .program(std::rc::Rc::new(flat))
        .limits(Limits {
            fuel: Some(1_000_000),
            heap_limit_bytes: Some(4 * 1024 * 1024),
            interrupt_every: 1024,
        })
        .hosts(HostRegistry::new())
        .build()
        .expect("vm");
    assert_eq!(
        vm.call::<_, i32>("main", ()).expect("run"),
        7,
        "the call form manufactured the wrapper at a distance"
    );
}

#[test]
fn generic_adapter_wrapper_spells_across_modules() {
    // `Wrap(5)` at a distance: the template's placeholder field
    // unifies against the wrapped argument; `Wrap<i32>(5)` spells it
    for src in [
        "use theirjson::{ Wrap };\n\
         entry fn main() {\n\
             let w = Wrap(5);\n\
         }\n",
        "use theirjson::{ Wrap };\n\
         entry fn main() {\n\
             let w = Wrap<i32>(5);\n\
         }\n",
    ] {
        let out = world("app", src, &[("theirjson", THEIRS)]);
        assert!(out.diags.is_empty(), "{src}: {:?}", out.diags);
    }
}

#[test]
fn undetermined_binder_at_a_distance_names_the_spelling() {
    // `Blanket<T>(str)` — the wrapped `str` names no binder, there or here
    let out = world(
        "app",
        "use theirjson::{ Blanket };\n\
         entry fn main() {\n\
             let w = Blanket(\"x\");\n\
         }\n",
        &[("theirjson", THEIRS)],
    );
    assert!(
        out.diags.iter().any(|d| d.msg.contains("not determined")),
        "{:?}",
        out.diags
    );
}

/// A tuple is not a record: the tuple-widening arm must require BOTH
/// sides to be tuple-named. The round-3 guard checked only the value's
/// name, so `(1u32, "x")` forged any record with the same field order.
#[test]
fn a_tuple_does_not_forge_a_record() {
    let ds = diags_of(
        "struct P { a: u32; s: str; }\n\
         entry fn main() -> i32 {\n\
             let p: P = (1u32, \"x\");\n\
             return 0;\n\
         }\n",
    );
    assert!(
        ds.iter()
            .any(|d| d.contains("let `p` is `P`") && d.contains("initializer")),
        "a tuple must not initialize a record: {ds:?}"
    );
}

/// The widening lane carries no committed debug probe: a non-widening
/// tuple assignment prints the real diagnostic only (the round-3 probe
/// dumped raw type ids to user stderr).
#[test]
fn the_widening_lane_carries_no_debug_probe() {
    let src = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../rut-lir/src/lir/call/mod.rs"
    ))
    .expect("the lir widening source is readable");
    assert!(
        !src.contains("TW-MISS"),
        "the widening lane must not print a debug probe"
    );
}

/// Tuple widening has no implicit optional step: tuple fields are raw
/// cells and the slot-coercion lane emits no element-wise `MakeOpt`, so
/// a non-optional tuple must not flow into an optional-element tuple (or
/// an outer optional tuple). Equal-shape tuple widening still works.
#[test]
fn tuple_widening_does_not_add_optionals() {
    let src = "entry fn main() -> i32 {\n\
               let t: (u32, str) = (1u32, \"a\");\n\
               let x: (u32, ?str) = t;\n\
               return 0;\n\
               }\n";
    let ds = diags_of(src);
    assert!(
        ds.iter()
            .any(|d| d.contains("let `x` is `(u32, ?str)`") && d.contains("initializer")),
        "a non-optional tuple element must not widen to optional: {ds:?}"
    );

    let src = "entry fn main() -> i32 {\n\
               let t: (u32, str) = (1u32, \"a\");\n\
               let a: ?(u32, ?str) = t;\n\
               return 0;\n\
               }\n";
    let ds = diags_of(src);
    assert!(
        ds.iter()
            .any(|d| d.contains("let `a` is `?(u32, ?str)`") && d.contains("initializer")),
        "a tuple must not implicitly become an outer optional: {ds:?}"
    );

    // the identical spelling still widens (the equal-shape lane)
    let ds = diags_of(
        "entry fn main() -> i32 {\n\
         let t: (u32, str) = (1u32, \"a\");\n\
         let x: (u32, str) = t;\n\
         return 0;\n\
         }\n",
    );
    assert!(
        ds.is_empty(),
        "equal-shape tuple widening stays legal: {ds:?}"
    );
}
