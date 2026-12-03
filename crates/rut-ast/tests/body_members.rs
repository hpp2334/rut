//! The member-home law in the grammar: a type declares its members in
//! its own body. Fields come first, then methods; a newtype body is
//! method-only; `impl` is not an item; an enum is variants only.

mod common;

use common::parse;
use rut_ast::parser::Mode;
use rut_ast::ItemRef;

#[test]
fn class_body_methods_attach() {
    let src = "class C { n: i32; fn bump(self) -> i32 { self.n += 1; return self.n; } }";
    let (doc, diags) = parse(src, Mode::Impl);
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ItemRef::Class(h) = ast.root().items(ast)[0] else {
        panic!("expected a class")
    };
    assert_eq!(h.get(ast).fields.len(), 1);
    assert_eq!(h.get(ast).methods.len(), 1);
}

#[test]
fn struct_body_methods_attach_and_pub_is_legal_on_them() {
    let src = "struct S { x: i32; pub fn get(self) -> i32 { return self.x; } }";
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
fn pub_on_a_struct_field_still_diagnoses() {
    let (_, diags) = parse("struct S { pub x: i32; }", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("structs have no field visibility")),
        "{diags:?}"
    );
}

#[test]
fn fields_after_methods_diagnose() {
    let (_, diags) = parse("class C { fn m(self) { } n: i32; }", Mode::Impl);
    assert!(
        diags.iter().any(|d| d.msg.contains("fields come first")),
        "{diags:?}"
    );
}

#[test]
fn marker_before_visibility_is_the_law() {
    let (_, diags) = parse("class C { pub [iterable] fn m(self) { } }", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("the bracket marker comes first")),
        "{diags:?}"
    );
}

#[test]
fn newtype_body_parses_and_impl_does_not() {
    let (doc, diags) = parse(
        "class M(i64) { fn get(self) -> i64 { return self.inner; } }",
        Mode::Impl,
    );
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ItemRef::Class(h) = ast.root().items(ast)[0] else {
        panic!("expected a class")
    };
    assert!(h.get(ast).newtype && h.get(ast).methods.len() == 1);

    let (_, diags) = parse("impl M { fn get(self) -> i64 { return 0; } }", Mode::Impl);
    assert!(!diags.is_empty(), "`impl` is not an item any more");
}

#[test]
fn a_field_in_a_newtype_body_diagnoses() {
    let (_, diags) = parse("class M(i64) { n: i32; }", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("wrapped type is its only field")),
        "{diags:?}"
    );
}

#[test]
fn an_enum_body_is_variants_only() {
    let (_, diags) = parse("enum E { A, fn m() { } }", Mode::Impl);
    assert!(!diags.is_empty(), "enum methods are not grammar: {diags:?}");
}
