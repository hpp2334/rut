//! The type vocabulary's grammar pins — `__builtin_typeof T` (the raw
//! type-id value over one type operand; the `__builtin_*` namespace
//! law's one keyword), plus the misplacement/malformation diagnostics
//! the vocabulary law spells. The type-position `typeof` lane is gone
//! (v3): the word is an ordinary identifier now, and the value word
//! diagnoses its own misplacement.

mod common;

use common::{first_fn_body, let_init, parse};

use rut_ast::{ExprRef, StmtRef, TyRef};

#[test]
fn builtin_typeof_takes_one_type_operand() {
    let (doc, diags) = parse("function f() { let x = __builtin_typeof int32; }");
    assert!(diags.is_empty(), "clean parse expected: {diags:?}");
    let ast = doc.ast();
    let ExprRef::Typeid(t) = let_init(ast, first_fn_body(ast)) else {
        panic!("expected Typeid(..) at the top");
    };
    let d = t.get(ast);
    assert_eq!(d.span.lo, 23, "the node spans the keyword");
    let TyRef::Path(tp) = d.ty else {
        panic!("expected the type operand");
    };
    assert_eq!(doc.text(tp.get(ast).segs[0].name.span), "int32");
}

#[test]
fn builtin_typeof_operand_spells_generic_shapes() {
    // a map shape with its arguments and an alias-expanded spelling are
    // the same node shape — one type operand
    let (doc, diags) = parse(
        "function f() { let a = __builtin_typeof map<string, float64>; let b = __builtin_typeof uint32; }",
    );
    assert!(diags.is_empty(), "clean parse expected: {diags:?}");
    let ast = doc.ast();
    match first_fn_body(ast).get(ast).stmts[0] {
        StmtRef::Let(h) => {
            let ExprRef::Typeid(t) = h.get(ast).init else {
                panic!("expected Typeid(..)");
            };
            let TyRef::Path(tp) = t.get(ast).ty else {
                panic!("expected the type operand");
            };
            assert_eq!(tp.get(ast).segs[0].generics.len(), 2);
        }
        ref s => panic!("let stmt, got {s:?}"),
    }
}

#[test]
fn builtin_typeof_in_type_position_is_the_misplacement() {
    let (_, diags) = parse("function f() { let x: __builtin_typeof int32 = 1; }");
    assert!(
        diags
            .iter()
            .any(|d| d.message == "`__builtin_typeof` is a value, not a type"),
        "the vocabulary law's type-position diagnostic: {diags:?}"
    );
}

#[test]
fn a_malformed_builtin_typeof_operand_anchors_at_the_keyword() {
    let (_, diags) = parse("function f() { let x = __builtin_typeof; }");
    assert!(
        diags.iter().any(|d| d.span.lo == 23
            && d.span.hi == 39
            && d.message
                .starts_with("`__builtin_typeof` needs a type operand")),
        "the parse error anchors at the keyword: {diags:?}"
    );
}

#[test]
fn the_word_is_reserved() {
    // a binding may not carry it — it is the vocabulary, not a name
    let (_, diags) = parse("function f() { let __builtin_typeof = 1; }");
    assert!(
        diags.iter().any(|d| d.message.contains("expected")),
        "`__builtin_typeof` must not bind as a name: {diags:?}"
    );
}

#[test]
fn builtin_typeof_is_an_atom_under_operators() {
    // the folded value composes: postfix, binary, cast — the atom
    // frame's postfix loop owns what follows
    let (_, diags) = parse(
        "function f() { let a = __builtin_typeof uint32 == __builtin_typeof uint64; let b = __builtin_typeof int64 + 1; }",
    );
    assert!(diags.is_empty(), "clean parse expected: {diags:?}");
}
