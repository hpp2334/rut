//! The package-name-table law's cross-package falsifiers, through the
//! public compiler door: each package owns its table, the crossing
//! re-mints every `Name`, and the linked program emits cleanly.

use rut_compiler::{Compiler, Manifest, ModuleSource, Spec, StagedPkg};

fn spec(name: &str, hash: u64) -> Spec {
    Spec::of(name, hash).expect("a package name")
}

fn staged(name: &str, hash: u64, src: &str, deps: &[&str]) -> StagedPkg {
    StagedPkg {
        spec: spec(name, hash),
        files: vec![ModuleSource::root(src.to_string())],
        manifest: Manifest::lib(name, deps),
        declared_by: None,
        engine_builtin: false,
    }
}

fn compile(pkgs: &[(&str, &str, &[&str])], root: &str) -> rut_compiler::Compilation {
    let mut compiler = Compiler::new();
    for (name, src, deps) in pkgs {
        compiler.add_pkg(staged(name, 0, src, deps));
    }
    compiler.compile(&spec(root, 0))
}

const LIB: &str = "export struct P { public a: i32; public b: i32 }\nexport function mk() -> P { return P { a: 1, b: 2 }; }\n";
const APP: &str = "import { mk } from \"lib\";\nstruct Q { public b: str; public a: str }\noffer function main() -> i32 { let p = mk(); let q = Q { a: \"x\", b: \"y\" }; return p.a + p.b + q.a.len() + q.b.len(); }\n";

#[test]
fn a_dep_member_spelled_like_an_own_member_resolves_to_the_dep() {
    let out = compile(&[("lib", LIB, &[]), ("app", APP, &["lib"])], "app");
    assert!(out.diags().is_empty(), "{:?}", out.diags());
}

#[test]
fn program_names_are_stable_across_packages() {
    let out = compile(&[("lib", LIB, &[]), ("app", APP, &["lib"])], "app");
    assert!(out.diags().is_empty(), "{:?}", out.diags());
    let emitted = out.emit_wasm().expect("the cross-package program emits");
    assert_eq!(emitted.offers.len(), 1);
    assert_eq!(emitted.offers[0].name, "main");
    assert!(out.root_ast_json().is_some());
}
