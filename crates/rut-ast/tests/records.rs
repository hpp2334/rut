//! The one-record law in the grammar: `struct` is the only user-defined
//! record declaration; `class` is an ordinary identifier; the record
//! literal is `ExprRef::Record`; `host struct` is the host-linked
//! declaration-file record.

mod common;

use common::{last_fn_body, let_init, parse};
use rut_ast::parser::Mode;
use rut_ast::{ExprRef, ItemRef, Linkage, StmtRef};

#[test]
fn struct_parses_in_both_modes() {
    let src = "struct Point {\n    pub x: i32;\n    pub y: i32;\n}\n";
    for mode in [Mode::Impl, Mode::Decl] {
        let (doc, diags) = parse(src, mode);
        assert!(diags.is_empty(), "{mode:?}: {diags:?}");
        let ast = doc.ast();
        let ItemRef::Struct(h) = ast.root().items(ast)[0] else {
            panic!("expected a struct");
        };
        let d = h.get(ast);
        assert_eq!(ast.name(d.name.ident), "Point");
        assert_eq!(d.fields.len(), 2);
        assert_eq!(d.linkage(), Linkage::Plain);
    }
}

#[test]
fn class_is_an_ordinary_identifier() {
    // a fn and a binding may spell `class`
    let (_, diags) = parse(
        "fn class() -> nil { let class = 1; let x = class; }",
        Mode::Impl,
    );
    assert!(diags.is_empty(), "`class` names a fn/binding: {diags:?}");

    // at module scope the dispatcher draws the ordinary error
    let (_, diags) = parse("class Foo { x: i32 }", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected a declaration, found `class`")),
        "module-scope `class` is no declaration: {diags:?}"
    );
}

#[test]
fn record_literal_is_expr_ref_record() {
    let src = "struct Point {\n    pub x: i32;\n    pub y: i32;\n}\n\
               fn f() -> Point { let p = Point { x: 1, y: 2 }; p }";
    let (doc, diags) = parse(src, Mode::Impl);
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
    let src = "struct P {\n    pub x: i32;\n    fn mk(x: i32) -> Self { let p = Self { x: x }; return p; }\n}\n";
    let (doc, diags) = parse(src, Mode::Impl);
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
fn host_struct_is_a_linked_struct_node() {
    let (doc, diags) = parse(
        "pub host struct Location {\n    file: str,\n    line: i32,\n}\n",
        Mode::Decl,
    );
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(h) = ast.root().items(ast)[0] else {
        panic!("expected a struct");
    };
    let d = h.get(ast);
    assert_eq!(d.linkage(), Linkage::Host);
    assert!(d.linkage().forces_pub(), "the crossing law is public");
    assert_eq!(d.fields.len(), 2);
    assert!(d.methods.is_empty());
    let field = d.fields[0].as_field().expect("a real field").get(ast);
    assert!(
        field.vis().is_none(),
        "host struct fields carry no visibility dial"
    );
}

#[test]
fn intrinsic_struct_is_a_linked_struct_node() {
    // the intrinsic linkage rides the modifier chain the same way — one
    // node per kind; it carries no fields and keeps the spelled vis
    let (doc, diags) = parse(
        "pub intrinsic struct Future<T> {\n    pub fn poll(self) -> bool;\n}\n",
        Mode::Impl,
    );
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(h) = ast.root().items(ast)[0] else {
        panic!("expected a struct");
    };
    let d = h.get(ast);
    assert_eq!(d.linkage(), Linkage::Intrinsic);
    assert!(
        !d.linkage().forces_pub(),
        "the intrinsic linkage does NOT force pub"
    );
    assert_eq!(d.vis(), rut_ast::Vis::Pub);
    assert_eq!(d.generics.len(), 1, "the type parameter rides the head");
    assert!(d.fields.is_empty(), "the layout belongs to the engine");
    assert_eq!(d.methods.len(), 1);
    let m = d.methods[0].as_method().expect("a real member").get(ast);
    assert!(m.body.is_none(), "every intrinsic member is bodiless");
}
