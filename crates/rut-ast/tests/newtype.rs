//! The positional one-field struct spelling is REFUSED — the
//! one-construction law: a struct has one shape grammar (the braced
//! field list) and one call-form constructor (the designated
//! — there is no call form at all). Every scenario pins the one hard
//! diagnostic and the fence: the following item survives.

mod common;

use common::parse;
use rut_ast::parser::Mode;
use rut_ast::ItemRef;

const REFUSAL: &str = "declares its fields in a braced body";

#[test]
fn positional_decl_refused() {
    let src = "struct W(i64);\n";
    let (_, diags) = parse(src, Mode::Impl);
    assert!(
        diags.iter().any(|d| d.msg.contains(REFUSAL)),
        "{src}: the positional spelling is refused: {diags:?}"
    );
}

#[test]
fn generic_positional_head_refused() {
    // the binder IN the wrapped arg (`Tail<T>([T])`) and the blanket
    // wrapper (`DebugWrap<T>(T)`) — every head shape refuses alike
    for src in ["struct Tail<T>([T]);\n", "struct DebugWrap<T>(T);\n"] {
        let (_, diags) = parse(src, Mode::Impl);
        assert!(
            diags.iter().any(|d| d.msg.contains(REFUSAL)),
            "{src}: the positional spelling is refused: {diags:?}"
        );
    }
}

#[test]
fn bounded_generic_positional_head_refused() {
    // the struct `requires` grammar composes with the head — the `(`
    // after it is still the refusal
    let src = "struct HashWrap<K requires Hashable>(K);\n";
    let (_, diags) = parse(src, Mode::Impl);
    assert!(
        diags.iter().any(|d| d.msg.contains(REFUSAL)),
        "{src}: the positional spelling is refused: {diags:?}"
    );
}

#[test]
fn pub_positional_decl_refused() {
    let src = "pub struct TheirJson(TheirType);\n";
    let (_, diags) = parse(src, Mode::Impl);
    assert!(
        diags.iter().any(|d| d.msg.contains(REFUSAL)),
        "{src}: the positional spelling is refused: {diags:?}"
    );
}

#[test]
fn wrapped_type_form_does_not_matter() {
    // composites, tuples, fn types, nullables — the refusal is the
    // GRAMMAR's, not the wrapped term's
    for src in [
        "struct Pair((i32, str));\n",
        "struct Cb(fn(i32) -> str);\n",
        "struct Opt(?i64);\n",
        "struct Arr([[i32]]);\n",
    ] {
        let (_, diags) = parse(src, Mode::Impl);
        assert!(
            diags.iter().any(|d| d.msg.contains(REFUSAL)),
            "{src}: the positional spelling is refused: {diags:?}"
        );
    }
}

#[test]
fn empty_parens_refused() {
    let (_, diags) = parse("struct Foo();\n", Mode::Impl);
    assert!(
        diags.iter().any(|d| d.msg.contains(REFUSAL)),
        "the empty positional form refuses under the one diag: {diags:?}"
    );
}

#[test]
fn body_after_positional_form_refused() {
    // the method-only body spelling dies with the mode — the `(` is
    // the refusal either way
    let (_, diags) = parse(
        "struct Foo(i32) { fn get(self) -> i32 { return 0; } }\n",
        Mode::Impl,
    );
    assert!(
        diags.iter().any(|d| d.msg.contains(REFUSAL)),
        "the positional spelling is refused: {diags:?}"
    );
}

#[test]
fn next_item_survives_the_fence() {
    // identity damage → an ErrorNode in the item list; the next
    // item's own parse is untouched
    let src = "struct W(i64);\nfn after() -> i32 { return 7; }\n";
    let (doc, diags) = parse(src, Mode::Impl);
    assert!(
        diags.iter().any(|d| d.msg.contains(REFUSAL)),
        "{src}: the refusal names the braced fix: {diags:?}"
    );
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert!(items.len() == 2, "both items land: {:?}", items.len());
    assert!(
        matches!(items[0], ItemRef::Error(_)),
        "the refused decl fences as an ErrorNode"
    );
    let ItemRef::Fn(fh) = items[1] else {
        panic!("the following fn survives, got {:?}", items[1]);
    };
    let f = fh.get(ast);
    assert_eq!(ast.name(f.name.ident), "after");
    assert!(f.body.is_some(), "the survivor keeps its body");
}

#[test]
fn braced_one_field_equivalent_parses_clean() {
    // the law's replacement spelling: the one-field braced body
    let src = "struct W { inner: i64; }\n";
    let (doc, diags) = parse(src, Mode::Impl);
    assert!(diags.is_empty(), "{src}: clean: {diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(ch) = ast.root().items(ast)[0] else {
        panic!("expected a struct");
    };
    let c = ch.get(ast);
    assert_eq!(c.fields.len(), 1);
    assert!(c.methods.is_empty());
}

#[test]
fn class_is_not_a_declaration() {
    // `class` is an ordinary identifier now — at module scope the
    // dispatcher draws the ordinary expected-declaration diagnostic
    let (_, diags) = parse("class Foo(i32);\n", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected a declaration, found `class`")),
        "`class` is no declaration: {diags:?}"
    );
}
