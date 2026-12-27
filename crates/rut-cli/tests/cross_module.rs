//! Cross-module interfaces, executed: an interface declared in one
//! module, types in other modules implementing it by naming it on their
//! own heads. Linked into one program and run: concrete member calls,
//! producer-side boxing (an interface-typed return in the members' own
//! module), interface-param boundaries carrying an existing box across
//! modules, consumer-side declared conformance on its own type, and
//! foreign generic interfaces in type position.

use std::rc::Rc;

/// Compile a module graph and run its `main`, returning the exit code.
fn run_graph(modules: &[(&str, &str)]) -> i32 {
    let mut program = rut_driver::Bundle::builder();
    // the hand world declares loosely: every pkg names every other
    // (the law bounds uses by declarations, never declarations by
    // uses — the suites' negative shapes are satisfaction/closure
    // lanes, not nameability)
    for (spec, src) in modules {
        let heads: Vec<&str> = modules
            .iter()
            .map(|(s, _)| *s)
            .filter(|s| *s != *spec)
            .collect();
        program = program.pkg(
            rut_driver::Pkg::builder(spec, src)
                .manifest(rut_driver::Manifest::lib(spec, &heads))
                .build(),
        );
    }
    let (root, _) = modules.last().expect("root");
    program = program.root(root);
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compile the graph");
    assert!(g.graph.diags.is_empty(), "{:?}", g.graph.diags);
    let limits = rut_vm::interp::Limits {
        fuel: Some(1_000_000),
        heap_limit_bytes: Some(4 * 1024 * 1024),
    };
    let mut vm = rut_vm::interp::Vm::builder()
        .program(Rc::new(g.graph.program.expect("program")))
        .limits(limits)
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    let n: i32 = vm.call("main", ()).expect("main runs");
    n
}

/// Compile a module graph and return its diagnostics (the refusal lane).
fn compile_expect_err(modules: &[(&str, &str)]) -> Vec<String> {
    let mut program = rut_driver::Bundle::builder();
    // the same loose table as [`run_graph`]: every pkg names every other
    for (spec, src) in modules {
        let heads: Vec<&str> = modules
            .iter()
            .map(|(s, _)| *s)
            .filter(|s| *s != *spec)
            .collect();
        program = program.pkg(
            rut_driver::Pkg::builder(spec, src)
                .manifest(rut_driver::Manifest::lib(spec, &heads))
                .build(),
        );
    }
    let (root, _) = modules.last().expect("root");
    program = program.root(root);
    let g = rut_driver::Session::builder()
        .bundle(program.build())
        .build()
        .compile()
        .expect("compile the graph");
    g.graph.diags.iter().map(|d| d.msg.clone()).collect()
}

const SHAPES: &str = "export interface Shape { function area(self) -> f64; }\nexport function describe(s: Shape) -> f64 { return s.area(); }\nexport function pick(k: bool) -> Shape {\n    if (k) { return Point { x: 1.0 }; }\n    return Circle { r: 2.0 };\n}\nexport struct Point implement Shape { public x: f64;\n    public function area(self) -> f64 { return self.x; }\n}\nexport struct Circle implement Shape { public r: f64;\n    public function area(self) -> f64 { return self.r; }\n}\n";

#[test]
fn cross_module_member_call_runs_the_foreign_members() {
    let out = run_graph(&[
        ("shapes", SHAPES),
        (
            "app",
            "\
import { Point } from \"shapes\";
offer function main() -> i32 {
    let p = Point { x: 3.0 };
    let a = p.area();
    return a as i32;
}
",
        ),
    ]);
    assert_eq!(
        out, 3,
        "Point's inherent members in shapes answered the call"
    );
}

#[test]
fn cross_module_boxed_dispatch_runs_both_types() {
    // merged origins: pick() boxes either concrete type at its own
    // `Shape` return (the members' module proves both satisfactions);
    // each result dispatches through the itable to its own members
    let true_case = run_graph(&[
        ("shapes", SHAPES),
        (
            "app",
            "\
import { Shape, pick } from \"shapes\";
offer function main() -> i32 {
    let s: Shape = pick(true);
    let a = s.area();
    return a as i32;
}
",
        ),
    ]);
    assert_eq!(true_case, 1, "Point's members via the itable");
    let false_case = run_graph(&[
        ("shapes", SHAPES),
        (
            "app",
            "\
import { Shape, pick } from \"shapes\";
offer function main() -> i32 {
    let s: Shape = pick(false);
    let a = s.area();
    return a as i32;
}
",
        ),
    ]);
    assert_eq!(false_case, 2, "Circle's members via the itable");
}

