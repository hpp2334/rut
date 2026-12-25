//! The declared-conformance lane: a used type's crossable declared
//! impls ride the exports, and a package-local conformance does not
//! cross.

fn graph_of(c: Result<rut_driver::Compiled, rut_driver::RunError>) -> rut_compiler::GraphOutput {
    match c {
        Ok(c) => c.graph,
        Err(e) => rut_compiler::GraphOutput {
            diags: vec![rut_ast::lexer::diag::Diag::new(
                rut_ast::lexer::span::Span::new(0, 0),
                e.msg,
            )],
            program: None,
        },
    }
}

fn world(root: &str, src: &str, deps: &[(&str, &str)]) -> rut_compiler::GraphOutput {
    let names: Vec<&str> = deps.iter().map(|(n, _)| *n).collect();
    let mut program = rut_driver::BundleBuilder::module(root, src)
        .manifest(rut_driver::Manifest::lib(root, &names));
    for (name, dep_src) in deps {
        program = program.pkg(rut_driver::Pkg::builder(name, dep_src).build());
    }
    graph_of(
        rut_driver::Session::builder()
            .bundle(program.build())
            .build()
            .compile(),
    )
}

fn run(p: rut_ir::program::Program, offer: &str) -> i32 {
    let prog = p;
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(rut_vm::interp::Limits::default())
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, i32>(offer, ()).expect("run")
}

const I: &str = "export interface I { function m(self) -> i32; }\n";

#[test]
fn used_type_impl_rides_the_exports() {
    let dep = format!(
        "{I}export struct C implement I {{\n  public function new() -> Self {{ return Self {{}}; }}\n  public function m(self) -> i32 {{ return 7; }}\n}}\n"
    );
    let out = world(
        "app",
        "import { I, C } from \"dep\";\noffer function main() -> i32 { let c = C::new(); let i: I = c; return i.m(); }\n",
        &[("dep", &dep)],
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    assert_eq!(run(out.program.expect("program"), "main"), 7);
}

#[test]
fn package_local_impl_does_not_cross() {
    let dep = format!(
        "{I}export struct D implement I {{\n  public function new() -> Self {{ return Self {{}}; }}\n  public(pkg) function m(self) -> i32 {{ return 7; }}\n}}\n"
    );
    let out = world(
        "app",
        "import { I, D } from \"dep\";\noffer function main() -> i32 { let d = D::new(); let i: I = d; return i.m(); }\n",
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
fn unnamed_used_generic_impl_crosses_by_its_factory() {
    // The app never spells `Holder`, it only receives `Holder<i32>` from
    // the factory. The type's declaration (and its impl) must still ride
    // the exports; a carried admission with no fill is not a proof.
    let dep = format!(
        "{I}export struct Holder<T> implement I {{\n  v: T;\n  public function new(v: T) -> Self {{ return Self {{ v: v }}; }}\n  public function m(self) -> i32 {{ return 7; }}\n}}\nexport function make() -> Holder<i32> {{ return Holder<i32>::new(1); }}\n"
    );
    let out = world(
        "app",
        "import { I, make } from \"dep\";\noffer function main() -> i32 { let h = make(); let i: I = h; return i.m(); }\n",
        &[("dep", &dep)],
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    assert_eq!(run(out.program.expect("program"), "main"), 7);
}
