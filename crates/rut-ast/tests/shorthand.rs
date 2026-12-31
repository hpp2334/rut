//! Struct-literal field-init shorthand — `Task { id, .. }` reads as
//! `Task { id: id, .. }`: the parser desugars the bare field name into a
//! single-segment path value spanned over exactly the name token (no
//! shorthand flag in the AST — the value is an ordinary expression
//! downstream, so lowering/checking see a plain variable read).

mod common;

use common::{last_fn_body, parse};

use rut_ast::{Ast, Doc, ExprRef, FieldInit, ItemRef, Lit, MethodRef, StmtRef, TyRef};

/// the one let's initializer in the last fn's body (clean parse required)
fn let_init(src: &str) -> (Doc, ExprRef) {
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    match last_fn_body(ast).get(ast).stmts[0] {
        StmtRef::Let(h) => {
            let init = h.get(ast).init;
            (doc, init)
        }
        ref s => panic!("expected a let, got {s:?}"),
    }
}

/// the field inits of a struct literal
fn fields(ast: &Ast, e: ExprRef) -> &[FieldInit] {
    let ExprRef::Record(sh) = e else {
        panic!("expected a struct literal, found {e:?}");
    };
    &sh.get(ast).fields
}

#[test]
fn shorthand_desugars_to_a_single_seg_path() {
    let src = "struct Task { id: int32; title: string; completed: boolean }\n\
               function mk(id: int32) -> Task { let t = Task { id, title: \"t\", completed: false }; t }";
    let (doc, init) = let_init(src);
    let ast = doc.ast();
    let fs = fields(ast, init);
    assert_eq!(fs.len(), 3);
    // the shorthand: `id` carries a single-segment path value whose
    // span is exactly the field-name token
    assert_eq!(doc.text(fs[0].field.unwrap().span), "id");
    let ExprRef::Path(ph) = fs[0].value else {
        panic!(
            "the shorthand must desugar to a path, got {:?}",
            fs[0].value
        );
    };
    let segs = &ph.get(ast).segs;
    assert_eq!(segs.len(), 1);
    assert_eq!(doc.text(segs[0].name.span), "id");
    assert!(segs[0].generics.is_empty());
    assert_eq!(
        ph.span(ast).text(src),
        "id",
        "the value's span is the name token"
    );
    assert_eq!(
        segs[0].name.span.text(src),
        "id",
        "the recorded seg span is the name token"
    );
    // the spelled fields are untouched
    assert_eq!(doc.text(fs[1].field.unwrap().span), "title");
    let ExprRef::Lit(lh) = fs[1].value else {
        panic!("a string lit, got {:?}", fs[1].value);
    };
    assert!(matches!(lh.get(ast).lit, Lit::Str(_)));
    assert_eq!(doc.text(fs[2].field.unwrap().span), "completed");
    let ExprRef::Lit(bh) = fs[2].value else {
        panic!("a boolean lit, got {:?}", fs[2].value);
    };
    assert!(matches!(bh.get(ast).lit, Lit::Bool(false)));
}

#[test]
fn self_literal_takes_shorthand() {
    let src = "struct P { x: int32; y: int32;\n\
               function with(x: int32) -> P { let p = Self { x, y: 0 }; p } }";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Struct(sh) = items[0] else {
        panic!("expected a struct, got {:?}", items[0]);
    };
    let MethodRef::Method(mh) = sh.get(ast).methods[0] else {
        panic!("expected a method");
    };
    let body = mh.get(ast).body.expect("a body");
    let StmtRef::Let(lh) = body.get(ast).stmts[0] else {
        panic!("expected a let, got {:?}", body.get(ast).stmts[0]);
    };
    let fs = fields(ast, lh.get(ast).init);
    assert_eq!(doc.text(fs[0].field.unwrap().span), "x");
    let ExprRef::Path(ph) = fs[0].value else {
        panic!(
            "the shorthand must desugar to a path, got {:?}",
            fs[0].value
        );
    };
    let segs = &ph.get(ast).segs;
    assert_eq!(segs.len(), 1);
    assert_eq!(doc.text(segs[0].name.span), "x");
}

#[test]
fn generic_literal_takes_shorthand() {
    let src = "struct P<T> { v: T; w: int32 }\n\
               function mk<T>(v: T) -> P<T> { let p = P::<T> { v, w: 0 }; p }";
    let (doc, init) = let_init(src);
    let ast = doc.ast();
    let fs = fields(ast, init);
    assert_eq!(doc.text(fs[0].field.unwrap().span), "v");
    let ExprRef::Path(ph) = fs[0].value else {
        panic!(
            "the shorthand must desugar to a path, got {:?}",
            fs[0].value
        );
    };
    assert_eq!(ph.get(ast).segs.len(), 1);
    assert_eq!(doc.text(ph.get(ast).segs[0].name.span), "v");
    // the literal head keeps its generic arguments
    let ExprRef::Record(sh) = init else {
        unreachable!()
    };
    let TyRef::Path(t) = sh.get(ast).ty else {
        panic!("expected a path head, got {:?}", sh.get(ast).ty);
    };
    let segs = &t.get(ast).segs;
    assert_eq!(doc.text(segs[0].name.span), "P");
    assert_eq!(segs[0].generics.len(), 1);
}

#[test]
fn trailing_comma_after_shorthand() {
    let src = "struct Task { id: int32; done: boolean }\n\
               function mk(id: int32) -> Task { let t = Task { id, done: false, }; t }";
    let (doc, init) = let_init(src);
    let ast = doc.ast();
    let fs = fields(ast, init);
    assert_eq!(fs.len(), 2, "the trailing comma adds no field");
    assert!(matches!(fs[0].value, ExprRef::Path(_)));
}

#[test]
fn a_dotted_key_is_not_a_shorthand_field() {
    // `Task { id.x }` parses as the written key expression with no
    // colon; the shortcut is only a BARE name (the data lane names the
    // field, the map lane keeps the expression)
    let src = "struct Task { id: int32 }\n\
               function f(id: int32) -> Task { let t = Task { id.x }; t }";
    let (doc, e) = let_init(src);
    let ast = doc.ast();
    let fs = fields(ast, e);
    assert!(!fs[0].colon);
    assert!(fs[0].field.is_none());
    assert!(matches!(fs[0].key, ExprRef::Field(_)));
}

#[test]
fn bare_name_at_eof_asks_for_the_closing_brace() {
    let src = "struct Task { id: int32 }\nfunction f() -> Task { let t = Task { id";
    let (_, diags) = parse(src);
    assert!(
        diags.iter().any(|d| d.message.contains("expected `}`")),
        "`Task {{ id` at EOF asks for the closing brace: {diags:?}"
    );
}
