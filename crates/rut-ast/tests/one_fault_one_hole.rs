//! THE INITIALIZER LAW — one fault, one hole: a `let`/`const`
//! initializer's expression frame that fails having consumed NOTHING owns
//! its fault token. The token is the initializer's first, never a
//! statement head, so the statement takes its recovery transaction to the
//! `;` (`FenceKind::Expr`, `Boundary::Semicolon`) and the tree keeps ONE
//! hole. An initializer that consumed at least one token may leave its
//! fault token to the next statement (the fault table answers as
//! before); a closer or `Eof` keeps the cursor as today.

mod common;

use common::{first_fn_body, parse};

use rut_ast::{BlockNode, ExprRef, Handle, StmtRef};

/// the panel row — `(span, message)` spelled once for the assertions
fn row(doc: &rut_ast::Doc, i: usize) -> (rut_ast::Span, String) {
    let d = &doc.ast().errors()[i];
    (d.span, d.message.clone())
}

/// the block's `let x` hole: a real `LetStmt` whose init is the one
/// Error slot covering `[let .. ;]` and carrying exactly `rows`
fn assert_let_with_error_init(
    doc: &rut_ast::Doc,
    body: Handle<BlockNode>,
    i: usize,
    name: &str,
    init_text: &str,
    row_idx: usize,
) {
    let ast = doc.ast();
    let StmtRef::Let(h) = body.get(ast).stmts[i] else {
        panic!(
            "stmts[{i}] is the let with the hole: {:?}",
            body.get(ast).stmts[i]
        );
    };
    let n = h.get(ast);
    assert_eq!(doc.text(n.name.span), name, "stmts[{i}] binds {name}");
    let ExprRef::Error(err) = n.init else {
        panic!("stmts[{i}]: the init is the Error slot: {:?}", n.init);
    };
    let e = err.get(ast);
    assert_eq!(
        doc.text(e.span),
        init_text,
        "stmts[{i}]: the Error slot covers the statement through its `;`"
    );
    let (span, message) = row(doc, row_idx);
    assert_eq!(
        e.diags.len(),
        1,
        "stmts[{i}]: the one fault diag rides the slot"
    );
    assert_eq!(e.diags[0].span, span, "stmts[{i}]: the slot's row span");
    assert_eq!(
        e.diags[0].message, message,
        "stmts[{i}]: the slot's row message"
    );
}

#[test]
fn an_initializer_that_consumed_nothing_owns_its_fault_token() {
    let src = "function f() {\n    let x = Self.foo;\n    let y = 2;\n}\n";
    let (doc, diags) = parse(src);
    // the panel is unchanged: one row at the `Self` token
    assert_eq!(diags.len(), 1, "one row: {diags:?}");
    let self_at = src.find("Self").unwrap() as u32;
    assert_eq!(
        row(&doc, 0),
        (
            rut_ast::Span::new(self_at, self_at + 4),
            "expected a path segment, found `Self`".to_string()
        )
    );
    // ONE hole: the block holds exactly two statements, both lets
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let b = body.get(ast);
    assert_eq!(
        b.stmts.len(),
        2,
        "no row-less tail statement: {:?}",
        b.stmts
    );
    assert_let_with_error_init(&doc, body, 0, "x", "let x = Self.foo;", 0);
    let StmtRef::Let(y) = b.stmts[1] else {
        panic!("the next let survives: {:?}", b.stmts[1]);
    };
    assert_eq!(doc.text(y.get(ast).name.span), "y");
    assert!(!matches!(y.get(ast).init, ExprRef::Error(_)));
    assert!(b.closed);
}

#[test]
fn the_typed_twin_takes_the_same_one_hole_shape() {
    // the annotation parsed, the initializer's frame consumed nothing:
    // the same recovery to the `;`, the annotation kept on the node
    let src = "function f() {\n    let x: Self = Self.foo;\n    let y = 2;\n}\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one row: {diags:?}");
    let self_at = src.find("= Self").unwrap() as u32 + 2;
    assert_eq!(
        row(&doc, 0),
        (
            rut_ast::Span::new(self_at, self_at + 4),
            "expected a path segment, found `Self`".to_string()
        )
    );
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let b = body.get(ast);
    assert_eq!(
        b.stmts.len(),
        2,
        "no row-less tail statement: {:?}",
        b.stmts
    );
    assert_let_with_error_init(&doc, body, 0, "x", "let x: Self = Self.foo;", 0);
    let StmtRef::Let(h) = b.stmts[0] else {
        panic!("the let keeps its node");
    };
    assert!(h.get(ast).ty.is_some(), "the parsed annotation survives");
    let StmtRef::Let(y) = b.stmts[1] else {
        panic!("the next let survives: {:?}", b.stmts[1]);
    };
    assert_eq!(doc.text(y.get(ast).name.span), "y");
}

#[test]
fn a_bare_self_initializer_takes_the_same_one_hole_shape() {
    // today the kept cursor re-read `Self;` as its own statement — a
    // row-less second hole; the law folds it into the let's own hole
    let src = "function f() {\n    let x = Self;\n    let y = 2;\n}\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one row: {diags:?}");
    let self_at = src.find("Self").unwrap() as u32;
    assert_eq!(
        row(&doc, 0),
        (
            rut_ast::Span::new(self_at, self_at + 4),
            "expected a path segment, found `Self`".to_string()
        )
    );
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let b = body.get(ast);
    assert_eq!(
        b.stmts.len(),
        2,
        "no row-less tail statement: {:?}",
        b.stmts
    );
    assert_let_with_error_init(&doc, body, 0, "x", "let x = Self;", 0);
    let StmtRef::Let(y) = b.stmts[1] else {
        panic!("the next let survives: {:?}", b.stmts[1]);
    };
    assert_eq!(doc.text(y.get(ast).name.span), "y");
}

