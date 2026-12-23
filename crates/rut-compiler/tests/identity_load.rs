//! Phase 2's package-key pins through the public compiler door: the
//! own-package name lives in the tree (whatever the key spells), one
//! name with two contents is the loud ambiguity, a unique package is
//! labelled by its name, and the root-module hint spells the bare name.

use rut_ast::Vis;
use rut_compiler::{Compiler, Manifest, ModuleSource, Spec, StagedPkg};

fn spec(name: &str, hash: u64) -> Spec {
    Spec::of(name, hash).expect("a package name")
}

fn staged(name: &str, hash: u64, root: &str, children: &[(&str, Vis, &str)]) -> StagedPkg {
    let mut files = Vec::with_capacity(1 + children.len());
    files.push(ModuleSource::root(root.to_string()));
    files.extend(children.iter().map(|(path, vis, text)| ModuleSource {
        path: path.to_string(),
        vis: *vis,
        text: text.to_string(),
        file: format!("{path}.rut"),
    }));
    StagedPkg {
        spec: spec(name, hash),
        files,
        manifest: Manifest::lib(name, &[]),
        declared_by: None,
        engine_builtin: false,
    }
}

const ROOT: &str = "mod sub;\n\npub fn helper() -> i64 { return 4; }\n\noffer fn main() -> i64 { return sub::use_helper(); }\n";
const CHILD: &str = "use app::{ helper };\n\npub fn use_helper() -> i64 { return helper() + 1; }\n";

#[test]
fn the_own_name_head_binds_whatever_the_key_spells() {
    let app = spec("app", 7);
    let mut compiler = Compiler::new();
    compiler.load(staged("app", 7, ROOT, &[("sub", Vis::Pkg, CHILD)]));
    compiler
        .check_program(&app)
        .expect("a child's own-package use resolves by bare name");
    let out = compiler.compile(&app);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    assert!(out.program.is_some(), "the package links");
}

#[test]
fn two_contents_of_one_name_are_the_loud_ambiguity() {
    let util_a = staged("util", 1, "pub fn half() -> i64 { return 1; }\n", &[]);
    let util_b = staged("util", 2, "pub fn half() -> i64 { return 2; }\n", &[]);
    let app = spec("app", 0);
    let mut compiler = Compiler::new();
    compiler.load(util_a);
    compiler.load(util_b);
    let mut consumer = staged(
        "app",
        0,
        "use util::{ half };\n\noffer fn main() -> i64 { return half(); }\n",
        &[],
    );
    consumer.manifest = Manifest::lib("app", &["util"]);
    compiler.load(consumer);
    let err = compiler
        .check_program(&app)
        .expect_err("two contents of one name cannot bind a bare head")
        .to_string();
    assert!(
        err.contains("2 identities of that name are loaded"),
        "{err}"
    );
    assert!(err.contains("util@0000000000000001"), "{err}");
    assert!(err.contains("util@0000000000000002"), "{err}");
}

#[test]
fn a_unique_package_is_labelled_by_its_name() {
    let app = spec("app", 7);
    let util = staged("util", 3, "pub fn half() -> i64 { return 1; }\n", &[]);
    let mut compiler = Compiler::new();
    let mut consumer = staged(
        "app",
        7,
        "use util::{ nope };\n\noffer fn main() -> i64 { return 0; }\n",
        &[],
    );
    consumer.manifest = Manifest::lib("app", &["util"]);
    compiler.load(util);
    compiler.load(consumer);
    let out = compiler.compile(&app);
    assert!(out.program.is_none());
    let diag = out
        .diags
        .iter()
        .find(|d| d.msg.contains("`nope`"))
        .unwrap_or_else(|| panic!("the missing leaf is diagnosed: {:?}", out.diags));
    assert_eq!(diag.file.as_deref(), Some("app"), "the NAME, never the key");
    assert!(
        out.diags
            .iter()
            .all(|d| d.file.as_deref() != Some("app@0000000000000007")),
        "no diag spells the key: {:?}",
        out.diags
    );
}

#[test]
fn the_root_module_hint_spells_the_bare_name() {
    let app = spec("app", 7);
    let root = "mod sub;\n\npub fn helper() -> i64 { return 4; }\n\noffer fn main() -> i64 { return sub::go(); }\n";
    let child = "pub fn go() -> i64 { return helper(); }\n";
    let mut compiler = Compiler::new();
    compiler.load(staged("app", 7, root, &[("sub", Vis::Pkg, child)]));
    let out = compiler.compile(&app);
    assert!(
        out.program.is_none(),
        "the bare name misses: {:?}",
        out.diags
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("`use app::{ helper }`")),
        "the root-module hint spells the bare name: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
    assert!(
        out.diags
            .iter()
            .all(|d| !d.msg.contains("app@0000000000000007")),
        "the hint never spells the package key: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
}
