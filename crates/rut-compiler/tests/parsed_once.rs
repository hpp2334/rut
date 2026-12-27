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

use rut_compiler::{Compiler, Manifest, ModuleSource, Spec, StagedPkg};

/// A staged package: the root file, then `(mod path, edge vis, text)`
/// children — each recorded as `<path>.rut`.
fn key(name: &str) -> Spec {
    Spec::of(name, 0).expect("a package name")
}

fn pkg(name: &str, root: &str, children: &[(&str, &str)]) -> StagedPkg {
    let mut files = Vec::with_capacity(1 + children.len());
    files.push(ModuleSource::root(root.to_string()));
    files.extend(children.iter().map(|(file, text)| ModuleSource {
        text: text.to_string(),
        module_path: file.to_string(),
    }));
    StagedPkg {
        spec: key(name),
        files,
        manifest: Manifest::lib(name, &[]),
        declared_by: None,
        engine_builtin: false,
    }
}

const ROOT: &str =
    "\n\nimport * as b from \"@/b\";\nexport function root_fn() {\n    b::ok();\n}\n";
const B: &str = "export function ok() {}\n";

/// 1-based line of a file-local span inside its own file's text.
fn line_of(text: &str, lo: u32) -> usize {
    text[..lo as usize].matches('\n').count() + 1
}

/// An open body at a child file's END is the parser's incomplete shape
/// — no diagnostic, exactly what a one-file program answers. One parse
/// window over a joined text swallowed the next file's items into the
/// open body and diagnosed THEM (in the wrong file); per file, `b` is
/// parsed alone and intact, and the root's call into it resolves.
#[test]
fn an_open_body_at_a_childs_end_does_not_swallow_the_next_file() {
    let mut compiler = Compiler::new();
    compiler.add_pkg(pkg(
        "app",
        ROOT,
        &[
            ("a.rut", "export function broken() {\n    let x = 1;\n"),
            ("b.rut", B),
        ],
    ));
    let out = compiler.compile(&key("app")).graph;
    assert!(
        out.diags.is_empty(),
        "no file's diagnostic lands in another: {:?}",
        out.diags
    );
    assert!(out.program.is_some(), "the package links");
}

/// A real error inside a child's open body: recovery resyncs inside
/// THAT child and never reads a byte of the next — every diagnostic
/// names `app/a` and none names `app/b`.
#[test]
fn a_real_error_in_a_child_names_only_that_child() {
    let mut compiler = Compiler::new();
    compiler.add_pkg(pkg(
        "app",
        ROOT,
        &[
            ("a.rut", "export function broken() { let = ;"),
            ("b.rut", B),
        ],
    ));
    let out = compiler.compile(&key("app")).graph;
    assert!(out.program.is_none(), "the error refuses the unit");
    assert!(!out.diags.is_empty());
    for d in &out.diags {
        assert_eq!(
            d.file.as_deref(),
            Some("app/a"),
            "the diag names its own file: {}",
            d.msg
        );
    }
}

/// A child file that opens with a UTF-8 BOM is a valid document: the
/// marker is skipped at ITS byte 0 (mid-way through a joined text it
/// was content, and the file failed to parse).
#[test]
fn a_bom_child_file_compiles() {
    let mut compiler = Compiler::new();
    compiler.add_pkg(pkg(
        "app",
        "\n\nimport * as a from \"@/a\";\nexport function root_fn() {\n    a::ok();\n}\n",
        &[("a.rut", "\u{FEFF}export function ok() {}\n")],
    ));
    let out = compiler.compile(&key("app")).graph;
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    assert!(out.program.is_some());
}

/// A CRLF child shrinks under normalization; the files after it keep
/// their own places (the old offset table was raw-length based, so `b`'s
/// decls read as module `a`'s and the root's use refused). `b`'s own
/// error is reported in `b`, on `b`'s own line.
#[test]
fn a_crlf_child_file_does_not_move_the_next_file() {
    let b = "export function ok() {\n    let q = undefined_name;\n}\n";
    let mut compiler = Compiler::new();
    compiler.add_pkg(pkg(
        "app",
        ROOT,
        &[
            (
                "a.rut",
                "export function helper() {\r\n    let x = 1;\r\n    let y = 2;\r\n}\r\n",
            ),
            ("b.rut", b),
        ],
    ));
    let out = compiler.compile(&key("app")).graph;
    assert!(out.program.is_none(), "the unknown name refuses the unit");
    assert!(!out.diags.is_empty());
    for d in &out.diags {
        assert_eq!(
            d.file.as_deref(),
            Some("app/b"),
            "the diag names `b`: {}",
            d.msg
        );
        assert_eq!(line_of(b, d.span.lo), 2, "on `b`'s own line 2");
    }
}

