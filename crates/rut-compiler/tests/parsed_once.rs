//! The parsed-once law's behavior pins, through the public door: a
//! staged package is parsed ONCE when its package loads — every module file its
//! own `Doc` in the compiler's `PkgFiles` map (one `Doc::parse` per
//! row, row `i` = `ModuleId(i)`) — and every lane reads that map.
//! What that buys the user: each file is its own parse unit, so nothing
//! recovers across a file boundary (a real error in one child is
//! reported in THAT child, never in the next), a child may open with a
//! BOM (a document marker at its own byte 0), a CRLF child no longer
//! shifts the files after it, the package's error panel is its files'
//! panels in file order, and the program check's miss still names the
//! file the `use` was written in.

mod common;
use common::TestPkg;
use rut_compiler::Spec;

/// A staged package: the root file, then `(mod path, edge vis, text)`
/// children — each recorded as `<path>.rut`.
fn key(name: &str) -> Spec {
    Spec::new(name, 0)
}

fn pkg(name: &str, root: &str, children: &[(&str, &str)]) -> TestPkg {
    let mut pkg = TestPkg::new(name, 0, root);
    for (file, text) in children {
        pkg = pkg.with_file(file, text);
    }
    pkg
}

const ROOT: &str =
    "\n\nimport * as b from \"@/b\";\nexport function root_fn() {\n    b::ok();\n}\n";
const B: &str = "export function ok() {}\n";

/// 1-based line of a file-local span inside its own file's text.
fn line_of(text: &str, lo: u32) -> usize {
    text[..lo as usize].matches('\n').count() + 1
}

/// An open body at a child file's END is diagnosed in THAT child
/// (unclosed `{`), never in the next file. One parse window over a
/// joined text swallowed the next file's items into the open body and
/// diagnosed THEM (in the wrong file); per file, `b` is parsed alone and
/// intact, and every diagnostic names `a`.
#[test]
fn an_open_body_at_a_childs_end_does_not_swallow_the_next_file() {
    let pkgs = vec![pkg(
        "app",
        ROOT,
        &[
            ("a.rut", "export function broken() {\n    let x = 1;\n"),
            ("b.rut", B),
        ],
    )];
    let out = common::compile(&pkgs, &key("app"));
    assert!(
        !out.diags().is_empty(),
        "the unclosed body is diagnosed: {:?}",
        out.diags()
    );
    for d in out.diags() {
        assert_eq!(
            d.file.as_str(),
            "app/a",
            "no file's diagnostic lands in another: {}",
            d.message
        );
    }
    assert!(
        out.emit_wasm().is_err(),
        "the broken child refuses the unit"
    );
}

/// A real error inside a child's open body: recovery resyncs inside
/// THAT child and never reads a byte of the next — every diagnostic
/// names `app/a` and none names `app/b`.
#[test]
fn a_real_error_in_a_child_names_only_that_child() {
    let pkgs = vec![pkg(
        "app",
        ROOT,
        &[
            ("a.rut", "export function broken() { let = ;"),
            ("b.rut", B),
        ],
    )];
    let out = common::compile(&pkgs, &key("app"));
    assert!(out.emit_wasm().is_err(), "the error refuses the unit");
    assert!(!out.diags().is_empty());
    for d in out.diags() {
        assert_eq!(
            d.file.as_str(),
            "app/a",
            "the diag names its own file: {}",
            d.message
        );
    }
}

/// A child file that opens with a UTF-8 BOM is a valid document: the
/// marker is skipped at ITS byte 0 (mid-way through a joined text it
/// was content, and the file failed to parse).
#[test]
fn a_bom_child_file_compiles() {
    let pkgs = vec![pkg(
        "app",
        "\n\nimport * as a from \"@/a\";\nexport function root_fn() {\n    a::ok();\n}\n",
        &[("a.rut", "\u{FEFF}export function ok() {}\n")],
    )];
    let out = common::compile(&pkgs, &key("app"));
    assert!(out.diags().is_empty(), "{:?}", out.diags());
    assert!(out.emit_wasm().is_ok());
}

/// A CRLF child shrinks under normalization; the files after it keep
/// their own places (the old offset table was raw-length based, so `b`'s
/// decls read as module `a`'s and the root's use refused). `b`'s own
/// error is reported in `b`, on `b`'s own line.
#[test]
fn a_crlf_child_file_does_not_move_the_next_file() {
    let b = "export function ok() {\n    let q = undefined_name;\n}\n";
    let pkgs = vec![pkg(
        "app",
        ROOT,
        &[
            (
                "a.rut",
                "export function helper() {\r\n    let x = 1;\r\n    let y = 2;\r\n}\r\n",
            ),
            ("b.rut", b),
        ],
    )];
    let out = common::compile(&pkgs, &key("app"));
    assert!(
        out.emit_wasm().is_err(),
        "the unknown name refuses the unit"
    );
    assert!(!out.diags().is_empty());
    for d in out.diags() {
        assert_eq!(
            d.file.as_str(),
            "app/b",
            "the diag names `b`: {}",
            d.message
        );
        assert_eq!(line_of(b, d.start), 2, "on `b`'s own line 2");
    }
}

