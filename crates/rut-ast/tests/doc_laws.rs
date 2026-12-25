//! The Doc pipeline's pins — the read doors, edit ≡ cold, the nesting
//! verdict's once-only law, the survivor laws (law 2). Moved from the
//! in-crate block; `DEEP_MSG` was a private const, so the two nesting
//! pins compare against the literal — a stronger pin (the test no
//! longer follows the const silently).

use rut_ast::lexer::source::Edit;
use rut_ast::lexer::span::Span;
use rut_ast::lexer::token::Tok;
use rut_ast::{AstPrinter, Doc, Interner, ItemRef};

fn doc(src: &str) -> Doc {
    Doc::parse(src.to_string(), &mut Interner::new())
}

/// edit ≡ cold, the compact form: tokens, printed tree, flat panel
fn assert_edit_cold(doc: &mut Doc, old: &str, new: &str) {
    doc.edit(Edit::between(old, new), &mut Interner::new());
    let cold = Doc::parse(new.to_string(), &mut Interner::new());
    assert_eq!(
        doc.tokens_in(doc.span()),
        cold.tokens_in(cold.span()),
        "tokens ≡ cold lex: {old:?} -> {new:?}"
    );
    assert_eq!(
        AstPrinter::json_of(doc),
        AstPrinter::json_of(&cold),
        "tree ≡ cold parse: {old:?} -> {new:?}"
    );
    assert_eq!(
        doc.ast().errors(),
        cold.ast().errors(),
        "flat panel ≡ cold: {old:?} -> {new:?}"
    );
}

const TWO_FNS: &str = "\
function area(w: i32, h: i32) -> i32 {
    w * h
}

function main() -> nil {
    let x = area(2, 3);
    print(x);
}
";

#[test]
fn text_door_joins_and_line_questions_answer() {
    let d = doc("let a = 1;\nlet b = 22;\n");
    assert_eq!(d.len(), 23);
    assert_eq!(d.text(Span::new(4, 5)), "a");
    assert_eq!(d.text(d.span()), "let a = 1;\nlet b = 22;\n");
    assert_eq!(d.line_of(0), 0);
    assert_eq!(d.line_of(10), 0, "the newline closes its own line");
    assert_eq!(d.line_of(11), 1);
    assert_eq!(d.line_of(23), 2, "the empty last line");
    assert_eq!(d.line_span(0), Span::new(0, 11));
    assert_eq!(d.line_span(1), Span::new(11, 23));
    assert_eq!(d.line_span(2), Span::new(23, 23));
}

#[test]
fn tokens_in_is_a_window_not_a_harvest() {
    let d = doc("let a = 1;\nlet b = 22;\n");
    // one line's tokens
    let line1 = d.tokens_in(Span::new(11, 22));
    let kinds: Vec<&Tok> = line1.iter().map(|t| &t.tok).collect();
    assert_eq!(kinds.len(), 5, "{kinds:?}");
    assert_eq!(line1[1].span, Span::new(15, 16), "the `b` token");
    // the token's own span yields it
    assert_eq!(d.tokens_in(Span::new(15, 16)).len(), 1);
    // a whitespace gap yields none
    assert_eq!(d.tokens_in(Span::new(10, 11)).len(), 0);
    // the whole span is the whole stream (the Eof included)
    assert_eq!(d.tokens_in(d.span()).last().unwrap().tok, Tok::Eof);
}

#[test]
fn name_at_is_the_fence_residue() {
    let d = doc("const ok = 1;\noops here\n");
    // the fence swallows `oops here` — the residue is the word under it
    let bad = Span::new(14, 23);
    assert_eq!(d.text(bad), "oops here");
    let (span, name) = d.name_at(15).expect("the fence residue");
    assert_eq!(name, "oops");
    assert_eq!(span, Span::new(14, 18));
    // a real node at the cursor: the tree owns the answer (None here)
    assert_eq!(d.name_at(6), None, "the `ok` ident sits in a ModuleConst");
    // dead space (whitespace) is no fence either
    assert_eq!(d.name_at(13), None);
}

