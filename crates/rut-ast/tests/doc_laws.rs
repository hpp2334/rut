//! The Doc pipeline's pins — the read doors, edit ≡ cold, the nesting
//! verdict's once-only law, the survivor laws (law 2). Moved from the
//! in-crate block; `DEEP_MSG` was a private const, so the two nesting
//! pins compare against the literal — a stronger pin (the test no
//! longer follows the const silently).

use rut_ast::lexer::source::Edit;
use rut_ast::lexer::span::Span;
use rut_ast::lexer::token::Tok;
use rut_ast::{AstPrinter, Doc, ExprRef, Interner, ItemRef, StmtRef};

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
function area(w: int32, h: int32) -> int32 {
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
    let mut d = doc("/// adds one\n/// and two\nfunction inc(x: int64) -> int64 { x + 1 }\n");
    let old = d.text(d.span()).to_string();
    // the head changed above the chain: the fresh fn must carry the
    // chain, verbatim, at its shifted offsets
    assert_edit_cold(
        &mut d,
        &old,
        "const above = 1;\n/// adds one\n/// and two\nfunction inc(x: int64) -> int64 { x * 2 }\n",
    );
    let ast = d.ast();
    let items = ast.root().items(ast);
    let ItemRef::Fn(h) = items[items.len() - 1] else {
        panic!("the fn survives")
    };
    let text = d.text(d.span());
    assert_eq!(
        h.get(ast).doc.lines(text).collect::<Vec<_>>(),
        vec!["adds one", "and two"],
        "the Go-convention chain re-grafted from the refreshed table"
    );
}

fn last_const_doc(d: &Doc) -> Vec<String> {
    let ast = d.ast();
    let text = d.text(d.span());
    let Some(ItemRef::ModuleConst(h)) = ast.root().items(ast).last().copied() else {
        panic!("expected a trailing module const");
    };
    h.get(ast).doc.lines(text).map(str::to_string).collect()
}

#[test]
fn doc_chains_pin_attachment_edge_cases() {
    // a multi-line `///` chain attaches whole, in source order
    let d = doc("/// first\n/// second\nconst a = 1;\n");
    assert_eq!(last_const_doc(&d), ["first", "second"]);

    // a one-blank-line gap after the closest row still attaches the chain
    let d = doc("/// first\n/// second\n\nconst a = 1;\n");
    assert_eq!(last_const_doc(&d), ["first", "second"]);

    // a blank line between chain rows stops at the closer row
    let d = doc("/// far\n\n/// near\nconst a = 1;\n");
    assert_eq!(last_const_doc(&d), ["near"]);

    // a block comment between the line comment and the decl breaks attachment
    let d = doc("/// doc\n/* gap */\nconst a = 1;\n");
    assert!(last_const_doc(&d).is_empty());

    // block doc comments never attach: only line comments do
    let d = doc("/** doc */\nconst a = 1;\n");
    assert!(last_const_doc(&d).is_empty());

    // a line comment that does not start its line never attaches
    let d = doc("const before = 1; // trailing\nconst a = 1;\n");
    assert!(last_const_doc(&d).is_empty());

    // a comment at EOF with no code after it attaches to nothing
    let d = doc("const a = 1;\n/// eof\n");
    assert!(last_const_doc(&d).is_empty());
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
    let errors = d.ast().errors();
    assert_eq!(
        errors
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "the first parse trips the budget once: {errors:?}"
    );
    // the deep construct is a shallow fence, never a deep tree
    let items = d.ast().root().items(d.ast());
    let Some(ItemRef::ModuleConst(h)) = items
        .iter()
        .copied()
        .find(|it| matches!(it, ItemRef::ModuleConst(_)))
    else {
        panic!("the deep const item survives: {items:?}")
    };
    assert!(
        matches!(h.get(d.ast()).init, ExprRef::Error(_)),
        "the over-deep initializer is a fence slot: {:?}",
        h.get(d.ast()).init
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
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one nesting row across the whole panel, not one per parse"
    );
}

#[test]
fn editing_inside_a_budget_fenced_deep_construct_stays_cold() {
    // Parser-only fence (left-deep `+`, no lexer bracket depth): the
    // surviving depth row must keep the fresh reparse at the once-only
    // verdict (edit ≡ cold, one global-first row).
    let chain = |first: &str| format!("{first}{}", " + 1".repeat(100));
    let old = format!("const deep = {};\nconst after = 1;\n", chain("1"));
    let mut d = doc(&old);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row before the edit"
    );
    let new = format!("const deep = {};\nconst after = 1;\n", chain("2"));
    assert_edit_cold(&mut d, &old, &new);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row after the edit"
    );
    let ast = d.ast();
    let items = ast.root().items(ast);
    let Some(ItemRef::ModuleConst(h)) = items
        .iter()
        .copied()
        .find(|it| matches!(it, ItemRef::ModuleConst(_)))
    else {
        panic!("the fenced const survives the edit: {items:?}")
    };
    assert!(
        matches!(h.get(ast).init, ExprRef::Error(_)),
        "the reparse keeps the shallow fenced initializer: {:?}",
        h.get(ast).init
    );
}

