//! Phase 2's mount-key pins through the public compiler door: the
//! own-package name lives in the tree (whatever the key spells), one
//! name with two contents is the loud ambiguity, a unique package is
//! labelled by its name, and the root-module hint spells the bare name.

use rut_ast::Vis;
use rut_compiler::{Compiler, Manifest, ModuleSource, Mounted, Spec};

fn spec(name: &str, hash: u64) -> Spec {
    Spec::of(name, hash).expect("a package name")
}

fn mounted(name: &str, hash: u64, root: &str, children: &[(&str, Vis, &str)]) -> Mounted {
    Mounted {
        spec: spec(name, hash),
        body: root.to_string(),
        mods: children
            .iter()
            .map(|(path, vis, text)| {
                (
                    path.to_string(),
                    ModuleSource {
                        path: path.to_string(),
                        vis: *vis,
                        text: text.to_string(),
                        file: format!("{path}.rut"),
                    },
                )
            })
            .collect(),
        manifest: Manifest::lib(name, &[]),
        mounted_by: None,
        engine_builtin: false,
    }
}

const ROOT: &str = "mod sub;\n\npub fn helper() -> i64 { return 4; }\n\noffer fn main() -> i64 { return sub::use_helper(); }\n";
const CHILD: &str = "use app::{ helper };\n\npub fn use_helper() -> i64 { return helper() + 1; }\n";

#[test]
fn the_own_name_head_binds_whatever_the_key_spells() {
    let app = spec("app", 7);
    let mut compiler = Compiler::new();
    compiler.mount(mounted("app", 7, ROOT, &[("sub", Vis::Pkg, CHILD)]));
    compiler
        .check_closure(&app)
        .expect("a child's own-package use resolves by bare name");
    let out = compiler.compile(&app);
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    assert!(out.program.is_some(), "the package links");
}

#[test]
fn two_contents_of_one_name_are_the_loud_ambiguity() {
    let util_a = mounted("util", 1, "pub fn half() -> i64 { return 1; }\n", &[]);
    let util_b = mounted("util", 2, "pub fn half() -> i64 { return 2; }\n", &[]);
    let app = spec("app", 0);
    let mut compiler = Compiler::new();
    compiler.mount(util_a);
    compiler.mount(util_b);
    let mut consumer = mounted(
        "app",
        0,
        "use util::{ half };\n\noffer fn main() -> i64 { return half(); }\n",
        &[],
    );
    consumer.manifest = Manifest::lib("app", &["util"]);
    compiler.mount(consumer);
    let err = compiler
        .check_closure(&app)
        .expect_err("two contents of one name cannot bind a bare head")
        .to_string();
    assert!(
        err.contains("2 identities of that name are mounted"),
        "{err}"
    );
    assert!(err.contains("util@0000000000000001"), "{err}");
    assert!(err.contains("util@0000000000000002"), "{err}");
}

#[test]
fn a_unique_package_is_labelled_by_its_name() {
    let app = spec("app", 7);
    let util = mounted("util", 3, "pub fn half() -> i64 { return 1; }\n", &[]);
    let mut compiler = Compiler::new();
    let mut consumer = mounted(
        "app",
        7,
        "use util::{ nope };\n\noffer fn main() -> i64 { return 0; }\n",
        &[],
    );
    consumer.manifest = Manifest::lib("app", &["util"]);
    compiler.mount(util);
    compiler.mount(consumer);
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
    compiler.mount(mounted("app", 7, root, &[("sub", Vis::Pkg, child)]));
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
        "the hint never spells the mount key: {:?}",
        out.diags.iter().map(|d| &d.msg).collect::<Vec<_>>()
    );
}
