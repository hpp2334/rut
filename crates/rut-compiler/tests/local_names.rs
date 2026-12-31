//! The package-name-table law's cross-package falsifiers, through the
//! public compiler door: each package owns its table, the crossing
//! re-mints every `Name`, and the linked program emits cleanly.

mod common;
use common::TestPkg;
use rut_compiler::Spec;

fn spec(name: &str, hash: u64) -> Spec {
    Spec::new(name, hash)
}

fn staged(name: &str, hash: u64, src: &str, deps: &[&str]) -> TestPkg {
    TestPkg::new(name, hash, src).with_deps(deps)
}

fn compile(pkgs: &[(&str, &str, &[&str])], root: &str) -> rut_compiler::Compilation {
    let packages: Vec<TestPkg> = pkgs
        .iter()
        .map(|(name, src, deps)| staged(name, 0, src, deps))
        .collect();
    common::compile(&packages, &spec(root, 0))
}

const LIB: &str = "export struct P { public a: int32; public b: int32 }\nexport function mk() -> P { return P { a: 1, b: 2 }; }\n";
const APP: &str = "import { mk } from \"lib\";\nstruct Q { public b: string; public a: string }\noffer function main() -> int32 { let p = mk(); let q = Q { a: \"x\", b: \"y\" }; return p.a + p.b + q.a.length() + q.b.length(); }\n";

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
}
