//! THE ONE HEAD LAW and THE LET-RUNG LAW, pinned through the one parse
//! entry and the tree's typed reads.
//!
//! The head table answers through its answer type's doors:
//! `ItemHead::is_decl_head` (the sync boundary — a NAMED
//! block-boundary head) and `ItemHead::decl_kind` (the
//! statement-position refusal — named or not), both doors on the
//! table's answer; `function (` is `ItemHead::None` (the closure
//! head). The let rung: a `let`/`const` whose name parsed is a real
//! `LetStmtNode` — the damage is an `Error` in the broken slot; no
//! typed/untyped distinction.

mod common;

use common::parse;

use rut_ast::{ExprRef, ItemRef, StmtRef, TyRef};

fn first_fn_body_stmts(
    doc: &rut_ast::Doc,
) -> (Vec<rut_ast::StmtRef>, rut_ast::Handle<rut_ast::BlockNode>) {
    let ast = doc.ast();
    let ItemRef::Fn(fh) = ast.root().items(ast)[0] else {
        panic!("the fn item survives");
    };
    let body = fh.get(ast).body.expect("the fn body");
    let stmts = body.get(ast).stmts.clone();
    (stmts, body)
}

#[test]
fn the_closure_head_is_no_item_head_in_a_body() {
    // `function (` at statement position is the closure expression: the
    // table answers `None`, the statement parses clean, the bare `;`
    // after it stays an ordinary empty statement
    let src = "function f() -> nil { function (x) { return x; }; }\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "the closure parses clean: {diags:?}");
    let (stmts, _body) = first_fn_body_stmts(&doc);
    assert!(
        matches!(stmts[0], StmtRef::Expr(ExprRef::Lambda(_))),
        "the closure is the statement's expression: {:?}",
        stmts[0]
    );
}

#[test]
fn the_parenthesized_closure_is_unchanged() {
    // the before/after parity case: a parenthesized closure call was
    // never an item head and parses exactly as before
    let src = "function f() -> nil { (function (x) { return x; })(1); }\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "no rows: {diags:?}");
    let (stmts, _body) = first_fn_body_stmts(&doc);
    assert!(
        matches!(stmts[0], StmtRef::Expr(ExprRef::Call(_))),
        "the call survives: {:?}",
        stmts[0]
    );
}

#[test]
fn the_async_declaration_head_still_refuses_inside_a_body() {
    // the closure exemption is `function (` alone — a named `async
    // function` head is still a declaration, refused once at `async`
    let src = "async function outer() { async function inner() { return 1; } }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one refusal row: {diags:?}");
    assert_eq!(
        diags[0].message,
        "a `function` declaration cannot appear inside a body"
    );
    assert_eq!(
        diags[0].span.text(doc.text(doc.span())),
        "async",
        "the row sits at the head keyword"
    );
}

#[test]
fn the_closure_head_answers_none_after_export_too() {
    // `export function (` is no declaration at module scope either —
    // the table answers `None`, so only error rows and no fn item
    let src = "export function (x) { return x; }\n";
    let (doc, diags) = parse(src);
    assert!(!diags.is_empty(), "error rows only: {diags:?}");
    let ast = doc.ast();
    for i in ast.root().items(ast) {
        assert!(!matches!(i, ItemRef::Fn(_)), "no FnNode in items: {:?}", i);
    }
}

#[test]
fn the_let_rung_keeps_the_binding_on_a_failed_init() {
    // `let x = ;` — the statement keeps its node: a real `LetStmt`
    // with an Error init slot, one located row, and the binding row
    // the locals pass records
    let src = "function f() -> nil { let x = ; return x; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one row: {diags:?}");
    assert_eq!(diags[0].message, "expected an expression, found `;`");
    let (stmts, _body) = first_fn_body_stmts(&doc);
    let ast = doc.ast();
    let StmtRef::Let(h) = stmts[0] else {
        panic!("the let keeps its node: {:?}", stmts[0]);
    };
    let init = h.get(ast).init;
    let ExprRef::Error(eh) = init else {
        panic!("the damage is the Error slot: {init:?}");
    };
    assert_eq!(
        eh.get(ast).diags[0].message,
        "expected an expression, found `;`",
        "the Error slot carries the row"
    );
    // the binding row (a Let row whose init is that Error) is the LSP's
    // per-file record now — its pins ride the envelope suites
    // (rut-lsp `definition::a_failed_let_init_still_jumps_to_the_let`)
    assert!(
        matches!(stmts[1], StmtRef::Return(_)),
        "the return follows: {:?}",
        stmts[1]
    );
}

