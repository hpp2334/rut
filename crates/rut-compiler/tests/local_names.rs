//! The package-name-table law's cross-package falsifiers, through the
//! public driver door: a dep's `Name` rows are re-minted into the
//! consumer's table at the crossing.

use std::collections::HashMap;

use rut_driver::{Bundle, Manifest, Pkg};
use rut_ir::types::TyKind;
use rut_ir::{IdentId, Name};

fn compile(pkgs: &[(&str, &str, &[&str])], root: &str) -> rut_compiler::GraphOutput {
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
        .expect("compile")
        .graph
}

const LIB: &str = "export struct P { public a: i32; public b: i32 }\nexport function mk() -> P { return P { a: 1, b: 2 }; }\n";
const APP: &str = "import { mk } from \"lib\";\nstruct Q { public b: str; public a: str }\noffer function main() -> i32 { let p = mk(); let q = Q { a: \"x\", b: \"y\" }; return p.a + p.b + q.a.len() + q.b.len(); }\n";

#[test]
fn a_dep_member_spelled_like_an_own_member_resolves_to_the_dep() {
    let g = compile(&[("lib", LIB, &[]), ("app", APP, &["lib"])], "app");
    assert!(g.diags.is_empty(), "{:?}", g.diags);
}

#[test]
fn program_names_are_stable_across_packages() {
    let g = compile(&[("lib", LIB, &[]), ("app", APP, &["lib"])], "app");
    assert!(g.diags.is_empty(), "{:?}", g.diags);
    let p = g.program.expect("program");
    let mut names: Vec<Name> = Vec::new();
    for row in &p.types.rows {
        names.push(row.name.clone());
        match &row.kind {
            TyKind::Struct { fields } => {
                names.extend(fields.iter().map(|f| f.name.clone()));
            }
            TyKind::Enum { members } => {
                names.extend(members.iter().map(|(n, _)| n.clone()));
            }
            TyKind::Param { name } => names.push(name.clone()),
            TyKind::IfaceObj { base, .. } => names.push(base.clone()),
            _ => {}
        }
    }
    for iface in &p.ifaces {
        names.push(iface.name.clone());
        names.push(iface.base.clone());
        names.extend(iface.methods.iter().map(|m| m.name.clone()));
    }
    let mut by_text: HashMap<&str, IdentId> = HashMap::new();
    for n in &names {
        match by_text.get(n.text.as_ref()) {
            Some(&id) => assert_eq!(id, n.id, "`{}` carries two ids in the program", n.text),
            None => {
                by_text.insert(&n.text, n.id);
            }
        }
    }
    assert!(
        p.types.id_of_name(rut_ir::sym::TUPLE).is_some(),
        "the well-known ids survive the re-mint"
    );
}