/// A file that did not parse contributes no host rows; its clean
/// siblings' rows stand (the compile reports the syntax).
#[test]
fn host_rows_skip_only_the_broken_file() {
    let rows = rut_compiler::host_rows(vec![pkg(
        "app",
        "export host function top(x: i64) -> i64;\n",
        &[
            ("a.rut", "export host function inner(x: i64) -> i64;\n"),
            (
                "b.rut",
                "export host function gone(x: i64) -> i64;\nlet = ;\n",
            ),
        ],
    )]);
    let mut names: Vec<String> = rows
        .iter()
        .filter(|(spec, _)| spec.pkg() == "app")
        .flat_map(|(_, rows)| rows)
        .map(|r| r.name().to_string())
        .collect();
    names.sort();
    assert_eq!(names, vec!["inner".to_string(), "top".to_string()]);
    assert_eq!(rows.len(), 1, "only the loaded spec answers rows");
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
    let mut first = Compiler::new();
    first.add_pkg(staged.clone());
    let first = first.compile(&key("app"));
    let mut second = Compiler::new();
    second.add_pkg(staged);
    let second = second.compile(&key("app"));
    assert!(first.graph.diags.is_empty(), "{:?}", first.graph.diags);
    assert!(second.graph.diags.is_empty(), "{:?}", second.graph.diags);
    assert!(
        first.graph.program.is_some(),
        "the first compiler links a program"
    );
    assert_eq!(
        first.graph.program, second.graph.program,
        "two independent compiles over the same packages are equal"
    );
}

