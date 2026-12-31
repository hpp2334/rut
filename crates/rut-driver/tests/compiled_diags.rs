//! A composed run renders its OWN diagnostics: `CompiledRun::render_diags`
//! reads the session's mounted files — no caller keeps a copy of the
//! sources to label a diag. What that buys the user: a child file's
//! error is reported in THAT child, on the child's own line, and an
//! earlier sibling's CRLF endings no longer move it.

mod common;
use rut_driver::bundle::ModuleText;
use rut_driver::{Bundle, Manifest, Pkg, Session};

/// A root that declares two children and calls into the first.
const ROOT: &str =
    "\n\nimport * as a from \"@/a\";\nexport function root_fn() -> int64 {\n    return a::ok();\n}\n";

/// A clean child: `ok` answers `1`.
const A: &str = "export function ok() -> int64 {\n    return 1;\n}\n";

/// A second child with one unknown name on its line 2 (column 13).
/// (Another name than `a`'s: two same-named fns in different modules
/// of one package refuse — the cross-module gate.)
const BAD_B: &str = "export function helper() -> int64 {\n    let q = undefined_name;\n}\n";

/// `app` over [`ROOT`] and the children `(mod path, text)`, each
/// recorded as `<path>.rut`.
fn world(children: &[(&str, &str)]) -> Bundle {
    let mods = children
        .iter()
        .map(|(path, text)| {
            (
                path.to_string(),
                ModuleText {
                    text: text.to_string(),
                    module_path: format!("{path}.rut"),
                },
            )
        })
        .collect();
    let root = Pkg::builder("app", ROOT).children(mods).build();
    Bundle::builder().pkg(root).root("app").build()
}

fn compile(bundle: Bundle) -> rut_driver::CompiledRun {
    Session::builder()
        .bundle(bundle)
        .build()
        .compile()
        .expect("the world composes")
}

/// A child file's error renders under `spec/<mod path>`, at the
/// child's own line and column, with the child's own line as the
/// snippet — and nothing is blamed on the clean sibling.
#[test]
fn a_child_diag_renders_in_its_own_file() {
    let compiled = compile(world(&[("a", A), ("b", BAD_B)]));
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .program
            .is_none(),
        "the unknown name refuses"
    );
    let text = compiled.render_diags();
    assert!(text.contains("--> app/b:2:13\n"), "{text}");
    assert!(text.contains("let q = undefined_name;"), "{text}");
    assert!(
        !text.contains("app/a"),
        "the clean sibling is never named: {text}"
    );
}

/// The root file's error renders under its BARE spec — the root is the
/// doc's `""` key, and the diag's file string is the spec alone.
#[test]
fn a_root_diag_renders_under_its_spec() {
    let root = Pkg::builder(
        "app",
        "export function root_fn() -> int64 {\n    let q = undefined_name;\n}\n",
    )
    .build();
    let compiled = compile(Bundle::builder().pkg(root).root("app").build());
    let text = compiled.render_diags();
    assert!(text.contains("--> app:2:13\n"), "{text}");
    assert!(
        !text.contains("--> app/"),
        "no child prefix on the root: {text}"
    );
}

/// A CRLF sibling before the broken file changes nothing: `b`'s files
/// are addressed by the doc, so its unknown name is still `app/b:2:13`
/// with `b`'s own line 2 (the old raw-length offset table moved every
/// later file's decls into the CRLF file's module).
#[test]
fn a_crlf_sibling_does_not_move_the_rendered_line() {
    let crlf_a =
        "export function ok() -> int64 {\r\n    let x: int64 = 1;\r\n    return x;\r\n}\r\n";
    let compiled = compile(world(&[("a", crlf_a), ("b", BAD_B)]));
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .program
            .is_none(),
        "the unknown name refuses"
    );
    let text = compiled.render_diags();
    assert!(text.contains("--> app/b:2:13\n"), "{text}");
    assert!(text.contains("let q = undefined_name;"), "{text}");
    assert!(
        !text.contains("app/a"),
        "the CRLF sibling is never named: {text}"
    );
}

/// A child's very long line renders a bounded, labeled snippet instead
/// of echoing the whole line.
#[test]
fn a_long_line_diag_renders_bounded_and_labeled() {
    let long = format!(
        "export function helper() -> int64 {{\n    let q = {}undefined_name;\n}}\n",
        " ".repeat(300_000)
    );
    let compiled = compile(world(&[("a", A), ("b", &long)]));
    let text = compiled.render_diags();
    assert!(text.contains("--> app/b:2:"), "{text}");
    assert!(text.len() <= 64 * 1024, "bounded: {} bytes", text.len());
    assert!(text.contains('…'), "clipped snippet marker: {text}");
    assert!(!text.contains(&" ".repeat(1000)), "snippet is bounded");
}

/// Grouped rendering labels each file and dedups an exact duplicate row.
#[test]
fn duplicate_grouped_rows_render_once_with_file_labels() {
    let src = "let x = bad;\n";
    let mut sources = std::collections::BTreeMap::new();
    sources.insert("app/b".to_string(), src);
    let d = rut_driver::Diag {
        file: "app/b".to_string(),
        start: 8,
        end: 11,
        kind: "name".to_string(),
        message: "unknown name".to_string(),
    };
    let text = common::render_diags_grouped(&[d.clone(), d], &sources, None);
    assert_eq!(text.matches("error: ").count(), 1, "{text}");
    assert!(text.contains("--> app/b:1:9\n"), "{text}");
}

/// The compose door CONSUMES the bundle — its pkgs move into the run,
/// nothing is cloned — and a multi-pkg program still composes and
/// links.
#[test]
fn an_owned_bundle_still_composes() {
    let lib = Pkg::builder(
        "lib",
        "export function twice(x: int64) -> int64 {\n    return x + x;\n}\n",
    )
    .build();
    let app = Pkg::builder(
        "app",
        "import { twice } from \"lib\";\n\noffer function main() -> int64 {\n    return twice(21);\n}\n",
    )
    .manifest(Manifest::lib("app", &["lib"]))
    .build();
    let bundle = Bundle::builder().pkg(lib).pkg(app).root("app").build();
    let compiled = compile(bundle);
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .diags
            .is_empty(),
        "{}",
        compiled.render_diags()
    );
    assert!(
        common::GraphOutput::from_compiled(compiled.clone())
            .program
            .is_some(),
        "the two pkgs link"
    );
    assert_eq!(compiled.render_diags(), "", "no diags, no block");
}
