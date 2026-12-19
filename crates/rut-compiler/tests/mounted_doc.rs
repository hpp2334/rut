//! The mounted-doc law's behavior pins, through the public door: a
//! staged package is parsed ONCE at its mount — every file a segment of
//! the package doc's address space — and every lane reads that doc. What
//! that buys the user: each file is its own parse unit, so nothing
//! recovers across a file boundary (a real error in one child is
//! reported in THAT child, never in the next), a child may open with a
//! BOM (a document marker at its own byte 0), a CRLF child no longer
//! shifts the files after it, and the closure check's miss still names
//! the file the `use` was written in.

use rut_ast::Vis;
use rut_compiler::{Compiler, Manifest, ModSource, Mounted};

/// A staged package: the root file, then `(mod path, edge vis, text)`
/// children — each recorded as `<path>.rut`.
fn pkg(spec: &str, root: &str, children: &[(&str, Vis, &str)]) -> Mounted {
    Mounted {
        spec: spec.to_string(),
        body: root.to_string(),
        mods: children
            .iter()
            .map(|(path, vis, text)| {
                (
                    path.to_string(),
                    ModSource {
                        path: path.to_string(),
                        vis: *vis,
                        text: text.to_string(),
                        file: format!("{path}.rut"),
                    },
                )
            })
            .collect(),
        manifest: Manifest::lib(spec, &[]),
        ..Default::default()
    }
}

const ROOT: &str = "mod a;\nmod b;\n\npub fn root_fn() {\n    b::ok();\n}\n";
const B: &str = "pub fn ok() {}\n";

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
    compiler
        .mount(pkg(
            "app",
            ROOT,
            &[
                ("a", Vis::Pkg, "pub fn broken() {\n    let x = 1;\n"),
                ("b", Vis::Pkg, B),
            ],
        ))
        .expect("a legal mount");
    let out = compiler.compile("app");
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
    compiler
        .mount(pkg(
            "app",
            ROOT,
            &[
                ("a", Vis::Pkg, "pub fn broken() { let = ;"),
                ("b", Vis::Pkg, B),
            ],
        ))
        .expect("a legal mount");
    let out = compiler.compile("app");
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
    compiler
        .mount(pkg(
            "app",
            "mod a;\n\npub fn root_fn() {\n    a::ok();\n}\n",
            &[("a", Vis::Pub, "\u{FEFF}pub fn ok() {}\n")],
        ))
        .expect("a legal mount");
    let out = compiler.compile("app");
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    assert!(out.program.is_some());
}

/// A CRLF child shrinks under normalization; the files after it keep
/// their own places (the old offset table was raw-length based, so `b`'s
/// decls read as module `a`'s and the root's use refused). `b`'s own
/// error is reported in `b`, on `b`'s own line.
#[test]
fn a_crlf_child_file_does_not_move_the_next_file() {
    let b = "pub fn ok() {\n    let q = undefined_name;\n}\n";
    let mut compiler = Compiler::new();
    compiler
        .mount(pkg(
            "app",
            ROOT,
            &[
                (
                    "a",
                    Vis::Pkg,
                    "pub fn helper() {\r\n    let x = 1;\r\n    let y = 2;\r\n}\r\n",
                ),
                ("b", Vis::Pkg, b),
            ],
        ))
        .expect("a legal mount");
    let out = compiler.compile("app");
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
    let mut compiler = Compiler::new();
    compiler
        .mount(pkg(
            "app",
            "pub host fn top(x: i64) -> i64;\n",
            &[
                ("a", Vis::Pub, "pub host fn inner(x: i64) -> i64;\n"),
                ("b", Vis::Pub, "pub host fn gone(x: i64) -> i64;\nlet = ;\n"),
            ],
        ))
        .expect("a legal mount");
    let mut names: Vec<String> = compiler
        .host_rows("app")
        .iter()
        .map(|r| r.rel_name())
        .collect();
    names.sort();
    assert_eq!(names, vec!["a::inner".to_string(), "top".to_string()]);
    assert!(
        compiler.host_rows("nope").is_empty(),
        "an unmounted spec answers nothing"
    );
}

/// The session owns one name table: the walk borrows it and hands it
/// back, so a second compile over the same mounts rides the same ids.
#[test]
fn a_second_compile_rides_the_same_table() {
    let mut compiler = Compiler::new();
    compiler
        .mount(pkg(
            "app",
            ROOT,
            &[("a", Vis::Pkg, "pub fn a_fn() {}\n"), ("b", Vis::Pkg, B)],
        ))
        .expect("a legal mount");
    for _ in 0..2 {
        let out = compiler.compile("app");
        assert!(out.diags.is_empty(), "{:?}", out.diags);
        assert!(out.program.is_some());
    }
}

/// The closure check reads the same doc: a `use` in a child naming an
/// unmounted head refuses with the child-file message shape.
#[test]
fn closure_check_names_the_importing_file() {
    let mut compiler = Compiler::new();
    compiler
        .mount(pkg(
            "app",
            "mod imp;\npub fn root_fn() {}\n",
            &[("imp", Vis::Pub, "use missing::{Thing};\n")],
        ))
        .expect("a legal mount");
    let err = compiler
        .check_closure("app")
        .expect_err("the head is not offered")
        .to_string();
    assert!(err.starts_with("`app` (imp): "), "{err}");
    // and a root-level use keeps the bare shape
    let mut flat = Compiler::new();
    flat.mount(pkg("app", "use missing::{Thing};\n", &[]))
        .expect("a legal mount");
    let err = flat
        .check_closure("app")
        .expect_err("not offered")
        .to_string();
    assert!(
        !err.starts_with("`app` ("),
        "the root's miss carries no file prefix: {err}"
    );
}
