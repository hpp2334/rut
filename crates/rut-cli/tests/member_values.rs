//! The member-value law, phase 1 (local types): every inherent member of
//! a type is a function value at `T::m` — the receiver is its first
//! parameter, never captured. The value form is a 0-capture closure over
//! the same instantiation the direct call mints.

use rut_vm::interp::{HostRegistry, Limits, Vm};
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The consumer world: ink mounted for the logger, the app package's own
/// source. A `mod` child rides the same manifest (the file-form module).
fn bundle(src: &str) -> rut_driver::Bundle {
    bundle_with(src, &[])
}

fn bundle_with(src: &str, children: &[(&str, &str)]) -> rut_driver::Bundle {
    let mut program = rut_driver::Bundle::builder();
    let ink = rut_native::dir_pkgs(&root().join("rut/ink")).expect("mount ink");
    for p in ink.pkgs() {
        program = program.pkg(p.clone());
    }
    let mut map = std::collections::BTreeMap::new();
    for (name, text) in children {
        map.insert(
            name.to_string(),
            rut_compiler::ModuleSource {
                text: text.to_string(),
                file: format!("{name}/index.rut"),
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
    let ink = rut_native::dir_pkgs(&root().join("rut/ink")).expect("mount ink");
    for p in ink.pkgs() {
        program = program.pkg(p.clone());
    }
    program = program.pkg(
        rut_driver::Pkg::builder(
            "libx",
            "export struct Bar { n: i32;\n\
             \x20   public function of(n: i32) -> Self { return Self { n: n }; }\n\
             \x20   public function g(self, x: i32) -> i32 { return self.n + x; }\n\
             }\n\
             export enum E { A, B }\n\
             export struct Cell<T> { v: T;\n\
             \x20   public function of(v: T) -> Self { return Self { v: v }; }\n\
             \x20   public function get(self) -> T { return self.v; }\n\
             \x20   public function put(self, x: T) -> T { self.v = x; return self.v; }\n\
             }\n\
             export interface Shape { function area(self) -> i32; }\n\
             export struct Circle implement Shape { r: i32;\n\
             \x20   public function of(r: i32) -> Self { return Self { r: r }; }\n\
             \x20   public function area(self) -> i32 { return self.r * self.r; }\n\
             }\n\
             export struct Holder<T> { v: T;\n\
             \x20   public function of(v: T) -> Self { return Self { v: v }; }\n\
             \x20   public function show(self, s: Shape) -> i32 { return s.area(); }\n\
             }\n",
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
        Ok(c) => c.graph.diags.iter().map(|d| d.msg.clone()).collect(),
        Err(e) => vec![e.msg],
    }
}

fn setup_bundle(program: rut_driver::Bundle) -> (Vm, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
    let ctx = program.host_pkg_ctx();
    let compiled = rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
        .expect("the module composes");
    assert!(
        compiled.graph.diags.is_empty(),
        "diags:\n{}",
        compiled
            .graph
            .diags
            .iter()
            .map(|d| d.msg.clone())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let prog = compiled.graph.program.expect("linked program");
    let lines = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let sink = lines.clone();
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(
        &ctx,
        rut_std::ink::pkg(move |m| sink.borrow_mut().push(m.to_string())),
    );
    hosts.verify_against(&ctx.flatten());
    let limits = Limits {
        fuel: Some(8_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
    };
    let vm = Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(limits)
        .hosts(hosts)
        .build()
        .expect("vm");
    (vm, lines)
}

fn setup(src: &str) -> (Vm, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
    setup_bundle(bundle(src))
}

fn setup_dep(src: &str) -> (Vm, std::rc::Rc<std::cell::RefCell<Vec<String>>>) {
    setup_bundle(bundle_dep(src))
}

fn run(src: &str) -> Vec<String> {
    let (mut vm, lines) = setup(src);
    vm.call::<_, ()>("main", ()).expect("main");
    let out = lines.borrow().clone();
    out
}

fn run_dep(src: &str) -> Vec<String> {
    let (mut vm, lines) = setup_dep(src);
    vm.call::<_, ()>("main", ()).expect("main");
    let out = lines.borrow().clone();
    out
}

fn run_with(src: &str, children: &[(&str, &str)]) -> Vec<String> {
    let (mut vm, lines) = setup_bundle(bundle_with(src, children));
    vm.call::<_, ()>("main", ()).expect("main");
    let out = lines.borrow().clone();
    out
}

fn diags(src: &str) -> Vec<String> {
    let program = bundle(src);
    match rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
    {
        Ok(c) => c.graph.diags.iter().map(|d| d.msg.clone()).collect(),
        Err(e) => vec![e.msg],
    }
}

fn diags_with(src: &str, children: &[(&str, &str)]) -> Vec<String> {
    let program = bundle_with(src, children);
    match rut_driver::Session::builder()
        .bundle(program)
        .build()
        .compile()
    {
        Ok(c) => c.graph.diags.iter().map(|d| d.msg.clone()).collect(),
        Err(e) => vec![e.msg],
    }
}

#[test]
fn a_member_value_is_the_unbound_member() {
    let lines = run(r#"
import { Logger } from "ink";

struct Tally { n: i32;
    public function of(n: i32) -> Self { return Self { n: n }; }
    public function plus(self, k: i32) -> i32 { return self.n + k; }
}

offer function main() {
    let log = Logger::new("t");
    let b = Tally::of(1);
    let f: function(Tally, i32) -> i32 = Tally::plus;   // the member value
    log.info(f"{f(b, 2)}");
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

struct Bar { n: i32;
    public function mk(n: i32) -> Self { return Self { n: n }; }
    public function g(self, x: str) -> i32 { return self.n + x.len(); }
}

offer function main() {
    let log = Logger::new("t");
    let b = Bar::mk(1);
    let y = Bar::g;
    log.info(f"{y(b, "ab")}");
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

struct Tally { n: i32;
    public function of(n: i32) -> Self { return Self { n: n }; }
    public function plus(self, k: i32) -> i32 { return self.n + k; }
}

offer function main() {
    let log = Logger::new("t");
    let mk = Tally::of;
    let b = mk(4);
    let f: function(Tally, i32) -> i32 = Tally::plus;
    log.info(f"{f(b, 2)}");
}
"#);
    assert_eq!(lines, vec!["6"], "{lines:?}");
}

#[test]
fn the_three_spellings_are_one_application() {
    let lines = run(r#"
import { Logger } from "ink";

struct Tally { n: i32;
    public function of(n: i32) -> Self { return Self { n: n }; }
    public function bump(self) -> i32 { self.n = self.n + 1; return self.n; }
}

function via_value(t: Tally) -> i32 {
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
    log.info(f"{x} {y} {z} {a.n} {b.n} {c.n}");
}
"#);
    assert_eq!(lines, vec!["1 1 1 1 1 1"], "{lines:?}");
}

#[test]
fn a_struct_member_is_a_value_too() {
    let lines = run(r#"
import { Logger } from "ink";

struct Pair { public a: i32; public b: i32;
    public function sum(self) -> i32 { return self.a + self.b; }
    public function zero() -> i32 { return 0; }
}

offer function main() {
    let log = Logger::new("t");
    let f = Pair::sum;
    let g = Pair::zero;
    let p = Pair { a: 2, b: 3 };
    log.info(f"{f(p)} {g()}");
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

struct Counter { n: i32;
    public function of(n: i32) -> Self { return Self { n: n }; }
    public function bump(self) -> i32 { self.n += 1; return self.n; }
}

offer function main() {
    let log = Logger::new("t");
    let b = Counter::of(0);
    let y = Counter::bump;
    let a = y(b);
    log.info(f"{a} {b.n}");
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
    let f: function(Box<i32>) -> i32 = Box::get;
    let b = Box<i32>::make(9);
    log.info(f"{f(b)}");
}
"#);
    assert_eq!(lines, vec!["9"], "{lines:?}");
}

#[test]
fn a_generic_member_value_names_the_call_form() {
    // the value grammar cannot spell `Bar::put<i32>`, so the fix is the
    // call spelling — the one that parses
    let ds = diags(
        r#"
struct Bar { n: i32;
    public function of(n: i32) -> Self { return Self { n: n }; }
    public function put<T>(self, v: T) -> i32 { return 1; }
}

offer function main() {
    let f = Bar::put;
    let _ = f;
}
"#,
    );
    assert!(
        ds.iter().any(|d| d
            == "`Bar::put` is generic — a generic member has no value; call it with its type arguments (`Bar::put<T>(..)`)"),
        "{ds:?}"
    );
}

#[test]
fn a_bare_generic_struct_diagnoses_with_the_spelling() {
    let ds = diags(
        r#"
struct Box<T> { v: T;
    public function make(v: T) -> Self { return Self { v: v }; }
}

offer function main() {
    let f: function(i32) -> i32 = Box::make;
}
"#,
    );
    assert!(
        ds.iter().any(
            |d| d == "cannot infer the type arguments for `Box` — spell them (`Box<..>::make`)"
        ),
        "{ds:?}"
    );
}

#[test]
fn an_async_member_has_no_value() {
    let ds = diags(
        r#"
struct A { n: i32;
    public function of() -> Self { return Self { n: 1 }; }
    public async function go(self) -> i32 { return self.n; }
}

offer function main() {
    let f = A::go;
}
"#,
    );
    assert!(
        ds.iter()
            .any(|d| d == "`A::go` is async — async methods have no value in this build"),
        "{ds:?}"
    );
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
struct C { n: i32;
    public function of(n: i32) -> Self { return Self { n: n }; }
    public function g(self) -> i32 { return self.n; }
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

struct C { n: i32;
    public function of(n: i32) -> Self { return Self { n: n }; }
    function secret(self) -> i32 { return self.n; }
}

offer function main() {
    let log = Logger::new("t");
    let b = C::of(2);
    let f = C::secret;
    log.info(f"{f(b)}");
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

struct Pair { public a: i32;
    public function make() -> Self { return Self { a: 0 }; }
}

offer function main() {
    let f = Box<i32, str>::make;
    let _ = f;
    let g = Pair<i32>::make;
    let _ = g;
}
"#,
    );
    assert!(
        ds.iter()
            .any(|d| d == "`Box`<..> takes 1 type argument(s), 2 given"),
        "{ds:?}"
    );
    assert!(
        ds.iter()
            .any(|d| d == "`Pair`<..> takes 0 type argument(s), 1 given"),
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
    let f = Color<i32>::red;
    let _ = f;
}
"#,
    );
    assert!(
        ds.iter()
            .any(|d| d == "generic type paths (`Color<..>::red`) are not supported in this build"),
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
    let c = Cell<i32>::of(4);
    let f: function(Cell<i32>) -> i32 = Cell::get;
    let x = f(c);
    let d = Cell<i32>::of(1);
    let y = Cell<i32>::put(d, 7);
    log.info(f"{x} {y} {d.get()}");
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

    let h1 = Holder<i32>::of(0);
    let c1 = Circle::of(4);
    let a = Holder<i32>::show(h1, c1);    // direct

    let h2 = Holder<i32>::of(0);
    let c2 = Circle::of(4);
    let b = h2.show(c2);                  // receiver

    let h3 = Holder<i32>::of(0);
    let c3 = Circle::of(4);
    let f = Holder<i32>::show;            // value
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
    let h = Holder<i32>::of(0);
    let y = h.show;
    let _ = y;
}
"#,
    );
    assert!(
        ds.iter().any(|d| d
            == "`Holder<i32>` has no field `show` — a method is a value at `Holder<i32>::show`, or call it (`x.show(..)`)"),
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
export struct Bar { n: i32;
    public function of(n: i32) -> Self { return Self { n: n }; }
    public function g(self, x: i32) -> i32 { return self.n + x; }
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
struct Bar { n: i32;
    public function of(n: i32) -> Self { return Self { n: n }; }
    public function g(self, x: i32) -> i32 { return self.n + x; }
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
            .any(|d| d == "argument 2 is `str`, `i32` expected"),
        "{ds:?}"
    );
}

/// The law's bare generic member call names the one spelling that fixes
/// it; the spelled form runs.
#[test]
fn a_generic_member_call_names_the_spelling() {
    let ds = diags(
        r#"
struct Bar { n: i32;
    public function of(n: i32) -> Self { return Self { n: n }; }
    public function put<T>(self, v: T) -> i32 { self.n = self.n + 1; return self.n; }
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
            .any(|d| d == "`Bar::put` is generic — spell the type arguments (`Bar::put<..>`)"),
        "{ds:?}"
    );

    let lines = run(r#"
import { Logger } from "ink";

struct Bar { n: i32;
    public function of(n: i32) -> Self { return Self { n: n }; }
    public function put<T>(self, v: T) -> i32 { self.n = self.n + 1; return self.n; }
}

offer function main() {
    let log = Logger::new("t");
    let b = Bar::of(0);
    let x = Bar::put<i32>(b, 7);
    log.info(f"{x} {b.n}");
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
struct Bar { n: i32;
    public function mk(n: i32) -> Self { return Self { n: n }; }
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
struct Bar { n: i32;
    public function of(n: i32) -> Self { return Self { n: n }; }
    public function g(self, x: i32) -> i32 { return self.n + x; }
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
    let f = str::len;
}
"#,
    );
    assert_eq!(
        ds,
        vec!["no member `len` on the builtin type `str`"],
        "{ds:?}"
    );
}

#[test]
fn an_interface_head_has_signatures_not_values() {
    let ds = diags(
        r#"
interface Shape {
    function area(self) -> i32;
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

struct Tally { n: i32;
    public function of(n: i32) -> Self { return Self { n: n }; }
    public function plus(self, k: i32) -> i32 { return self.n + k; }
}

offer function main() {
    let log = Logger::new("t");
    let f: (function (Tally, i32) -> u64) = function (t, n) -> u64 { return t.plus(n) as u64; };
    let b = Tally::of(1);
    log.info(f"{f(b, 2)}");
}
"#);
    assert_eq!(lines, vec!["3"], "{lines:?}");
}
