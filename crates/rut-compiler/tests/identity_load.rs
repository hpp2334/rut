//! Phase 2's package-key pins through the public compiler door: the
//! own-package name lives in the tree (whatever the key spells), one
//! name with two contents is the loud ambiguity, a unique package is
//! labelled by its name, and the root-module hint spells the bare name.

mod common;
use common::TestPkg;
use rut_compiler::Spec;

fn spec(name: &str, hash: u64) -> Spec {
    Spec::new(name, hash)
}

fn staged(name: &str, hash: u64, root: &str, children: &[(&str, &str)]) -> TestPkg {
    let mut pkg = TestPkg::new(name, hash, root);
    for (file, text) in children {
        pkg = pkg.with_file(file, text);
    }
    pkg
}

const ROOT: &str = "\n\nimport * as sub from \"@/sub\";\nexport function helper() -> int64 { return 4; }\n\noffer function main() -> int64 { return sub::use_helper(); }\n";
const CHILD: &str = "import { helper } from \"@\";\n\nexport function use_helper() -> int64 { return helper() + 1; }\n";

#[test]
fn a_child_back_edge_onto_the_root_refuses_g7() {
    // D24: the root is on the DFS path, so a child's `"@"` import is
    // the back edge onto `index.rut` — the old "own name binds by key"
    // fixture is now the root cycle's pin. The G7 sentence is the
    // compile's one diagnostic, at the child's own file.
    let app = spec("app", 7);
    let pkgs = vec![staged("app", 7, ROOT, &[("sub.rut", CHILD)])];
    let out = common::compile(&pkgs, &app);
    assert_eq!(
        out.diags().len(),
        1,
        "exactly one G7 diagnostic: {:?}",
        out.diags()
    );
    assert_eq!(
        out.diags()[0].message,
        "cyclic import: `index.rut` is already being resolved"
    );
    assert_eq!(out.diags()[0].file.as_str(), "app/sub");
    assert!(out.emit_wasm().is_err(), "the root cycle links nothing");
}

#[test]
fn two_contents_of_one_name_are_the_loud_ambiguity() {
    let util_a = staged(
        "util",
        1,
        "export function half() -> int64 { return 1; }\n",
        &[],
    );
    let util_b = staged(
        "util",
        2,
        "export function half() -> int64 { return 2; }\n",
        &[],
    );
    let app = spec("app", 0);
    let mut consumer = staged(
        "app",
        0,
        "import { half } from \"util\";\n\noffer function main() -> int64 { return half(); }\n",
        &[],
    );
    consumer = consumer.with_deps(&["util"]);
    let pkgs = vec![util_a, util_b, consumer];
    let out = common::compile(&pkgs, &app);
    assert!(out.emit_wasm().is_err());
    let joined = out
        .diags()
        .iter()
        .map(|d| d.message.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        joined.contains("2 identities of that name are loaded"),
        "{joined}"
    );
    assert!(joined.contains("util@0000000000000001"), "{joined}");
    assert!(joined.contains("util@0000000000000002"), "{joined}");
}

#[test]
fn a_unique_package_is_labelled_by_its_name() {
    let app = spec("app", 7);
    let util = staged(
        "util",
        3,
        "export function half() -> int64 { return 1; }\n",
        &[],
    );
    let mut consumer = staged(
        "app",
        7,
        "import { nope } from \"util\";\n\noffer function main() -> int64 { return 0; }\n",
        &[],
    );
    consumer = consumer.with_deps(&["util"]);
    let pkgs = vec![util, consumer];
    let out = common::compile(&pkgs, &app);
    assert!(out.emit_wasm().is_err());
    let diag = out
        .diags()
        .iter()
        .find(|d| d.message.contains("`nope`"))
        .unwrap_or_else(|| panic!("the missing leaf is diagnosed: {:?}", out.diags()));
    assert_eq!(diag.file.as_str(), "app", "the NAME, never the key");
    assert!(
        out.diags()
            .iter()
            .all(|d| d.file.as_str() != "app@0000000000000007"),
        "no diag spells the key: {:?}",
        out.diags()
    );
}

#[test]
fn the_root_module_hint_spells_the_bare_name() {
    let app = spec("app", 7);
    let root = "\n\nimport * as sub from \"@/sub\";\nexport function helper() -> int64 { return 4; }\n\noffer function main() -> int64 { return sub::go(); }\n";
    let child = "export function go() -> int64 { return helper(); }\n";
    let pkgs = vec![staged("app", 7, root, &[("sub.rut", child)])];
    let out = common::compile(&pkgs, &app);
    assert!(
        out.emit_wasm().is_err(),
        "the bare name misses: {:?}",
        out.diags()
    );
    assert!(
        out.diags()
            .iter()
            .any(|d| d.message.contains("import it: `import { helper } from")),
        "the root-module hint spells the bare name: {:?}",
        out.diags().iter().map(|d| &d.message).collect::<Vec<_>>()
    );
    assert!(
        out.diags()
            .iter()
            .all(|d| !d.message.contains("app@0000000000000007")),
        "the hint never spells the package key: {:?}",
        out.diags().iter().map(|d| &d.message).collect::<Vec<_>>()
    );
}