#[test]
fn an_edit_inside_a_fn_reparses_the_tail_not_the_file() {
    let mut d = doc(TWO_FNS);
    // the survivor keeps its SLOT — `area`'s handle is stable, the
    // tree below the module is untouched
    let before = d.ast().root().items(d.ast()).len();
    let old = d.text(d.span()).to_string();
    let new = old.replace("let x = area(2, 3);", "let x = area(20, 30);");
    assert_edit_cold(&mut d, &old, &new);
    let items = d.ast().root().items(d.ast());
    assert_eq!(items.len(), before, "two fns before, two after");
    assert_eq!(
        d.text(Span::new(0, 38)),
        TWO_FNS[..38.min(TWO_FNS.len())].to_string().as_str(),
        "the surviving head is byte-identical"
    );
}

#[test]
fn item_split_delete_and_append_stay_cold_equal() {
    let mut d = doc("let a = 1;\nlet b = 2;\n");
    let old = d.text(d.span()).to_string();
    // split: a new item between the two
    assert_edit_cold(&mut d, &old, "let a = 1;\nlet mid = 9;\nlet b = 2;\n");
    // delete the middle item
    let old = d.text(d.span()).to_string();
    assert_edit_cold(&mut d, &old, "let a = 1;\nlet b = 2;\n");
    // append at EOF
    let old = d.text(d.span()).to_string();
    assert_edit_cold(&mut d, &old, "let a = 1;\nlet b = 2;\nlet c = 3;\n");
    // delete everything (the tokens vanish; the Eof stays)
    let old = d.text(d.span()).to_string();
    assert_edit_cold(&mut d, &old, "\n");
    // and back from the empty document
    let old = d.text(d.span()).to_string();
    assert_edit_cold(&mut d, &old, "let z = 0;\n");
}

#[test]
fn an_edit_inside_a_literal_reanchors_the_window() {
    let mut d = doc("let s = r#\"\nline one\nline two\n\"#;\nlet n = 2;\n");
    let old = d.text(d.span()).to_string();
    assert_edit_cold(
        &mut d,
        &old,
        "let s = r#\"\nline one\nline TWO\n\"#;\nlet n = 2;\n",
    );
}

#[test]
fn the_eof_whitespace_corner_moves_only_the_module_span() {
    // inserting whitespace at EOF after a trailing newline: the
    // splice converges with an empty dirty range — no token, no
    // item changed, the module's span rides the longer Eof
    let mut d = doc("let a = 1;\n");
    let old = d.text(d.span()).to_string();
    let new = format!("{old}   ");
    d.edit(Edit::between(&old, &new), &mut Interner::new());
    let cold = doc(&new);
    assert_eq!(d.tokens_in(d.span()), cold.tokens_in(cold.span()));
    assert_eq!(
        AstPrinter::json_of(&d),
        AstPrinter::json_of(&cold),
        "only the module span moved"
    );
    // a pure no-op edit is a pure no-op
    let before = AstPrinter::json_of(&d);
    d.edit(Edit::between(&new, &new), &mut Interner::new());
    assert_eq!(AstPrinter::json_of(&d), before);
}

#[test]
fn doc_chains_regraft_after_an_edit_above() {
    let mut d = doc("/// adds one\nfunction inc(x: i64) -> i64 { x + 1 }\n");
    let old = d.text(d.span()).to_string();
    // the head changed: the fresh fn must carry the chain, verbatim
    assert_edit_cold(
        &mut d,
        &old,
        "/// adds one\nfunction inc(x: i64) -> i64 { x * 2 }\n",
    );
    let ast = d.ast();
    let items = ast.root().items(ast);
    let ItemRef::Fn(h) = items[items.len() - 1] else {
        panic!("the fn survives")
    };
    let text = d.text(d.span());
    assert_eq!(
        h.get(ast).doc.lines(text).collect::<Vec<_>>(),
        vec!["adds one"],
        "the Go-convention chain re-grafted from the refreshed table"
    );
}

