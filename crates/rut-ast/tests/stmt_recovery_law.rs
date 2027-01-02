//! Statement recovery law: THE let rung (a `let`/`const` whose name
//! parsed keeps a real `LetStmt` whose init is the Error slot), generic
//! `let mut` recovery, the `for` header missing-`let` fence, nested
//! declaration refusal in balanced bodies, the standalone-block refusal
//! and empty `when` arms.

mod common;

use common::{first_fn_body, parse};

use rut_ast::lexer::span::Span;
use rut_ast::{ElseBranch, ExprRef, ItemRef, StmtRef};

#[test]
fn let_and_const_failed_initializers_take_the_let_rung_and_the_next_let_parses_clean() {
    for (bad, msg) in [
        ("let x = ;", "expected an expression, found `;`"),
        ("let x: ;", "expected a type name, found `;`"),
        ("const c = ;", "expected an expression, found `;`"),
    ] {
        let src = format!("function f() {{\n    {bad}\n    let y = 2;\n}}\n");
        let (doc, diags) = parse(&src);
        assert_eq!(diags.len(), 1, "{bad}: one row per fault: {diags:?}");
        let semi = src.find(';').unwrap() as u32;
        assert_eq!(diags[0].span, Span::new(semi, semi + 1), "{bad}");
        assert_eq!(diags[0].message, msg, "{bad}");

        let ast = doc.ast();
        let body = first_fn_body(ast);
        let b = body.get(ast);
        assert_eq!(b.stmts.len(), 2, "{bad}: {:?}", b.stmts);
        // THE let rung: the statement keeps its binding — a real
        // `LetStmt` whose init is the Error slot carrying the one
        // fault diag
        let StmtRef::Let(h) = b.stmts[0] else {
            panic!("{bad}: the let keeps its node, got {:?}", b.stmts[0]);
        };
        let ExprRef::Error(err) = h.get(ast).init else {
            panic!("{bad}: the init is the Error slot: {:?}", h.get(ast).init);
        };
        let head = src.find("    ").unwrap() as u32 + 4;
        let semi_hi = src.find(';').unwrap() as u32 + 1;
        assert_eq!(
            err.get(ast).span,
            Span::new(head, semi_hi),
            "{bad}: the Error slot covers [region_lo, recovery_end]"
        );
        assert_eq!(err.get(ast).diags.len(), 1, "{bad}: the one fault diag");
        assert_eq!(err.get(ast).diags[0].span, diags[0].span, "{bad}");
        assert_eq!(err.get(ast).diags[0].message, msg, "{bad}");
        let StmtRef::Let(next) = b.stmts[1] else {
            panic!("{bad}: the next let must survive: {:?}", b.stmts[1]);
        };
        assert_eq!(doc.text(next.get(ast).name.span), "y");
        assert!(b.closed, "{bad}: the block stays closed");
    }
}

#[test]
fn let_mut_flows_through_generic_binding_recovery() {
    let src = "function f() {\n    let mut count = 0;\n    let y = 1;\n}\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one generic row for `let mut`: {diags:?}");
    let count_at = src.find("count").unwrap() as u32;
    assert_eq!(
        diags[0].span,
        Span::new(count_at, count_at + 5),
        "the generic `=` expectation anchors at the following token"
    );
    assert_eq!(diags[0].message, "expected `=`, found `count`");
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let b = body.get(ast);
    assert_eq!(b.stmts.len(), 2, "{:?}", b.stmts);
    let StmtRef::Let(first) = b.stmts[0] else {
        panic!(
            "the binding named `mut` is the generic first let: {:?}",
            b.stmts[0]
        );
    };
    assert_eq!(doc.text(first.get(ast).name.span), "mut");
    let StmtRef::Let(next) = b.stmts[1] else {
        panic!("the next let must survive: {:?}", b.stmts[1]);
    };
    assert_eq!(doc.text(next.get(ast).name.span), "y");
}

#[test]
fn an_ordinary_binding_named_mut_stays_legal() {
    let (doc, diags) = parse("function f() { let mut = 1; let y = mut; }");
    assert!(diags.is_empty(), "`let mut = 1;` is ordinary: {diags:?}");
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let b = body.get(ast);
    assert_eq!(b.stmts.len(), 2);
    let StmtRef::Let(first) = b.stmts[0] else {
        panic!("expected the let statement");
    };
    assert_eq!(doc.text(first.get(ast).name.span), "mut");
    assert!(matches!(b.stmts[1], StmtRef::Let(_)));
}

