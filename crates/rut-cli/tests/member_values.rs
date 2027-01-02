//! The member-value law, phase 1 (local types): every inherent member of
//! a type is a function value at `T::m` — the receiver is its first
//! parameter, never captured. The value form is a 0-capture closure over
//! the same instantiation the direct call mints.

mod common;

/// The consumer world: ink mounted for the logger, the app package's own
/// source. A `mod` child rides the same manifest (the file-form module).
fn bundle(src: &str) -> rut_driver::Bundle {
    bundle_with(src, &[])
}

fn bundle_with(src: &str, children: &[(&str, &str)]) -> rut_driver::Bundle {
    let mut program = rut_driver::Bundle::builder();
    program = common::mount_bundle(program, &common::ink_bundle());
    let mut map = std::collections::BTreeMap::new();
    for (name, text) in children {
        map.insert(
            name.to_string(),
            rut_driver::bundle::ModuleText {
                text: text.to_string(),
                module_path: format!("{name}/index.rut"),
            },
        );
    }
    program = program.pkg(
        rut_driver::Pkg::builder("app", src)
            .children(map)
            .manifest(rut_driver::Manifest::lib("app", &["ink"]))
            .build(),
    );
    program.root("app").build()
}

/// A used struct / used enum live in a mounted package (`libx`), so the
/// head resolves as `foreign_types` — the arm phase 1 gates out.
fn bundle_dep(app_src: &str) -> rut_driver::Bundle {
    let mut program = rut_driver::Bundle::builder();
    program = common::mount_bundle(program, &common::ink_bundle());
    program = program.pkg(
        rut_driver::Pkg::builder(
            "libx",
            "export struct Bar { n: int32;\n\
             \x20   public function of(n: int32) -> Self { return Self { n: n }; }\n\
             \x20   public function g(self, x: int32) -> int32 { return self.n + x; }\n\
             }\n\
             export enum E { A, B }\n\
             export struct Cell<T> { v: T;\n\
             \x20   public function of(v: T) -> Self { return Self { v: v }; }\n\
             \x20   public function get(self) -> T { return self.v; }\n\
             \x20   public function put(self, x: T) -> T { self.v = x; return self.v; }\n\
             }\n\
             export interface Shape { function area(self) -> int32; }\n\
             export struct Circle implement Shape { r: int32;\n\
             \x20   public function of(r: int32) -> Self { return Self { r: r }; }\n\
             \x20   public function area(self) -> int32 { return self.r * self.r; }\n\
             }\n\
             export struct Holder<T> { v: T;\n\
             \x20   public function of(v: T) -> Self { return Self { v: v }; }\n\
             \x20   public function show(self, s: Shape) -> int32 { return s.area(); }\n\
             }\n\
             export function id<T>(x: T) -> T { return x; }\n\
             export function add1(x: int32) -> int32 { return x + 1; }\n",
        )
        .manifest(rut_driver::Manifest::lib("libx", &[]))
        .build(),
    );
    program = program.pkg(
        rut_driver::Pkg::builder("app", app_src)
            .manifest(rut_driver::Manifest::lib("app", &["ink", "libx"]))
            .build(),
    );
    program.root("app").build()
}

fn diags_dep(src: &str) -> Vec<String> {
    let program = bundle_dep(src);
    match rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
    {
        Ok(c) => c.diags().iter().map(|d| d.message.clone()).collect(),
        Err(e) => vec![e.message],
    }
}

fn run_bundle(program: rut_driver::Bundle) -> Vec<String> {
    common::run_program_main(
        program,
        rut_host::ProviderPolicy::new(),
        8_000_000,
        Some(16 * 1024 * 1024),
    )
    .unwrap_or_else(|(k, m)| panic!("member value case trapped: {} — {m}", k.name()))
    .0
}

fn run(src: &str) -> Vec<String> {
    run_bundle(bundle(src))
}

fn run_dep(src: &str) -> Vec<String> {
    run_bundle(bundle_dep(src))
}

fn run_with(src: &str, children: &[(&str, &str)]) -> Vec<String> {
    run_bundle(bundle_with(src, children))
}

fn diags(src: &str) -> Vec<String> {
    let program = bundle(src);
    match rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
    {
        Ok(c) => c.diags().iter().map(|d| d.message.clone()).collect(),
        Err(e) => vec![e.message],
    }
}