#[test]
fn the_let_rung_keeps_a_parsed_annotation() {
    // the typed twin: the same shape with the annotation kept
    let src = "function f() -> nil { let x: int32 = ; return x; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one row: {diags:?}");
    assert_eq!(diags[0].message, "expected an expression, found `;`");
    let (stmts, _body) = first_fn_body_stmts(&doc);
    let ast = doc.ast();
    let StmtRef::Let(h) = stmts[0] else {
        panic!("the let keeps its node: {:?}", stmts[0]);
    };
    let TyRef::Path(th) = h.get(ast).ty.expect("the annotation kept") else {
        panic!("the annotation is a path");
    };
    assert_eq!(doc.text(th.get(ast).segs[0].name.span), "int32");
    assert!(
        matches!(h.get(ast).init, ExprRef::Error(_)),
        "the init is the Error slot"
    );
    // the row's kept annotation is the LSP's record now — its pin rides
    // the envelope suite
    // (rut-lsp `hover::a_failed_init_let_hover_shows_the_written_annotation`)
}

#[test]
fn the_let_rung_keeps_the_binding_at_eof() {
    // `let x = <EOF>` — the statement keeps its node with an Error
    // init slot, the binding row records x, and the block's own
    // unclosed `{` row is present
    let src = "function f() -> nil { let x = ";
    let (doc, diags) = parse(src);
    let (stmts, _body) = first_fn_body_stmts(&doc);
    let ast = doc.ast();
    let StmtRef::Let(h) = stmts[0] else {
        panic!("the let keeps its node: {:?}", stmts[0]);
    };
    assert_eq!(doc.text(h.get(ast).name.span), "x");
    assert!(
        matches!(h.get(ast).init, ExprRef::Error(_)),
        "the init is the Error slot"
    );
    // the binding row for x (the zero-width scope at EOF) is the LSP's
    // record now — its source-end-hole pin rides the envelope suite
    // (rut-lsp `definition::the_source_end_hole_resolves_the_kept_let_at_eof`)
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.message.contains("unclosed `{`"))
            .count(),
        1,
        "the one unclosed-brace row: {diags:?}"
    );
}

#[test]
fn the_let_rung_keeps_the_binding_on_a_failed_annotation() {
    // `let x: = ;` — the annotation rung failed: the statement keeps
    // its node with no type and an Error init slot
    let src = "function f() -> nil { let x: = ; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one row: {diags:?}");
    let (stmts, _body) = first_fn_body_stmts(&doc);
    let ast = doc.ast();
    let StmtRef::Let(h) = stmts[0] else {
        panic!("the let keeps its node: {:?}", stmts[0]);
    };
    assert!(h.get(ast).ty.is_none(), "no annotation survived");
    assert!(
        matches!(h.get(ast).init, ExprRef::Error(_)),
        "the init is the Error slot"
    );
    // the binding row is the LSP's record now — its pin rides the
    // envelope suite
    // (rut-lsp `completion::a_failed_annotation_lets_row_shows_after_its_semicolon`)
}

#[test]
fn an_unnamed_head_no_longer_closes_the_block() {
    // the unified boundary predicate's consequence: `struct {` inside
    // a body is an unnamed head — not a sync boundary — so the block
    // does NOT hand the cursor back to the module frame; the statement
    // frame refuses the declaration once at `struct`, the recovery
    // consumes the balanced body, and the block survives unclosed with
    // the broken statement fenced inside it
    let src = "function f() -> nil { struct { x: int32 }";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 2, "refusal + unclosed brace: {diags:?}");
    assert_eq!(
        diags[0].message,
        "a `struct` declaration cannot appear inside a body"
    );
    assert_eq!(
        diags[0].span.text(doc.text(doc.span())),
        "struct",
        "the refusal sits at the head keyword"
    );
    assert!(
        diags[1].message.contains("unclosed `{`"),
        "the unclosed-brace row: {diags:?}"
    );
    let (stmts, body) = first_fn_body_stmts(&doc);
    let ast = doc.ast();
    assert_eq!(stmts.len(), 1, "one fenced statement: {stmts:?}");
    assert!(
        matches!(stmts[0], StmtRef::Error(_)),
        "the broken declaration is the Error: {:?}",
        stmts[0]
    );
    assert!(!body.get(ast).closed, "the block never closed");
}
