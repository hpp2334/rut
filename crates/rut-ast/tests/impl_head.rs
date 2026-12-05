//! The declared-conformance head clause: `class/struct Name .. impl I1, I2`
//! parses as a signature-only list on the head (the members stay in the
//! body), the newtype spelling places it after the wrapped `(T)`, and the
//! word `impl` stays a plain identifier everywhere off the head.

mod common;

use common::parse;
use rut_ast::parser::Mode;
use rut_ast::{Ast, ItemRef, TyRef};

/// the dotted name of a type path, for readable assertions
fn ty_name(ast: &Ast, t: TyRef) -> String {
    match t {
        TyRef::Path(h) => h
            .get(ast)
            .segs
            .iter()
            .map(|s| ast.name(s.name.ident))
            .collect::<Vec<_>>()
            .join("::"),
        _ => "<non-path>".to_string(),
    }
}

#[test]
fn class_and_struct_heads_carry_impl_lists() {
    let src = "\
struct S impl Shape, Encodable { x: i32; }
struct C impl Shape, io::Writable { y: i32; }
struct Flow<E> impl IntoFlow<E> { e: E; }
";
    let (doc, diags) = parse(src, Mode::Impl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);

    let ItemRef::Struct(sh) = items[0] else {
        panic!("expected a struct, got {:?}", items[0]);
    };
    let s = sh.get(ast);
    let names: Vec<String> = s.impls.iter().map(|&t| ty_name(ast, t)).collect();
    assert_eq!(names, ["Shape", "Encodable"], "struct clause in order");
    assert_eq!(s.fields.len(), 1, "the members stay in the body");

    let ItemRef::Struct(ch) = items[1] else {
        panic!("expected a class, got {:?}", items[1]);
    };
    let c = ch.get(ast);
    let names: Vec<String> = c.impls.iter().map(|&t| ty_name(ast, t)).collect();
    assert_eq!(names, ["Shape", "io::Writable"], "module-qualified entries");
    assert_eq!(c.fields.len(), 1);

    let ItemRef::Struct(ch) = items[2] else {
        panic!("expected a class, got {:?}", items[2]);
    };
    let c = ch.get(ast);
    assert_eq!(c.impls.len(), 1);
    let TyRef::Path(ih) = c.impls[0] else {
        panic!("expected a path target");
    };
    let segs = &ih.get(ast).segs;
    assert_eq!(ast.name(segs[0].name.ident), "IntoFlow");
    assert_eq!(segs[0].generics.len(), 1, "generic interface argument");
    let TyRef::Path(arg) = segs[0].generics[0] else {
        panic!("expected a path argument");
    };
    assert_eq!(ast.name(arg.get(ast).segs[0].name.ident), "E");
}

#[test]
fn newtype_impl_clause_follows_the_wrapped_type() {
    let src = "\
struct JsonI64(i64) impl JsonI64Encode, JsonDecode;
struct Wrapped(str) impl Enc { pub fn encode(self) -> nil { } }
";
    let (doc, diags) = parse(src, Mode::Impl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);

    let ItemRef::Struct(ch) = items[0] else {
        panic!("expected a class, got {:?}", items[0]);
    };
    let c = ch.get(ast);
    assert!(c.newtype, "the positional spelling stays a newtype");
    assert_eq!(c.impls.len(), 2, "the clause follows the `(T)`");
    let names: Vec<String> = c.impls.iter().map(|&t| ty_name(ast, t)).collect();
    assert_eq!(names, ["JsonI64Encode", "JsonDecode"]);
    assert_eq!(c.fields.len(), 1, "the synthesized inner field only");

    let ItemRef::Struct(ch) = items[1] else {
        panic!("expected a class, got {:?}", items[1]);
    };
    let c = ch.get(ast);
    assert!(c.newtype && c.impls.len() == 1 && c.methods.len() == 1);
}

