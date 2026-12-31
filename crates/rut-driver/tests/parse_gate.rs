//! The parse gate: the program is collected once, gated first, then
//! compiled in topological order. A broken dependency reports its own
//! parse errors (never a consumer's false unknown import), every broken
//! package is reported in one pass, and every bad `use` head is
//! reported beside the panels — dependencies first.

use rut_compiler::{Compiler, Spec};
use rut_driver::bundle::ModuleText;
use rut_driver::Manifest;
use rut_driver::{Diag, Pkg};

struct GraphOutput {
    diags: Vec<Diag>,
    program: Option<()>,
}

fn graph_of(comp: rut_compiler::Compilation) -> GraphOutput {
    let diags: Vec<Diag> = comp
        .diags()
        .iter()
        .map(|d| Diag {
            file: d.file.clone(),
            start: d.start,
            end: d.end,
            kind: d.kind.clone(),
            message: d.message.clone(),
        })
        .collect();
    let program = if diags.is_empty() { Some(()) } else { None };
    GraphOutput { diags, program }
}

fn spec(name: &str, hash: u64) -> Spec {
    rut_driver::Spec::new(name, hash)
}

fn staged(name: &str, hash: u64, root: &str, children: &[(&str, &str)], deps: &[&str]) -> Pkg {
    let _ = (hash, spec(name, hash));
    let children: std::collections::BTreeMap<String, ModuleText> = children
        .iter()
        .map(|(path, text)| {
            (
                format!("{path}.rut"),
                ModuleText {
                    text: text.to_string(),
                    module_path: format!("{path}.rut"),
                },
            )
        })
        .collect();
    Pkg::builder(name, root)
        .children(children)
        .manifest(Manifest::lib(name, deps))
        .build()
}

fn compile(pkgs: Vec<Pkg>, root: &Spec) -> GraphOutput {
    graph_of(Compiler::compile(&pkgs, root))
}

fn msgs(g: &GraphOutput) -> Vec<String> {
    g.diags.iter().map(|d| d.message.clone()).collect()
}

#[test]
fn a_dependency_with_a_syntax_error_reports_its_own_parse_errors() {
    let widget = staged("widget", 1, "}\n", &[], &[]);
    let expected = compile(vec![widget.clone()], widget.spec());

    let app = staged(
        "app",
        2,
        "import { pi } from \"widget\";\nexport function main() -> int64 { return 0; }\n",
        &[],
        &["widget"],
    );
    let root = app.spec().clone();
    let out = compile(vec![widget, app], &root);
    assert!(out.program.is_none(), "a broken dependency refuses the run");
    assert!(
        !expected.diags.is_empty(),
        "the broken root parses with errors"
    );
    assert_eq!(
        out.diags, expected.diags,
        "exactly the dependency's own parse errors, labelled"
    );
    assert!(
        out.diags
            .iter()
            .all(|d| !d.message.contains("unknown import") && !d.message.contains("has no")),
        "no false unknown import: {:?}",
        msgs(&out)
    );
    assert!(
        out.diags.iter().all(|d| d.file == ("widget")),
        "every diagnostic is labelled with the dependency: {:?}",
        out.diags
    );
}

#[test]
fn every_broken_package_is_reported_at_once() {
    let widget = staged("widget", 1, "}\n", &[], &[]);
    let app = staged(
        "app",
        2,
        "import { pi } from \"widget\";\nexport function main() -> nil { return; }\n",
        &[("broken", "}\n")],
        &["widget"],
    );
    let root = app.spec().clone();
    let out = compile(vec![widget, app], &root);
    assert!(out.program.is_none(), "broken packages refuse the run");
    let dep_at = out
        .diags
        .iter()
        .position(|d| d.file == ("widget"))
        .unwrap_or_else(|| panic!("the dependency's panel is reported: {:?}", out.diags));
    let consumer_at = out
        .diags
        .iter()
        .position(|d| d.file == ("app/broken"))
        .unwrap_or_else(|| panic!("the consumer's panel is reported: {:?}", out.diags));
    assert!(
        dep_at < consumer_at,
        "the dependency's panel prints first: {:?}",
        out.diags
    );
    assert!(
        out.diags
            .iter()
            .all(|d| !d.message.contains("unknown import") && !d.message.contains("has no")),
        "no false unknown import: {:?}",
        msgs(&out)
    );
}

#[test]
fn a_bad_use_head_is_reported_with_the_broken_packages() {
    let widget = staged("widget", 1, "}\n", &[], &[]);
    let app = staged(
        "app",
        2,
        "import { pi } from \"widget\";\nimport { ghost } from \"missing\";\nexport function main() -> nil { return; }\n",
        &[],
        &["widget"],
    );
    let root = app.spec().clone();
    let out = compile(vec![widget, app], &root);
    assert!(out.program.is_none(), "the broken program refuses");
    let panel_at = out
        .diags
        .iter()
        .position(|d| d.file == ("widget"))
        .unwrap_or_else(|| panic!("the dependency's panel is reported: {:?}", out.diags));
    let head_at = out
        .diags
        .iter()
        .position(|d| d.message.contains("cannot resolve `missing`"))
        .unwrap_or_else(|| panic!("the bad head is reported: {:?}", msgs(&out)));
    assert!(
        panel_at < head_at,
        "the panel prints before the consumer's head: {:?}",
        out.diags
    );
}

#[test]
fn every_bad_use_head_is_reported_at_once() {
    let widget = staged(
        "widget",
        1,
        "import { ghost } from \"missing\";\nexport function pi() -> int64 { return 1; }\n",
        &[],
        &[],
    );
    let app = staged(
        "app",
        2,
        "import { pi } from \"widget\";\nimport { ghost } from \"nope\";\nexport function main() -> int64 { return 0; }\n",
        &[],
        &["widget"],
    );
    let root = app.spec().clone();
    let out = compile(vec![widget, app], &root);
    assert!(out.program.is_none(), "the bad heads refuse");
    assert_eq!(out.diags.len(), 2, "both bad heads: {:?}", msgs(&out));
    let dep_at = out
        .diags
        .iter()
        .position(|d| d.message.contains("cannot resolve `missing`"))
        .unwrap_or_else(|| panic!("the dependency's bad head is reported: {:?}", msgs(&out)));
    let consumer_at = out
        .diags
        .iter()
        .position(|d| d.message.contains("cannot resolve `nope`"))
        .unwrap_or_else(|| panic!("the consumer's bad head is reported: {:?}", msgs(&out)));
    assert!(dep_at < consumer_at, "dependencies first: {:?}", out.diags);
    assert_eq!(out.diags[dep_at].file, "widget");
    assert_eq!(out.diags[consumer_at].file, "app");
}
