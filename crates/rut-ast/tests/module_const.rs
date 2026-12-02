//! The module-constant law's grammar gate: at module scope `const`
//! declares and `let` is exactly one diagnostic naming the fix — the
//! rejected head is consumed, so no generic recovery row doubles it.

mod common;

use common::parse;
use rut_ast::parser::Mode;
use rut_ast::{ItemRef, Vis};

const IMPL: Mode = Mode::Impl;

#[test]
fn module_const_parses_to_its_own_item() {
    let (doc, diags) = parse("const ANSWER: i32 = 42;\npub const NAME = \"rut\";\n", IMPL);
    assert!(diags.is_empty(), "clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);

    let ItemRef::ModuleConst(h) = items[0] else {
        panic!("`const` is a module declaration");
    };
    let d = h.get(ast);
    assert_eq!(ast.name(d.name.ident), "ANSWER");
    assert!(d.ty.is_some(), "the annotation rides the const");
    assert_eq!(d.vis(), Vis::Self_);
    assert_eq!(doc.text(d.span), "const ANSWER: i32 = 42;");

    let ItemRef::ModuleConst(h) = items[1] else {
        panic!("`pub const` is a module declaration");
    };
    let d = h.get(ast);
    assert_eq!(d.vis(), Vis::Pub);
    assert_eq!(doc.text(d.span), "pub const NAME = \"rut\";");
}

#[test]
fn module_scope_let_is_one_diagnostic_with_the_const_fix() {
    let (doc, diags) = parse("let token = 1;\n", IMPL);
    assert_eq!(diags.len(), 1, "exactly one diagnostic: {diags:?}");
    assert!(
        diags[0]
            .msg
            .contains("module constant is declared with `const`"),
        "the fix is named: {}",
        diags[0].msg
    );
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 1, "the fence is the one item");
    let ItemRef::Error(h) = items[0] else {
        panic!("the rejected head fences");
    };
    assert_eq!(doc.text(h.get(ast).span), "let token = 1;");
}

#[test]
fn pub_module_scope_let_names_the_pub_const_spelling() {
    let (doc, diags) = parse("pub let token = 1;\n", IMPL);
    assert_eq!(diags.len(), 1, "exactly one diagnostic: {diags:?}");
    assert!(
        diags[0].msg.contains("`pub const`"),
        "the surface spelling is named: {}",
        diags[0].msg
    );
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 1, "the fence is the one item");
    let ItemRef::Error(h) = items[0] else {
        panic!("the rejected head fences");
    };
    assert_eq!(doc.text(h.get(ast).span), "pub let token = 1;");
}

#[test]
fn local_const_and_for_const_are_untouched() {
    let src = "fn f(xs: Vec<i32>) -> nil {\n\
               \x20   const x = 1;\n\
               \x20   const (a, b) = (1, 2);\n\
               \x20   for (const t of xs) {\n\
               \x20       print(t);\n\
               \x20   }\n\
               }\n";
    let (doc, diags) = parse(src, IMPL);
    assert!(diags.is_empty(), "clean parse: {diags:?}");
    assert!(doc.ast().is_clean());
}