#[test]
fn the_semicolon_fault_token_keeps_its_shape() {
    // `let x = ;` took the recover transaction before the law — it still
    // does (the fault token is a tail token, never a statement head)
    let src = "function f() {\n    let x = ;\n    let y = 2;\n}\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one row: {diags:?}");
    let semi_at = src.find(';').unwrap() as u32;
    assert_eq!(
        row(&doc, 0),
        (
            rut_ast::Span::new(semi_at, semi_at + 1),
            "expected an expression, found `;`".to_string()
        )
    );
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let b = body.get(ast);
    assert_eq!(b.stmts.len(), 2, "{:?}", b.stmts);
    assert_let_with_error_init(&doc, body, 0, "x", "let x = ;", 0);
    let StmtRef::Let(y) = b.stmts[1] else {
        panic!("the next let survives: {:?}", b.stmts[1]);
    };
    assert_eq!(doc.text(y.get(ast).name.span), "y");
}

#[test]
fn the_eof_fault_token_keeps_the_cursor() {
    // the `Eof` arm of the fault table is unconditional — the unfinished
    // let keeps its cursor so the enclosing block's own unclosed-brace
    // row still lands
    let src = "function f() -> nil { let x = ";
    let (doc, diags) = parse(src);
    assert_eq!(
        diags.len(),
        2,
        "the Eof row and the unclosed-brace row: {diags:?}"
    );
    assert_eq!(
        row(&doc, 0),
        (
            rut_ast::Span::new(30, 30),
            "expected an expression, found end of file".to_string()
        )
    );
    assert_eq!(
        row(&doc, 1),
        (
            rut_ast::Span::new(20, 21),
            "unclosed `{` — expected `}` before end of file".to_string()
        )
    );
    let ast = doc.ast();
    let body = first_fn_body(ast);
    assert_let_with_error_init(&doc, body, 0, "x", "let x =", 0);
    assert!(!body.get(ast).closed, "the body stays unclosed at Eof");
}

#[test]
fn an_initializer_that_consumed_a_token_keeps_its_fault_token() {
    // the map body: the initializer consumed `map::<string, int32`, so
    // the fault table answers as before — the kept `{` re-reads at
    // statement position and the three rows/three holes stand
    let src = "function f() {\n    let m = map::<string, int32 { \"a\": 1 };\n    let y = 2;\n}\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 3, "three rows: {diags:?}");
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let b = body.get(ast);
    assert_eq!(b.stmts.len(), 4, "{:?}", b.stmts);
    assert_let_with_error_init(&doc, body, 0, "m", "let m = map::<string, int32", 0);
    // the kept `{` re-reads at statement position: the standalone-block
    // refusal's own recover transaction covers the balanced record body,
    // the stray `;` is one row-sized hole, `y` survives
    let StmtRef::Error(body_hole) = b.stmts[1] else {
        panic!("stmts[1] is the re-read record body: {:?}", b.stmts[1]);
    };
    assert_eq!(
        doc.text(body_hole.get(ast).span),
        "{ \"a\": 1 }",
        "stmts[1] span"
    );
    assert_eq!(
        body_hole.get(ast).diags.len(),
        1,
        "stmts[1] carries its row"
    );
    assert_eq!(
        body_hole.get(ast).diags[0].message,
        "a standalone block is not a statement — blocks belong to if/while/for/function/when"
    );
    let StmtRef::Error(semi_hole) = b.stmts[2] else {
        panic!("stmts[2] is the stray `;`: {:?}", b.stmts[2]);
    };
    assert_eq!(doc.text(semi_hole.get(ast).span), ";", "stmts[2] span");
    assert_eq!(
        semi_hole.get(ast).diags.len(),
        1,
        "stmts[2] carries its row"
    );
    assert_eq!(
        semi_hole.get(ast).diags[0].message,
        "expected an expression, found `;`"
    );
    let StmtRef::Let(y) = b.stmts[3] else {
        panic!("the next let survives: {:?}", b.stmts[3]);
    };
    assert_eq!(doc.text(y.get(ast).name.span), "y");
}

#[test]
fn a_consumed_initializer_that_completes_never_reaches_the_law() {
    // `let x = a b;`: the initializer consumed `a` and COMPLETED — the
    // fault is the `;` expectation, never a frame failure — so the law
    // does not apply: the let keeps its `a`, `b;` is the next statement
    let src = "function f() {\n    let x = a b;\n    let y = 2;\n}\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one row: {diags:?}");
    let b_at = src.find(" b;").unwrap() as u32 + 1;
    assert_eq!(
        row(&doc, 0),
        (
            rut_ast::Span::new(b_at, b_at + 1),
            "expected `;`, found `b`".to_string()
        )
    );
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let b = body.get(ast);
    assert_eq!(b.stmts.len(), 3, "{:?}", b.stmts);
    let StmtRef::Let(h) = b.stmts[0] else {
        panic!("the let keeps its node: {:?}", b.stmts[0]);
    };
    let ExprRef::Path(p) = h.get(ast).init else {
        panic!("the completed init survives: {:?}", h.get(ast).init);
    };
    assert_eq!(doc.text(p.span(ast)), "a", "the init is `a`");
    let StmtRef::Expr(next) = b.stmts[1] else {
        panic!("`b;` is the next statement: {:?}", b.stmts[1]);
    };
    let ExprRef::Path(bp) = next else {
        panic!("the next statement is `b`: {next:?}");
    };
    assert_eq!(doc.text(bp.span(ast)), "b");
    let StmtRef::Let(y) = b.stmts[2] else {
        panic!("the last let survives: {:?}", b.stmts[2]);
    };
    assert_eq!(doc.text(y.get(ast).name.span), "y");
}
