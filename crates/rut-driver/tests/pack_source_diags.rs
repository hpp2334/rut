//! Pack source diagnostics precede the tree gates: parse errors, doubled
//! module spellings and own-package specifier refusals are Source-class
//! (exit 1) diagnostics rendered with file:line:column; the orphan gate
//! runs only on a clean source tree (input refusal, exit 2).

use std::path::Path;

mod common;
use common::{empty, pack_zip};

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("pack-source-diags-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

fn package(tag: &str, files: &[(&str, &str)]) -> (rut_testkit::Scratch, std::path::PathBuf) {
    let ws = scratch(tag);
    let dir = ws.join("pkg");
    write(&dir, "rut.jsonc", r#"{"name": "pkg"}"#);
    for (rel, text) in files {
        write(&dir, rel, text);
    }
    (ws, dir)
}

#[test]
fn a_parse_error_with_a_sibling_reports_the_parse_diagnostic_not_the_orphan() {
    let (_ws, dir) = package(
        "parse",
        &[
            (
                "src/index.rut",
                "offer function main() -> int32 {\n    let x = 1\n    return x;\n}\n",
            ),
            (
                "src/util.rut",
                "export function helper() -> int32 { return 1; }\n",
            ),
        ],
    );
    let err = pack_zip(&dir, &empty())
        .map(|_| ())
        .expect_err("the parse error refuses");
    assert!(
        matches!(err, rut_driver::PackError::Source(_)),
        "a source diagnostic is Source-class: {err:?}"
    );
    let text = err.to_string();
    assert!(text.contains("error:"), "{text}");
    assert!(
        text.contains("src/index.rut:") && text.contains("-->"),
        "the diagnostic names the broken file and line:column: {text}"
    );
    assert!(
        !text.contains("nothing imports this module"),
        "the reachability gate never masks the parse error: {text}"
    );
}

#[test]
fn an_import_typo_reports_the_specifier_diagnostic_at_the_import_line() {
    let (_ws, dir) = package(
        "specifier",
        &[
            (
                "src/index.rut",
                "import { helper } from \"./fmt/txt\";\noffer function main() -> int32 { return 0; }\n",
            ),
            (
                "src/fmt/text.rut",
                "export function helper() -> int32 { return 1; }\n",
            ),
        ],
    );
    let err = pack_zip(&dir, &empty())
        .map(|_| ())
        .expect_err("the specifier typo refuses");
    assert!(
        matches!(err, rut_driver::PackError::Source(_)),
        "a specifier refusal is Source-class: {err:?}"
    );
    let text = err.to_string();
    assert!(
        text.contains("no `fmt/txt.rut` or `fmt/txt/index.rut` resolves `./fmt/txt`"),
        "{text}"
    );
    assert!(
        text.contains("src/index.rut:1:"),
        "the diagnostic reports the import line with its column: {text}"
    );
    assert!(
        !text.contains("nothing imports this module"),
        "the healthy sibling is never blamed: {text}"
    );
}

#[test]
fn a_doubled_module_spelling_refuses_naming_both_paths() {
    let (_ws, dir) = package(
        "doubled",
        &[
            (
                "src/index.rut",
                "offer function main() -> int32 { return 0; }\n",
            ),
            ("src/a.rut", "export function a() -> int32 { return 1; }\n"),
            (
                "src/a/index.rut",
                "export function a() -> int32 { return 2; }\n",
            ),
        ],
    );
    let err = pack_zip(&dir, &empty())
        .map(|_| ())
        .expect_err("the doubled spelling refuses");
    assert!(
        matches!(err, rut_driver::PackError::Source(_)),
        "a doubled spelling is a source diagnostic: {err:?}"
    );
    let text = err.to_string();
    assert!(
        text.contains("`a.rut`") && text.contains("`a/index.rut`"),
        "the message names both module paths: {text}"
    );
}

#[test]
fn an_orphan_refuses_only_when_the_source_tree_is_clean() {
    let (_ws, dir) = package(
        "orphan",
        &[
            (
                "src/index.rut",
                "offer function main() -> int32 { return 0; }\n",
            ),
            (
                "src/orphan.rut",
                "export function unused() -> int32 { return 1; }\n",
            ),
        ],
    );
    let err = pack_zip(&dir, &empty())
        .map(|_| ())
        .expect_err("the orphan refuses at the tree gate");
    assert!(
        matches!(err, rut_driver::PackError::Law(_)),
        "the tree gate is an input refusal, not Source: {err:?}"
    );
    let text = err.to_string();
    assert!(
        text.contains("nothing imports this module") && text.contains("orphan.rut"),
        "{text}"
    );
}

#[test]
fn a_file_import_cycle_reports_a_source_diagnostic_at_the_closing_import() {
    let (_ws, dir) = package(
        "cycle",
        &[
            (
                "src/index.rut",
                "import { total } from \"@/a\";\noffer function main() -> int32 { return total(); }\n",
            ),
            (
                "src/a.rut",
                "import { one } from \"@/b\";\nexport function total() -> int32 { return one() + 1; }\n",
            ),
            (
                "src/b.rut",
                "import { total } from \"@/a\";\nexport function one() -> int32 { if (false) { return total(); } return 1; }\n",
            ),
        ],
    );
    let err = pack_zip(&dir, &empty())
        .map(|_| ())
        .expect_err("the import cycle refuses");
    assert!(
        matches!(err, rut_driver::PackError::Source(_)),
        "a file import cycle is a source diagnostic: {err:?}"
    );
    let text = err.to_string();
    assert!(
        text.contains("cyclic import: `a.rut` is already being resolved"),
        "{text}"
    );
    assert!(
        text.contains("src/b.rut:1:"),
        "the diagnostic renders at the closing edge's file and line:column: {text}"
    );
}

#[test]
fn crlf_and_bom_source_diagnostics_use_raw_line_and_column() {
    let src = "\u{feff}offer function main() -> int32 {\r\n    let x = 1;\r\n    let = 7;\r\n    return x;\r\n}\r\n";
    let (_ws, dir) = package("crlf-bom", &[("src/index.rut", src)]);
    let err = pack_zip(&dir, &empty())
        .map(|_| ())
        .expect_err("the parse error refuses");
    assert!(
        matches!(err, rut_driver::PackError::Source(_)),
        "a source diagnostic is Source-class: {err:?}"
    );
    let text = err.to_string();
    assert!(
        text.contains("src/index.rut:3:9\n"),
        "the diagnostic line/col follows raw CRLF/BOM text: {text}"
    );
    assert!(
        text.contains("   3 |     let = 7;\n     |         ^\n"),
        "exact raw line/caret snapshot: {text}"
    );
    assert!(text.contains("expected a binding name"), "{text}");
    assert!(!text.contains('\u{feff}'), "no raw BOM leaks: {text:?}");
    assert!(
        !text.contains('\r'),
        "raw CR stays out of snippets: {text:?}"
    );
}