fn diags_with(src: &str, children: &[(&str, &str)]) -> Vec<String> {
    let program = bundle_with(src, children);
    match rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
    {
        Ok(c) => c.diags().iter().map(|d| d.message.clone()).collect(),
        Err(e) => vec![e.message],
    }
}

#[test]
fn a_member_value_is_the_unbound_member() {
    let lines = run(r#"
import { Logger } from "ink";

struct Tally { n: int32;
    public function of(n: int32) -> Self { return Self { n: n }; }
    public function plus(self, k: int32) -> int32 { return self.n + k; }
}

offer function main() {
    let log = Logger::new("t");
    let b = Tally::of(1);
    let f: function(Tally, int32) -> int32 = Tally::plus;   // the member value
    let v = f(b, 2); log.info(f"{v}");
}
"#);
    assert_eq!(lines, vec!["3"], "{lines:?}");
}

/// The acceptance surface's own spelling: `let y = Bar::g; y(b, "ab")`
/// runs the member's body with `b` as the receiver.
#[test]
fn a_member_value_takes_the_receiver_as_its_first_parameter() {
    let lines = run(r#"
import { Logger } from "ink";

struct Bar { n: int32;
    public function mk(n: int32) -> Self { return Self { n: n }; }
    public function g(self, x: string) -> int32 { return self.n + x.length(); }
}

offer function main() {
    let log = Logger::new("t");
    let b = Bar::mk(1);
    let y = Bar::g;
    let v = y(b, "ab"); log.info(f"{v}");
}
"#);
    assert_eq!(lines, vec!["3"], "{lines:?}");
}

/// A struct method (no `self`) has a value too — the law has no
/// static/instance split at the value position.
#[test]
fn a_struct_method_value_has_no_receiver_slot() {
    let lines = run(r#"
import { Logger } from "ink";

struct Tally { n: int32;
    public function of(n: int32) -> Self { return Self { n: n }; }
    public function plus(self, k: int32) -> int32 { return self.n + k; }
}

offer function main() {
    let log = Logger::new("t");
    let mk = Tally::of;
    let b = mk(4);
    let f: function(Tally, int32) -> int32 = Tally::plus;
    let v = f(b, 2); log.info(f"{v}");
}
"#);
    assert_eq!(lines, vec!["6"], "{lines:?}");
}

#[test]
fn the_three_spellings_are_one_application() {
    let lines = run(r#"
import { Logger } from "ink";

struct Tally { n: int32;
    public function of(n: int32) -> Self { return Self { n: n }; }
    public function bump(self) -> int32 { self.n = self.n + 1; return self.n; }
}

function via_value(t: Tally) -> int32 {
    let f = Tally::bump;          // the value form
    return f(t);
}

offer function main() {
    let log = Logger::new("t");
    let a = Tally::of(0);
    let b = Tally::of(0);
    let c = Tally::of(0);
    let x = via_value(a);         // the value form
    let y = Tally::bump(b);       // the direct form
    let z = (Tally::bump)(c);     // the same AST as the line above
    // the receiver is shared, never copied: all three moved their own `Tally`
    let n2 = a.n; let n3 = b.n; let n4 = c.n; log.info(f"{x} {y} {z} {n2} {n3} {n4}");
}
"#);
    assert_eq!(lines, vec!["1 1 1 1 1 1"], "{lines:?}");
}

#[test]
fn a_struct_member_is_a_value_too() {
    let lines = run(r#"
import { Logger } from "ink";

struct Pair { public a: int32; public b: int32;
    public function sum(self) -> int32 { return self.a + self.b; }
    public function zero() -> int32 { return 0; }
}

offer function main() {
    let log = Logger::new("t");
    let f = Pair::sum;
    let g = Pair::zero;
    let p = Pair { a: 2, b: 3 };
    let v = f(p); let v2 = g(); log.info(f"{v} {v2}");
}
"#);
    assert_eq!(lines, vec!["5 0"], "{lines:?}");
}

/// Cell values share: the value form moves the caller's object exactly
/// like `b.bump()` would — nothing copies.
#[test]
fn the_value_form_shares_the_receiver_cell() {
    let lines = run(r#"
import { Logger } from "ink";

struct Counter { n: int32;
    public function of(n: int32) -> Self { return Self { n: n }; }
    public function bump(self) -> int32 { self.n += 1; return self.n; }
}

offer function main() {
    let log = Logger::new("t");
    let b = Counter::of(0);
    let y = Counter::bump;
    let a = y(b);
    let n2 = b.n; log.info(f"{a} {n2}");
}
"#);
    assert_eq!(lines, vec!["1 1"], "{lines:?}");
}

/// `Box::get` in a value position takes the struct arguments from the
/// expected `fn` type's first parameter (the receiver slot).
#[test]
fn the_expected_fn_type_names_the_struct_arguments() {
    let lines = run(r#"
import { Logger } from "ink";

struct Box<T> { v: T;
    public function make(v: T) -> Self { return Self { v: v }; }
    public function get(self) -> T { return self.v; }
}

offer function main() {
    let log = Logger::new("t");
    let f: function(Box<int32>) -> int32 = Box::get;
    let b = Box::<int32>::make(9);
    let v2 = f(b); log.info(f"{v2}");
}
"#);
    assert_eq!(lines, vec!["9"], "{lines:?}");
}

#[test]
fn a_generic_member_value_needs_the_turbofish() {
    let ds = diags(
        r#"
struct Bar { n: int32;
    public function of(n: int32) -> Self { return Self { n: n }; }
    public function put<T>(self, v: T) -> int32 { return 1; }
}

offer function main() {
    let f = Bar::put;
    let _ = f;
}
"#,
    );
    assert!(
        ds.iter()
            .any(|d| d == "`Bar::put` is generic — spell the type arguments (`Bar::put::<..>`)"),
        "{ds:?}"
    );

    let lines = run(r#"
import { Logger } from "ink";

struct Bar { n: int32;
    public function of(n: int32) -> Self { return Self { n: n }; }
    public function put<T>(self, v: T) -> int32 { self.n = self.n + 1; return self.n; }
}

offer function main() {
    let log = Logger::new("t");
    let b = Bar::of(0);
    let f = Bar::put::<int32>;
    let x = f(b, 7);
    log.info(f"{x}");
}
"#);
    assert_eq!(lines, vec!["1"], "{lines:?}");
}

#[test]
fn generic_function_values_work_across_import_spellings() {
    let root = r#"
import { Logger } from "ink";
import { id } from "@/m";
import * as m from "@/m";

offer function main() {
    let log = Logger::new("t");
    let f = id::<int32>;
    let g = m::id::<int32>;
    let same = f == g;
    let a = f(4);
    let b = g(5);
    let bx = m::Box::<int32>::of(9);
    let getv = m::Box::<int32>::get;
    let v = getv(bx);
    let putf = m::Box::<int32>::put::<string>;
    let w = putf(bx, "hi");
    log.info(f"{a} {b} {v} {w} {same}");
}
"#;
    let child = r#"
export function id<T>(x: T) -> T { return x; }

export struct Box<T> { v: T;
    public function of(v: T) -> Self { return Self { v: v }; }
    public function get(self) -> T { return self.v; }
    public function put<U>(self, x: U) -> T { let _ = x; return self.v; }
}
"#;
    let out = run_with(root, &[("m", child)]);
    assert_eq!(out, vec!["4 5 9 9 true"], "{out:?}");
}

#[test]
fn generic_function_values_work_through_dependency_imports_and_namespace() {
    let lines = run_dep(
        r#"
import { Logger } from "ink";
import { id } from "libx";
import * as lx from "libx";

offer function main() {
    let log = Logger::new("t");
    let named = id::<int32>;
    let ns = lx::id::<int32>;
    let a = named(4);
    let b = ns(5);
    let add1 = lx::add1;
    let c = add1(6);
    let same = named == lx::id::<int32>;
    log.info(f"{a} {b} {c} {same}");
}
"#,
    );
    assert_eq!(lines, vec!["4 5 7 true"], "{lines:?}");
}

#[test]
fn a_bare_generic_struct_diagnoses_with_the_spelling() {
    let ds = diags(
        r#"
struct Box<T> { v: T;
    public function make(v: T) -> Self { return Self { v: v }; }
}

offer function main() {
    let f: function(int32) -> int32 = Box::make;
}
"#,
    );
    assert!(
        ds.iter()
            .any(|d| d
                == "cannot infer the type arguments for `Box` — spell them (`Box::<..>::make`)"),
        "{ds:?}"
    );
}

#[test]
fn an_async_member_has_a_value() {
    let ds = diags(
        r#"
struct A { n: int32;
    public function of() -> Self { return Self { n: 1 }; }
    public async function go(self) -> int32 { return self.n; }
}

offer function main() {
    let f = A::go;
}
"#,
    );
    assert!(ds.is_empty(), "{ds:?}");
}

/// Law 4 — the head is available exactly where the call lane's is: a
/// type of another module names its qualified spelling (the call lane's
/// bind-it diagnostic), never a value minted through the bare name.
#[test]
fn a_cross_module_head_names_its_module() {
    let root_src = r#"

offer function main() {
    let f = C::g;
    let _ = f;
}
"#;
    let child = r#"
struct C { n: int32;
    public function of(n: int32) -> Self { return Self { n: n }; }
    public function g(self) -> int32 { return self.n; }
}
"#;
    let ds = diags_with(root_src, &[("a", child)]);
    assert!(
        ds.iter()
            .any(|d| d.contains("`C` is declared in `a/index.rut`")
                && d.contains("import it: `import { C } from \"@/a\"")),
        "{ds:?}"
    );
}

/// The member dial's allow side: a non-`pub` member in the declaring
/// module is visible to its own module — the value form mints.
#[test]
fn a_same_module_private_member_is_a_value() {
    let lines = run(r#"
import { Logger } from "ink";

struct C { n: int32;
    public function of(n: int32) -> Self { return Self { n: n }; }
    function secret(self) -> int32 { return self.n; }
}

offer function main() {
    let log = Logger::new("t");
    let b = C::of(2);
    let f = C::secret;
    let v = f(b); log.info(f"{v}");
}
"#);
    assert_eq!(lines, vec!["2"], "{lines:?}");
}

/// The head's spelled struct args are the struct's binders, by arity —
/// the call lane's own text. A non-generic head refuses spelled args.
#[test]
fn a_head_with_too_many_struct_args_is_refused() {
    let ds = diags(
        r#"
struct Box<T> { v: T;
    public function make(v: T) -> Self { return Self { v: v }; }
}

struct Pair { public a: int32;
    public function make() -> Self { return Self { a: 0 }; }
}

offer function main() {
    let f = Box::<int32, string>::make;
    let _ = f;
    let g = Pair::<int32>::make;
    let _ = g;
}
"#,
    );
    assert!(
        ds.iter()
            .any(|d| d == "`Box::<..>` takes 1 type argument(s), 2 given"),
        "{ds:?}"
    );
    assert!(
        ds.iter()
            .any(|d| d == "`Pair::<..>` takes 0 type argument(s), 1 given"),
        "{ds:?}"
    );
}

/// An enum declares no generics — a spelled enum head is refused, as on
/// the call lane.
#[test]
fn an_enum_head_with_generics_is_refused() {
    let ds = diags(
        r#"
enum Color { Red, Blue }

offer function main() {
    let f = Color::<int32>::red;
    let _ = f;
}
"#,
    );
    assert!(
        ds.iter()
            .any(|d| d == "generic type paths (`Color::<..>::red`) are not supported in this build"),
        "{ds:?}"
    );
}

/// A used (packed) struct's member is a value and a direct call too: the
/// exporter's fn binds directly for a plain struct, and the receiver
/// folds into argument 1 (the one-signature law — `params[0]` IS the
/// receiver).
#[test]
fn a_used_struct_member_is_a_value_and_a_direct_call() {
    let lines = run_dep(
        r#"
import { Logger } from "ink";
import { Bar } from "libx";

offer function main() {
    let log = Logger::new("t");
    let b = Bar::of(1);
    let f = Bar::g;
    let x = f(b, 2);
    let c = Bar::of(10);
    let y = Bar::g(c, 5);
    log.info(f"{x} {y}");
}
"#,
    );
    assert_eq!(lines, vec!["3 15"], "{lines:?}");
}

/// A used (packed) generic struct's member value and direct call ride the
/// mirror instantiation; the receiver is argument 1, exactly as local.
#[test]
fn a_used_generic_struct_member_is_a_value_and_a_direct_call() {
    let lines = run_dep(
        r#"
import { Logger } from "ink";
import { Cell } from "libx";

offer function main() {
    let log = Logger::new("t");
    let c = Cell::<int32>::of(4);
    let f: function(Cell<int32>) -> int32 = Cell::get;
    let x = f(c);
    let d = Cell::<int32>::of(1);
    let y = Cell::<int32>::put(d, 7);
    let v = d.get(); log.info(f"{x} {y} {v}");
}
"#,
    );
    assert_eq!(lines, vec!["4 7 7"], "{lines:?}");
}

/// A used generic struct's member whose parameter is interface-typed: the
/// three spellings must share one mirror instantiation (the origins a
/// mirror request carries must match the receiver lane's empty list).
#[test]
fn the_three_spellings_agree_on_a_used_structs_interface_param() {
    let lines = run_dep(
        r#"
import { Logger } from "ink";
import { Circle, Holder } from "libx";

offer function main() {
    let log = Logger::new("t");

    let h1 = Holder::<int32>::of(0);
    let c1 = Circle::of(4);
    let a = Holder::<int32>::show(h1, c1);    // direct

    let h2 = Holder::<int32>::of(0);
    let c2 = Circle::of(4);
    let b = h2.show(c2);                  // receiver

    let h3 = Holder::<int32>::of(0);
    let c3 = Circle::of(4);
    let f = Holder::<int32>::show;            // value
    let d = f(h3, c3);

    log.info(f"{a} {b} {d}");
}
"#,
    );
    assert_eq!(lines, vec!["16 16 16"], "{lines:?}");
}

/// The `.`-read hint answers a used struct's methods too (the foreign rows
/// are the only place the used struct's method names live).
#[test]
fn a_used_struct_method_read_names_the_value_spelling() {
    let ds = diags_dep(
        r#"
import { Holder } from "libx";

offer function main() {
    let h = Holder::<int32>::of(0);
    let y = h.show;
    let _ = y;
}
"#,
    );
    assert!(
        ds.iter().any(|d| d
            == "`Holder<int32>` has no field `show` — a method is a value at `Holder::<int32>::show`, or call it (`x.show(..)`)"),
        "{ds:?}"
    );
}

/// A used enum's variant miss is the member lane's miss, named per kind.
#[test]
fn a_used_enum_miss_is_diagnosed() {
    let ds = diags_dep(
        r#"
import { E } from "libx";

offer function main() {
    let v = E::Nope;
    let _ = v;
}
"#,
    );
    assert!(
        ds.iter().any(|d| d == "no member `Nope` on enum `E`"),
        "{ds:?}"
    );
}

/// The qualified member lane: `m::Bar::g` is the value, `m::Bar::g(b, s)`
/// the same application as the bare two-segment spellings.
#[test]
fn a_qualified_module_member_is_a_value_and_a_call() {
    let root = r#"
import { Logger } from "ink";
import * as m from "@/m";


offer function main() {
    let log = Logger::new("t");
    let b = m::Bar::of(1);
    let f = m::Bar::g;
    let x = f(b, 2);
    let c = m::Bar::of(5);
    let y = m::Bar::g(c, 3);
    log.info(f"{x} {y}");
}
"#;
    let child = r#"
export struct Bar { n: int32;
    public function of(n: int32) -> Self { return Self { n: n }; }
    public function g(self, x: int32) -> int32 { return self.n + x; }
}
"#;
    let out = run_with(root, &[("m", child)]);
    assert_eq!(out, vec!["3 8"], "{out:?}");
}

/// The direct form prices its arguments exactly like the receiver form:
/// arity first, then each argument at its parameter's type.
#[test]
fn a_direct_call_checks_arity_and_argument_types() {
    let ds = diags(
        r#"
struct Bar { n: int32;
    public function of(n: int32) -> Self { return Self { n: n }; }
    public function g(self, x: int32) -> int32 { return self.n + x; }
}

offer function main() {
    let b = Bar::of(1);
    let x = Bar::g(b);
    let y = Bar::g(b, "s");
    let _ = x;
    let _ = y;
}
"#,
    );
    assert!(
        ds.iter().any(|d| d == "call arity: 1 args for 2 params"),
        "{ds:?}"
    );
    assert!(
        ds.iter()
            .any(|d| d == "argument 2 is `string`, `int32` expected"),
        "{ds:?}"
    );
}

/// The law's bare generic member call names the one spelling that fixes
/// it; the spelled form runs.
#[test]
fn a_generic_member_call_names_the_spelling() {
    let ds = diags(
        r#"
struct Bar { n: int32;
    public function of(n: int32) -> Self { return Self { n: n }; }
    public function put<T>(self, v: T) -> int32 { self.n = self.n + 1; return self.n; }
}

offer function main() {
    let b = Bar::of(0);
    let x = Bar::put(b, 1);
    let _ = x;
}
"#,
    );
    assert!(
        ds.iter()
            .any(|d| d == "`Bar::put` is generic — spell the type arguments (`Bar::put::<..>`)"),
        "{ds:?}"
    );

    let lines = run(r#"
import { Logger } from "ink";

struct Bar { n: int32;
    public function of(n: int32) -> Self { return Self { n: n }; }
    public function put<T>(self, v: T) -> int32 { self.n = self.n + 1; return self.n; }
}

offer function main() {
    let log = Logger::new("t");
    let b = Bar::of(0);
    let x = Bar::put::<int32>(b, 7);
    let n2 = b.n; log.info(f"{x} {n2}");
}
"#);
    assert_eq!(lines, vec!["1 1"], "{lines:?}");
}

/// A self-less member still has no receiver spelling: only the type
/// spelling applies it.
#[test]
fn a_self_less_member_through_a_receiver_still_refuses() {
    let ds = diags(
        r#"
struct Bar { n: int32;
    public function mk(n: int32) -> Self { return Self { n: n }; }
}

offer function main() {
    let b = Bar::mk(1);
    let y = b.mk(2);
    let _ = y;
}
"#,
    );
    assert!(
        ds.iter().any(|d| {
            d
            == "`mk` takes no `self` — call it as `Bar::mk`, or spell `self` as its first parameter"
        }),
        "{ds:?}"
    );
}

/// A method read through `.` is a field miss with the law's hint.
#[test]
fn a_method_read_names_the_value_spelling() {
    let ds = diags(
        r#"
struct Bar { n: int32;
    public function of(n: int32) -> Self { return Self { n: n }; }
    public function g(self, x: int32) -> int32 { return self.n + x; }
}

offer function main() {
    let b = Bar::of(1);
    let y = b.g;
    let _ = y;
}
"#,
    );
    assert!(
        ds.iter().any(|d| d
            == "`Bar` has no field `g` — a method is a value at `Bar::g`, or call it (`x.g(..)`)"),
        "{ds:?}"
    );
}

#[test]
fn a_builtin_head_names_the_builtin_type() {
    let ds = diags(
        r#"
offer function main() {
    let f = string::len;
}
"#,
    );
    assert_eq!(
        ds,
        vec!["no member `len` on the builtin type `string`"],
        "{ds:?}"
    );
}

#[test]
fn an_interface_head_has_signatures_not_values() {
    let ds = diags(
        r#"
interface Shape {
    function area(self) -> int32;
}

offer function main() {
    let f = Shape::area;
}
"#,
    );
    assert!(
        ds.iter().any(|d| d
            == "`Shape` is an interface — its members are signatures; call one on a value (`x.area(..)`)"),
        "{ds:?}"
    );
}

/// The unknown-name join is `::` — the path the author actually wrote.
#[test]
fn an_unresolved_qualified_path_joins_with_colons() {
    let ds = diags(
        r#"
offer function main() {
    let f = Nope::thing;
}
"#,
    );
    assert!(
        ds.iter().any(|d| d == "unknown name `Nope::thing`"),
        "{ds:?}"
    );
}

/// The function-type pin: the outer grouping parens and elided
/// parameter types bind under the expected `fn` type.
#[test]
fn the_outer_grouping_parens_and_elided_params_bind() {
    let lines = run(r#"
import { Logger } from "ink";

struct Tally { n: int32;
    public function of(n: int32) -> Self { return Self { n: n }; }
    public function plus(self, k: int32) -> int32 { return self.n + k; }
}

offer function main() {
    let log = Logger::new("t");
    let f: (function (Tally, int32) -> uint64) = function (t, n) -> uint64 { return t.plus(n) as uint64; };
    let b = Tally::of(1);
    let v = f(b, 2); log.info(f"{v}");
}
"#);
    assert_eq!(lines, vec!["3"], "{lines:?}");
}