#[test]
fn cross_module_interface_param_boundary_carries_the_box() {
    // the param boundary: an interface-typed parameter crosses modules —
    // the value arrives ALREADY BOXED (its satisfaction proven in the
    // members' unit, here by `pick`), and the callee's `s.area()`
    // dispatches through the box's slot
    let out = run_graph(&[
        ("shapes", SHAPES),
        (
            "app",
            "\
import { Shape, describe, pick } from \"shapes\";
offer function main() -> i32 {
    let s: Shape = pick(true);
    let a = describe(s);
    return a as i32;
}
",
        ),
    ]);
    assert_eq!(
        out, 1,
        "the boxed value crossed the param boundary and dispatched"
    );
}

#[test]
fn cross_module_fn_value_position() {
    // the bare fn-path lane crosses `use`: an imported fn's value binds
    // the exporter's scope-qualified fn (the link relocates closure
    // targets exactly like call targets)
    let out = run_graph(&[
        (
            "helpers",
            "export function triple(x: i32) -> i32 { return x * 3; }",
        ),
        (
            "app",
            "\
import { triple } from \"helpers\";
function apply(f: function(i32) -> i32, v: i32) -> i32 { return f(v); }
offer function main() -> i32 {
    return apply(triple, 4);
}
",
        ),
    ]);
    assert_eq!(
        out, 12,
        "the imported fn's value answered the indirect call"
    );
}

#[test]
fn consumer_side_satisfaction_of_a_foreign_interface() {
    // consumer-side satisfaction: the CONSUMER's own type qualifies for
    // a FOREIGN interface by having the member (pub, on its own
    // inherent impl) — the once-orphan shape, now registration-free:
    // there is no placement to refuse, the member-set match is all
    // there is. The box crosses into the interface's home module as a
    // plain interface value.
    let extras = "import { Shape } from \"shapes\";\nexport struct Wrap2 implement Shape { public x: f64; \n    public function area(self) -> f64 { return 7.0; }\n}\nexport function log_area(w: Wrap2) -> f64 {\n    let s: Shape = w;\n    return s.area();\n}\n";
    let out = run_graph(&[
        ("shapes", "export interface Shape { function area(self) -> f64; }\nexport function describe(s: Shape) -> f64 { return s.area(); }\n"),
        ("extras", extras),
        ("app", "import { Shape, describe } from \"shapes\";\nimport { Wrap2, log_area } from \"extras\";\nstruct Point implement Shape { public x: f64; \n    public function area(self) -> f64 { return 42.0; }\n}\noffer function main() -> i32 {\n    let p = Point { x: 5.0 };\n    let a = p.area();            // the concrete member, statically\n    let s: Shape = p;            // consumer-side satisfaction, boxed here\n    let b = s.area();            // ...dispatches through the itable\n    let c = describe(s);         // the box crosses the foreign boundary\n    let d = log_area(Wrap2 { x: 1.0 });  // extras proves its own pair\n    return (a + b + c + d) as i32;\n}\n"),
    ]);
    assert_eq!(
        out, 133,
        "42 + 42 + 42 + 7 — the foreign pair answered everywhere"
    );
}

// ---- generic foreign interfaces (the v1 gates stay lifted) ----

const WRAP: &str = "export interface Wrap<T> { function unwrap_or(self, d: T) -> T; }\n";

