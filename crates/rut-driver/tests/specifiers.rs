//! The specifier law (plan § "The specifier law"): one spelling check,
//! one resolver, four outcome rows.
//!
//! Pinned here:
//! - `ModuleEdges::resolve`: `@`/`@/…` from the package root, `./`/`../`
//!   from the importing record's directory; `..` pops a segment and a
//!   pop past `src/` refuses (`Escapes`); a bare name is no file (`Bare`);
//! - `probe_rows`: file first, barrel second, from a nested file and a
//!   nested barrel;
//! - `rut_ast::parser::spec_kind`: segments are `[A-Za-z0-9_]+` or `..`
//!   (relative only) — `..` under `@` is the specifier-format refusal,
//!   accepted under `./`/`../`, and a compiled `@` import carrying `..`
//!   diagnoses at its literal;
//! - the four rows through a real package pack/compile world: neither
//!   record exists, both exist (loud ambiguity), a directory without its
//!   barrel, and climbing out of `src/` — covering the root, a nested
//!   file, and a nested barrel (`a/b`);
//! - an import cycle between files refuses (G7) — in memory and at the
//!   disk loader — and a root back edge names `index.rut`;
//! - an unreached `.rut` refuses at pack gate B.

mod common;

use std::path::Path;

use common::empty;
use rut_ast::parser::{spec_kind, SpecKind};
use rut_compiler::{ModuleEdges, SpecRefused};

fn scratch(tag: &str) -> rut_testkit::Scratch {
    rut_testkit::Scratch::new(&format!("specifiers-{tag}"))
}

fn write(dir: &Path, rel: &str, text: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(p, text).unwrap();
}

