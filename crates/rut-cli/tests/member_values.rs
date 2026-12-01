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
    program =
        program.pkg(rut_native::tree_pkg("calc_host").expect("the toolchain tree's rut/calc_host"));
    let mut map = std::collections::BTreeMap::new();
    for (name, text) in children {
        map.insert(
            name.to_string(),
            rut_driver::ModSource {
                path: name.to_string(),
                vis: rut_ast::Vis::Self_,
                text: text.to_string(),
                file: format!("{name}/mod.rut"),
            },
        );
    }
    program = program.pkg(
        rut_driver::Pkg::builder("app", src, rut_driver::Mode::Impl)
            .children(map)
            .manifest(rut_driver::Manifest::lib("app", &["ink"]))
            .build(),
    );
    program.build()
}

/// A used class / used enum live in a mounted package (`libx`), so the
/// head resolves as `extern_types` — the arm phase 1 gates out.
fn bundle_dep(app_src: &str) -> rut_driver::Bundle {
    let mut program = rut_driver::Bundle::builder();
    let ink = rut_native::dir_pkgs(&root().join("rut/ink")).expect("mount ink");
    for p in ink.pkgs() {
        program = program.pkg(p.clone());
    }
    program =
        program.pkg(rut_native::tree_pkg("calc_host").expect("the toolchain tree's rut/calc_host"));
    program = program.pkg(
        rut_driver::Pkg::builder(
            "libx",
            "pub class Bar { n: i32; }\n\
             impl Bar {\n\
             \x20   pub fn of(n: i32) -> Self { return Self { n: n }; }\n\
             \x20   pub fn g(self, x: i32) -> i32 { return self.n + x; }\n\
             }\n\
             pub enum E { A, B }\n\
             pub class Cell<T> { v: T; }\n\
             impl<T> Cell<T> {\n\
             \x20   pub fn of(v: T) -> Self { return Self { v: v }; }\n\
             \x20   pub fn get(self) -> T { return self.v; }\n\
             \x20   pub fn put(self, x: T) -> T { self.v = x; return self.v; }\n\
             }\n\
             pub interface Shape { fn area(self) -> i32; }\n\
             pub class Circle { r: i32; }\n\
             impl Circle {\n\
             \x20   pub fn of(r: i32) -> Self { return Self { r: r }; }\n\
             \x20   pub fn area(self) -> i32 { return self.r * self.r; }\n\
             }\n\
             pub class Holder<T> { v: T; }\n\
             impl<T> Holder<T> {\n\
             \x20   pub fn of(v: T) -> Self { return Self { v: v }; }\n\
             \x20   pub fn show(self, s: Shape) -> i32 { return s.area(); }\n\
             }\n",
            rut_driver::Mode::Impl,
        )
        .manifest(rut_driver::Manifest::lib("libx", &[]))
        .build(),
    );
    program = program.pkg(
        rut_driver::Pkg::builder("app", app_src, rut_driver::Mode::Impl)
            .manifest(rut_driver::Manifest::lib("app", &["ink", "libx"]))
            .build(),
    );
    program.build()
}