#[test]
fn generic_foreign_interface_satisfied_by_local_type_static_dispatch() {
    // the consumer unit's own generic type satisfies a FOREIGN generic
    // interface by having the member; a call site in the SAME unit
    // dispatches statically through the monomorphized member, and the
    // foreign generic interface spells in TYPE POSITION (`Wrap<i32>`)
    // exactly like a local one.
    let extras = "import { Wrap } from \"traits\";\nstruct Box2<T> implement Wrap<T> { public v: T; \n    public function unwrap_or(self, d: T) -> T { return self.v; }\n}\nexport function make() -> Box2<i32> { return Box2 { v: 7 }; }\nexport function try_get(b: Box2<i32>) -> i32 { return b.unwrap_or(-1); }\n";
    let out = run_graph(&[
        ("traits", WRAP),
        ("extras", extras),
        (
            "app",
            "\
import { Wrap } from \"traits\";
import { Box2, make, try_get } from \"extras\";
offer function main() -> i32 {
    let b: Box2<i32> = make();
    if (b.unwrap_or(0) != 7) { return 1; }
    let w: Wrap<i32> = b;
    if (w.unwrap_or(1) != 7) { return 2; }
    return try_get(make());
}
",
        ),
    ]);
    assert_eq!(
        out, 7,
        "the consumer unit's members answered every call site"
    );
}

#[test]
fn foreign_generic_interface_param_boundary_carries_the_box() {
    // the generic spelling of the boundary: a foreign generic interface
    // in param-type position (`fn describe(w: Wrap<i32>)`), the value
    // boxed in the members' unit (its own `Wrap<i32>`-typed local), the
    // box crossing and dispatching in the callee
    let extras = "import { Wrap } from \"traits\";\nexport struct Box2<T> implement Wrap<T> { public v: T; \n    public function unwrap_or(self, d: T) -> T { return self.v; }\n}\nexport function make() -> Box2<i32> { return Box2 { v: 9 }; }\nexport function boxed() -> Wrap<i32> { let w: Wrap<i32> = make(); return w; }\n";
    let out = run_graph(&[
        ("traits", WRAP),
        ("extras", extras),
        (
            "app",
            "\
import { Wrap } from \"traits\";
import { boxed } from \"extras\";
function describe(w: Wrap<i32>) -> i32 { return w.unwrap_or(0); }
offer function main() -> i32 {
    return describe(boxed());
}
",
        ),
    ]);
    assert_eq!(
        out, 9,
        "the spelled foreign interface type answered the call"
    );
}

