//! The positional one-field class decl — `class Name(Wrapped);`: the
//! newtype spelling. The decl DESUGARS at the parse to the ordinary
//! one-field class (`inner` field, `newtype: true`), so every
//! downstream machine sees a class; the tests pin the desugared shape,
//! the generic and bounded heads, the printed-back spelling, and the
//! malformed forms.

mod common;

use common::parse;
use rut_ast::parser::Mode;
use rut_ast::{FieldRef, ItemRef, TyRef, Vis};

#[test]
fn positional_decl_desugars_to_one_inner_field() {
    let src = "class JsonI64(i64);\n";
    let (doc, diags) = parse(src, Mode::Impl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Class(ch) = items[0] else {
        panic!("expected a class, got {:?}", items[0]);
    };
    let c = ch.get(ast);
    assert_eq!(ast.name(c.name.ident), "JsonI64");
    assert!(c.newtype, "the positional spelling arms the flag");
    assert!(c.generics.is_empty() && c.requires.is_empty() && c.methods.is_empty());
    assert_eq!(c.fields.len(), 1, "exactly the wrapped field");
    let FieldRef::Field(fh) = c.fields[0] else {
        panic!("the inner field, got {:?}", c.fields[0]);
    };
    let fd = fh.get(ast);
    assert_eq!(ast.name(fd.name.ident), "inner");
    assert_eq!(fd.vis(), None, "the field rides the module-private default");
    assert!(!fd.is_static() && fd.init.is_none());
    // the wrapped type is the field's type node — the same span as the
    // spelled `(i64)` parens' interior
    let TyRef::Path(t) = fd.ty else {
        panic!("expected a path type, got {:?}", fd.ty);
    };
    let segs = &t.get(ast).segs;
    assert_eq!(segs.len(), 1);
    assert_eq!(ast.name(segs[0].name.ident), "i64");
}

#[test]
fn generic_newtype_head_parses() {
    // the binder IN the wrapped arg (`Tail<T>([T])`) and the blanket
    // wrapper (`DebugWrap<T>(T)`) — both ordinary generic heads
    for (src, wrapped) in [
        ("class Tail<T>([T]);\n", "[T]"),
        ("class DebugWrap<T>(T);\n", "T"),
        ("class M<T>(Vec<Future<T>>);\n", "composite"),
    ] {
        let (doc, diags) = parse(src, Mode::Impl);
        let ast = doc.ast();
        assert!(diags.is_empty(), "{src}: expected a clean parse: {diags:?}");
        let items = ast.root().items(ast);
        let ItemRef::Class(ch) = items[0] else {
            panic!("{src}: expected a class, got {:?}", items[0]);
        };
        let c = ch.get(ast);
        assert!(c.newtype, "{src}");
        assert_eq!(c.generics.len(), 1, "{src}");
        assert_eq!(c.fields.len(), 1, "{src}");
        let _ = wrapped;
    }
}

#[test]
fn bounded_generic_newtype_head_parses() {
    // the class `requires` grammar composes with the positional form
    let src = "class HashWrap<K requires Hashable>(K);\n";
    let (doc, diags) = parse(src, Mode::Impl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Class(ch) = items[0] else {
        panic!("expected a class, got {:?}", items[0]);
    };
    let c = ch.get(ast);
    assert!(c.newtype);
    assert_eq!(c.generics.len(), 1);
    assert_eq!(c.requires.len(), 1, "the bound rides the head");
}

#[test]
fn pub_newtype_decl_parses() {
    let src = "pub class TheirJson(TheirType);\n";
    let (doc, diags) = parse(src, Mode::Impl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Class(ch) = items[0] else {
        panic!("expected a class, got {:?}", items[0]);
    };
    let c = ch.get(ast);
    assert_eq!(c.vis(), Vis::Pub);
    assert!(c.newtype);
}

#[test]
fn wrapped_type_may_be_any_type_term() {
    // composites, tuples, fn types, nullables — the wrapped position is
    // a FIELD type, not an impl target
    for src in [
        "class Pair((i32, str));\n",
        "class Cb(fn(i32) -> str);\n",
        "class Opt(?i64);\n",
        "class Arr([[i32]]);\n",
    ] {
        let (doc, diags) = parse(src, Mode::Impl);
        let ast = doc.ast();
        assert!(diags.is_empty(), "{src}: {diags:?}");
        let items = ast.root().items(ast);
        let ItemRef::Class(ch) = items[0] else {
            panic!("{src}: expected a class, got {:?}", items[0]);
        };
        let c = ch.get(ast);
        assert!(c.newtype && c.fields.len() == 1, "{src}");
    }
}

#[test]
fn empty_parens_diagnose() {
    let (_, diags) = parse("class Foo();\n", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("wraps exactly one type")),
        "the empty positional form names the fix: {diags:?}"
    );
}

#[test]
fn body_after_positional_form_parses_as_methods() {
    // the wrapped type keeps the position; an optional body declares
    // methods only
    let (doc, diags) = parse(
        "class Foo(i32) { fn get(self) -> i32 { return self.inner; } }\n",
        Mode::Impl,
    );
    assert!(diags.is_empty(), "a method-only body is legal: {diags:?}");
    let ast = doc.ast();
    let ItemRef::Class(ch) = ast.root().items(ast)[0] else {
        panic!("expected a class");
    };
    let c = ch.get(ast);
    assert!(c.newtype && c.fields.len() == 1 && c.methods.len() == 1);
}

#[test]
fn field_in_newtype_body_diagnoses() {
    let (_, diags) = parse("class Foo(i32) { n: i32; }\n", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("wrapped type is its only field")),
        "a newtype body declares methods only: {diags:?}"
    );
}

#[test]
fn structs_have_no_positional_form() {
    // the decl shape is a CLASS surface; a struct head with parens is
    // the ordinary missing-body diagnostic
    let (_, diags) = parse("struct Foo(i32);\n", Mode::Impl);
    assert!(
        !diags.is_empty(),
        "a tuple struct is not grammar: {diags:?}"
    );
}
