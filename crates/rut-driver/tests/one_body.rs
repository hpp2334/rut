//! Phase 5 one-body pins: an interface parameter is an ordinary parameter
//! value and a private function with one compiles once (and a dead one is
//! still checked).

use std::rc::Rc;

use rut_driver::{Bundle, Manifest, Pkg};

fn compile(src: &str) -> rut_compiler::GraphOutput {
    let pkg = Pkg::builder("app", src)
        .manifest(Manifest::lib("app", &[]))
        .build();
    rut_driver::Session::builder()
        .bundle(Bundle::builder().pkg(pkg).root("app").build())
        .build()
        .compile()
        .expect("compile")
        .graph
}

fn diags(g: &rut_compiler::GraphOutput) -> Vec<String> {
    g.diags.iter().map(|d| d.msg.clone()).collect()
}

const BASE: &str = r#"
interface Show { function show(self) -> i32; }
struct A implement Show {
    public v: i32;
    public function show(self) -> i32 { return self.v; }
}
"#;

#[test]
fn a_private_function_with_an_interface_parameter_compiles_once() {
    let src = format!(
        "{BASE}function helper(x: Show) -> i32 {{ return x.show(); }}\noffer function main() -> i32 {{ let a = A {{ v: 5 }}; return helper(a); }}\n"
    );
    let g = compile(&src);
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    assert_eq!(
        p.funcs
            .iter()
            .filter(|f| f.name.as_ref() == "helper")
            .count(),
        1,
        "one helper body"
    );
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
        "{BASE}function helper(x: Show) -> i32 {{ return x.show(); }}\noffer function main() -> i32 {{ let a = A {{ v: 9 }}; return helper(a) + helper(A {{ v: 2 }}); }}\n"
    );
    let g = compile(&src);
    assert!(g.diags.is_empty(), "{:?}", diags(&g));
    let p = g.program.unwrap();
    let helper = p
        .funcs
        .iter()
        .find(|f| f.name.as_ref() == "helper")
        .expect("helper body");
    assert!(
        helper.code.iter().any(|op| matches!(
            op,
            rut_ir::ops::Op::CallI { .. } | rut_ir::ops::Op::Call { .. }
        )),
        "the interface-typed call lowers through its dispatch/call op"
    );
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
        "{BASE}function dead(x: Show) -> i32 {{ return x.nope(); }}\noffer function main() -> i32 {{ return 0; }}\n"
    );
    let g = compile(&src);
    assert!(
        g.diags.iter().any(|d| d.msg.contains("nope")),
        "the dead private body is checked: {:?}",
        diags(&g)
    );
}