#[test]
fn editing_inside_statement_and_type_budget_fences_stays_cold() {
    // A statement-level fence (Let node depth counted) edits cold.
    let deep = format!("a{}", ".b".repeat(63));
    let old = format!("function f() -> nil {{\n    let x = {deep};\n}}\n");
    let mut d = doc(&old);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row before the statement edit"
    );
    let new = old.replacen("let x = a.", "let x = b.", 1);
    assert_edit_cold(&mut d, &old, &new);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row after the statement edit"
    );
    let ast = d.ast();
    let items = ast.root().items(ast);
    let Some(ItemRef::Fn(fh)) = items
        .iter()
        .copied()
        .find(|it| matches!(it, ItemRef::Fn(_)))
    else {
        panic!("the fn survives: {items:?}");
    };
    let body = fh.get(ast).body.expect("fn body");
    assert!(
        body.get(ast)
            .stmts
            .iter()
            .any(|st| matches!(st, StmtRef::Error(_))),
        "the over-deep statement is fenced: {:?}",
        body.get(ast).stmts
    );

    // A type-in-expression fence (cast type depth + following ops)
    // edits cold too.
    let old_ty = format!(
        "const x = 1 as {}int64{};\n",
        "?".repeat(62),
        " + 1".repeat(60)
    );
    let mut d = doc(&old_ty);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row before the type edit"
    );
    let new_ty = format!(
        "const x = 2 as {}int64{};\n",
        "?".repeat(62),
        " + 1".repeat(60)
    );
    assert_edit_cold(&mut d, &old_ty, &new_ty);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row after the type edit"
    );
    let ast = d.ast();
    let items = ast.root().items(ast);
    let Some(ItemRef::ModuleConst(h)) = items
        .iter()
        .copied()
        .find(|it| matches!(it, ItemRef::ModuleConst(_)))
    else {
        panic!("the const survives: {items:?}");
    };
    assert!(
        matches!(h.get(ast).init, ExprRef::Error(_)),
        "the over-deep cast expression is fenced"
    );
}

#[test]
fn editing_inside_generic_and_break_budget_fences_stays_cold() {
    // Generic-argument depth in an expression path fences cold.
    let old = format!(
        "const x = Foo::<{}int64>(1){};\n",
        "?".repeat(62),
        " + 1".repeat(60)
    );
    let new = old.replacen("Foo::<", "Bar::<", 1);
    let mut d = doc(&old);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row before the generic edit"
    );
    assert_edit_cold(&mut d, &old, &new);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row after the generic edit"
    );
    let ast = d.ast();
    let items = ast.root().items(ast);
    let Some(ItemRef::ModuleConst(h)) = items
        .iter()
        .copied()
        .find(|it| matches!(it, ItemRef::ModuleConst(_)))
    else {
        panic!("the const survives: {items:?}");
    };
    assert!(
        matches!(h.get(ast).init, ExprRef::Error(_)),
        "the over-deep generic expression is fenced"
    );

    // A break/continue statement inside the nested-if/lambda shape edits
    // cold with the same one-row depth verdict.
    let nested = "if (true) { ".repeat(30);
    let close = "} ".repeat(30);
    let old = format!(
        "function f() -> nil {{ {nested}let x = function () {{ break; }}; let y = 1; {close} }}\n"
    );
    let new = old.replacen("let y = 1;", "let y = 2;", 1);
    let mut d = doc(&old);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row before the break edit"
    );
    assert_edit_cold(&mut d, &old, &new);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row after the break edit"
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
        "export host function f(x: int64) -> int64;\n".to_string(),
        &mut Interner::new(),
    );
    assert!(d.ast().is_clean(), "{:?}", d.ast().errors());
    let old = d.text(d.span()).to_string();
    let new = "export host function g(y: int64) -> int64;\n".to_string();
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
    let mut d = doc("function a() -> int32 {\n    let x = 1;\n");
    assert!(
        d.ast()
            .errors()
            .iter()
            .any(|e| e.message.contains("unclosed `{`") && e.message.contains("end of file")),
        "the open fn carries the missing-closer row: {:?}",
        d.ast().errors()
    );
    let old = d.text(d.span()).to_string();
    assert_edit_cold(&mut d, &old, "function a() -> int32 {\n    let x = 1;\n}\n");
}

#[test]
fn typing_a_closing_brace_at_eof_closes_the_open_fn() {
    // ground truth 9, typed one keystroke at a time: `}` first
    // (a true append at EOF — the M4 shape), then the newline —
    // every step ≡ cold
    let mut d = doc("function a() -> int32 {\n    let x = 1;\n");
    assert!(!d.ast().is_clean(), "the open fn is diagnosed");
    let old = d.text(d.span()).to_string();
    assert_edit_cold(&mut d, &old, &format!("{old}}}"));
    assert!(d.ast().is_clean(), "typing `}}` closes the open fn");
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
    // bolted-on tail items, no stale rows, ≡ cold. The open parse
    // now carries the missing-closer diagnostic (opener-owns-closer).
    let cases = [
        ("struct S {\n    public x: int32,\n", "}\n"),
        ("struct C {\n    x: int32,\n", "}\n"),
        ("enum E {\n    A,\n", "}\n"),
        ("interface I {\n    function m(self);\n", "}\n"),
        ("struct S {\n    function m(self) -> int32 {\n", "}\n}\n"),
        ("import { a,\n", "};\n"),
    ];
    for (src, tail) in cases {
        let mut d = doc(src);
        assert!(
            !d.ast().is_clean(),
            "the open item at EOF must carry a diagnostic: {src:?}"
        );
        let errors = d.ast().errors();
        if src.starts_with("import") {
            assert!(
                errors
                    .iter()
                    .any(|e| e.message.contains("expected an imported name")),
                "{src:?}: {errors:?}"
            );
        } else if src.starts_with("enum") {
            assert!(
                errors
                    .iter()
                    .any(|e| e.message.contains("expected an enum member")),
                "{src:?}: {errors:?}"
            );
        } else {
            assert!(
                errors.iter().any(
                    |e| e.message.contains("unclosed `{`") && e.message.contains("end of file")
                ),
                "{src:?}: {errors:?}"
            );
        }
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
        ("type A = int32\n", ";\n"),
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
