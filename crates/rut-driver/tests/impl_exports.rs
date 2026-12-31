//! The declared-conformance lane: a used type's crossable declared
//! impls ride the exports, and a package-local conformance does not
//! cross.

mod common;
use common as rut_vm;
fn graph_of(c: Result<rut_driver::CompiledRun, rut_driver::RunError>) -> common::GraphOutput {
    match c {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

fn world(root: &str, src: &str, deps: &[(&str, &str)]) -> common::GraphOutput {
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

fn run(p: common::TestProgram, offer: &str) -> i32 {
    let prog = p;
    let mut vm = rut_vm::interp::Vm::builder()
        .program(std::rc::Rc::new(prog))
        .limits(rut_vm::interp::Limits::default())
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm");
    vm.call::<_, i32>(offer, ()).expect("run")
}

const I: &str = "export interface I { function m(self) -> int32; }\n";

#[test]
fn used_type_impl_rides_the_exports() {
    let dep = format!(
        "{I}export struct C implement I {{\n  public function new() -> Self {{ return Self {{}}; }}\n  public function m(self) -> int32 {{ return 7; }}\n}}\n"
    );
    let out = world(
        "app",
        "import { I, C } from \"dep\";\noffer function main() -> int32 { let c = C::new(); let i: I = c; return i.m(); }\n",
        &[("dep", &dep)],
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    assert_eq!(run(out.program.expect("program"), "main"), 7);
}

#[test]
fn package_local_impl_does_not_cross() {
    let dep = format!(
        "{I}export struct D implement I {{\n  public function new() -> Self {{ return Self {{}}; }}\n  public(pkg) function m(self) -> int32 {{ return 7; }}\n}}\n"
    );
    let out = world(
        "app",
        "import { I, D } from \"dep\";\noffer function main() -> int32 { let d = D::new(); let i: I = d; return i.m(); }\n",
        &[("dep", &dep)],
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.message.contains("does not implement `I`")),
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
        "{I}export struct Holder<T> implement I {{\n  v: T;\n  public function new(v: T) -> Self {{ return Self {{ v: v }}; }}\n  public function m(self) -> int32 {{ return 7; }}\n}}\nexport function make() -> Holder<int32> {{ return Holder::<int32>::new(1); }}\n"
    );
    let out = world(
        "app",
        "import { I, make } from \"dep\";\noffer function main() -> int32 { let h = make(); let i: I = h; return i.m(); }\n",
        &[("dep", &dep)],
    );
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    assert_eq!(run(out.program.expect("program"), "main"), 7);
}
