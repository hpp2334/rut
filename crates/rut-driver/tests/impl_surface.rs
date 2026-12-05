//! The declared-conformance surface lane: a used type's crossable
//! declared impls ride the surface, a package-local conformance does not
//! cross, and the linked `type_impls` table is the runtime `is` truth.

use rut_ast::parser::Mode;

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

fn run(p: rut_core::binary::Program, entry: &str) -> i32 {
    let prog = rut_core::link::flatten(p);
    rut_vm::verify::verify(&prog).expect("verify");
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(rut_vm::interp::Limits::default())
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, i32>(entry, ()).expect("run")
}

const I: &str = "pub interface I { fn m(self) -> i32; }\n";

#[test]
fn used_type_impl_crosses_the_surface() {
    let dep = format!(
        "{I}pub struct C impl I {{\n  pub fn new() -> Self {{ return Self {{}}; }}\n  pub fn m(self) -> i32 {{ return 7; }}\n}}\n"
    );
    let out = world(
        "app",
        "use dep::{I, C};\nentry fn main() -> i32 { let c = C::new(); let i: I = c; return i.m(); }\n",
        &[("dep", &dep)],
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    assert_eq!(run(out.program.expect("program"), "main"), 7);
}

#[test]
fn package_local_impl_does_not_cross() {
    let dep = format!(
        "{I}pub struct D impl I {{\n  pub fn new() -> Self {{ return Self {{}}; }}\n  pub(pkg) fn m(self) -> i32 {{ return 7; }}\n}}\n"
    );
    let out = world(
        "app",
        "use dep::{I, D};\nentry fn main() -> i32 { let d = D::new(); let i: I = d; return i.m(); }\n",
        &[("dep", &dep)],
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("does not implement `I`")),
        "{:?}",
        out.diags
    );
}

#[test]
fn runtime_is_reads_the_declaration_not_the_fill() {
    // C names I and J; the boxing site fills J only. `is I` answers from
    // the linked declaration table, not from a missing I fill.
    let dep = format!(
        "{I}pub interface J {{ fn j(self) -> i32; }}\npub struct C impl I, J {{\n  pub fn new() -> Self {{ return Self {{}}; }}\n  pub fn m(self) -> i32 {{ return 1; }}\n  pub fn j(self) -> i32 {{ return 2; }}\n}}\n"
    );
    let out = world(
        "app",
        "use dep::{I, J, C};\nentry fn main() -> i32 { let c: J = C::new(); return if (c is I) { 1 } else { 0 }; }\n",
        &[("dep", &dep)],
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    assert_eq!(run(out.program.expect("program"), "main"), 1);
}

#[test]
fn is_on_a_used_type_defers_to_the_runtime_table() {
    let dep = format!(
        "{I}pub struct C impl I {{\n  pub fn new() -> Self {{ return Self {{}}; }}\n  pub fn m(self) -> i32 {{ return 7; }}\n}}\npub fn make() -> C {{ return C::new(); }}\n"
    );
    let out = world(
        "app",
        "use dep::{I, C, make};\nentry fn main() -> i32 { let c: C = make(); return if (c is I) { 1 } else { 0 }; }\n",
        &[("dep", &dep)],
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    assert_eq!(run(out.program.expect("program"), "main"), 1);
}

#[test]
fn unnamed_used_generic_impl_crosses_by_its_factory() {
    // The app never spells `Holder`, it only receives `Holder<i32>` from
    // the factory. The type's declaration (and its impl) must still cross
    // the surface; a carried admission with no fill is not a proof.
    let dep = format!(
        "{I}pub struct Holder<T> impl I {{\n  v: T;\n  pub fn new(v: T) -> Self {{ return Self {{ v: v }}; }}\n  pub fn m(self) -> i32 {{ return 7; }}\n}}\npub fn make() -> Holder<i32> {{ return Holder<i32>::new(1); }}\n"
    );
    let out = world(
        "app",
        "use dep::{I, make};\nentry fn main() -> i32 { let h = make(); let i: I = h; return i.m(); }\n",
        &[("dep", &dep)],
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    assert_eq!(run(out.program.expect("program"), "main"), 7);
}