#[test]
fn broken_regions_repair_and_refence_like_cold() {
    // a fence between two good items; the edit REPLACES the garbage
    let mut d = doc("const ok = 1;\noops here\nconst tail = 3;\n");
    assert!(!d.ast().is_clean());
    let old = d.text(d.span()).to_string();
    assert_edit_cold(
        &mut d,
        &old,
        "const ok = 1;\nconst fine = 2;\nconst tail = 3;\n",
    );
    assert!(
        d.ast().is_clean(),
        "the fence is gone, the repair parsed clean"
    );
    // and the other direction: good source gains garbage mid-file
    let old = d.text(d.span()).to_string();
    assert_edit_cold(
        &mut d,
        &old,
        "const ok = 1;\n%%% garbage %%%\nconst tail = 3;\n",
    );
    assert!(!d.ast().is_clean());
}

#[test]
fn the_nesting_verdict_stays_the_global_first_site() {
    // a surviving deep site BEFORE the boundary and a fresh one
    // after: the flat panel must report exactly the earlier row
    // (the once-only law, ≡ cold)
    let deep = |body: &str| {
        let mut inner = body.to_string();
        for _ in 0..70 {
            inner = format!("({inner})");
        }
        inner
    };
    let src0 = format!("const deep = {};\nconst later = 1;\n", deep("1"));
    let mut d = doc(&src0);
    assert!(
        d.ast().errors().iter().any(|e| e.msg == "nesting too deep"),
        "the first parse trips the budget once"
    );
    let old = d.text(d.span()).to_string();
    let new = format!(
        "const deep = {};\nconst later = {};\n",
        deep("1"),
        deep("2")
    );
    assert_edit_cold(&mut d, &old, &new);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.msg == "nesting too deep")
            .count(),
        1,
        "one nesting row across the whole panel, not one per parse"
    );
}

#[test]
fn stale_handles_die_loudly_not_lie() {
    let mut d = doc("const a = 1;\nconst b = 2;\n");
    let ast = d.ast();
    let items = ast.root().items(ast);
    let ItemRef::ModuleConst(h) = items[1] else {
        panic!()
    };
    // the edit deletes item b — its slot becomes a hole
    let old = d.text(d.span()).to_string();
    d.edit(Edit::between(&old, "const a = 1;\n"), &mut Interner::new());
    let err = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| h.get(d.ast())));
    assert!(
        err.is_err(),
        "a stale handle must panic, never read yesterday"
    );
}

#[test]
fn host_row_edits_reparse_cold_equal() {
    // a host-row document: the rows ride ordinary files — the edit
    // lane reparses them ≡ cold like any other item
    let mut d = Doc::parse(
        "export host function f(x: i64) -> i64;\n".to_string(),
        &mut Interner::new(),
    );
    assert!(d.ast().is_clean(), "{:?}", d.ast().errors());
    let old = d.text(d.span()).to_string();
    let new = "export host function g(y: i64) -> i64;\n".to_string();
    d.edit(Edit::between(&old, &new), &mut Interner::new());
    let cold = Doc::parse(new.clone(), &mut Interner::new());
    assert_eq!(
        d.ast().errors(),
        cold.ast().errors(),
        "same grammar, same verdicts"
    );
    assert_eq!(AstPrinter::json_of(&d), AstPrinter::json_of(&cold));
}

// ── law 2's pins: a survivor is a clean, closed item ──