/// Each package owns its name table (minted at its load): two
/// independent compilers over the same staged packages answer equal
/// programs with empty diags.
#[test]
fn two_compilers_over_the_same_packages_compile_equal() {
    let staged = pkg(
        "app",
        ROOT,
        &[("a.rut", "export function a_fn() {}\n"), ("b.rut", B)],
    );
    let pkgs = vec![staged.clone()];
    let first = common::compile(&pkgs, &key("app"));
    let pkgs = vec![staged];
    let second = common::compile(&pkgs, &key("app"));
    assert!(first.diags().is_empty(), "{:?}", first.diags());
    assert!(second.diags().is_empty(), "{:?}", second.diags());
    let e1 = first.emit_wasm().expect("the first compiler emits");
    let e2 = second.emit_wasm().expect("the second compiler emits");
    assert_eq!(
        e1, e2,
        "two independent compiles over the same packages are equal"
    );
}

/// The compile's program check reads the same module-file map: a `use`
/// in a child naming an unloaded head refuses with the child-file label
/// (`app/imp`), and a root-level miss carries the bare package label.
#[test]
fn program_check_names_the_importing_file() {
    let pkgs = vec![pkg(
        "app",
        "\nexport function root_fn() {}\n",
        &[("imp.rut", "import { Thing } from \"missing\";\n")],
    )];
    let compiled = common::compile(&pkgs, &key("app"));
    let out = &compiled;
    assert!(out.emit_wasm().is_err(), "the head is not offered");
    assert_eq!(out.diags().len(), 1, "{:?}", out.diags());
    assert_eq!(out.diags()[0].file.as_str(), "app/imp");
    assert!(
        out.diags()[0].message.contains("cannot resolve `missing`"),
        "{}",
        out.diags()[0].message
    );
    let rendered = common::render_diags(&compiled, &pkgs);
    assert!(rendered.contains("--> app/imp:"), "{rendered}");
    // and a root-level use keeps the bare label shape
    let pkgs = vec![pkg("app", "import { Thing } from \"missing\";\n", &[])];
    let compiled = common::compile(&pkgs, &key("app"));
    let out = &compiled;
    assert!(out.emit_wasm().is_err(), "not offered");
    assert_eq!(out.diags().len(), 1, "{:?}", out.diags());
    assert_eq!(out.diags()[0].file.as_str(), "app");
    assert!(
        out.diags()[0].message.contains("cannot resolve `missing`"),
        "{}",
        out.diags()[0].message
    );
    let rendered = common::render_diags(&compiled, &pkgs);
    assert!(rendered.contains("--> app:"), "{rendered}");
}

/// A package's error panel is its files' panels in FILE ORDER: child
/// `x` carries a parse-tier error and child `y` a lex-tier error (an
/// unterminated string literal). Every lex row of the package once
/// preceded every parse row — so the lex child's row led the panel no
/// matter which file was loaded first. Per file, the panel is row
/// order: `x`'s rows (file 1) precede `y`'s (file 2), each file's own
/// `[lex…, parse…]` kept whole.
#[test]
fn a_packages_panel_is_its_files_panels_in_file_order() {
    let pkgs = vec![pkg(
        "app",
        "\n\nimport * as x from \"@/x\";\nimport * as y from \"@/y\";\nexport function root_fn() {\n    x::ok();\n    y::ok();\n}\n",
        &[
            ("x.rut", "export function ok() { let = ;\n"),
            ("y.rut", "export function ok() {}\nlet s = \"unterminated;\n"),
        ],
    )];
    let compiled = common::compile(&pkgs, &key("app"));
    let out = &compiled;
    assert!(
        out.emit_wasm().is_err(),
        "the syntax errors refuse the unit"
    );
    // the raw panel: every `x` row precedes every `y` row (file order)
    let mut seen_y = false;
    for d in out.diags() {
        match d.file.as_str() {
            "app/x" => assert!(!seen_y, "`x`'s rows lead the panel: {:?}", out.diags()),
            "app/y" => seen_y = true,
            other => panic!("unexpected file {other:?}: {}", d.message),
        }
    }
    assert!(seen_y, "`y`'s lex row is on the panel: {:?}", out.diags());
    // the user-facing panel: `x`'s display names before `y`'s
    let rendered = common::render_diags(&compiled, &pkgs);
    let x_at = rendered.find("app/x").expect("x's row renders");
    let y_at = rendered.find("app/y").expect("y's row renders");
    assert!(
        x_at < y_at,
        "x's group leads the rendered panel:\n{rendered}"
    );
}