#[test]
fn for_missing_let_is_one_row_and_the_enclosing_else_survives() {
    let src = "function f(flag: boolean, items: [int32]) {\n    if (flag) {\n        for (e of items) { work(e); }\n    } else {\n        let y = 2;\n    }\n}\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one row for the missing `let`: {diags:?}");
    let e_at = src.find("(e of").unwrap() as u32 + 1;
    assert_eq!(diags[0].span, Span::new(e_at, e_at + 1));
    assert_eq!(diags[0].message, "expected `let` in a for header");
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let b = body.get(ast);
    assert_eq!(b.stmts.len(), 1, "{:?}", b.stmts);
    let StmtRef::If(ih) = b.stmts[0] else {
        panic!("the enclosing if must survive: {:?}", b.stmts[0]);
    };
    let node = ih.get(ast);
    let then = node.then.get(ast);
    assert!(then.closed, "the then-block keeps its own closing brace");
    assert_eq!(then.stmts.len(), 1);
    assert!(matches!(then.stmts[0], StmtRef::Error(_)));
    let Some(ElseBranch::Block(eh)) = node.els else {
        panic!("the else branch must survive, got {:?}", node.els);
    };
    let els = eh.get(ast);
    assert!(els.closed);
    assert_eq!(els.stmts.len(), 1);
    let StmtRef::Let(y) = els.stmts[0] else {
        panic!("the else body's let must survive: {:?}", els.stmts[0]);
    };
    assert_eq!(doc.text(y.get(ast).name.span), "y");
}

#[test]
fn nested_declarations_in_a_balanced_body_are_one_error_and_the_block_survives() {
    let fn_msg = "a `function` declaration cannot appear inside a body";
    let decls = [
        ("function inner() { return 1; }", fn_msg),
        ("async function inner() { return 1; }", fn_msg),
        ("offer function inner() { return 1; }", fn_msg),
        ("host function inner() -> int32;", fn_msg),
        ("host async function inner() -> int32;", fn_msg),
        (
            "struct S { x: int32; }",
            "a `struct` declaration cannot appear inside a body",
        ),
        (
            "interface I { function m(self); }",
            "an `interface` declaration cannot appear inside a body",
        ),
        (
            "enum E { A, B }",
            "an `enum` declaration cannot appear inside a body",
        ),
        (
            "type T = int32;",
            "a `type` declaration cannot appear inside a body",
        ),
        ("intrinsic function inner() -> nil;", fn_msg),
        (
            "intrinsic struct IS { x: int32; }",
            "a `struct` declaration cannot appear inside a body",
        ),
        (
            "intrinsic primitive p { function f(self) -> int32; }",
            "an `intrinsic primitive` declaration cannot appear inside a body",
        ),
    ];
    for (decl, msg) in decls {
        let src = format!(
            "function outer() {{\n    let before = 1;\n    {decl}\n    let after = 2;\n}}\n"
        );
        let (doc, diags) = parse(&src);
        assert_eq!(diags.len(), 1, "`{decl}`: one row: {diags:?}");
        let at = src.find(decl).unwrap() as u32;
        let head = decl.split_whitespace().next().unwrap();
        assert_eq!(
            diags[0].span,
            Span::new(at, at + head.len() as u32),
            "`{decl}`: the declaration head's own span"
        );
        assert_eq!(diags[0].message, msg);
        let ast = doc.ast();
        let body = first_fn_body(ast);
        let b = body.get(ast);
        assert_eq!(b.stmts.len(), 3, "`{decl}`: {:?}", b.stmts);
        assert!(matches!(b.stmts[0], StmtRef::Let(_)));
        let StmtRef::Error(err) = b.stmts[1] else {
            panic!("`{decl}`: one ErrorStmt expected, got {:?}", b.stmts[1]);
        };
        assert_eq!(err.get(ast).span.lo, at);
        let StmtRef::Let(after) = b.stmts[2] else {
            panic!(
                "`{decl}`: the following statement must survive: {:?}",
                b.stmts[2]
            );
        };
        assert_eq!(doc.text(after.get(ast).name.span), "after");
        assert!(b.closed, "`{decl}`: the outer block stays closed");
        assert_eq!(
            ast.root().items(ast).len(),
            1,
            "`{decl}`: one item, no cascade"
        );
    }
}

