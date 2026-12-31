//! The package-name-table law's cross-package falsifiers, driven through
//! the public driver and run on the VM.
//!
//! A consumer struct implementing a dep-declared interface is already
//! exercised by `cross_traits::consumer_satisfies_a_foreign_interface_on_its_own_type`,
//! so it is cited here and skipped.

mod common;
use common as rut_vm;
use std::rc::Rc;

use rut_driver::{Bundle, Manifest, Pkg};

fn compile(pkgs: &[(&str, &str, &[&str])], root: &str) -> common::GraphOutput {
    let mut b = Bundle::builder().root(root);
    for (name, src, deps) in pkgs {
        b = b.pkg(
            Pkg::builder(name, src)
                .manifest(Manifest::lib(name, deps))
                .build(),
        );
    }
    rut_driver::Session::builder()
        .bundle(b.build())
        .build()
        .compile()
        .map(common::GraphOutput::from_compiled)
        .expect("compile")
}

fn vm(p: common::TestProgram, fuel: u64) -> rut_vm::interp::Vm {
    rut_vm::interp::Vm::builder()
        .program(Rc::new(p))
        .limits(rut_vm::interp::Limits {
            fuel: Some(fuel),
            heap_limit_bytes: Some(8 * 1024 * 1024),
        })
        .hosts(rut_vm::interp::HostRegistry::new())
        .build()
        .expect("vm")
}

#[test]
fn a_dep_template_reads_a_member_of_the_consumers_struct() {
    let lib = "export function first<T>(x: T) -> int32 { return x.value; }\n";
    let app = r#"import { first } from "lib";
struct C { public value: int32 }
offer function main() -> int32 { return first::<C>(C { value: 7 }); }
"#;
    let g = compile(&[("lib", lib, &[]), ("app", app, &["lib"])], "app");
    assert!(g.diags.is_empty(), "{:?}", g.diags);
    let p = g.program.expect("program");
    assert_eq!(vm(p, 1_000_000).call::<_, i32>("main", ()).unwrap(), 7);
}

const LIB: &str = "export struct P { public a: int32; public b: int32 }\nexport function mk() -> P { return P { a: 1, b: 2 }; }\n";
const APP: &str = "import { mk } from \"lib\";\nstruct Q { public b: string; public a: string }\noffer function main() -> int32 { let p = mk(); let q = Q { a: \"x\", b: \"y\" }; return p.a + p.b + q.a.length() + q.b.length(); }\n";

#[test]
fn same_spelled_members_on_both_sides_run() {
    let g = compile(&[("lib", LIB, &[]), ("app", APP, &["lib"])], "app");
    assert!(g.diags.is_empty(), "{:?}", g.diags);
    let p = g.program.expect("program");
    assert_eq!(vm(p, 1_000_000).call::<_, i32>("main", ()).unwrap(), 5);
}
