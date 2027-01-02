//! Recovery state-machine pins: one diagnostic per fault, balanced
//! recovery preserving the next construct, `ErrorNode.span` covering
//! `[region_lo, recovery_end]`, and the single recovery owner.

mod common;

use common::{first_fn_body, parse};

use rut_ast::lexer::span::Span;
use rut_ast::{ExprRef, ItemRef, StmtRef};

#[test]
fn one_fault_one_diagnostic_and_the_next_statement_parses_clean() {
    let src = "function f() {\n    let x = ; let y = 2;\n    return y;\n}\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one row per fault: {diags:?}");
    let semi = src.find(';').unwrap() as u32;
    assert_eq!(diags[0].span, Span::new(semi, semi + 1));
    assert_eq!(diags[0].message, "expected an expression, found `;`");

    let ast = doc.ast();
    let body = first_fn_body(ast);
    let b = body.get(ast);
    assert_eq!(b.stmts.len(), 3, "{:?}", b.stmts);
    // THE let rung: the failed init keeps the binding — a real
    // `LetStmt` whose init Error slot covers the recovered region
    let StmtRef::Let(h) = b.stmts[0] else {
        panic!("the let keeps its node: {:?}", b.stmts[0]);
    };
    let ExprRef::Error(err) = h.get(ast).init else {
        panic!("the init is the Error slot: {:?}", h.get(ast).init);
    };
    let StmtRef::Let(next) = b.stmts[1] else {
        panic!("the same-line next let must survive: {:?}", b.stmts[1]);
    };
    assert_eq!(doc.text(next.get(ast).name.span), "y");
    assert!(matches!(b.stmts[2], StmtRef::Return(_)));
    assert!(b.closed);

    let let_at = src.find("let x").unwrap() as u32;
    let semi_hi = src.find(';').unwrap() as u32 + 1;
    assert_eq!(err.get(ast).span, Span::new(let_at, semi_hi));
    assert_eq!(err.get(ast).diags.len(), 1, "the slot carries its one diag");
    assert_eq!(err.get(ast).diags[0].span, Span::new(semi, semi + 1));
    assert_eq!(ast.root().items(ast).len(), 1, "no module-scope cascade");
}

#[test]
fn consumed_boundary_prevents_a_second_expect_of_the_semicolon() {
    for bad in ["let x = ;", "let x: ;", "const c = ;"] {
        let src = format!("function f() {{ {bad} let y = 2; }}");
        let (_, diags) = parse(&src);
        assert_eq!(diags.len(), 1, "`{bad}`: {diags:?}");
        assert!(
            !diags.iter().any(|d| d.message.starts_with("expected `;`")),
            "`{bad}`: no re-expect of the consumed `;`: {diags:?}"
        );
    }
}

#[test]
fn balanced_recovery_does_not_truncate_nested_payloads_at_inner_semicolons() {
    let src = "function outer() {\n    let before = 1;\n    struct S { a: int32; b: int32; }\n    let after = 2;\n}\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one declaration row: {diags:?}");
    let at = src.find("struct S").unwrap() as u32;
    assert_eq!(diags[0].span, Span::new(at, at + 6));
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let b = body.get(ast);
    assert_eq!(b.stmts.len(), 3, "{:?}", b.stmts);
    let StmtRef::Error(err) = b.stmts[1] else {
        panic!("the nested declaration is one ErrorStmt: {:?}", b.stmts[1]);
    };
    let close_hi = src.find("b: int32; }").unwrap() as u32 + 11;
    assert_eq!(
        err.get(ast).span,
        Span::new(at, close_hi),
        "the ErrorNode spans the whole balanced declaration"
    );
    assert_eq!(err.get(ast).diags.len(), 1);
    let StmtRef::Let(after) = b.stmts[2] else {
        panic!("the following statement survives: {:?}", b.stmts[2]);
    };
    assert_eq!(doc.text(after.get(ast).name.span), "after");
    assert!(b.closed);
}

#[test]
fn no_generic_row_pairs_with_a_specific_statement_row() {
    let src = "function f(xs: [int32]) {\n    for (e of xs) { work(e); }\n    let after = 2;\n}\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "specific row only: {diags:?}");
    assert_eq!(diags[0].message, "expected `let` in a for header");
    assert_ne!(diags[0].message, "expected a declaration");
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let b = body.get(ast);
    assert_eq!(b.stmts.len(), 2, "{:?}", b.stmts);
    assert!(matches!(b.stmts[0], StmtRef::Error(_)));
    let StmtRef::Let(after) = b.stmts[1] else {
        panic!("the next statement survives: {:?}", b.stmts[1]);
    };
    assert_eq!(doc.text(after.get(ast).name.span), "after");
    assert!(b.closed);
}

#[test]
fn class_at_module_scope_consumes_its_balanced_body_and_the_next_item_parses() {
    let src = "function before() -> int32 { return 0; }\nclass Foo { public x: int32; }\nfunction after() -> int32 { return 1; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one row for the `class` head: {diags:?}");
    let class_at = src.find("class").unwrap() as u32;
    assert_eq!(diags[0].span, Span::new(class_at, class_at + 5));
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 3, "{items:?}");
    assert!(matches!(items[0], ItemRef::Fn(_)));
    assert!(matches!(items[1], ItemRef::Error(_)));
    let ItemRef::Fn(after) = items[2] else {
        panic!("the next item must parse whole: {:?}", items[2]);
    };
    assert_eq!(doc.text(after.get(ast).name.span), "after");
}

#[test]
fn statement_frames_route_through_recovery_and_no_frame_calls_sync() {
    let stmt = include_str!("../src/parser/frame/stmt.rs");
    let expr = include_str!("../src/parser/frame/expr.rs");
    let frame = include_str!("../src/parser/frame/mod.rs");
    let parser = include_str!("../src/parser/mod.rs");
    for (name, src) in [("frame/stmt.rs", stmt), ("frame/expr.rs", expr)] {
        assert!(
            !src.contains("sync_stmt"),
            "{name} must not call the one recovery owner's sync_stmt"
        );
        assert!(
            !src.contains("sync_item"),
            "{name} must not call the one recovery owner's sync_item"
        );
    }
    assert!(
        stmt.contains("Step::Recover"),
        "statement frames return the explicit Recover transition"
    );
    assert!(
        frame.contains("RecoverFrame"),
        "the recovery frame lives on the frame stack"
    );
    assert!(
        !parser.contains("switch_to_hole") && !parser.contains("restore_from_hole"),
        "no root token-stream swap remains"
    );
    assert!(
        !stmt.contains("starts_module_item") && !expr.contains("starts_module_item"),
        "the item-head table is the one boundary head derivation"
    );
}