fn diags_dep(src: &str) -> Vec<String> {
    let program = bundle_dep(src);
    match rut_driver::Session::builder()
        .bundle(program)
        .entrypoint("app")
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
        .entrypoint("app")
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
    let flat = rut_core::link::flatten(prog);
    rut_vm::verify::verify(&flat).expect("verify");
    let lines = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
    let sink = lines.clone();
    let mut hosts = HostRegistry::new();
    hosts.install_host_pkg(
        &ctx,
        rut_std::logger::pkg(move |m| sink.borrow_mut().push(m.to_string())),
    );
    hosts.install_host_pkg(&ctx, rut_std::math::pkg());
    hosts.verify_against(&ctx.flatten());
    let limits = Limits {
        fuel: Some(8_000_000),
        heap_limit_bytes: Some(16 * 1024 * 1024),
        interrupt_every: 1024,
    };
    let vm = Vm::builder()
        .program(std::rc::Rc::new(flat))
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
        .entrypoint("app")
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
        .entrypoint("app")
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
use ink::{ Logger };

class Tally { n: i32; }

impl Tally {
    pub fn of(n: i32) -> Self { return Self { n: n }; }
    pub fn plus(self, k: i32) -> i32 { return self.n + k; }
}

entry fn main() {
    let log = Logger("t");
    let b = Tally::of(1);
    let f: fn(Tally, i32) -> i32 = Tally::plus;   // the member value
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
use ink::{ Logger };

class Bar { n: i32; }

impl Bar {
    pub fn mk(n: i32) -> Self { return Self { n: n }; }
    pub fn g(self, x: str) -> i32 { return self.n + x.len(); }
}

entry fn main() {
    let log = Logger("t");
    let b = Bar::mk(1);
    let y = Bar::g;
    log.info(f"{y(b, "ab")}");
}
"#);
    assert_eq!(lines, vec!["3"], "{lines:?}");
}

/// A class method (no `self`) has a value too — the law has no
/// static/instance split at the value position.
#[test]
fn a_class_method_value_has_no_receiver_slot() {
    let lines = run(r#"
use ink::{ Logger };

class Tally { n: i32; }

impl Tally {
    pub fn of(n: i32) -> Self { return Self { n: n }; }
    pub fn plus(self, k: i32) -> i32 { return self.n + k; }
}

entry fn main() {
    let log = Logger("t");
    let mk = Tally::of;
    let b = mk(4);
    let f: fn(Tally, i32) -> i32 = Tally::plus;
    log.info(f"{f(b, 2)}");
}
"#);
    assert_eq!(lines, vec!["6"], "{lines:?}");
}

#[test]
fn the_three_spellings_are_one_application() {
    let lines = run(r#"
use ink::{ Logger };

class Tally { n: i32; }

impl Tally {
    pub fn of(n: i32) -> Self { return Self { n: n }; }
    pub fn bump(self) -> i32 { self.n = self.n + 1; return self.n; }
}

fn via_value(t: Tally) -> i32 {
    let f = Tally::bump;          // the value form
    return f(t);
}

entry fn main() {
    let log = Logger("t");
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
use ink::{ Logger };

struct Pair { a: i32; b: i32 }

impl Pair {
    pub fn sum(self) -> i32 { return self.a + self.b; }
    pub fn zero() -> i32 { return 0; }
}

entry fn main() {
    let log = Logger("t");
    let f = Pair::sum;
    let g = Pair::zero;
    let p = Pair { a: 2, b: 3 };
    log.info(f"{f(p)} {g()}");
}
"#);
    assert_eq!(lines, vec!["5 0"], "{lines:?}");
}

/// An enum's inherent member is a value; the variant namespace keeps
/// precedence (`Color::Red` is the variant).
#[test]
fn an_enum_member_is_a_value_and_variants_still_win() {
    let lines = run(r#"
use ink::{ Logger };

enum Color { Red, Blue }

impl Color {
    pub fn score(self) -> i32 {
        if (self == Color::Red) { return 10; }
        return 20;
    }
}

entry fn main() {
    let log = Logger("t");
    let red = Color::Red;
    let f = Color::score;
    log.info(f"{f(red)} {f(Color::Blue)}");
}
"#);
    assert_eq!(lines, vec!["10 20"], "{lines:?}");
}

/// Cell values share: the value form moves the caller's object exactly
/// like `b.bump()` would — nothing copies.
#[test]
fn the_value_form_shares_the_receiver_cell() {
    let lines = run(r#"
use ink::{ Logger };

class Counter { n: i32; }

impl Counter {
    pub fn of(n: i32) -> Self { return Self { n: n }; }
    pub fn bump(self) -> i32 { self.n += 1; return self.n; }
}

entry fn main() {
    let log = Logger("t");
    let b = Counter::of(0);
    let y = Counter::bump;
    let a = y(b);
    log.info(f"{a} {b.n}");
}
"#);
    assert_eq!(lines, vec!["1 1"], "{lines:?}");
}

/// `Box::get` in a value position takes the class arguments from the
/// expected `fn` type's first parameter (the receiver slot).
#[test]
fn the_expected_fn_type_names_the_class_arguments() {
    let lines = run(r#"
use ink::{ Logger };

class Box<T> { v: T; }

impl<T> Box<T> {
    pub fn make(v: T) -> Self { return Self { v: v }; }
    pub fn get(self) -> T { return self.v; }
}

entry fn main() {
    let log = Logger("t");
    let f: fn(Box<i32>) -> i32 = Box::get;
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
class Bar { n: i32; }

impl Bar {
    pub fn of(n: i32) -> Self { return Self { n: n }; }
    pub fn put<T>(self, v: T) -> i32 { return 1; }
}

entry fn main() {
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
fn a_bare_generic_class_diagnoses_with_the_spelling() {
    let ds = diags(
        r#"
class Box<T> { v: T; }

impl<T> Box<T> {
    pub fn make(v: T) -> Self { return Self { v: v }; }
}

entry fn main() {
    let f: fn(i32) -> i32 = Box::make;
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
class A { n: i32; }

impl A {
    pub fn of() -> Self { return Self { n: 1 }; }
    pub async fn go(self) -> i32 { return self.n; }
}

entry fn main() {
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
mod a;

entry fn main() {
    let f = C::g;
    let _ = f;
}
"#;
    let child = r#"
class C { n: i32; }

impl C {
    pub fn of(n: i32) -> Self { return Self { n: n }; }
    pub fn g(self) -> i32 { return self.n; }
}
"#;
    let ds = diags_with(root_src, &[("a", child)]);
    assert!(
        ds.iter()
            .any(|d| d.contains("`C` is declared in module `a`")
                && d.contains("bind it with `use a::{ C }`")),
        "{ds:?}"
    );
}

/// The member dial's allow side: a non-`pub` member in the declaring
/// module is visible to its own module — the value form mints.
#[test]
fn a_same_module_private_member_is_a_value() {
    let lines = run(r#"
use ink::{ Logger };

class C { n: i32; }

impl C {
    pub fn of(n: i32) -> Self { return Self { n: n }; }
    fn secret(self) -> i32 { return self.n; }
}

entry fn main() {
    let log = Logger("t");
    let b = C::of(2);
    let f = C::secret;
    log.info(f"{f(b)}");
}
"#);
    assert_eq!(lines, vec!["2"], "{lines:?}");
}

/// The head's spelled class args are the class's binders, by arity —
/// the call lane's own text. A non-generic head refuses spelled args.
#[test]
fn a_head_with_too_many_class_args_is_refused() {
    let ds = diags(
        r#"
class Box<T> { v: T; }

impl<T> Box<T> {
    pub fn make(v: T) -> Self { return Self { v: v }; }
}

class Pair { a: i32; }

impl Pair {
    pub fn make() -> Self { return Self { a: 0 }; }
}

entry fn main() {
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

impl Color {
    pub fn red(self) -> bool { return self == Color::Red; }
}

entry fn main() {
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

/// A used (packed) class's member is a value and a direct call too: the
/// exporter's fn binds directly for a plain class, and `CallM` folds the
/// receiver into argument 1.
#[test]
fn a_used_class_member_is_a_value_and_a_direct_call() {
    let lines = run_dep(
        r#"
use ink::{ Logger };
use libx::{ Bar };

entry fn main() {
    let log = Logger("t");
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

/// A used (packed) generic class's member value and direct call ride the
/// mirror instantiation; the receiver is argument 1, exactly as local.
#[test]
fn a_used_generic_class_member_is_a_value_and_a_direct_call() {
    let lines = run_dep(
        r#"
use ink::{ Logger };
use libx::{ Cell };

entry fn main() {
    let log = Logger("t");
    let c = Cell<i32>::of(4);
    let f: fn(Cell<i32>) -> i32 = Cell::get;
    let x = f(c);
    let d = Cell<i32>::of(1);
    let y = Cell<i32>::put(d, 7);
    log.info(f"{x} {y} {d.get()}");
}
"#,
    );
    assert_eq!(lines, vec!["4 7 7"], "{lines:?}");
}

/// A used generic class's member whose parameter is interface-typed: the
/// three spellings must share one mirror instantiation (the origins a
/// mirror request carries must match the receiver lane's empty list).
#[test]
fn the_three_spellings_agree_on_a_used_classes_interface_param() {
    let lines = run_dep(
        r#"
use ink::{ Logger };
use libx::{ Circle, Holder };

entry fn main() {
    let log = Logger("t");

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

/// The `.`-read hint answers a used class's methods too (the extern rows
/// are the only place the used class's method names live).
#[test]
fn a_used_class_method_read_names_the_value_spelling() {
    let ds = diags_dep(
        r#"
use libx::{ Holder };

entry fn main() {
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
use libx::{ E };

entry fn main() {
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
use ink::{ Logger };

mod m;

entry fn main() {
    let log = Logger("t");
    let b = m::Bar::of(1);
    let f = m::Bar::g;
    let x = f(b, 2);
    let c = m::Bar::of(5);
    let y = m::Bar::g(c, 3);
    log.info(f"{x} {y}");
}
"#;
    let child = r#"
pub class Bar { n: i32; }

impl Bar {
    pub fn of(n: i32) -> Self { return Self { n: n }; }
    pub fn g(self, x: i32) -> i32 { return self.n + x; }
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
class Bar { n: i32; }

impl Bar {
    pub fn of(n: i32) -> Self { return Self { n: n }; }
    pub fn g(self, x: i32) -> i32 { return self.n + x; }
}

entry fn main() {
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
class Bar { n: i32; }

impl Bar {
    pub fn of(n: i32) -> Self { return Self { n: n }; }
    pub fn put<T>(self, v: T) -> i32 { self.n = self.n + 1; return self.n; }
}

entry fn main() {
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
use ink::{ Logger };

class Bar { n: i32; }

impl Bar {
    pub fn of(n: i32) -> Self { return Self { n: n }; }
    pub fn put<T>(self, v: T) -> i32 { self.n = self.n + 1; return self.n; }
}

entry fn main() {
    let log = Logger("t");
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
class Bar { n: i32; }

impl Bar {
    pub fn mk(n: i32) -> Self { return Self { n: n }; }
}

entry fn main() {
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
class Bar { n: i32; }

impl Bar {
    pub fn of(n: i32) -> Self { return Self { n: n }; }
    pub fn g(self, x: i32) -> i32 { return self.n + x; }
}

entry fn main() {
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
entry fn main() {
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
    fn area(self) -> i32;
}

entry fn main() {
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
entry fn main() {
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
use ink::{ Logger };

class Tally { n: i32; }

impl Tally {
    pub fn of(n: i32) -> Self { return Self { n: n }; }
    pub fn plus(self, k: i32) -> i32 { return self.n + k; }
}

entry fn main() {
    let log = Logger("t");
    let f: (fn (Tally, i32) -> u64) = fn (t, n) -> u64 { return t.plus(n) as u64; };
    let b = Tally::of(1);
    log.info(f"{f(b, 2)}");
}
"#);
    assert_eq!(lines, vec!["3"], "{lines:?}");
}
