//! The one-record law in the grammar: `struct` is the only user-defined
//! record declaration; `class` is an ordinary identifier; the record
//! literal is `ExprRef::Record`; the `intrinsic struct` is the
//! engine-linked record.

mod common;

use common::{last_fn_body, let_init, parse};

use rut_ast::{ExprRef, ItemRef, Linkage, MethodRef, StmtRef};

#[test]
fn struct_parses() {
    let src = "struct Point {\n    public x: int32;\n    public y: int32;\n}\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(h) = ast.root().items(ast)[0] else {
        panic!("expected a struct");
    };
    let d = h.get(ast);
    assert_eq!(doc.text(d.name.span), "Point");
    assert_eq!(d.fields.len(), 2);
    assert_eq!(d.linkage(), Linkage::Plain);
}

#[test]
fn class_is_an_ordinary_identifier() {
    // a fn and a binding may spell `class`
    let (_, diags) = parse("function class() -> nil { let class = 1; let x = class; }");
    assert!(diags.is_empty(), "`class` names a fn/binding: {diags:?}");

    // at module scope `class` is an ordinary identifier at a declaration
    // head: the ordinary refusal row, no tailored hint; the balanced body
    // is consumed and the following item parses clean
    let (doc, diags) = parse("class Foo { x: int32 }\nfunction after() -> int32 { return 1; }\n");
    assert_eq!(diags.len(), 1, "one class row: {diags:?}");
    assert_eq!(
        diags[0].message, "expected a declaration, found `class`",
        "module-scope `class` gets the ordinary refusal, with no tailored hint: {diags:?}"
    );
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "fence + following item: {items:?}");
    assert!(matches!(items[0], ItemRef::Error(_)));
    assert!(matches!(items[1], ItemRef::Fn(_)));

    // a companion refused head (`impl`) is one row too
    let (_, diags) = parse("impl M { fn get(self) -> int64 { return 0; } }\n");
    assert_eq!(diags.len(), 1, "one impl row: {diags:?}");
    assert!(
        diags[0]
            .message
            .contains("expected a declaration, found `impl`"),
        "generic refused-head row: {diags:?}"
    );
}

#[test]
fn record_literal_is_expr_ref_record() {
    let src = "struct Point {\n    public x: int32;\n    public y: int32;\n}\n\
               function f() -> Point { let p = Point { x: 1, y: 2 }; p }";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let init = let_init(ast, last_fn_body(ast));
    let ExprRef::Record(h) = init else {
        panic!("expected a record literal, got {init:?}");
    };
    assert_eq!(h.get(ast).fields.len(), 2);
}

#[test]
fn self_literal_is_a_record() {
    let src = "struct P {\n    public x: int32;\n    function mk(x: int32) -> Self { let p = Self { x: x }; return p; }\n}\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(h) = ast.root().items(ast)[0] else {
        panic!("expected a struct");
    };
    let methods = &h.get(ast).methods;
    let rut_ast::MethodRef::Method(mh) = methods[0] else {
        panic!("expected a method");
    };
    let body = mh.get(ast).body.expect("a body");
    let StmtRef::Let(lh) = body.get(ast).stmts[0] else {
        panic!("expected a let");
    };
    assert!(matches!(lh.get(ast).init, ExprRef::Record(_)));
}

#[test]
fn intrinsic_struct_is_a_linked_struct_node() {
    // the intrinsic linkage rides the modifier chain the same way — one
    // node per kind; it carries no fields and keeps the spelled vis
    let (doc, diags) = parse(
        "export intrinsic struct Future<T> {\n    public function poll(self) -> boolean;\n}\n",
    );
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(h) = ast.root().items(ast)[0] else {
        panic!("expected a struct");
    };
    let d = h.get(ast);
    assert_eq!(d.linkage(), Linkage::Intrinsic);
    assert_eq!(d.vis(), rut_ast::Vis::Pub);
    assert_eq!(d.generics.len(), 1, "the type parameter rides the head");
    assert!(d.fields.is_empty(), "the layout belongs to the engine");
    assert_eq!(d.methods.len(), 1);
    let MethodRef::Method(mh) = d.methods[0] else {
        panic!("a real member: {:?}", d.methods[0]);
    };
    let m = mh.get(ast);
    assert!(m.body.is_none(), "every intrinsic member is bodiless");
}
