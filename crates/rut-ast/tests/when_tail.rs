//! Parser surface pins for the `when` tail promotion law: a `when`
//! immediately before its enclosing block's `}` (no `;`) is the
//! block's tail expression (`ExprRef::WhenExpr`); a trailing `;` keeps
//! the statement shape, and `return`/`let`/nested-block positions are
//! unchanged.

mod common;

use common::{last_fn_body, parse};

use rut_ast::{BlockNode, Doc, ExprRef, Handle, Lit, PatRef, StmtRef, UnOp};

fn fn_body(src: &str) -> (Doc, Handle<BlockNode>) {
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let body = last_fn_body(ast);
    (doc, body)
}

#[test]
fn tail_when_is_a_when_expression() {
    let (doc, body) =
        fn_body("function f(b: boolean) -> string { when (b) { true -> \"y\", else -> \"n\" } }");
    let ast = doc.ast();
    let b = body.get(ast);
    assert!(b.stmts.is_empty(), "the when is the tail, not a statement");
    let ExprRef::WhenExpr(wh) = b.tail.expect("the when tail") else {
        panic!("expected a when expression tail, got {:?}", b.tail);
    };
    assert_eq!(wh.get(ast).arms.len(), 2);
}

#[test]
fn when_followed_by_semicolon_stays_a_statement() {
    let (doc, diags) =
        parse("function f(b: boolean) -> string { when (b) { true -> \"y\", else -> \"n\" }; }");
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let b = last_fn_body(ast).get(ast);
    assert!(b.tail.is_none(), "the `;` discards the when");
    let StmtRef::When(wh) = b.stmts[0] else {
        panic!("expected the when statement, got {:?}", b.stmts[0]);
    };
    assert_eq!(wh.get(ast).arms.len(), 2);
}

#[test]
fn nil_pattern_parses_as_a_one_segment_path() {
    let (doc, body) =
        fn_body("function f(v: ?int32) -> int32 { when (v) { nil -> 1, else -> 0 } }");
    let ast = doc.ast();
    let ExprRef::WhenExpr(wh) = body.get(ast).tail.expect("the when tail") else {
        panic!("expected a when expression tail");
    };
    let PatRef::Path(ph) = wh.get(ast).arms[0].get(ast).pats[0] else {
        panic!("expected a path pattern");
    };
    let segs = &ph.get(ast).segs;
    assert_eq!(segs.len(), 1);
    assert_eq!(doc.text(segs[0].name.span), "nil");
}

#[test]
fn when_in_nested_block_tail_is_an_expression() {
    let (doc, body) = fn_body(
        "function f(a: boolean, b: boolean) -> string { if (a) { when (b) { true -> \"y\", else -> \"n\" } } else { \"z\" } }",
    );
    let ast = doc.ast();
    let StmtRef::If(ih) = body.get(ast).stmts[0] else {
        panic!("expected the if statement");
    };
    let then = ih.get(ast).then.get(ast);
    assert!(
        matches!(then.tail, Some(ExprRef::WhenExpr(_))),
        "the nested block's tail is the when expression, got {:?}",
        then.tail
    );
}

#[test]
fn return_when_still_parses_as_a_return() {
    let (doc, body) = fn_body(
        "function f(b: boolean) -> string { return when (b) { true -> \"y\", else -> \"n\" }; }",
    );
    let ast = doc.ast();
    let StmtRef::Return(rh) = body.get(ast).stmts[0] else {
        panic!(
            "expected a return statement, got {:?}",
            body.get(ast).stmts[0]
        );
    };
    let Some(v) = rh.get(ast).value else {
        panic!("a valued return");
    };
    assert!(matches!(v, ExprRef::WhenExpr(_)));
}

#[test]
fn when_in_a_let_initializer_is_unchanged() {
    let (doc, body) = fn_body(
        "function f(b: boolean) -> string { let w = when (b) { true -> \"y\", else -> \"n\" }; w }",
    );
    let ast = doc.ast();
    let StmtRef::Let(lh) = body.get(ast).stmts[0] else {
        panic!("expected the let statement");
    };
    assert!(matches!(lh.get(ast).init, ExprRef::WhenExpr(_)));
    assert!(matches!(body.get(ast).tail, Some(ExprRef::Path(_))));
}

#[test]
fn empty_when_arms_diagnose_at_the_closing_brace_and_keep_the_next_statement() {
    let src = "function f(b: boolean) { when (b) {} let y = 2; }";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "{diags:?}");
    let close = src.find("{}").unwrap() as u32 + 1;
    assert_eq!(
        diags[0].span,
        rut_ast::lexer::span::Span::new(close, close + 1)
    );
    assert_eq!(diags[0].message, "a `when` needs at least one arm");
    let ast = doc.ast();
    let body = last_fn_body(ast).get(ast);
    assert_eq!(body.stmts.len(), 2, "{:?}", body.stmts);
    let StmtRef::When(wh) = body.stmts[0] else {
        panic!("expected the when statement, got {:?}", body.stmts[0]);
    };
    assert!(wh.get(ast).arms.is_empty());
    assert!(matches!(body.stmts[1], StmtRef::Let(_)));
}

#[test]
fn negative_literal_pattern_is_a_negated_literal() {
    let (doc, body) =
        fn_body("function f(n: int32) -> string { when (n) { -1 -> \"n\", else -> \"p\" } }");
    let ast = doc.ast();
    let ExprRef::WhenExpr(wh) = body.get(ast).tail.expect("the when tail") else {
        panic!("expected a when expression tail");
    };
    let PatRef::Lit(lh) = wh.get(ast).arms[0].get(ast).pats[0] else {
        panic!("expected a literal pattern");
    };
    let ExprRef::Unary(uh) = lh.get(ast).expr else {
        panic!("expected a negated literal expression");
    };
    let u = uh.get(ast);
    assert_eq!(u.op, UnOp::Neg);
    let ExprRef::Lit(lit) = u.expr else {
        panic!("expected the negated literal leaf");
    };
    assert!(matches!(lit.get(ast).lit, Lit::Int(1, _)));
}