#[test]
fn two_instantiations_of_one_foreign_generic_interface() {
    // the mint cache: `Wrap<i32>` and `Wrap<str>` are two descriptors
    // off one carried decl — each dispatches to its own instantiation,
    // and a widened local of either dispatches statically (the
    // single-origin mint the registry produced)
    let extras = "import { Wrap } from \"traits\";\nexport struct Box2<T> implement Wrap<T> { public v: T; \n    public function unwrap_or(self, d: T) -> T { return self.v; }\n}\nexport function make_i() -> Box2<i32> { return Box2 { v: 7 }; }\nexport function make_s() -> Box2<str> { return Box2 { v: \"hi\" }; }\n";
    let out = run_graph(&[
        ("traits", WRAP),
        ("extras", extras),
        (
            "app",
            "\
import { Wrap } from \"traits\";
import { Box2, make_i, make_s } from \"extras\";
offer function main() -> i32 {
    let a: Box2<i32> = make_i();
    let b: Box2<str> = make_s();
    let x: i32 = a.unwrap_or(0);
    let y: str = b.unwrap_or(\"d\");
    let w: Wrap<i32> = a;
    let z: i32 = w.unwrap_or(1);
    return x + z + y.len() as i32;
}
",
        ),
    ]);
    assert_eq!(out, 16, "both instantiations answered (7 + 7 + 2)");
}

#[test]
fn foreign_owned_concrete_type_boxes_in_the_consumer() {
    // the once-missing shape: the type is FOREIGN-owned (declared and
    // membered in `shapes`), and the CONSUMER's unit is where the box is
    // minted (`let s: Shape = p;`). The fill's member is foreign there;
    // it resolves through the payload's carried origin row, so the box
    // dispatches without a nil stub.
    let out = run_graph(&[
        (
            "shapes",
            "\
export interface Shape { function area(self) -> f64; }
export struct Point implement Shape { public x: f64; 
  public function of(x: f64) -> Self { return Self { x: x }; }
  public function area(self) -> f64 { return self.x; }
}
",
        ),
        (
            "app",
            "\
import { Shape, Point } from \"shapes\";
offer function main() -> i32 {
    let p: Point = Point::of(3.0);
    let s: Shape = p;
    return s.area() as i32;
}
",
        ),
    ]);
    assert_eq!(out, 3, "the foreign-owned box dispatched in the consumer");
}

// ---- the fill/dispatch identity law ---------------------------------------
//
// The reactor shape (downstream tur): a kit defines per-kind source
// structs over generic interfaces; a consumer boxes the concrete
// sources at its own bindings and passes the BOXES back into the kit's
// generic ctx methods (`ctx.set<f64>(src, v)` — the param is
// `Writable<T>`, the value's static type is `Readable<T>`). The fill
// the callee's dynamic dispatch reads must be keyed on the value's
// carried ORIGIN row — the row the payload cell carries — never on the
// box's own spelling. A fill recorded against the box row while the
// dispatch reads the payload row is the trap shape: `no impl for
// interface slot N on SourceF64`.

const REACTOR_KIT: &str = "\
export interface Readable<T> { function get(self) -> T; function atom_id(self) -> u64; }
export interface Writable<T> { function put(self, v: T) -> nil; }
export struct SourceF64 implement Readable<f64>, Writable<f64> {
  public v: f64;
  public atom: u64;

  public function of(v: f64) -> Self { return Self { v: v, atom: 7 }; }
  public function get(self) -> f64 { return self.v; }
  public function put(self, v: f64) -> nil { self.v = v; }
  public function atom_id(self) -> u64 { return self.atom; }
}
export struct SourceStr implement Readable<str>, Writable<str> {
  public v: str;
  public atom: u64;

  public function of(v: str) -> Self { return Self { v: v, atom: 8 }; }
  public function get(self) -> str { return self.v; }
  public function put(self, v: str) -> nil { self.v = v; }
  public function atom_id(self) -> u64 { return self.atom; }
}
export struct SourceBool implement Readable<bool>, Writable<bool> {
  public v: bool;
  public atom: u64;

  public function of(v: bool) -> Self { return Self { v: v, atom: 9 }; }
  public function get(self) -> bool { return self.v; }
  public function put(self, v: bool) -> nil { self.v = v; }
  public function atom_id(self) -> u64 { return self.atom; }
}
// the read-only lane: satisfies Readable only — the write face refuses it
export struct StaticValue implement Readable<f64> {
  public v: f64;

  public function of(v: f64) -> Self { return Self { v: v }; }
  public function get(self) -> f64 { return self.v; }
  public function atom_id(self) -> u64 { return 0; }
}
export struct MutationCtx {
  n: i32;

  public function over(n: i32) -> Self { return Self { n: n }; }
  public function get<T>(self, r: Readable<T>) -> T { return r.get(); }
  public function set<T>(self, s: Writable<T>, v: T) -> nil { s.put(v); }
}
export function source_f64(v: f64) -> SourceF64 { return SourceF64::of(v); }
export function source_str(v: str) -> SourceStr { return SourceStr::of(v); }
export function source_bool(v: bool) -> SourceBool { return SourceBool::of(v); }
export function static_value(v: f64) -> StaticValue { return StaticValue::of(v); }
export function mutate_ctx() -> MutationCtx { return MutationCtx::over(0); }
";

#[test]
fn boxed_foreign_sources_dispatch_through_the_generic_ctx() {
    // the boxed spell: the consumer widens at its OWN binding
    // (`let src: Readable<f64> = source_f64(..)`) and passes the BOX
    // back into the kit's generic set/get. The dispatch lands — and
    // the write is observable through a fresh read (tick mutations
    // land).
    let out = run_graph(&[
        ("kit", REACTOR_KIT),
        (
            "app",
            "\
import { Readable, source_f64, mutate_ctx } from \"kit\";
offer function main() -> i32 {
    let src: Readable<f64> = source_f64(60.0);
    let ctx = mutate_ctx();
    ctx.set<f64>(src, 2.5);
    let after: f64 = ctx.get<f64>(src);
    return after as i32;
}
",
        ),
    ]);
    assert_eq!(
        out, 2,
        "the write through the boxed handle landed (60.0 -> 2.5)"
    );
}

#[test]
fn a_consumer_fn_over_boxed_params_refuses_the_cross_interface_pass() {
    // the declared tightening: parameters bind untracked in the one
    // body, so a private fn that widens its interface-typed parameters
    // into another interface has no tracked origin and refuses, exactly
    // as an exported one already does
    let out = compile_expect_err(&[
        ("kit", REACTOR_KIT),
        (
            "app",
            "\
import { MutationCtx, Readable, source_f64, source_str, mutate_ctx } from \"kit\";
function sync(ctx: MutationCtx, remaining: Readable<f64>, pill: Readable<str>) -> f64 {
    ctx.set<f64>(remaining, 41.0);
    ctx.set<str>(pill, \"Running\");
    return ctx.get<f64>(remaining);
}
offer function main() -> i32 {
    let remaining: Readable<f64> = source_f64(60.0);
    let pill: Readable<str> = source_str(\"Ready\");
    let out = sync(mutate_ctx(), remaining, pill);
    let probe = mutate_ctx();
    let after: f64 = probe.get<f64>(remaining);
    return (out + after) as i32;
}
",
        ),
    ]);
    let refusals = out
        .iter()
        .filter(|d| d.contains("does not implement") && d.contains("origin is untracked"))
        .count();
    assert_eq!(
        refusals, 2,
        "both interface-typed parameters refuse the widening: {out:?}"
    );
}

#[test]
fn a_mutation_lambda_writes_through_its_captured_sources() {
    // the b_start shape: a lambda captures the CONCRETE sources; the
    // body's boxed passes re-bind through the captures' carried
    // origins
    let out = run_graph(&[
        ("kit", REACTOR_KIT),
        (
            "app",
            "\
import { MutationCtx, source_f64, source_bool, mutate_ctx } from \"kit\";
offer function main() -> i32 {
    let remaining = source_f64(60.0);
    let running = source_bool(false);
    let f = function (ctx: MutationCtx) {
        ctx.set<bool>(running, true);
        ctx.set<f64>(remaining, 5.0);
    };
    f(mutate_ctx());
    let probe = mutate_ctx();
    let r: f64 = probe.get<f64>(remaining);
    let b: bool = probe.get<bool>(running);
    return r as i32 + b as i32;
}
",
        ),
    ]);
    assert_eq!(out, 6, "the captures' writes landed (5.0 + true)");
}

#[test]
fn an_untracked_box_refuses_the_cross_interface_pass() {
    // the origin law's edge: a box whose concrete origin is untracked
    // (a fn RETURN — no binding pins a row) proves nothing; the pass
    // refuses at compile time instead of recording a fill the
    // dispatch can never find
    let out = compile_expect_err(&[
        ("kit", REACTOR_KIT),
        (
            "app",
            "\
import { MutationCtx, Readable, source_f64, mutate_ctx } from \"kit\";
function fresh() -> Readable<f64> { return source_f64(1.0); }
offer function main() -> i32 {
    let ctx = mutate_ctx();
    ctx.set<f64>(fresh(), 2.0);
    return 0;
}
",
        ),
    ]);
    assert!(
        out.iter()
            .any(|d| d.contains("does not implement") && d.contains("origin is untracked")),
        "the untracked pass diagnoses: {out:?}"
    );
}

#[test]
fn the_write_face_refuses_a_read_only_source() {
    // the write-side law through the origin: StaticValue satisfies
    // Readable only — spelling it into a write slot diagnoses with the
    // missing member, never a silent dispatch
    let out = compile_expect_err(&[
        ("kit", REACTOR_KIT),
        (
            "app",
            "\
import { MutationCtx, Readable, static_value, mutate_ctx } from \"kit\";
offer function main() -> i32 {
    let lit: Readable<f64> = static_value(9.0);
    let ctx = mutate_ctx();
    ctx.set<f64>(lit, 1.0);
    return 0;
}
",
        ),
    ]);
    assert!(
        out.iter()
            .any(|d| d.contains("does not implement `Writable")),
        "the read-only source refuses the write slot: {out:?}"
    );
}

// the orphan-placement law is DEAD: `impl I for T` was the only thing
// placement could gate; the head clause lives on the type's own head
// (consumer_side_satisfaction_of_a_foreign_interface pins the once-orphan
// shape running).
