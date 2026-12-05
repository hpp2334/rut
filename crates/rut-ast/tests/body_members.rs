//! The member-home law in the grammar: a type declares its members in
//! its own body. Fields come first, then methods; `impl` is not an
//! item; an enum is variants only.

mod common;

use common::parse;
use rut_ast::parser::Mode;
use rut_ast::ItemRef;

#[test]
fn struct_body_methods_attach() {
    let src = "struct C { n: i32; fn bump(self) -> i32 { self.n += 1; return self.n; } }";
    let (doc, diags) = parse(src, Mode::Impl);
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(h) = ast.root().items(ast)[0] else {
        panic!("expected a struct")
    };
    assert_eq!(h.get(ast).fields.len(), 1);
    assert_eq!(h.get(ast).methods.len(), 1);
}

#[test]
fn struct_body_methods_attach_and_pub_is_legal_on_them() {
    let src = "struct S { pub x: i32; pub fn get(self) -> i32 { return self.x; } }";
    let (doc, diags) = parse(src, Mode::Impl);
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(h) = ast.root().items(ast)[0] else {
        panic!("expected a struct")
    };
    assert_eq!(h.get(ast).fields.len(), 1);
    assert_eq!(h.get(ast).methods.len(), 1);
}

#[test]
fn pub_on_a_struct_field_is_legal() {
    let (_, diags) = parse("struct S { pub x: i32; }", Mode::Impl);
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn fields_after_methods_diagnose() {
    let (_, diags) = parse("struct C { fn m(self) { } n: i32; }", Mode::Impl);
    assert!(
        diags.iter().any(|d| d.msg.contains("fields come first")),
        "{diags:?}"
    );
}

#[test]
fn marker_before_visibility_is_the_law() {
    let (_, diags) = parse("struct C { pub [iterable] fn m(self) { } }", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("the bracket marker comes first")),
        "{diags:?}"
    );
}

#[test]
fn one_field_body_takes_fields_then_methods_and_impl_does_not() {
    // a one-field braced body is an ordinary struct body: fields
    // first, then methods (the "methods only" mode is gone)
    let (doc, diags) = parse(
        "struct M { inner: i64; fn get(self) -> i64 { return self.inner; } }",
        Mode::Impl,
    );
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(h) = ast.root().items(ast)[0] else {
        panic!("expected a struct")
    };
    assert_eq!(h.get(ast).fields.len(), 1);
    assert_eq!(h.get(ast).methods.len(), 1);

    let (_, diags) = parse("impl M { fn get(self) -> i64 { return 0; } }", Mode::Impl);
    assert!(!diags.is_empty(), "`impl` is not an item any more");
}

#[test]
fn the_positional_spelling_refuses() {
    let (_, diags) = parse("struct M(i64) { n: i32; }", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("declares its fields in a braced body")),
        "{diags:?}"
    );
}

#[test]
fn an_enum_body_is_variants_only() {
    let (_, diags) = parse("enum E { A, fn m() { } }", Mode::Impl);
    assert!(!diags.is_empty(), "enum methods are not grammar: {diags:?}");
}