#[test]
fn impl_is_a_contextual_word_off_the_head() {
    let src = "\
struct C {
    impl: i32;
}
fn impl() -> i32 { return 1; }
fn f(impl: i32) -> i32 {
    let impl = 2;
    return impl + 1;
}
";
    let (doc, diags) = parse(src, Mode::Impl);
    assert!(
        diags.is_empty(),
        "off the head `impl` is an ordinary identifier: {diags:?}"
    );
    let ast = doc.ast();
    let ItemRef::Struct(ch) = ast.root().items(ast)[0] else {
        panic!("expected a class");
    };
    let field = ch.get(ast).fields[0]
        .as_field()
        .expect("the field named `impl`");
    assert_eq!(ast.name(field.get(ast).name.ident), "impl");

    // the retired block form stays unparseable — the clause is head-only
    let (_, diags) = parse("impl Shape for C { }\n", Mode::Impl);
    assert!(
        !diags.is_empty(),
        "a module-scope `impl` is still not an item: {diags:?}"
    );
}

#[test]
fn a_broken_impl_target_keeps_the_body() {
    // a missing target names the fix and still parses the body
    let (doc, diags) = parse("struct C impl { x: i32; }\n", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected an interface name after `impl`")),
        "the clause diagnostic is specific: {diags:?}"
    );
    let ast = doc.ast();
    let ItemRef::Struct(ch) = ast.root().items(ast)[0] else {
        panic!("expected a class");
    };
    let c = ch.get(ast);
    assert!(c.impls.is_empty(), "a failed target is dropped");
    assert_eq!(c.fields.len(), 1, "the body still parses");

    // a trailing comma is an ordinary parse error: the parsed list and
    // the body survive
    let (doc, diags) = parse("struct D impl Shape, { y: i32; }\n", Mode::Impl);
    assert!(!diags.is_empty(), "the dangling comma diagnoses: {diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(ch) = ast.root().items(ast)[0] else {
        panic!("expected a class");
    };
    let c = ch.get(ast);
    assert_eq!(c.impls.len(), 1, "the parsed target is kept");
    assert_eq!(
        ty_name(ast, c.impls[0]),
        "Shape",
        "the parsed list survives"
    );
    assert_eq!(c.fields.len(), 1, "the body survives");

    // a non-empty garbage target is dropped up to the terminator: the
    // body and the following item both survive
    let (doc, diags) = parse(
        "struct C impl A, 1 { x: i32; }\nstruct D { y: i32; }\n",
        Mode::Impl,
    );
    assert!(!diags.is_empty(), "the garbage target diagnoses: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "the following item survives: {diags:?}");
    let ItemRef::Struct(ch) = items[0] else {
        panic!("expected struct C");
    };
    let c = ch.get(ast);
    assert_eq!(c.impls.len(), 1, "the parsed target is kept");
    assert_eq!(c.fields.len(), 1, "C's body survives");
    let ItemRef::Struct(ch) = items[1] else {
        panic!("expected struct D");
    };
    assert_eq!(ch.get(ast).fields.len(), 1, "D survives");

    // an immediate non-identifier target is dropped up to the body, so
    // the head still takes its body and the following item survives
    let (doc, diags) = parse(
        "struct C impl 1 { x: i32; }\nstruct D { y: i32; }\n",
        Mode::Impl,
    );
    assert!(!diags.is_empty(), "the garbage target diagnoses: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "the following item survives: {diags:?}");
    let ItemRef::Struct(ch) = items[0] else {
        panic!("expected struct C");
    };
    let c = ch.get(ast);
    assert!(c.impls.is_empty(), "the garbage target is dropped");
    assert_eq!(c.fields.len(), 1, "C's body survives");
    let ItemRef::Struct(ch) = items[1] else {
        panic!("expected struct D");
    };
    let d = ch.get(ast);
    assert_eq!(ast.name(d.name.ident), "D");
    assert_eq!(d.fields.len(), 1, "D's body survives");
}

#[test]
fn the_clause_does_not_move_the_decl_spans() {
    let src = "pub struct P impl A, B {\n    x: i32;\n}\n";
    let (doc, diags) = parse(src, Mode::Impl);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(ch) = ast.root().items(ast)[0] else {
        panic!("expected a class");
    };
    let c = ch.get(ast);
    let lo = src.find("pub").unwrap() as u32;
    let brace = src.find('{').unwrap() as u32;
    let close = src.rfind('}').unwrap() as u32 + 1;
    assert_eq!(c.span.lo, lo, "the span starts at the first modifier");
    assert_eq!(c.span.hi, close, "the span ends at the decl's own `}}`");
    assert_eq!(c.body_span.lo, brace, "body_span starts at `{{`");
    assert_eq!(c.body_span.hi, close, "body_span covers the braces");
}
