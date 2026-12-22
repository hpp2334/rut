//! Corpus conformance for the formatter — the round-trip
//! invariant realized over the four corpus trees (the parser's own
//! enumerator): every corpus file formats, the formatted text REPARSES
//! to a clean tree, and formatting is IDEMPOTENT
//! (`fmt(fmt(x)) == fmt(x)`). The corpus is the conformance suite, not
//! byte-frozen: the files keep their hand-written layout; only the
//! three laws above are asserted.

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
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../rut"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../benches/workloads"),
    ];
    let mut stack = roots.to_vec();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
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
                    ds.first().map(|d| d.msg.clone()).unwrap_or_default()
                ));
                continue;
            }
        };
        let reparsed = parse_with_recover(out.clone(), &mut Interner::new());
        if !reparsed.ast().is_clean() {
            failures.push(format!(
                "{}: FORMATTED text does not reparse: {}",
                f.display(),
                reparsed.ast().errors()[0].msg
            ));
            continue;
        }
        let out2 = match rut_fmt::format(&out, &rut_fmt::Style::default()) {
            Ok(o) => o,
            Err(ds) => {
                failures.push(format!(
                    "{}: fmt(fmt) refused: {}",
                    f.display(),
                    ds.first().map(|d| d.msg.clone()).unwrap_or_default()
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
pub interface Shape {
    fn area(self) -> f64;
}

interface Wrap<T> {
    fn unwrap_or(self, d: T) -> T;
}

struct Circle {
    r: f64;

    pub fn area(self) -> f64 { return self.r * 3.0; }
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
        out.contains("pub interface Shape {"),
        "vis prefix as spelled: {out}"
    );
    assert!(out.contains("interface Wrap<T> {"), "generics print: {out}");
    assert!(
        out.contains("struct Circle {") && out.contains("pub fn area(self) -> f64"),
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
        "struct Meters {\n    inner: f64;\n    pub fn get(self) -> f64 { return self.inner; }\n}\n";
    let out = rut_fmt::format(with_body, &rut_fmt::Style::default()).expect("fmt accepts it");
    assert!(out.contains("struct Meters {"), "{out}");
    assert!(out.contains("inner: f64;"), "{out}");
    assert!(out.contains("pub fn get(self) -> f64"), "{out}");
    let bare = "struct JsonI64 { inner: i64; }\n";
    let out = rut_fmt::format(bare, &rut_fmt::Style::default()).expect("fmt accepts it");
    assert!(out.contains("struct JsonI64 {"), "{out}");
    assert!(out.contains("inner: i64;"), "{out}");
}

/// a struct head prints its `requires` bounds.
#[test]
fn struct_requires_prints() {
    let src = "struct Box<K requires Hash> {\n    pub k: K;\n}\n";
    let out = rut_fmt::format(src, &rut_fmt::Style::default()).expect("fmt accepts it");
    assert!(out.contains("struct Box<K requires Hash> {"), "{out}");
}

/// a one-field struct body's trailing comment stays on the declaration
/// and the next item keeps its own line (the `end_el` pass must not be
/// skipped).
#[test]
fn one_field_body_trailing_comment_stays_on_the_decl() {
    let src = "struct M { inner: i64; fn f(self) -> i64 { return self.inner; }\n} // trailing note\nfn g() { }\n";
    let out = rut_fmt::format(src, &rut_fmt::Style::default()).expect("fmt accepts it");
    assert!(out.contains("} // trailing note"), "{out}");
    assert!(
        out.contains("// trailing note\nfn g()"),
        "the next item keeps its line: {out}"
    );
}

#[test]
fn fields_only_body_trailing_comment_stays_on_the_decl() {
    let src = "struct A { pub x: i32; } // trailing note\nfn g() { }\n";
    let out = rut_fmt::format(src, &rut_fmt::Style::default()).expect("fmt accepts it");
    assert!(out.contains("} // trailing note"), "{out}");
    assert!(
        !out.contains("x: i32; // trailing note"),
        "the comment belongs to the decl, not the last field: {out}"
    );
    assert!(
        out.contains("// trailing note\nfn g()"),
        "the next item keeps its line: {out}"
    );
}

/// The leaf law — a `*` on a use line is refused (the parser's
/// `STAR_MSG`); the ordinary leaves keep their spellings, and a clean
/// leaf-less group round-trips to a tree that is still leaf-less.
#[test]
fn use_leaves_round_trip_and_a_star_is_refused() {
    // the refusal: the same sentence, one diag, from the parse the
    // formatter refuses to guess at
    let err = rut_fmt::format("use pkg::*;\n", &rut_fmt::Style::default())
        .expect_err("a star is refused");
    assert_eq!(err.len(), 1, "exactly one diag: {err:?}");
    assert_eq!(
        err[0].msg,
        "there is no `*` in a `use` — a `use` names its leaves (`use pkg::{ A, B }`)"
    );
    // the top-level use law reaches the formatter the same way: a use
    // inside a body is one refusal, never a guess
    let err = rut_fmt::format("fn f() { use pkg::A; }\n", &rut_fmt::Style::default())
        .expect_err("a use inside a body is refused");
    assert_eq!(err.len(), 1, "exactly one diag: {err:?}");
    assert_eq!(
        err[0].msg,
        "`use` is a top-level declaration — imports and re-exports live at the top of a file, not inside a body"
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
    // the ordinary leaves keep their spellings
    assert_eq!(
        p("use pkg::{ helper, Widget };\n"),
        "use pkg::{ helper, Widget };\n",
        "the plain brace list is unchanged"
    );
    assert_eq!(
        p("use pkg::A;\n"),
        "use pkg::{ A };\n",
        "the flat single-name leaf still normalizes to braces"
    );
    // the empty group: a leaf-less use at a walked depth prints a group
    // that reparses to the same leaf-less tree (the round-trip is the
    // assertion — not the spacing)
    let out = p("use pkg::a::{ };\n");
    let q = parse_with_recover(out.clone(), &mut Interner::new());
    let ast = q.ast();
    let items = ast.root().items(ast);
    let Some(ItemRef::Use(h)) = items.iter().find(|i| matches!(i, ItemRef::Use(_))) else {
        panic!("the printed text reparses to a use: {out:?} / {items:?}")
    };
    let u = h.get(ast);
    let segs: Vec<&str> = u.path.iter().map(|s| q.text(s.span)).collect();
    assert_eq!(segs, vec!["pkg", "a"], "the path survives the round trip");
    assert!(u.names.is_empty(), "no leaf reappears: {out:?}");
}

/// `pub use` — the re-export: the printer spells the vis prefix, the
/// printed text reparses clean (with the vis back on the node), and
/// formatting is idempotent. A private `use` prints bare, unchanged.
#[test]
fn pub_use_round_trips_with_its_prefix() {
    let src = "\
pub use util::{ helper, Widget };
pub(pkg) use util::{ scoped };
use util::{ hidden };
";
    let p = parse_with_recover(src.to_string(), &mut Interner::new());
    assert!(
        p.ast().is_clean(),
        "the fixture must parse clean: {:?}",
        p.ast().errors()
    );
    let out = rut_fmt::format(src, &rut_fmt::Style::default()).expect("fmt accepts it");
    assert!(
        out.contains("pub use util::{ helper, Widget };"),
        "the pub prefix prints: {out}"
    );
    assert!(
        out.contains("pub(pkg) use util::{ scoped };"),
        "the scoped prefix prints: {out}"
    );
    let bare = out
        .lines()
        .find(|l| l.starts_with("use "))
        .unwrap_or_else(|| panic!("the private use prints bare: {out}"));
    assert_eq!(bare, "use util::{ hidden };", "{out}");
    let q = parse_with_recover(out.clone(), &mut Interner::new());
    assert!(
        q.ast().is_clean(),
        "the formatted text must reparse clean: {:?}",
        q.ast().errors()
    );
    let out2 = rut_fmt::format(&out, &rut_fmt::Style::default()).expect("fmt(fmt) accepts it");
    assert_eq!(out2, out, "formatting must be idempotent");
}
