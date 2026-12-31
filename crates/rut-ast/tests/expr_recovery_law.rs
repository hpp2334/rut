//! Expression recovery law: `::` path-head record literals, the missing
//! `>` generic type-argument head, and one-row failed expressions (no
//! next-line cascade).

mod common;

use common::{first_fn_body, let_init, parse};

use rut_ast::lexer::span::Span;
use rut_ast::{Doc, ExprRef, ItemRef, StmtRef, TyRef};

fn let_init_of(src: &str) -> (Doc, ExprRef, Vec<rut_ast::lexer::diag::Diag>) {
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let init = let_init(ast, body);
    (doc, init, diags)
}

fn head_segments(doc: &Doc, e: ExprRef) -> Vec<String> {
    let ast = doc.ast();
    let ExprRef::Record(h) = e else {
        panic!("expected a record literal, found {e:?}");
    };
    let TyRef::Path(t) = h.get(ast).ty else {
        panic!("expected a path head");
    };
    t.get(ast)
        .segs
        .iter()
        .map(|s| doc.text(s.name.span).to_string())
        .collect()
}

#[test]
fn path_head_record_literals_take_multi_segment_and_generic_heads() {
    for (src, want) in [
        (
            "function f() { let r = dep::Rec { x: 1 }; }",
            vec!["dep", "Rec"],
        ),
        (
            "function f() { let r = Event::Move { x: 1 }; }",
            vec!["Event", "Move"],
        ),
        (
            "function f() { let r = a::Box::<int32> { v: 1 }; }",
            vec!["a", "Box"],
        ),
    ] {
        let (doc, e, diags) = let_init_of(src);
        assert!(diags.is_empty(), "`{src}` parses clean: {diags:?}");
        assert!(
            matches!(e, ExprRef::Record(_)),
            "`{src}` must parse as a record literal, got {e:?}"
        );
        assert_eq!(head_segments(&doc, e), want);
    }

    let (doc, e, diags) = let_init_of("function f() { let r = a::Box::<int32> { v: 1 }; }");
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ExprRef::Record(h) = e else {
        panic!("expected a record literal");
    };
    let TyRef::Path(t) = h.get(ast).ty else {
        panic!("expected a path head");
    };
    let segs = &t.get(ast).segs;
    assert!(segs[0].generics.is_empty());
    assert_eq!(segs[1].generics.len(), 1);
    let TyRef::Path(arg) = segs[1].generics[0] else {
        panic!("expected a path type argument");
    };
    assert_eq!(doc.text(arg.get(ast).segs[0].name.span), "int32");
}

#[test]
fn dotted_access_stays_a_field_node_never_a_path_head_record() {
    let (doc, e, diags) = let_init_of("function f(obj: C) { let r = obj.field.sub; }");
    // `obj` is an undefined type name only to the compiler; the parser
    // is clean.
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ExprRef::Field(outer) = e else {
        panic!("dotted access must remain a FieldNode, got {e:?}");
    };
    let ExprRef::Field(inner) = outer.get(ast).recv else {
        panic!("the inner field access must remain a FieldNode");
    };
    assert!(matches!(inner.get(ast).recv, ExprRef::Path(_)));
    assert_eq!(doc.text(outer.get(ast).name.span), "sub");

    let (doc, e, diags) = let_init_of("function f() { let r = a::b.c; }");
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ExprRef::Field(f) = e else {
        panic!("dotted access must remain a FieldNode, got {e:?}");
    };
    let ExprRef::Path(p) = f.get(ast).recv else {
        panic!("the receiver is the `::` path");
    };
    let names: Vec<String> = p
        .get(ast)
        .segs
        .iter()
        .map(|s| doc.text(s.name.span).to_string())
        .collect();
    assert_eq!(names, ["a", "b"]);
    assert_eq!(doc.text(f.get(ast).name.span), "c");
}

#[test]
fn missing_generic_close_is_one_located_row_and_the_next_let_survives() {
    let src = "function f() {\n    let m = map::<string, int32;\n    let y = 2;\n}\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one row for the missing `>`: {diags:?}");
    assert_eq!(diags[0].message, "expected '>' to close type arguments");
    let lt = src.find("::<").unwrap() as u32 + 2;
    assert_eq!(diags[0].span, Span::new(lt, lt + 1));
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let b = body.get(ast);
    assert_eq!(b.stmts.len(), 2, "{:?}", b.stmts);
    assert!(
        matches!(b.stmts[0], StmtRef::Error(_)),
        "the failed let is one ErrorStmt, got {:?}",
        b.stmts[0]
    );
    let StmtRef::Let(next) = b.stmts[1] else {
        panic!("the next let must survive: {:?}", b.stmts[1]);
    };
    assert_eq!(doc.text(next.get(ast).name.span), "y");
}

#[test]
fn missing_generic_close_before_a_map_body_is_one_row_at_the_lt() {
    let src = "function f() {\n    let m = map::<string, int32 { \"a\": 1 };\n    let y = 2;\n}\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one row for the missing `>`: {diags:?}");
    assert_eq!(diags[0].message, "expected '>' to close type arguments");
    let lt = src.find("::<").unwrap() as u32 + 2;
    assert_eq!(diags[0].span, Span::new(lt, lt + 1));
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let b = body.get(ast);
    assert_eq!(b.stmts.len(), 2, "{:?}", b.stmts);
    assert!(matches!(b.stmts[0], StmtRef::Error(_)));
    let StmtRef::Let(next) = b.stmts[1] else {
        panic!("the next let must survive: {:?}", b.stmts[1]);
    };
    assert_eq!(doc.text(next.get(ast).name.span), "y");
}

#[test]
fn valid_comparisons_still_parse_as_binary_expressions() {
    let (doc, e, diags) = let_init_of("function f(a: int32, b: int32) { let r = a < b; }");
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ExprRef::Binary(b) = e else {
        panic!("a < b must stay a binary comparison, got {e:?}");
    };
    assert_eq!(b.get(ast).op, rut_ast::BinOp::Lt);
    let ExprRef::Path(l) = b.get(ast).lhs else {
        panic!("lhs is the a path");
    };
    assert_eq!(doc.text(l.get(ast).segs[0].name.span), "a");
    let ExprRef::Path(r) = b.get(ast).rhs else {
        panic!("rhs is the b path");
    };
    assert_eq!(doc.text(r.get(ast).segs[0].name.span), "b");
}

#[test]
fn failed_expression_emits_no_duplicate_row_and_preserves_the_next_statement() {
    let src = "function f() {\n    let x = ;\n    let y = 1;\n}\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one row per fault: {diags:?}");
    let semi = src.find(';').unwrap() as u32;
    assert_eq!(diags[0].span, Span::new(semi, semi + 1));
    assert_eq!(diags[0].message, "expected an expression, found `;`");
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let b = body.get(ast);
    assert!(matches!(b.stmts[0], StmtRef::Error(_)));
    let StmtRef::Let(next) = b.stmts[1] else {
        panic!("the next let must survive: {:?}", b.stmts[1]);
    };
    assert_eq!(doc.text(next.get(ast).name.span), "y");
    // no module-scope cascade: the function is the one surviving item
    assert_eq!(ast.root().items(ast).len(), 1);
    assert!(matches!(ast.root().items(ast)[0], ItemRef::Fn(_)));
}
