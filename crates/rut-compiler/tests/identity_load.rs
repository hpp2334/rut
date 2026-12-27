//! Phase 2's package-key pins through the public compiler door: the
//! own-package name lives in the tree (whatever the key spells), one
//! name with two contents is the loud ambiguity, a unique package is
//! labelled by its name, and the root-module hint spells the bare name.

use rut_compiler::{Compiler, Manifest, ModuleSource, Spec, StagedPkg};

fn spec(name: &str, hash: u64) -> Spec {
    Spec::of(name, hash).expect("a package name")
}

fn staged(name: &str, hash: u64, root: &str, children: &[(&str, &str)]) -> StagedPkg {
    let mut files = Vec::with_capacity(1 + children.len());
    files.push(ModuleSource::root(root.to_string()));
    files.extend(children.iter().map(|(file, text)| ModuleSource {
        text: text.to_string(),
        module_path: file.to_string(),
    }));
    StagedPkg {
        spec: spec(name, hash),
        files,
        manifest: Manifest::lib(name, &[]),
        declared_by: None,
        engine_builtin: false,
    }
}

const ROOT: &str = "\n\nimport * as sub from \"@/sub\";\nexport function helper() -> i64 { return 4; }\n\noffer function main() -> i64 { return sub::use_helper(); }\n";
const CHILD: &str = "import { helper } from \"@\";\n\nexport function use_helper() -> i64 { return helper() + 1; }\n";

#[test]
fn a_child_back_edge_onto_the_root_refuses_g7() {
    // D24: the root is on the DFS path, so a child's `"@"` import is
    // the back edge onto `index.rut` — the old "own name binds by key"
    // fixture is now the root cycle's pin. The G7 sentence is the
    // compile's one diagnostic, at the child's own file.
    let app = spec("app", 7);
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged("app", 7, ROOT, &[("sub.rut", CHILD)]));
    let out = compiler.compile(&app).graph;
    assert_eq!(
        out.diags.len(),
        1,
        "exactly one G7 diagnostic: {:?}",
        out.diags
    );
    assert_eq!(
        out.diags[0].msg,
        "cyclic import: `index.rut` is already being resolved"
    );
    assert_eq!(out.diags[0].file.as_deref(), Some("app/sub"));
    assert!(out.program.is_none(), "the root cycle links nothing");
}

#[test]
fn two_contents_of_one_name_are_the_loud_ambiguity() {
    let util_a = staged(
        "util",
        1,
        "export function half() -> i64 { return 1; }\n",
        &[],
    );
    let util_b = staged(
        "util",
        2,
        "export function half() -> i64 { return 2; }\n",
        &[],
    );
    let app = spec("app", 0);
    let mut compiler = Compiler::new();
    compiler.add_pkg(util_a);
    compiler.add_pkg(util_b);
    let mut consumer = staged(
        "app",
        0,
        "import { half } from \"util\";\n\noffer function main() -> i64 { return half(); }\n",
        &[],
    );
    consumer.manifest = Manifest::lib("app", &["util"]);
    compiler.add_pkg(consumer);
    let out = compiler.compile(&app).graph;
    assert!(out.program.is_none());
    let joined = out
        .diags
        .iter()
        .map(|d| d.msg.clone())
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
        "export function half() -> i64 { return 1; }\n",
        &[],
    );
    let mut compiler = Compiler::new();
    let mut consumer = staged(
        "app",
        7,
        "import { nope } from \"util\";\n\noffer function main() -> i64 { return 0; }\n",
        &[],
    );
    consumer.manifest = Manifest::lib("app", &["util"]);
    compiler.add_pkg(util);
    compiler.add_pkg(consumer);
    let out = compiler.compile(&app).graph;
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
    let root = "\n\nimport * as sub from \"@/sub\";\nexport function helper() -> i64 { return 4; }\n\noffer function main() -> i64 { return sub::go(); }\n";
    let child = "export function go() -> i64 { return helper(); }\n";
    let mut compiler = Compiler::new();
    compiler.add_pkg(staged("app", 7, root, &[("sub.rut", child)]));
    let out = compiler.compile(&app).graph;
    assert!(
        out.program.is_none(),
        "the bare name misses: {:?}",
        out.diags
    );
    assert!(
        out.diags
            .iter()
            .any(|d| d.msg.contains("import it: `import { helper } from")),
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
