//! The declared-conformance head clause: `struct Name implement I1, I2`
//! parses as a signature-only list on the head (the members stay in the
//! body), and the word `implement` stays a plain identifier everywhere off the
//! head.

mod common;

use common::parse;

use rut_ast::{FieldRef, ItemRef, TyRef};

/// the dotted name of a type path, for readable assertions
fn ty_name(doc: &rut_ast::Doc, t: TyRef) -> String {
    let ast = doc.ast();
    match t {
        TyRef::Path(h) => h
            .get(ast)
            .segs
            .iter()
            .map(|s| doc.text(s.name.span))
            .collect::<Vec<_>>()
            .join("::"),
        _ => "<non-path>".to_string(),
    }
}

#[test]
fn class_and_struct_heads_carry_impl_lists() {
    let src = "\
struct S implement Shape, Encodable { x: int32; }
struct C implement Shape, io::Writable { y: int32; }
struct Flow<E> implement IntoFlow<E> { e: E; }
";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);

    let ItemRef::Struct(sh) = items[0] else {
        panic!("expected a struct, got {:?}", items[0]);
    };
    let s = sh.get(ast);
    let names: Vec<String> = s.impls.iter().map(|&t| ty_name(&doc, t)).collect();
    assert_eq!(names, ["Shape", "Encodable"], "struct clause in order");
    assert_eq!(s.fields.len(), 1, "the members stay in the body");

    let ItemRef::Struct(ch) = items[1] else {
        panic!("expected a class, got {:?}", items[1]);
    };
    let c = ch.get(ast);
    let names: Vec<String> = c.impls.iter().map(|&t| ty_name(&doc, t)).collect();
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
    assert_eq!(doc.text(segs[0].name.span), "IntoFlow");
    assert_eq!(segs[0].generics.len(), 1, "generic interface argument");
    let TyRef::Path(arg) = segs[0].generics[0] else {
        panic!("expected a path argument");
    };
    assert_eq!(doc.text(arg.get(ast).segs[0].name.span), "E");
}

#[test]
fn implement_clause_follows_the_head() {
    let src = "\
struct JsonI64 implement JsonI64Encode, JsonDecode { inner: int64; }
struct Wrapped implement Enc { inner: string; public function encode(self) -> nil { } }
";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);

    let ItemRef::Struct(ch) = items[0] else {
        panic!("expected a struct, got {:?}", items[0]);
    };
    let c = ch.get(ast);
    assert_eq!(c.impls.len(), 2, "the clause follows the head");
    let names: Vec<String> = c.impls.iter().map(|&t| ty_name(&doc, t)).collect();
    assert_eq!(names, ["JsonI64Encode", "JsonDecode"]);
    assert_eq!(c.fields.len(), 1, "the one field only");

    let ItemRef::Struct(ch) = items[1] else {
        panic!("expected a struct, got {:?}", items[1]);
    };
    let c = ch.get(ast);
    assert!(c.impls.len() == 1 && c.fields.len() == 1 && c.methods.len() == 1);
}

#[test]
fn implement_is_a_contextual_word_off_the_head() {
    let src = "\
struct C {
    impl: int32;
}
function impl() -> int32 { return 1; }
function f(impl: int32) -> int32 {
    let impl = 2;
    return impl + 1;
}
";
    let (doc, diags) = parse(src);
    assert!(
        diags.is_empty(),
        "off the head `impl` is an ordinary identifier: {diags:?}"
    );
    let ast = doc.ast();
    let ItemRef::Struct(ch) = ast.root().items(ast)[0] else {
        panic!("expected a class");
    };
    let FieldRef::Field(field) = ch.get(ast).fields[0] else {
        panic!("the field named `impl`: {:?}", ch.get(ast).fields[0]);
    };
    assert_eq!(doc.text(field.get(ast).name.span), "impl");

    // the retired block form stays unparseable — the clause is head-only
    let (_, diags) = parse("impl Shape for C { }\n");
    assert!(
        !diags.is_empty(),
        "a module-scope `impl` is still not an item: {diags:?}"
    );
}

#[test]
fn a_broken_implement_target_keeps_the_body() {
    // a missing target names the fix and still parses the body
    let (doc, diags) = parse("struct C implement { x: int32; }\n");
    assert!(
        diags.iter().any(|d| d
            .message
            .contains("expected an interface name after `implement`")),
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
    let (doc, diags) = parse("struct D implement Shape, { y: int32; }\n");
    assert!(!diags.is_empty(), "the dangling comma diagnoses: {diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(ch) = ast.root().items(ast)[0] else {
        panic!("expected a class");
    };
    let c = ch.get(ast);
    assert_eq!(c.impls.len(), 1, "the parsed target is kept");
    assert_eq!(
        ty_name(&doc, c.impls[0]),
        "Shape",
        "the parsed list survives"
    );
    assert_eq!(c.fields.len(), 1, "the body survives");

    // a non-empty garbage target is dropped up to the terminator: the
    // body and the following item both survive
    let (doc, diags) = parse("struct C implement A, 1 { x: int32; }\nstruct D { y: int32; }\n");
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
    let (doc, diags) = parse("struct C implement 1 { x: int32; }\nstruct D { y: int32; }\n");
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
    assert_eq!(doc.text(d.name.span), "D");
    assert_eq!(d.fields.len(), 1, "D's body survives");
}

#[test]
fn the_clause_does_not_move_the_decl_spans() {
    let src = "export struct P implement A, B {\n    x: int32;\n}\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(ch) = ast.root().items(ast)[0] else {
        panic!("expected a class");
    };
    let c = ch.get(ast);
    let lo = src.find("export").unwrap() as u32;
    let brace = src.find('{').unwrap() as u32;
    let close = src.rfind('}').unwrap() as u32 + 1;
    assert_eq!(c.span.lo, lo, "the span starts at the first modifier");
    assert_eq!(c.span.hi, close, "the span ends at the decl's own `}}`");
    assert_eq!(c.body_span.lo, brace, "body_span starts at `{{`");
    assert_eq!(c.body_span.hi, close, "body_span covers the braces");
}