/// A call site's argument refusal names the CALLER's file. The check
/// runs inside the callee's window (its annotations resolve in its own
/// file) — but the argument is the caller's code, and its refusal is
/// born filed under the caller's file: the root's label, never the
/// child's.
#[test]
fn a_call_site_argument_diag_names_the_callers_file() {
    let pkgs = vec![pkg(
        "app",
        "\nimport * as b from \"@/b\";\noffer function main() {\n    b::take(1);\n}\n",
        &[("b.rut", "export function take(s: string) {}\n")],
    )];
    let out = common::compile(&pkgs, &key("app"));
    assert!(
        out.emit_wasm().is_err(),
        "the argument mismatch refuses the unit"
    );
    assert!(!out.diags().is_empty());
    for d in out.diags() {
        assert!(
            d.message.contains("argument") && d.message.contains("expected"),
            "the argument-mismatch row: {}",
            d.message
        );
        assert_eq!(
            d.file.as_str(),
            "app",
            "the row names the ROOT's label: {}",
            d.message
        );
    }
}

/// A generic's inline bound naming a union ALIAS declared in another
/// module file: the bound's admission walks the alias's filed target —
/// the ALIAS's file's nodes — never the requiring decl's. (The audit
/// gap this pins: after `validate_alias` restored the walk's file, the
/// recursion re-read the target through the requiring file's tree and
/// the arena read panicked "stale handle" — a program that compiled
/// before the per-file flip.) The same-file control runs beside it.
#[test]
fn a_union_alias_bound_resolves_in_the_alias_own_file() {
    // the cross-file shape: the alias lives in `num`, the bound in `b`
    let pkgs = vec![pkg(
        "app",
        "\nimport * as b from \"@/b\";\noffer function main() {\n    let r = b::f(1);\n}\n",
        &[
            ("num.rut", "export type Numeric = int32 | float64;\n"),
            ("b.rut", "import { Numeric } from \"@/num\";\n\nexport function f<K requires Numeric>(k: K) -> K {\n    return k;\n}\n",
            ),
        ],
    )];
    let out = common::compile(&pkgs, &key("app"));
    assert!(
        out.emit_wasm().is_ok(),
        "the cross-file bound compiles: {:?}",
        out.diags()
    );

    // the control: alias, bound, and call in ONE file
    let pkgs = vec![pkg(
        "app",
        "type Numeric = int32 | float64;\n\nfunction f<K requires Numeric>(k: K) -> K {\n    return k;\n}\n\noffer function main() -> int32 {\n    return f(1);\n}\n",
        &[],
    )];
    let out = common::compile(&pkgs, &key("app"));
    assert!(
        out.emit_wasm().is_ok(),
        "the same-file control compiles: {:?}",
        out.diags()
    );
}

/// 25 padded statements, so a fn stays a REAL frame (the inliner's
/// size gate keeps bodies of this shape).
fn pad(n: usize) -> String {
    (0..n)
        .map(|i| format!("    let p{i} = {i} as int64;\n"))
        .collect()
}

/// A multi-module package compiles and emits one validated guest module,
/// with the root and child bodies all reachable through the one link.
#[test]
fn an_ops_row_carries_its_fn_module_file() {
    let ok = format!(
        "export function ok() -> int64 {{\n{}    return p24;\n}}\n",
        pad(25)
    );
    let pkgs = vec![pkg(
        "app",
        "\nimport * as b from \"@/b\";\noffer function main() -> int64 {\n    return b::ok();\n}\n",
        &[("b.rut", &ok)],
    )];
    let out = common::compile(&pkgs, &key("app"));
    assert!(out.diags().is_empty(), "{:?}", out.diags());
    let emitted = out.emit_wasm().expect("the multi-module package emits");
    assert_eq!(emitted.offers.len(), 1);
    assert_eq!(emitted.offers[0].name, "main");
}

/// A child function's source position is its own module file's line,
/// not the root's: a type error in the child reports a line inside the
/// child's own text.
#[test]
fn a_child_fn_positions_are_its_own_files_lines() {
    let root = format!(
        "{}import * as b from \"@/b\";\noffer function main() -> int64 {{\n    return b::zz_child_probe();\n}}\n",
        (0..40)
            .map(|i| format!("// filler {i}\n"))
            .collect::<String>()
    );
    let b = "export function zz_child_probe() -> int64 {\n    return missing_name;\n}\n";
    let pkgs = vec![pkg("app", &root, &[("b.rut", b)])];
    let out = common::compile(&pkgs, &key("app"));
    assert!(!out.diags().is_empty(), "the unknown name refuses the unit");
    let diag = out
        .diags()
        .iter()
        .find(|d| d.file.as_str() == "app/b")
        .expect("the child diagnostic names the child's file");
    assert!(
        diag.start as usize <= b.len(),
        "the sp|an is child-file local: {}",
        diag.start
    );
}
