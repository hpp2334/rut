//! The Doc pipeline's pins — the read doors, the nesting verdict's
//! once-only law, comment-chain attachment, and the parser's budget
//! fences observed through a cold parse. Moved from the in-crate block;
//! `DEEP_MSG` was a private const, so the two nesting pins compare
//! against the literal — a stronger pin (the test no longer follows the
//! const silently).

use rut_ast::lexer::span::Span;
use rut_ast::lexer::token::Tok;
use rut_ast::{Doc, ExprRef, Interner, ItemRef, StmtRef, TreeIndex};

fn doc(src: &str) -> Doc {
    Doc::parse(src.to_string(), &mut Interner::new())
}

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
fn the_fence_residue_is_the_token_under_an_error_node() {
    let d = doc("const ok = 1;\noops here\n");
    // the fence swallows `oops here` — the residue is the word under it
    let bad = Span::new(14, 23);
    assert_eq!(d.text(bad), "oops here");
    // the composition the consumer spells: the index lands on an
    // `ErrorNode`, the token under the cursor is the residue
    let index = TreeIndex::build(d.ast());
    let h = index.node_at(15).expect("the fence covers the garbage");
    assert!(
        h.is::<rut_ast::ErrorNode>(),
        "the fenced region is an ErrorNode, got {:?}",
        h.kind
    );
    let (span, name) = d.token_at(15).expect("the fence residue");
    assert_eq!(name, "oops");
    assert_eq!(span, Span::new(14, 18));
    // a real node at the cursor: the tree owns the answer (the index
    // lands on the ModuleConst — no residue read)
    assert!(
        !index.node_at(6).unwrap().is::<rut_ast::ErrorNode>(),
        "the `ok` ident sits in a ModuleConst"
    );
    // dead space (whitespace) is neither a fence nor a token: the
    // index answers the root module (the tree's window), the token
    // window answers nothing
    assert!(!index.node_at(13).unwrap().is::<rut_ast::ErrorNode>());
    assert_eq!(d.token_at(13), None);
}

#[test]
fn doc_chains_attach_at_shifted_offsets() {
    // the head changed above the chain: the fn carries the chain,
    // verbatim, at its shifted offsets
    let d = doc(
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
        vec!["/ adds one", "/ and two"],
        "the Go-convention chain attaches at the shifted offsets"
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
    // a multi-line `///` comment chain attaches whole, in source order
    let d = doc("/// first\n/// second\nconst a = 1;\n");
    assert_eq!(last_const_doc(&d), ["/ first", "/ second"]);

    // a one-blank-line gap after the closest row still attaches the chain
    let d = doc("/// first\n/// second\n\nconst a = 1;\n");
    assert_eq!(last_const_doc(&d), ["/ first", "/ second"]);

    // a blank line between chain rows stops at the closer row
    let d = doc("/// far\n\n/// near\nconst a = 1;\n");
    assert_eq!(last_const_doc(&d), ["/ near"]);

    // a block comment between the line comment and the decl breaks attachment
    let d = doc("/// doc\n/* gap */\nconst a = 1;\n");
    assert!(last_const_doc(&d).is_empty());

    // block comments never attach: only line comments do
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
fn broken_regions_and_their_repair_parse_cleanly() {
    // a fence between two good items
    let d = doc("const ok = 1;\noops here\nconst tail = 3;\n");
    assert!(!d.ast().is_clean());
    // the repaired source parses clean
    let d = doc("const ok = 1;\nconst fine = 2;\nconst tail = 3;\n");
    assert!(
        d.ast().is_clean(),
        "the repair parsed clean: {:?}",
        d.ast().errors()
    );
    // good source gains garbage mid-file
    let d = doc("const ok = 1;\n%%% garbage %%%\nconst tail = 3;\n");
    assert!(!d.ast().is_clean());
}

#[test]
fn the_nesting_verdict_stays_the_global_first_site() {
    let deep = |body: &str| {
        let mut inner = body.to_string();
        for _ in 0..70 {
            inner = format!("({inner})");
        }
        inner
    };
    let src0 = format!("const deep = {};\nconst later = 1;\n", deep("1"));
    let d = doc(&src0);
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
    // two deep sites in one file still keep the single global-first row
    let new = format!(
        "const deep = {};\nconst later = {};\n",
        deep("1"),
        deep("2")
    );
    let d = doc(&new);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one nesting row across the whole panel, not one per site"
    );
}

#[test]
fn left_deep_budget_fenced_construct_parses_cold() {
    // Parser-only fence (left-deep `+`, no lexer bracket depth): the
    // depth row is the one global-first verdict and the initializer is
    // a shallow fence slot (cold parse, one global-first row).
    let chain = |first: &str| format!("{first}{}", " + 1".repeat(100));
    let old = format!("const deep = {};\nconst after = 1;\n", chain("1"));
    let d = doc(&old);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row"
    );
    let new = format!("const deep = {};\nconst after = 1;\n", chain("2"));
    let d = doc(&new);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row"
    );
    let ast = d.ast();
    let items = ast.root().items(ast);
    let Some(ItemRef::ModuleConst(h)) = items
        .iter()
        .copied()
        .find(|it| matches!(it, ItemRef::ModuleConst(_)))
    else {
        panic!("the fenced const survives: {items:?}")
    };
    assert!(
        matches!(h.get(ast).init, ExprRef::Error(_)),
        "the shallow fenced initializer: {:?}",
        h.get(ast).init
    );
}

