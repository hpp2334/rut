//! Parser surface pins for the `as` RHS: any type name parses after
//! `as` (the typechecker owns the numeric-only judgement), precedence
//! and chaining stay left-associative, and `as` in an import stays an
//! alias.

mod common;

use common::{first_fn_body, let_init, parse};

use rut_ast::{BinOp, BlockNode, Doc, ExprRef, Handle, ItemRef, Lit, StmtRef, TyRef};

fn fn_body(src: &str) -> (Doc, Handle<BlockNode>) {
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let body = first_fn_body(ast);
    (doc, body)
}

fn rhs_name(doc: &Doc, ty: TyRef) -> String {
    let ast = doc.ast();
    let TyRef::Path(ph) = ty else {
        panic!("expected a type path RHS, got {ty:?}");
    };
    let segs = &ph.get(ast).segs;
    assert_eq!(segs.len(), 1, "the RHS is one type name");
    doc.text(segs[0].name.span).to_string()
}

fn cast_init(src: &str) -> String {
    let (doc, body) = fn_body(src);
    let ast = doc.ast();
    let ExprRef::Cast(ch) = let_init(ast, body) else {
        panic!("expected a cast initializer");
    };
    rhs_name(&doc, ch.get(ast).ty)
}

#[test]
fn as_accepts_any_type_on_the_right() {
    for (src, want) in [
        ("function f() { let x = 3 as string; }", "string"),
        ("function f() { let y = 1 as boolean; }", "boolean"),
        ("function f(b: bytes) { let z = b as bytes; }", "bytes"),
        ("function f(x: int32) { let w = x as MyType; }", "MyType"),
        (
            "function f(x: int32) { let v = x as int32 as float64; }",
            "float64",
        ),
    ] {
        assert_eq!(cast_init(src), want, "source: {src}");
    }
}

#[test]
fn cast_chains_are_left_associative() {
    let (doc, body) = fn_body("function f(x: int32) { let v = x as int32 as float64; }");
    let ast = doc.ast();
    let ExprRef::Cast(outer) = let_init(ast, body) else {
        panic!("expected the outer cast");
    };
    assert_eq!(rhs_name(&doc, outer.get(ast).ty), "float64");
    let ExprRef::Cast(inner) = outer.get(ast).expr else {
        panic!("expected the inner cast");
    };
    assert_eq!(rhs_name(&doc, inner.get(ast).ty), "int32");
    assert!(matches!(inner.get(ast).expr, ExprRef::Path(_)));
}

#[test]
fn cast_binds_tighter_than_additive_operators() {
    let (doc, body) =
        fn_body("function f(x: int32) { let a = x as int32 + 1; let b = 1 + x as float64; }");
    let ast = doc.ast();
    let b = body.get(ast);

    let StmtRef::Let(ah) = b.stmts[0] else {
        panic!("expected the `a` let");
    };
    let ExprRef::Binary(ab) = ah.get(ast).init else {
        panic!("expected `x as int32 + 1` to be a binary");
    };
    let a = ab.get(ast);
    assert_eq!(a.op, BinOp::Add);
    assert!(matches!(a.lhs, ExprRef::Cast(_)));
    let ExprRef::Lit(al) = a.rhs else {
        panic!("expected the literal rhs");
    };
    assert!(matches!(al.get(ast).lit, Lit::Int(1, _)));

    let StmtRef::Let(bh) = b.stmts[1] else {
        panic!("expected the `b` let");
    };
    let ExprRef::Binary(bb) = bh.get(ast).init else {
        panic!("expected `1 + x as float64` to be a binary");
    };
    let bin = bb.get(ast);
    assert_eq!(bin.op, BinOp::Add);
    assert!(matches!(bin.lhs, ExprRef::Lit(_)));
    assert!(matches!(bin.rhs, ExprRef::Cast(_)));
}

#[test]
fn as_in_an_import_is_an_alias_not_a_cast() {
    let (doc, diags) = parse("import { a as b } from \"p\";\n");
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Import(ih) = items[0] else {
        panic!("expected the import item");
    };
    let import = ih.get(ast);
    let rut_ast::ImportClause::Named(names) = &import.clause else {
        panic!("expected a named clause, got {:?}", import.clause);
    };
    assert_eq!(names.len(), 1);
    assert_eq!(doc.text(names[0].name.span), "a");
    let alias = names[0].alias.expect("`a as b` binds b");
    assert_eq!(doc.text(alias.span), "b");
}
