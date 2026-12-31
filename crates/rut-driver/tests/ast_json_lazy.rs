//! The AST JSON door is lazy over a clean single-module compile: a broken
//! compile yields no AST JSON and never trips the printer, a clean
//! single-module package yields it, and a multi-module root yields none.

mod common;

use rut_driver::bundle::ModuleText;
use rut_driver::{Bundle, Pkg, Session};

fn compile(bundle: Bundle) -> rut_driver::CompiledRun {
    Session::builder()
        .bundle(bundle)
        .build()
        .compile()
        .expect("the world composes")
}

/// A single-module clean compile answers its flattened tagged AST JSON.
#[test]
fn a_clean_single_module_compile_has_ast_json() {
    let compiled = compile(
        Bundle::builder()
            .pkg(
                Pkg::builder(
                    "app",
                    "offer function main() -> int64 {\n    return 0;\n}\n",
                )
                .build(),
            )
            .root("app")
            .build(),
    );
    assert!(compiled.diags().is_empty(), "{}", compiled.render_diags());
    let json = compiled.ast_json().expect("clean single-module AST JSON");
    assert!(json.starts_with('{'), "{json}");
    assert!(json.contains("\"kind\":\"Module\""), "{json}");
}

/// A broken compile answers `None` — the AST JSON is not computed for a
/// broken tree, whether the refusal is a parse error or a compile diag.
#[test]
fn a_broken_compile_has_no_ast_json() {
    let compile_bad = compile(
        Bundle::builder()
            .pkg(
                Pkg::builder(
                    "app",
                    "offer function main() -> int64 {\n    let q = undefined_name;\n}\n",
                )
                .build(),
            )
            .root("app")
            .build(),
    );
    assert!(!compile_bad.diags().is_empty(), "the unknown name refuses");
    assert!(
        compile_bad.ast_json().is_none(),
        "no AST JSON on a broken compile"
    );

    let parse_bad = compile(
        Bundle::builder()
            .pkg(Pkg::builder("app", "offer function main() {\n    let x = 1;\n").build())
            .root("app")
            .build(),
    );
    assert!(!parse_bad.diags().is_empty(), "the parse error refuses");
    assert!(
        parse_bad.ast_json().is_none(),
        "no AST JSON on a broken parse"
    );
}

/// A clean multi-module root answers `None`: only the single-module root
/// has a flattened AST JSON.
#[test]
fn a_multi_module_compile_has_no_ast_json() {
    let mods = [(
        "a".to_string(),
        ModuleText {
            text: "export function ok() -> int64 {\n    return 1;\n}\n".to_string(),
            module_path: "a.rut".to_string(),
        },
    )]
    .into_iter()
    .collect();
    let root = Pkg::builder(
        "app",
        "\n\nimport * as a from \"@/a\";\nexport function root_fn() -> int64 {\n    return a::ok();\n}\n",
    )
    .children(mods)
    .build();
    let compiled = compile(Bundle::builder().pkg(root).root("app").build());
    assert!(compiled.diags().is_empty(), "{}", compiled.render_diags());
    assert!(
        compiled.ast_json().is_none(),
        "a multi-module root has no flattened AST JSON"
    );
}