#[test]
fn a_surviving_fn_body_ends_at_its_own_brace() {
    // a space at byte 34 of the two-fn file: the survivor's body
    // must end at its own `}`, exactly the cold parse's span
    let mut d = doc(TWO_FNS);
    let old = d.text(d.span()).to_string();
    let mut new = old.clone();
    new.insert(34, ' ');
    assert_edit_cold(&mut d, &old, &new);
    // and the corpus edit of ground truth 4 replayed: [870,876)
    // (`fer fn`) becomes `{`, so `offer fn` becomes `of{` — the
    // surviving `count` body's span must be the cold parse's, not
    // the old `offer`'s end
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../benches/workloads/binary-trees/src/index.rut");
    let src = std::fs::read_to_string(&path).expect("the binary-trees corpus file");
    let mut d = Doc::parse(src.clone(), &mut Interner::new());
    let new = format!("{}{{{}", &src[..870], &src[876..]);
    assert_edit_cold(&mut d, &src, &new);
}

#[test]
fn an_append_at_eof_after_a_fn_is_cold_equal() {
    // ground truth 9: the fn is still open at EOF — not a survivor;
    // the append must reparse it, not bolt a row onto the tail
    let mut d = doc("function a() -> i32 {\n    let x = 1;\n");
    let old = d.text(d.span()).to_string();
    assert_edit_cold(&mut d, &old, "function a() -> i32 {\n    let x = 1;\n}\n");
}

#[test]
fn typing_a_closing_brace_at_eof_closes_the_open_fn() {
    // ground truth 9, typed one keystroke at a time: `}` first
    // (a true append at EOF — the M4 shape), then the newline —
    // every step ≡ cold
    let mut d = doc("function a() -> i32 {\n    let x = 1;\n");
    let old = d.text(d.span()).to_string();
    assert_edit_cold(&mut d, &old, &format!("{old}}}"));
    let old = d.text(d.span()).to_string();
    assert_edit_cold(&mut d, &old, &format!("{old}\n"));
}

#[test]
fn a_damaged_items_rows_survive_an_edit_in_the_next_item() {
    // ground truth 8: the damaged use's recovery row lands ON the
    // next item's first token — the boundary must move back so the
    // reparse re-derives it, exactly as a cold parse holds it
    // the damaged edge: the `;` missing — the recovery row lands ON
    // the next item's first token
    let mut d = doc("import { Logger } from \"ink\"\nfunction b() {}\n");
    assert!(!d.ast().is_clean());
    let old = d.text(d.span()).to_string();
    assert_edit_cold(
        &mut d,
        &old,
        "import { Logger } from \"ink\"\nfunction bb() {}\n",
    );
}

#[test]
fn an_open_item_at_eof_is_not_a_survivor() {
    // law 2 over every brace-bodied root kind: typing the item's
    // closing text at EOF reparses the open item whole — no
    // bolted-on tail items, no stale rows, ≡ cold
    let cases = [
        ("struct S {\n    public x: i32,\n", "}\n"),
        ("struct C {\n    x: i32,\n", "}\n"),
        ("enum E {\n    A,\n", "}\n"),
        ("interface I {\n    function m(self);\n", "}\n"),
        ("struct S {\n    function m(self) -> i32 {\n", "}\n}\n"),
        ("import { a,\n", "};\n"),
    ];
    for (src, tail) in cases {
        let mut d = doc(src);
        let new = format!("{src}{tail}");
        assert_edit_cold(&mut d, src, &new);
    }
}

#[test]
fn a_damaged_last_semi_item_is_not_a_survivor() {
    // law 2's clean half over the `;`-terminated kinds: the old
    // parse holds the missing-`;` row AT the append point — the
    // damaged last item is not a survivor; the append reparses it
    // whole instead of keeping the stale row and bolting a fence
    // on (each spelling watched red at 859ed547)
    let cases = [
        ("type A = i32\n", ";\n"),
        ("let a = 1\n", ";\n"),
        ("import { A } from \"p\"\n", ";\n"),
        ("host function f()\n", ";\n"),
    ];
    for (src, tail) in cases {
        let mut d = doc(src);
        let new = format!("{src}{tail}");
        assert_edit_cold(&mut d, src, &new);
    }
}