/// One package directory on disk: manifest + root + tracked module files.
fn package(
    tag: &str,
    root: &str,
    files: &[(&str, &str)],
) -> (rut_testkit::Scratch, std::path::PathBuf) {
    let ws = scratch(tag);
    let dir = ws.join("pkg");
    write(&dir, "rut.jsonc", r#"{"name": "pkg"}"#);
    write(&dir, "src/index.rut", root);
    for (rel, text) in files {
        write(&dir, &format!("src/{rel}"), text);
    }
    (ws, dir)
}

/// The source-zip artifact entries for a fixture at the canonical
/// package prefix.
fn src_zip_entries(root: &str, files: &[(&str, &str)]) -> Vec<(String, Vec<u8>)> {
    let mut entries = vec![
        ("rut.jsonc".to_string(), br#"{"name": "pkg"}"#.to_vec()),
        ("src/index.rut".to_string(), root.as_bytes().to_vec()),
    ];
    for (rel, text) in files {
        entries.push((format!("src/{rel}"), text.as_bytes().to_vec()));
    }
    entries
}

/// Every diagnostic a real package world raises: the loader's recorded
/// mid-miss expectations, then the compile error (or graph diags).
fn world_diags(root: &str, files: &[(&str, &str)]) -> Vec<String> {
    let (_ws, dir) = package("diag", root, files);
    match common::load_packed(&dir, &empty()) {
        Err(e) => vec![e.to_string()],
        Ok((program, missing)) => {
            let mut out: Vec<String> = missing
                .iter()
                .filter_map(|m| match m.why() {
                    rut_driver::MissWhy::MidEdit { expected, .. } => Some(expected.clone()),
                    _ => None,
                })
                .collect();
            match rut_driver::Session::builder()
                .bundle(program)
                .build()
                .compile()
            {
                Ok(c) => out.extend(
                    common::GraphOutput::from_compiled(c.clone())
                        .diags
                        .iter()
                        .map(|d| d.message.clone()),
                ),
                Err(e) => out.push(e.to_string()),
            }
            out
        }
    }
}

fn has_row(diags: &[String], want: &str) {
    assert!(
        diags.iter().any(|d| d.contains(want)),
        "expected a diagnostic containing {want:?}, got {diags:#?}"
    );
}

/// A one-module compile: parse + graph check through the public bundle
/// door, returning the error/refusal text (or joined diags).
fn compile_source(src: &str) -> String {
    let bundle = rut_driver::Bundle::builder()
        .pkg(rut_driver::Pkg::builder("app", src).build())
        .root("app")
        .build();
    match rut_driver::Session::builder()
        .bundle(bundle)
        .build()
        .compile()
    {
        Ok(c) => c
            .diags()
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join("\n"),
        Err(e) => e.to_string(),
    }
}

/// A multi-file package compile: children keyed by their own records,
/// returning the graph's checked output (or one span-0 error diag).
fn compile_pkg(root: &str, files: &[(&str, &str)], deps: &[&str]) -> common::GraphOutput {
    let children: std::collections::BTreeMap<String, rut_driver::bundle::ModuleText> = files
        .iter()
        .map(|(file, text)| {
            (
                file.to_string(),
                rut_driver::bundle::ModuleText {
                    text: text.to_string(),
                    module_path: file.to_string(),
                },
            )
        })
        .collect();
    let manifest = rut_driver::Manifest::lib("app", deps);
    let bundle = rut_driver::Bundle::builder()
        .pkg(
            rut_driver::Pkg::builder("app", root)
                .children(children)
                .manifest(manifest)
                .build(),
        )
        .root("app")
        .build();
    match rut_driver::Session::builder()
        .bundle(bundle)
        .build()
        .compile()
    {
        Ok(c) => common::GraphOutput::from_compiled(c.clone()),
        Err(e) => common::GraphOutput {
            diags: vec![common::test_diag(e.message)],
            program: None,
        },
    }
}

#[test]
fn relative_specifiers_normalize_against_the_importing_record() {
    assert_eq!(ModuleEdges::resolve("x/y.rut", "../a"), Ok("a".into()));
    assert_eq!(
        ModuleEdges::resolve("x/y/index.rut", "../a"),
        Ok("x/a".into())
    );
    assert_eq!(ModuleEdges::resolve("x/y.rut", "../"), Ok("".into()));
    assert_eq!(ModuleEdges::resolve("x/y.rut", "./"), Ok("x".into()));
    assert_eq!(ModuleEdges::resolve("x/y.rut", "./a"), Ok("x/a".into()));
    assert_eq!(ModuleEdges::resolve("index.rut", "@/a"), Ok("a".into()));
    assert_eq!(ModuleEdges::resolve("x/y.rut", "@"), Ok("".into()));
    assert_eq!(ModuleEdges::resolve("x/y.rut", "@/a/b"), Ok("a/b".into()));
    assert_eq!(
        ModuleEdges::resolve("index.rut", "ink"),
        Err(SpecRefused::Bare)
    );
}

#[test]
fn relative_specifiers_refuse_a_pop_past_the_root() {
    assert_eq!(
        ModuleEdges::resolve("index.rut", "../a"),
        Err(SpecRefused::Escapes)
    );
    assert_eq!(
        ModuleEdges::resolve("x/y.rut", "../../a"),
        Err(SpecRefused::Escapes)
    );
    assert_eq!(
        ModuleEdges::resolve("x/y.rut", "../../x/a"),
        Err(SpecRefused::Escapes)
    );
    assert_eq!(
        ModuleEdges::resolve("x/y.rut", "../../../a"),
        Err(SpecRefused::Escapes)
    );
}

#[test]
fn the_probe_pair_is_file_then_barrel_from_nested_records() {
    assert_eq!(
        ModuleEdges::probe_rows("x/y.rut", "./a"),
        Ok(vec!["x/a.rut".to_string(), "x/a/index.rut".to_string()])
    );
    assert_eq!(
        ModuleEdges::probe_rows("x/y/index.rut", "../a"),
        Ok(vec!["x/a.rut".to_string(), "x/a/index.rut".to_string()])
    );
    assert_eq!(
        ModuleEdges::probe_rows("x/y.rut", "@/a/b"),
        Ok(vec!["a/b.rut".to_string(), "a/b/index.rut".to_string()])
    );
    assert_eq!(
        ModuleEdges::probe_rows("x/y.rut", "@"),
        Ok(vec!["index.rut".to_string()])
    );
    assert_eq!(
        ModuleEdges::probe_rows("x/y.rut", "./"),
        Ok(vec!["x.rut".to_string(), "x/index.rut".to_string()])
    );
    assert_eq!(
        ModuleEdges::probe_rows("x/y.rut", "../"),
        Ok(vec!["index.rut".to_string()])
    );
}

#[test]
fn the_grammar_accepts_dotdot_only_in_the_relative_family() {
    let help = "an import specifier is `@/a/b`, `./a/b`, `../a/b` or a dependency's name (`ink`, `builtin`)";
    assert_eq!(spec_kind("@/a/../b"), Err(help));
    assert_eq!(spec_kind("@/../a"), Err(help));
    assert_eq!(spec_kind("@/a/b"), Ok(SpecKind::FromRoot));
    assert_eq!(spec_kind("@"), Ok(SpecKind::Root));
    assert_eq!(spec_kind("./a/../b"), Ok(SpecKind::Relative));
    assert_eq!(spec_kind("../a/../b"), Ok(SpecKind::Relative));
    assert_eq!(spec_kind("./"), Ok(SpecKind::Relative));
    assert_eq!(spec_kind("../"), Ok(SpecKind::Relative));
    assert_eq!(spec_kind("ink"), Ok(SpecKind::Bare));
}

#[test]
fn an_at_specifier_carrying_dotdot_diagnoses_at_its_literal() {
    let src = "import { x } from \"@/a/../b\";\noffer function main() -> nil {\n}\n";
    let text = compile_source(src);
    assert!(
        text.contains(
            "an import specifier is `@/a/b`, `./a/b`, `../a/b` or a dependency's name (`ink`, `builtin`)"
        ),
        "{text}"
    );
}

#[test]
fn neither_record_exists_names_the_probed_pair_root_nested_file_and_barrel() {
    // root: `@/missing` probes `missing.rut` then `missing/index.rut`
    let diags = world_diags(
        "import { value } from \"@/missing\";\noffer function main() -> nil {\n}\n",
        &[],
    );
    has_row(
        &diags,
        "no `missing.rut` or `missing/index.rut` resolves `@/missing`",
    );

    // nested file: `src/x/y.rut` importing `./missing` probes under `x/`
    let diags = world_diags(
        "import { value } from \"@/x/y\";\noffer function main() -> int32 { return value(); }\n",
        &[(
            "x/y.rut",
            "import { value } from \"./missing\";\nexport function value() -> int32 { return value(); }\n",
        )],
    );
    has_row(
        &diags,
        "no `x/missing.rut` or `x/missing/index.rut` resolves `./missing`",
    );

    // nested barrel: `src/a/b/index.rut` importing `../missing` probes `a/`
    let diags = world_diags(
        "import { value } from \"@/a/b\";\noffer function main() -> int32 { return value(); }\n",
        &[(
            "a/b/index.rut",
            "import { value } from \"../missing\";\nexport function value() -> int32 { return value(); }\n",
        )],
    );
    has_row(
        &diags,
        "no `a/missing.rut` or `a/missing/index.rut` resolves `../missing`",
    );
}

#[test]
fn both_records_present_is_the_loud_ambiguity_root_and_nested() {
    // root file + directory barrel at the same stem — the source-zip
    // package door refuses the bytes loudly (the pack walk's tree gate
    // runs after, so the artifact parse is the ambiguity's own door)
    let entries = src_zip_entries(
        "import { value } from \"@/both\";\noffer function main() -> int32 { return value(); }\n",
        &[
            (
                "both.rut",
                "export function value() -> int32 { return 1; }\n",
            ),
            (
                "both/index.rut",
                "export function value() -> int32 { return 2; }\n",
            ),
        ],
    );
    let bytes = rut_driver::bundle::write_srczip(&entries).expect("write the zip");
    let err = rut_driver::Bundle::parse(&bytes).expect_err("the ambiguity refuses");
    has_row(
        &[err.to_string()],
        "both `both.rut` and `both/index.rut` exist; the spelling is ambiguous — keep one",
    );

    // nested stem `a/b` (a/b.rut beside a/b/index.rut)
    let entries = src_zip_entries(
        "import { value } from \"@/a/b\";\noffer function main() -> int32 { return value(); }\n",
        &[
            (
                "a/b.rut",
                "export function value() -> int32 { return 1; }\n",
            ),
            (
                "a/b/index.rut",
                "export function value() -> int32 { return 2; }\n",
            ),
        ],
    );
    let bytes = rut_driver::bundle::write_srczip(&entries).expect("write the zip");
    let err = rut_driver::Bundle::parse(&bytes).expect_err("the ambiguity refuses");
    has_row(
        &[err.to_string()],
        "both `a/b.rut` and `a/b/index.rut` exist; the spelling is ambiguous — keep one",
    );
}

#[test]
fn a_staged_doubled_module_spelling_is_the_i4_diagnostic() {
    // staged input can carry both spellings (the source-zip and disk
    // loaders refuse jammed); the graph gate names both module paths
    // instead of panicking in the load
    let g = compile_pkg(
        "import { value } from \"@/layout\";\noffer function main() -> int32 { return value(); }\n",
        &[
            (
                "layout.rut",
                "export function value() -> int32 { return 1; }\n",
            ),
            (
                "layout/index.rut",
                "export function value() -> int32 { return 2; }\n",
            ),
        ],
        &[],
    );
    assert!(
        g.diags
            .iter()
            .any(|d| d.message.contains("`layout.rut`") && d.message.contains("`layout/index.rut`")),
        "I4 names both module paths: {:?}",
        g.diags
    );
    assert_eq!(
        g.diags[0].file, "app/layout",
        "the gate labels the diagnostic with the module name"
    );
    assert!(g.program.is_none(), "a doubled spelling links nothing");
}

#[test]
fn a_directory_without_its_barrel_names_the_directory_and_index() {
    // root stem: `src/dir/` exists with a file, no `index.rut`
    let diags = world_diags(
        "import * as d from \"@/dir\";\nimport * as helper from \"@/dir/helper\";\noffer function main() -> int32 { return helper::helper(); }\n",
        &[(
            "dir/helper.rut",
            "export function helper() -> int32 { return 1; }\n",
        )],
    );
    has_row(&diags, "`dir/` has no `index.rut`");

    // nested barrel stem: `src/a/b/` exists without its `index.rut`
    let diags = world_diags(
        "import * as d from \"@/a/b\";\nimport * as helper from \"@/a/b/helper\";\noffer function main() -> int32 { return helper::helper(); }\n",
        &[(
            "a/b/helper.rut",
            "export function helper() -> int32 { return 1; }\n",
        )],
    );
    has_row(&diags, "`a/b/` has no `index.rut`");
}

#[test]
fn climbing_out_of_src_names_the_specifier_root_nested_file_and_barrel() {
    // root record `index.rut`
    let diags = world_diags(
        "import { a } from \"../a\";\noffer function main() -> nil {\n}\n",
        &[],
    );
    has_row(
        &diags,
        "`../a` leaves the package's `src/` — a dependency is imported by its name",
    );

    // nested file `x/y.rut` importing `../../a`
    let diags = world_diags(
        "import { value } from \"@/x/y\";\noffer function main() -> int32 { return value(); }\n",
        &[(
            "x/y.rut",
            "import { a } from \"../../a\";\nexport function value() -> int32 { return a(); }\n",
        )],
    );
    has_row(
        &diags,
        "`../../a` leaves the package's `src/` — a dependency is imported by its name",
    );

    // nested barrel `a/b/index.rut` importing `../../../a`
    let diags = world_diags(
        "import { value } from \"@/a/b\";\noffer function main() -> int32 { return value(); }\n",
        &[(
            "a/b/index.rut",
            "import { a } from \"../../../a\";\nexport function value() -> int32 { return a(); }\n",
        )],
    );
    has_row(
        &diags,
        "`../../../a` leaves the package's `src/` — a dependency is imported by its name",
    );
}

#[test]
fn a_bare_specifier_never_names_a_file_of_the_package() {
    assert_eq!(
        ModuleEdges::resolve("index.rut", "ink"),
        Err(SpecRefused::Bare)
    );
    assert_eq!(
        ModuleEdges::resolve("a/b.rut", "ink"),
        Err(SpecRefused::Bare)
    );
    let diags = world_diags(
        "import { value } from \"ink\";\noffer function main() -> int32 { return value(); }\n",
        &[(
            "ink.rut",
            "export function value() -> int32 { return 1; }\n",
        )],
    );
    assert!(
        diags.iter().any(|d| d.contains("ink")),
        "the bare name is never probed as a package file: {diags:#?}"
    );
}

#[test]
fn an_import_cycle_between_files_refuses() {
    let g = compile_pkg(
        "import { total } from \"@/a\";\noffer function main() -> int32 { return total(); }\n",
        &[
            (
                "a.rut",
                "import { one } from \"@/b\";\nexport function total() -> int32 { return one() + 1; }\n",
            ),
            (
                "b.rut",
                "import { total } from \"@/a\";\nexport function one() -> int32 { if (false) { return total(); } return 1; }\n",
            ),
        ],
        &[],
    );
    assert_eq!(g.diags.len(), 1, "exactly one G7 diagnostic: {:?}", g.diags);
    assert_eq!(
        g.diags[0].message,
        "cyclic import: `a.rut` is already being resolved"
    );
    assert_eq!(g.diags[0].file, "app/b");
    assert_eq!(g.diags[0].start, 22);
    assert_eq!(g.diags[0].end, 27);
    assert!(g.program.is_none(), "the cyclic files link nothing");
}

#[test]
fn an_import_cycle_refuses_at_the_disk_loader_too() {
    let (_ws, dir) = package(
        "disk-cycle",
        "import { total } from \"@/a\";\noffer function main() -> int32 { return total(); }\n",
        &[
            (
                "a.rut",
                "import { one } from \"@/b\";\nexport function total() -> int32 { return one() + 1; }\n",
            ),
            (
                "b.rut",
                "import { total } from \"@/a\";\nexport function one() -> int32 { if (false) { return total(); } return 1; }\n",
            ),
        ],
    );
    let err = common::load(&dir, &empty()).expect_err("the loader refuses the cycle");
    assert!(
        err.to_string()
            .contains("cyclic import: `a.rut` is already being resolved"),
        "{err}"
    );
}

#[test]
fn a_root_cycle_names_the_root_record() {
    // the root is on the DFS path: `a` importing `@` is the back edge
    // onto `index.rut`
    let g = compile_pkg(
        "import { value } from \"@/a\";\noffer function main() -> int32 { return value(); }\n",
        &[(
            "a.rut",
            "import { root } from \"@\";\nexport function value() -> int32 { return 1; }\n",
        )],
        &[],
    );
    assert_eq!(g.diags.len(), 1, "exactly one G7 diagnostic: {:?}", g.diags);
    assert_eq!(
        g.diags[0].message,
        "cyclic import: `index.rut` is already being resolved"
    );
    assert_eq!(g.diags[0].file, "app/a");
    assert!(g.program.is_none(), "the root cycle links nothing");
}

#[test]
fn an_unreached_rut_refuses_at_pack_gate_b() {
    let (_ws, dir) = package(
        "unreached",
        "offer function main() -> int32 { return 0; }\n",
        &[(
            "orphan.rut",
            "export function unused() -> int32 { return 1; }\n",
        )],
    );
    let err = common::load_packed(&dir, &empty()).expect_err("gate B refuses");
    assert!(
        err.to_string().contains("nothing imports this module")
            && err.to_string().contains("orphan.rut"),
        "gate B names the orphan: {err}"
    );
}