#[test]
fn statement_and_type_budget_fences_parse_cold() {
    // A statement-level fence (Let node depth counted).
    let deep = format!("a{}", ".b".repeat(63));
    let old = format!("function f() -> nil {{\n    let x = {deep};\n}}\n");
    let d = doc(&old);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row for the statement fence"
    );
    let new = old.replacen("let x = a.", "let x = b.", 1);
    let d = doc(&new);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row for the statement fence"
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

    // A type-in-expression fence (cast type depth + following ops).
    let old_ty = format!(
        "const x = 1 as {}int64{};\n",
        "?".repeat(62),
        " + 1".repeat(60)
    );
    let d = doc(&old_ty);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row for the type fence"
    );
    let new_ty = format!(
        "const x = 2 as {}int64{};\n",
        "?".repeat(62),
        " + 1".repeat(60)
    );
    let d = doc(&new_ty);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row for the type fence"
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
fn generic_and_break_budget_fences_parse_cold() {
    // Generic-argument depth in an expression path fences cold.
    let old = format!(
        "const x = Foo::<{}int64>(1){};\n",
        "?".repeat(62),
        " + 1".repeat(60)
    );
    let new = old.replacen("Foo::<", "Bar::<", 1);
    let d = doc(&old);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row for the generic fence"
    );
    let d = doc(&new);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row for the generic fence"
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

    // A break/continue statement inside the nested-if/lambda shape
    // carries the same one-row depth verdict.
    let nested = "if (true) { ".repeat(30);
    let close = "} ".repeat(30);
    let old = format!(
        "function f() -> nil {{ {nested}let x = function () {{ break; }}; let y = 1; {close} }}\n"
    );
    let new = old.replacen("let y = 1;", "let y = 2;", 1);
    let d = doc(&old);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row for the break fence"
    );
    let d = doc(&new);
    assert_eq!(
        d.ast()
            .errors()
            .iter()
            .filter(|e| e.message == "nesting too deep")
            .count(),
        1,
        "one depth row for the break fence"
    );
}

#[test]
fn an_open_fn_at_eof_carries_the_missing_closer_row() {
    let d = doc("function a() -> int32 {\n    let x = 1;\n");
    assert!(
        d.ast()
            .errors()
            .iter()
            .any(|e| e.message.contains("unclosed `{`") && e.message.contains("end of file")),
        "the open fn carries the missing-closer row: {:?}",
        d.ast().errors()
    );
    let d = doc("function a() -> int32 {\n    let x = 1;\n}\n");
    assert!(
        d.ast().is_clean(),
        "the closed fn parses clean: {:?}",
        d.ast().errors()
    );
}

#[test]
fn a_closing_brace_closes_the_open_fn() {
    let d = doc("function a() -> int32 {\n    let x = 1;\n");
    assert!(!d.ast().is_clean(), "the open fn is diagnosed");
    for src in [
        "function a() -> int32 {\n    let x = 1;\n}",
        "function a() -> int32 {\n    let x = 1;\n}\n",
    ] {
        let d = doc(src);
        assert!(
            d.ast().is_clean(),
            "the closing brace closes the open fn: {:?}",
            d.ast().errors()
        );
    }
}

