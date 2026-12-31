//! Corpus conformance for the formatter — the round-trip
//! invariant realized over the corpus trees (the parser's own
//! enumerator, including the engine surface tree at
//! `crates/rut-driver/builtin`): every corpus file formats, the
//! formatted text REPARSES to a clean tree, and formatting is
//! IDEMPOTENT (`fmt(fmt(x)) == fmt(x)`). The corpus is the conformance
//! suite, not byte-frozen: the files keep their hand-written layout;
//! only the three laws above are asserted.

mod common;

use common::span_free;
use rut_ast::parser::parse_with_recover;
use rut_ast::Interner;
use rut_ast::ItemRef;

fn corpus() -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let roots = [
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../demo/src/examples"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../pkgs"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/rut-driver/builtin"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../benches/workloads"),
    ];
    let mut stack = roots.to_vec();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let Ok(meta) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(p);
            } else if p.extension().map(|x| x == "rut").unwrap_or(false) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

#[test]
fn corpus_formats_reparse_clean_and_are_idempotent() {
    let files = corpus();
    assert!(
        files.len() >= 50,
        "expected the full corpus, found {}",
        files.len()
    );
    let mut failures = Vec::new();
    for f in &files {
        let src = std::fs::read_to_string(f).unwrap();
        // the parser's own gate first — the formatter's input law
        let base = parse_with_recover(src.clone(), &mut Interner::new());
        if !base.ast().is_clean() {
            failures.push(format!(
                "{}: does not parse at base ({} diags)",
                f.display(),
                base.ast().errors().len()
            ));
            continue;
        }
        let out = match rut_fmt::format(&src, &rut_fmt::Style::default()) {
            Ok(o) => o,
            Err(ds) => {
                failures.push(format!(
                    "{}: fmt refused: {}",
                    f.display(),
                    ds.first().map(|d| d.message.clone()).unwrap_or_default()
                ));
                continue;
            }
        };
        let reparsed = parse_with_recover(out.clone(), &mut Interner::new());
        if !reparsed.ast().is_clean() {
            failures.push(format!(
                "{}: FORMATTED text does not reparse: {}",
                f.display(),
                reparsed.ast().errors()[0].message
            ));
            continue;
        }
        let out2 = match rut_fmt::format(&out, &rut_fmt::Style::default()) {
            Ok(o) => o,
            Err(ds) => {
                failures.push(format!(
                    "{}: fmt(fmt) refused: {}",
                    f.display(),
                    ds.first().map(|d| d.message.clone()).unwrap_or_default()
                ));
                continue;
            }
        };
        if out2 != out {
            failures.push(format!(
                "{}: NOT idempotent (fmt(fmt(x)) != fmt(x))",
                f.display()
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "formatter corpus failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn corpus_dump_trees_match_through_format() {
    // the round-trip invariant itself: dump(parse(x)) == dump(parse(fmt(x)))
    // ignoring spans — the printed source parses to the SAME tree.
    // Literals need NO normalization: fmt reprints them VERBATIM as
    // span×src slices, so the dump's source-sliced spellings match
    // byte-for-byte — that byte-stability IS the point of the test.
    let files = corpus();
    let mut failures = Vec::new();
    for f in &files {
        let src = std::fs::read_to_string(f).unwrap();
        let p1 = parse_with_recover(src.clone(), &mut Interner::new());
        let want = span_free(&rut_ast::AstPrinter::text_of(&p1));
        let Ok(out) = rut_fmt::format(&src, &rut_fmt::Style::default()) else {
            continue; // covered by the other test's message
        };
        let p2 = parse_with_recover(out.clone(), &mut Interner::new());
        let got = span_free(&rut_ast::AstPrinter::text_of(&p2));
        if got != want {
            // find the first differing line for a readable failure
            let w: Vec<&str> = want.lines().collect();
            let g: Vec<&str> = got.lines().collect();
            let mut first = String::new();
            for i in 0..w.len().max(g.len()) {
                let a = w.get(i).copied().unwrap_or("<eof>");
                let b = g.get(i).copied().unwrap_or("<eof>");
                if a != b {
                    first = format!("line {}: `{}` != `{}`", i, a, b);
                    break;
                }
            }
            failures.push(format!("{}: dump trees differ: {}", f.display(), first));
        }
    }
    assert!(
        failures.is_empty(),
        "round-trip failures ({}):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// the declared-conformance law: an `interface` and the implementing
/// type body round-trip — the printed source reparses clean and
/// formatting is idempotent, and the printer spells the new forms
/// (`interface Name { .. }`, a type's methods in its own body).
#[test]
fn interface_and_body_methods_round_trip() {
    let src = "\
export interface Shape {
    function area(self) -> float64;
}

interface Wrap<T> {
    function unwrap_or(self, d: T) -> T;
}

struct Circle {
    r: float64;

    public function area(self) -> float64 { return self.r * 3.0; }
}
";
    let p = parse_with_recover(src.to_string(), &mut Interner::new());
    assert!(
        p.ast().is_clean(),
        "the fixture must parse clean: {:?}",
        p.ast().errors()
    );
    let out = rut_fmt::format(src, &rut_fmt::Style::default()).expect("fmt accepts it");
    assert!(
        out.contains("export interface Shape {"),
        "vis prefix as spelled: {out}"
    );
    assert!(out.contains("interface Wrap<T> {"), "generics print: {out}");
    assert!(
        out.contains("struct Circle {") && out.contains("public function area(self) -> float64"),
        "the body method prints in the type body: {out}"
    );
    assert!(!out.contains("impl "), "no impl spelling anywhere: {out}");
    let q = parse_with_recover(out.clone(), &mut Interner::new());
    assert!(
        q.ast().is_clean(),
        "the formatted text must reparse clean: {:?}",
        q.ast().errors()
    );
    let out2 = rut_fmt::format(&out, &rut_fmt::Style::default()).expect("fmt(fmt) accepts it");
    assert_eq!(out2, out, "formatting must be idempotent");
}

/// a braced one-field struct prints its fields and methods like any
/// struct body — the round-trip scenarios of the retired positional
/// spelling, folded into the ordinary corpus.
#[test]
fn one_field_body_prints_fields_then_methods() {
    let with_body =
        "struct Meters {\n    inner: float64;\n    public function get(self) -> float64 { return self.inner; }\n}\n";
    let out = rut_fmt::format(with_body, &rut_fmt::Style::default()).expect("fmt accepts it");
    assert!(out.contains("struct Meters {"), "{out}");
    assert!(out.contains("inner: float64;"), "{out}");
    assert!(
        out.contains("public function get(self) -> float64"),
        "{out}"
    );
    let bare = "struct JsonI64 { inner: int64; }\n";
    let out = rut_fmt::format(bare, &rut_fmt::Style::default()).expect("fmt accepts it");
    assert!(out.contains("struct JsonI64 {"), "{out}");
    assert!(out.contains("inner: int64;"), "{out}");
}

/// a struct head prints its `requires` bounds.
#[test]
fn struct_requires_prints() {
    let src = "struct Box<K requires Hash> {\n    public k: K;\n}\n";
    let out = rut_fmt::format(src, &rut_fmt::Style::default()).expect("fmt accepts it");
    assert!(out.contains("struct Box<K requires Hash> {"), "{out}");
}

/// a one-field struct body's trailing comment stays on the declaration
/// and the next item keeps its own line (the `end_el` pass must not be
/// skipped).
#[test]
fn one_field_body_trailing_comment_stays_on_the_decl() {
    let src = "struct M { inner: int64; function f(self) -> int64 { return self.inner; }\n} // trailing note\nfunction g() { }\n";
    let out = rut_fmt::format(src, &rut_fmt::Style::default()).expect("fmt accepts it");
    assert!(out.contains("} // trailing note"), "{out}");
    assert!(
        out.contains("// trailing note\nfunction g()"),
        "the next item keeps its line: {out}"
    );
}

#[test]
fn fields_only_body_trailing_comment_stays_on_the_decl() {
    let src = "struct A { public x: int32; } // trailing note\nfunction g() { }\n";
    let out = rut_fmt::format(src, &rut_fmt::Style::default()).expect("fmt accepts it");
    assert!(out.contains("} // trailing note"), "{out}");
    assert!(
        !out.contains("x: int32; // trailing note"),
        "the comment belongs to the decl, not the last field: {out}"
    );
    assert!(
        out.contains("// trailing note\nfunction g()"),
        "the next item keeps its line: {out}"
    );
}

/// The leaf law — a `*` without `as` is refused (P5); the ordinary
/// clauses keep their spellings, and a clean leaf-less edge
/// round-trips to a tree that is still leaf-less.
#[test]
fn import_edges_round_trip_and_a_bare_star_is_refused() {
    // the refusal: the same sentence, one diag, from the parse the
    // formatter refuses to guess at
    let err = rut_fmt::format("import * from \"pkg\";\n", &rut_fmt::Style::default())
        .expect_err("a bare star is refused");
    assert_eq!(err.len(), 1, "exactly one diag: {err:?}");
    assert_eq!(
        err[0].message,
        "a `*` names a namespace — `import * as name from \"…\"`"
    );
    // the top-level law reaches the formatter the same way: an import
    // inside a body is one refusal, never a guess
    let err = rut_fmt::format(
        "function f() { import { A } from \"pkg\"; }\n",
        &rut_fmt::Style::default(),
    )
    .expect_err("an import inside a body is refused");
    assert_eq!(err.len(), 1, "exactly one diag: {err:?}");
    assert_eq!(
        err[0].message,
        "`import` is a top-level declaration — imports and re-exports live at the top of a file, not inside a body"
    );
    let p = |src: &str| {
        let parsed = parse_with_recover(src.to_string(), &mut Interner::new());
        assert!(
            parsed.ast().is_clean(),
            "the fixture must parse clean: {:?}",
            parsed.ast().errors()
        );
        let out = rut_fmt::format(src, &rut_fmt::Style::default()).expect("fmt accepts it");
        let q = parse_with_recover(out.clone(), &mut Interner::new());
        assert!(
            q.ast().is_clean(),
            "the formatted text must reparse clean: {:?}",
            q.ast().errors()
        );
        let out2 = rut_fmt::format(&out, &rut_fmt::Style::default()).expect("fmt(fmt) accepts it");
        assert_eq!(out2, out, "formatting must be idempotent: {src:?}");
        out
    };
    // the ordinary clauses keep their spellings
    assert_eq!(
        p("import { helper, Widget } from \"pkg\";\n"),
        "import { helper, Widget } from \"pkg\";\n",
        "the plain brace list is unchanged"
    );
    // the empty list: a leaf-less edge prints a list that reparses to
    // the same leaf-less tree (the round-trip is the assertion — not
    // the spacing)
    let out = p("import { } from \"ink\";\n");
    let q = parse_with_recover(out.clone(), &mut Interner::new());
    let ast = q.ast();
    let items = ast.root().items(ast);
    let Some(ItemRef::Import(h)) = items.iter().find(|i| matches!(i, ItemRef::Import(_))) else {
        panic!("the printed text reparses to an import edge: {out:?} / {items:?}")
    };
    let d = h.get(ast);
    let rut_ast::ImportClause::Named(names) = &d.clause else {
        panic!("a named clause: {out:?}");
    };
    assert!(names.is_empty(), "no leaf reappears: {out:?}");
    assert!(d.closed, "the printed list closed");
}

/// the re-export edges: the printer spells the keyword's vis, the
/// printed text reparses clean (with the vis back on the node), and
/// formatting is idempotent. A private `import` prints bare, unchanged.
#[test]
fn export_edges_round_trip_with_their_vis() {
    let src = "\
export { helper, Widget } from \"util\";
export(pkg) { scoped } from \"util\";
import { hidden } from \"util\";
";
    let p = parse_with_recover(src.to_string(), &mut Interner::new());
    assert!(
        p.ast().is_clean(),
        "the fixture must parse clean: {:?}",
        p.ast().errors()
    );
    let out = rut_fmt::format(src, &rut_fmt::Style::default()).expect("fmt accepts it");
    assert!(
        out.contains("export { helper, Widget } from \"util\";"),
        "the re-export keyword prints: {out}"
    );
    assert!(
        out.contains("export(pkg) { scoped } from \"util\";"),
        "the scoped keyword prints: {out}"
    );
    let bare = out
        .lines()
        .find(|l| l.starts_with("import "))
        .unwrap_or_else(|| panic!("the private import prints bare: {out}"));
    assert_eq!(bare, "import { hidden } from \"util\";", "{out}");
    let q = parse_with_recover(out.clone(), &mut Interner::new());
    assert!(
        q.ast().is_clean(),
        "the formatted text must reparse clean: {:?}",
        q.ast().errors()
    );
    let out2 = rut_fmt::format(&out, &rut_fmt::Style::default()).expect("fmt(fmt) accepts it");
    assert_eq!(out2, out, "formatting must be idempotent");
}
