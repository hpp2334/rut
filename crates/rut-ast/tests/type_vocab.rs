//! The type vocabulary's grammar pins — `typeid T` (a value
//! expression over one type operand) and `typeof e` (a type-position
//! operator over one expression operand), plus the three
//! misplacement/malformation diagnostics the vocabulary law spells.

mod common;

use common::{first_fn_body, let_init, parse};
use rut_ast::parser::Mode;
use rut_ast::{ExprRef, StmtRef, TyRef};

#[test]
fn typeid_takes_one_type_operand() {
    let (doc, diags) = parse("fn f() { let x = typeid i32; }", Mode::Impl);
    assert!(diags.is_empty(), "clean parse expected: {diags:?}");
    let ast = doc.ast();
    let ExprRef::Typeid(t) = let_init(ast, first_fn_body(ast)) else {
        panic!("expected Typeid(..) at the top");
    };
    let d = t.get(ast);
    assert_eq!(d.span.lo, 17, "the node spans the keyword");
    let TyRef::Path(tp) = d.ty else {
        panic!("expected the type operand");
    };
    assert_eq!(ast.name(tp.get(ast).segs[0].name.ident), "i32");
}

#[test]
fn typeid_operand_spells_generic_shapes() {
    // a map shape with its arguments and an alias-expanded spelling are
    // the same node shape — one type operand
    let (doc, diags) = parse(
        "fn f() { let a = typeid map<str, f64>; let b = typeid u32; }",
        Mode::Impl,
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
fn typeof_takes_one_expr_operand_in_type_position() {
    let (doc, diags) = parse(
        "struct P { x: i32; }\nfn f() { let g: typeof P::mk = nil; }",
        Mode::Impl,
    );
    assert!(diags.is_empty(), "clean parse expected: {diags:?}");
    let ast = doc.ast();
    let Some(b) = ast.root().items(ast).iter().rev().find_map(|i| match i {
        rut_ast::ItemRef::Fn(h) => h.get(ast).body,
        _ => None,
    }) else {
        panic!("no fn body");
    };
    match b.get(ast).stmts[0] {
        StmtRef::Let(h) => {
            let Some(TyRef::Typeof(t)) = h.get(ast).ty else {
                panic!("expected TyTypeof(..)");
            };
            let d = t.get(ast);
            assert_eq!(d.span.lo, 37, "the annotation spans the keyword");
            let ExprRef::Path(p) = d.expr else {
                panic!("expected the expression operand");
            };
            assert_eq!(p.get(ast).segs.len(), 2);
        }
        ref s => panic!("let stmt, got {s:?}"),
    }
}

#[test]
fn typeof_nests_in_type_wrappers() {
    // `?typeof P::mk` — the operator rides any type position
    let (_, diags) = parse(
        "struct P { x: i32; }\nfn f() { let g: ?typeof P::mk = nil; }",
        Mode::Impl,
    );
    assert!(diags.is_empty(), "clean parse expected: {diags:?}");
}

#[test]
fn typeof_in_value_position_is_the_misplacement() {
    let (_, diags) = parse("fn f() { let x = typeof i32; }", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg == "`typeof` is a type, not a value — use `typeid`"),
        "the vocabulary law's value-position diagnostic: {diags:?}"
    );
}

#[test]
fn typeid_in_type_position_is_the_misplacement() {
    let (_, diags) = parse("fn f() { let x: typeid i32 = 1; }", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg == "`typeid` is a value, not a type"),
        "the vocabulary law's type-position diagnostic: {diags:?}"
    );
}

#[test]
fn a_malformed_typeid_operand_anchors_at_the_keyword() {
    let (_, diags) = parse("fn f() { let x = typeid; }", Mode::Impl);
    assert!(
        diags.iter().any(|d| d.span.lo == 17
            && d.span.hi == 23
            && d.msg.starts_with("`typeid` needs a type operand")),
        "the parse error anchors at the keyword: {diags:?}"
    );
}

#[test]
fn a_malformed_typeof_operand_anchors_at_the_keyword() {
    let (_, diags) = parse("fn f() { let x: typeof = 1; }", Mode::Impl);
    assert!(
        diags.iter().any(|d| d.span.lo == 16
            && d.span.hi == 22
            && d.msg.starts_with("`typeof` needs an expression operand")),
        "the parse error anchors at the keyword: {diags:?}"
    );
}

#[test]
fn the_words_are_reserved() {
    // a binding may not carry them — they are the vocabulary, not names
    for kw in ["typeid", "typeof"] {
        let (_, diags) = parse(&format!("fn f() {{ let {kw} = 1; }}"), Mode::Impl);
        assert!(
            diags.iter().any(|d| d.msg.contains("expected")),
            "`{kw}` must not bind as a name: {diags:?}"
        );
    }
}

#[test]
fn typeid_is_an_atom_under_operators() {
    // the folded value composes: postfix, binary, cast — the atom
    // frame's postfix loop owns what follows
    let (_, diags) = parse(
        "fn f() { let a = typeid u32 == typeid u64; let b = typeid i64 + 1; }",
        Mode::Impl,
    );
    assert!(diags.is_empty(), "clean parse expected: {diags:?}");
}