#[test]
fn an_open_item_at_eof_carries_the_missing_closer_row() {
    // every brace-bodied root kind: the open item at EOF carries its
    // missing-closer diagnostic and the closing tail removes it
    let cases = [
        ("struct S {\n    public x: int32,\n", "}\n"),
        ("struct C {\n    x: int32,\n", "}\n"),
        ("enum E {\n    A,\n", "}\n"),
        ("interface I {\n    function m(self);\n", "}\n"),
        ("struct S {\n    function m(self) -> int32 {\n", "}\n}\n"),
        ("import { a,\n", "};\n"),
    ];
    for (src, tail) in cases {
        let d = doc(src);
        assert!(
            !d.ast().is_clean(),
            "the open item at EOF must carry a diagnostic: {src:?}"
        );
        let errors = d.ast().errors();
        let closed = doc(&format!("{src}{tail}"));
        if src.starts_with("import") {
            assert!(
                errors
                    .iter()
                    .any(|e| e.message.contains("expected an imported name")),
                "{src:?}: {errors:?}"
            );
            assert!(
                !closed
                    .ast()
                    .errors()
                    .iter()
                    .any(|e| e.message.contains("expected an imported name")),
                "{src:?}: the tail closes the import: {:?}",
                closed.ast().errors()
            );
        } else if src.starts_with("enum") {
            assert!(
                errors
                    .iter()
                    .any(|e| e.message.contains("expected an enum member")),
                "{src:?}: {errors:?}"
            );
            assert!(
                !closed
                    .ast()
                    .errors()
                    .iter()
                    .any(|e| e.message.contains("expected an enum member")),
                "{src:?}: the tail closes the enum: {:?}",
                closed.ast().errors()
            );
        } else {
            assert!(
                errors.iter().any(
                    |e| e.message.contains("unclosed `{`") && e.message.contains("end of file")
                ),
                "{src:?}: {errors:?}"
            );
            assert!(
                !closed
                    .ast()
                    .errors()
                    .iter()
                    .any(|e| e.message.contains("unclosed `{`")),
                "{src:?}: the tail closes the item: {:?}",
                closed.ast().errors()
            );
        }
    }
}

#[test]
fn a_missing_semicolon_item_is_diagnosed_until_closed() {
    // law 2's clean half over the `;`-terminated kinds: the missing-`;`
    // row clears when the semicolon arrives
    let cases = [
        ("type A = int32\n", ";\n"),
        ("import { A } from \"p\"\n", ";\n"),
        ("host function f()\n", ";\n"),
    ];
    for (src, tail) in cases {
        let d = doc(src);
        assert!(!d.ast().is_clean(), "a missing `;` is diagnosed: {src:?}");
        let closed = doc(&format!("{src}{tail}"));
        assert!(
            closed.ast().is_clean(),
            "the `;` closes the item: {src:?}: {:?}",
            closed.ast().errors()
        );
    }
}

#[test]
fn line_of_answers_every_byte_of_crlf_and_lone_cr_documents() {
    // CRLF: the CR and the LF that close a line both stay on the line
    // they close, and the line starts after the LF
    let d = doc("let a = 1;\r\nlet b = 22;\r\n");
    assert_eq!(d.len(), 25);
    assert_eq!(d.line_span(0), Span::new(0, 12));
    assert_eq!(d.line_span(1), Span::new(12, 25));
    assert_eq!(d.line_of(9), 0);
    assert_eq!(
        d.line_of(10),
        0,
        "the CR closing a line counts as its own end"
    );
    assert_eq!(
        d.line_of(11),
        0,
        "the LF completing the CRLF stays on the line it closes"
    );
    assert_eq!(d.line_of(12), 1);
    assert_eq!(d.line_of(22), 1);
    assert_eq!(d.line_of(23), 1, "the CRLF closing line 1 stays on line 1");
    assert_eq!(d.line_of(24), 1);
    assert_eq!(d.line_of(25), 2, "the empty last line");
    for byte in 0..=d.len() {
        let span = d.line_span(d.line_of(byte));
        assert!(
            span.lo <= byte && byte <= span.hi,
            "byte {byte} sits on the line spanning {span:?}"
        );
    }

    // lone CR: the same convention over the other line break
    let d = doc("let a = 1;\rlet b = 22;\r");
    assert_eq!(d.len(), 23);
    assert_eq!(d.line_span(0), Span::new(0, 11));
    assert_eq!(d.line_span(1), Span::new(11, 23));
    assert_eq!(d.line_of(9), 0);
    assert_eq!(
        d.line_of(10),
        0,
        "the lone CR closing a line counts as its own end"
    );
    assert_eq!(d.line_of(11), 1);
    assert_eq!(d.line_of(22), 1);
    assert_eq!(d.line_of(23), 2, "the empty last line");
    for byte in 0..=d.len() {
        let span = d.line_span(d.line_of(byte));
        assert!(
            span.lo <= byte && byte <= span.hi,
            "byte {byte} sits on the line spanning {span:?}"
        );
    }
}

#[test]
fn line_spans_tile_the_document_line_by_line() {
    // every line's span starts where the previous one ended, keeps its
    // own line break, and the last line ends at the text's length —
    // the lines tile the whole document exactly
    for src in [
        "let a = 1;\r\nlet b = 22;\r\n",
        "let a = 1;\rlet b = 22;\r",
        "const a = 1;\n\nconst b = 2;\n",
    ] {
        let d = doc(src);
        let last = d.line_of(d.len());
        let mut next_lo = 0;
        for line in 0..=last {
            let span = d.line_span(line);
            assert_eq!(
                span.lo, next_lo,
                "line {line} starts where the previous line ended"
            );
            assert!(
                span.lo < span.hi || line == last,
                "line {line} keeps its own line break: {span:?}"
            );
            next_lo = span.hi;
        }
        assert_eq!(next_lo, d.len(), "the lines tile the document exactly");
    }
}