/// The compile's program check reads the same module-file map: a `use`
/// in a child naming an unloaded head refuses with the child-file label
/// (`app/imp`), and a root-level miss carries the bare package label.
#[test]
fn program_check_names_the_importing_file() {
    let mut compiler = Compiler::new();
    compiler.add_pkg(pkg(
        "app",
        "\nexport function root_fn() {}\n",
        &[("imp.rut", "import { Thing } from \"missing\";\n")],
    ));
    let compiled = compiler.compile(&key("app"));
    let out = &compiled.graph;
    assert!(out.program.is_none(), "the head is not offered");
    assert_eq!(out.diags.len(), 1, "{:?}", out.diags);
    assert_eq!(out.diags[0].file.as_deref(), Some("app/imp"));
    assert!(
        out.diags[0].msg.contains("cannot resolve `missing`"),
        "{}",
        out.diags[0].msg
    );
    let rendered = compiled.packages.render_diags(&compiled.graph.diags);
    assert!(rendered.contains("--> app/imp:"), "{rendered}");
    // and a root-level use keeps the bare label shape
    let mut flat = Compiler::new();
    flat.add_pkg(pkg("app", "import { Thing } from \"missing\";\n", &[]));
    let compiled = flat.compile(&key("app"));
    let out = &compiled.graph;
    assert!(out.program.is_none(), "not offered");
    assert_eq!(out.diags.len(), 1, "{:?}", out.diags);
    assert_eq!(out.diags[0].file.as_deref(), Some("app"));
    assert!(
        out.diags[0].msg.contains("cannot resolve `missing`"),
        "{}",
        out.diags[0].msg
    );
    let rendered = compiled.packages.render_diags(&compiled.graph.diags);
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
    let mut compiler = Compiler::new();
    compiler.add_pkg(pkg(
        "app",
        "\n\nimport * as x from \"@/x\";\nimport * as y from \"@/y\";\nexport function root_fn() {\n    x::ok();\n    y::ok();\n}\n",
        &[
            ("x.rut", "export function ok() { let = ;\n"),
            ("y.rut", "export function ok() {}\nlet s = \"unterminated;\n"),
        ],
    ));
    let compiled = compiler.compile(&key("app"));
    let out = &compiled.graph;
    assert!(out.program.is_none(), "the syntax errors refuse the unit");
    // the raw panel: every `x` row precedes every `y` row (file order)
    let mut seen_y = false;
    for d in &out.diags {
        match d.file.as_deref() {
            Some("app/x") => assert!(!seen_y, "`x`'s rows lead the panel: {:?}", out.diags),
            Some("app/y") => seen_y = true,
            other => panic!("unexpected file {other:?}: {}", d.msg),
        }
    }
    assert!(seen_y, "`y`'s lex row is on the panel: {:?}", out.diags);
    // the user-facing panel: `x`'s display names before `y`'s
    let rendered = compiled.packages.render_diags(&compiled.graph.diags);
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
    let mut compiler = Compiler::new();
    compiler.add_pkg(pkg(
        "app",
        "\nimport * as b from \"@/b\";\noffer function main() {\n    b::take(1);\n}\n",
        &[("b.rut", "export function take(s: str) {}\n")],
    ));
    let out = compiler.compile(&key("app")).graph;
    assert!(
        out.program.is_none(),
        "the argument mismatch refuses the unit"
    );
    assert!(!out.diags.is_empty());
    for d in &out.diags {
        assert!(
            d.msg.contains("argument") && d.msg.contains("expected"),
            "the argument-mismatch row: {}",
            d.msg
        );
        assert_eq!(
            d.file.as_deref(),
            Some("app"),
            "the row names the ROOT's label: {}",
            d.msg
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
    let mut compiler = Compiler::new();
    compiler.add_pkg(pkg(
        "app",
        "\nimport * as b from \"@/b\";\noffer function main() {\n    let r = b::f(1);\n}\n",
        &[
            ("num.rut", "export type Numeric = i32 | f64;\n"),
            ("b.rut", "import { Numeric } from \"@/num\";\n\nexport function f<K requires Numeric>(k: K) -> K {\n    return k;\n}\n",
            ),
        ],
    ));
    let out = compiler.compile(&key("app")).graph;
    assert!(
        out.program.is_some(),
        "the cross-file bound compiles: {:?}",
        out.diags
    );

    // the control: alias, bound, and call in ONE file
    let mut same = Compiler::new();
    same.add_pkg(pkg(
        "app",
        "type Numeric = i32 | f64;\n\nfunction f<K requires Numeric>(k: K) -> K {\n    return k;\n}\n\noffer function main() -> i32 {\n    return f(1);\n}\n",
        &[],
    ));
    let out = same.compile(&key("app")).graph;
    assert!(
        out.program.is_some(),
        "the same-file control compiles: {:?}",
        out.diags
    );
}

/// 25 padded statements, so a fn stays a REAL frame (the inliner's
/// size gate keeps bodies of this shape).
fn pad(n: usize) -> String {
    (0..n)
        .map(|i| format!("    let p{i} = {i} as i64;\n"))
        .collect()
}

/// The op table's row is module-file-qualified: every op of a fn compiled
/// in a child module file carries that module file's row; the root's
/// fns carry row 0.
#[test]
fn an_ops_row_carries_its_fn_module_file() {
    let ok = format!(
        "export function ok() -> i64 {{\n{}    return p24;\n}}\n",
        pad(25)
    );
    let mut compiler = Compiler::new();
    compiler.add_pkg(pkg(
        "app",
        "\nimport * as b from \"@/b\";\noffer function main() -> i64 {\n    return b::ok();\n}\n",
        &[("b.rut", &ok)],
    ));
    let out = compiler.compile(&key("app")).graph;
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let program = out.program.expect("the package links");
    for (name, want) in [("main", 0), ("ok", 1)] {
        let f = program
            .funcs
            .iter()
            .find_map(|f| match f {
                rut_ir::program::Func::Rut(fc) if fc.name.as_ref() == name => Some(fc),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{name} is compiled"));
        assert!(!f.spans.is_empty(), "{name} has ops");
        for &(pc, module_file, _) in &f.spans {
            assert_eq!(module_file, want, "{name}'s op {pc}");
        }
    }
}

/// A frame's line is ITS OWN FILE's line. The root file carries forty
/// comment lines; the child's fn sits on `b`'s lines 2..27 — and so do
/// its ops. (On the number line they read 47..72: the root's line starts
/// added.)
#[test]
fn a_child_fn_positions_are_its_own_files_lines() {
    let root = format!(
        "{}import * as b from \"@/b\";\noffer function main() -> i64 {{\n    return b::zz_child_probe();\n}}\n",
        (0..40)
            .map(|i| format!("// filler {i}\n"))
            .collect::<String>()
    );
    let b = format!(
        "export function zz_child_probe() -> i64 {{\n{}    return p24;\n}}\n",
        pad(25)
    );
    let mut compiler = Compiler::new();
    compiler.add_pkg(pkg("app", &root, &[("b.rut", &b)]));
    let out = compiler.compile(&key("app")).graph;
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    let program = out.program.expect("the package links");
    let probe = program
        .funcs
        .iter()
        .find_map(|f| match f {
            rut_ir::program::Func::Rut(fc) if fc.name.as_ref() == "zz_child_probe" => Some(fc),
            _ => None,
        })
        .expect("the child fn is compiled");
    assert!(!probe.pos.is_empty());
    let b_lines = b.matches('\n').count() as u32 + 1;
    for &(line, _) in &probe.pos {
        assert!(
            line >= 1 && line <= b_lines,
            "got {line}, `b` has {b_lines} lines"
        );
    }
}
