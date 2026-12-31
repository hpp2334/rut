//! Phase 5 one-body pins: an interface parameter is an ordinary parameter
//! value and a private function with one compiles once (and a dead one is
//! still checked).

mod common;
use common as rut_vm;
use std::rc::Rc;

use rut_driver::{Bundle, Manifest, Pkg};

fn compile(src: &str) -> common::GraphOutput {
    let pkg = Pkg::builder("app", src)
        .manifest(Manifest::lib("app", &[]))
        .build();
    rut_driver::Session::builder()
        .bundle(Bundle::builder().pkg(pkg).root("app").build())
        .build()
        .compile()
        .map(common::GraphOutput::from_compiled)
        .expect("compile")
}

fn diags(g: &common::GraphOutput) -> Vec<String> {
    g.diags.iter().map(|d| d.message.clone()).collect()
}

const BASE: &str = r#"
interface Show { function show(self) -> int32; }
struct A implement Show {
    public v: int32;
    public function show(self) -> int32 { return self.v; }
}
"#;

#[test]
fn a_private_function_with_an_interface_parameter_compiles_once() {
    let src = format!(
        "{BASE}function helper(x: Show) -> int32 {{ return x.show(); }}\noffer function main() -> int32 {{ let a = A {{ v: 5 }}; return helper(a); }}\n"
    );
    let g = compile(&src);
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    let mut vm = rut_vm::interp::Vm::builder()
        .program(Rc::new(p))
        .limits(rut_vm::interp::Limits {
            fuel: Some(1_000_000),
            heap_limit_bytes: Some(4 * 1024 * 1024),
        })
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .unwrap();
    assert_eq!(vm.call::<_, i32>("main", ()).unwrap(), 5);
}

#[test]
fn a_callee_with_an_interface_parameter_keeps_its_indirect_calls() {
    let src = format!(
        "{BASE}function helper(x: Show) -> int32 {{ return x.show(); }}\noffer function main() -> int32 {{ let a = A {{ v: 9 }}; return helper(a) + helper(A {{ v: 2 }}); }}\n"
    );
    let g = compile(&src);
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    let mut vm = rut_vm::interp::Vm::builder()
        .program(Rc::new(p))
        .limits(rut_vm::interp::Limits {
            fuel: Some(1_000_000),
            heap_limit_bytes: Some(4 * 1024 * 1024),
        })
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .unwrap();
    assert_eq!(vm.call::<_, i32>("main", ()).unwrap(), 11);
}

#[test]
fn a_dead_private_function_with_an_interface_parameter_is_still_checked() {
    let src = format!(
        "{BASE}function dead(x: Show) -> int32 {{ return x.nope(); }}\noffer function main() -> int32 {{ return 0; }}\n"
    );
    let g = compile(&src);
    assert!(
        g.diags.iter().any(|d| d.message.contains("nope")),
        "the dead private body is checked: {:?}",
        diags(&g)
    );
}