#[test]
fn an_unclosed_body_still_yields_to_the_next_item_head() {
    let src =
        "offer function main() {\n    let x = 1;\n    async function helper() -> nil { return; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one opener row: {diags:?}");
    assert_eq!(
        diags[0].message,
        "unclosed `{` — expected `}` before end of file"
    );
    let opener = src.find('{').unwrap() as u32;
    assert_eq!(diags[0].span, Span::new(opener, opener + 1));
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "{items:?}");
    let ItemRef::Fn(main) = items[0] else {
        panic!("main expected");
    };
    assert!(!main.get(ast).body.expect("body").get(ast).closed);
    let ItemRef::Fn(helper) = items[1] else {
        panic!("helper must parse whole as the next item: {:?}", items[1]);
    };
    assert_eq!(doc.text(helper.get(ast).name.span), "helper");
    assert!(helper.get(ast).closed);
}

#[test]
fn standalone_block_is_one_error_stmt_and_the_next_statement_survives() {
    let src = "function f() {\n    { let inner = 1; }\n    let after = 2;\n}\n";
    let (doc, diags) = parse(src);
    assert_eq!(
        diags.len(),
        1,
        "one row for the standalone block: {diags:?}"
    );
    let brace = src.find("{ let inner").unwrap() as u32;
    assert_eq!(diags[0].span, Span::new(brace, brace + 1));
    assert_eq!(
        diags[0].message,
        "a standalone block is not a statement — blocks belong to if/while/for/function/when"
    );
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let b = body.get(ast);
    assert_eq!(b.stmts.len(), 2, "{:?}", b.stmts);
    let StmtRef::Error(err) = b.stmts[0] else {
        panic!("the standalone block is one ErrorStmt: {:?}", b.stmts[0]);
    };
    let close_hi = src.find("1; }").unwrap() as u32 + 4;
    assert_eq!(err.get(ast).span, Span::new(brace, close_hi));
    let StmtRef::Let(after) = b.stmts[1] else {
        panic!("the next statement must survive: {:?}", b.stmts[1]);
    };
    assert_eq!(doc.text(after.get(ast).name.span), "after");
    assert!(b.closed);
    assert_eq!(ast.root().items(ast).len(), 1, "no module-scope cascade");
}

#[test]
fn standalone_block_at_expression_head_is_one_located_row_and_the_let_survives() {
    let src = "function f() {\n    let x = { let inner = 1; };\n    let after = 2;\n}\n";
    let (doc, diags) = parse(src);
    assert_eq!(
        diags.len(),
        1,
        "one row for the expression block: {diags:?}"
    );
    let brace = src.find("{ let inner").unwrap() as u32;
    assert_eq!(diags[0].span, Span::new(brace, brace + 1));
    assert_eq!(
        diags[0].message,
        "a standalone block is not a statement — blocks belong to if/while/for/function/when"
    );
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let b = body.get(ast);
    assert_eq!(b.stmts.len(), 2, "{:?}", b.stmts);
    let StmtRef::Let(x) = b.stmts[0] else {
        panic!("the let survives with a fenced init: {:?}", b.stmts[0]);
    };
    assert!(matches!(x.get(ast).init, rut_ast::ExprRef::Error(_)));
    let StmtRef::Let(after) = b.stmts[1] else {
        panic!("the next statement survives: {:?}", b.stmts[1]);
    };
    assert_eq!(doc.text(after.get(ast).name.span), "after");
    assert!(b.closed);
}

#[test]
fn empty_when_arms_are_one_located_row_and_the_next_statement_survives() {
    let src = "function f(b: boolean) {\n    when (b) {}\n    let after = 2;\n}\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one row for the empty when: {diags:?}");
    let close = src.find("{}").unwrap() as u32 + 1;
    assert_eq!(diags[0].span, Span::new(close, close + 1));
    assert_eq!(diags[0].message, "a `when` needs at least one arm");
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let b = body.get(ast);
    assert_eq!(b.stmts.len(), 2, "{:?}", b.stmts);
    let StmtRef::When(wh) = b.stmts[0] else {
        panic!("expected the when statement");
    };
    assert!(wh.get(ast).arms.is_empty());
    assert!(matches!(b.stmts[1], StmtRef::Let(_)));
}
