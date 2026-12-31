//! The module-constant law's grammar gate: at module scope `const`
//! declares and `let` is exactly one diagnostic naming the fix — the
//! rejected head is consumed, so no generic recovery row doubles it.

mod common;

use common::parse;

use rut_ast::{ItemRef, Vis};

#[test]
fn module_const_parses_to_its_own_item() {
    let (doc, diags) = parse("const ANSWER: int32 = 42;\nexport const NAME = \"rut\";\n");
    assert!(diags.is_empty(), "clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);

    let ItemRef::ModuleConst(h) = items[0] else {
        panic!("`const` is a module declaration");
    };
    let d = h.get(ast);
    assert_eq!(doc.text(d.name.span), "ANSWER");
    assert!(d.ty.is_some(), "the annotation rides the const");
    assert_eq!(d.vis(), Vis::Self_);
    assert_eq!(doc.text(d.span), "const ANSWER: int32 = 42;");

    let ItemRef::ModuleConst(h) = items[1] else {
        panic!("`pub const` is a module declaration");
    };
    let d = h.get(ast);
    assert_eq!(d.vis(), Vis::Pub);
    assert_eq!(doc.text(d.span), "export const NAME = \"rut\";");
}

#[test]
fn module_scope_let_is_one_diagnostic_with_the_const_fix() {
    let (doc, diags) = parse("let token = 1;\n");
    assert_eq!(diags.len(), 1, "exactly one diagnostic: {diags:?}");
    assert!(
        diags[0]
            .message
            .contains("module constant is declared with `const`"),
        "the fix is named: {}",
        diags[0].message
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
fn export_let_names_the_export_const_spelling() {
    let (doc, diags) = parse("export let token = 1;\n");
    assert_eq!(diags.len(), 1, "exactly one diagnostic: {diags:?}");
    assert!(
        diags[0].message.contains("`export let`")
            && diags[0].message.contains("`export const NAME: T = value;`"),
        "the surface spelling is named: {}",
        diags[0].message
    );
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 1, "the fence is the one item");
    let ItemRef::Error(h) = items[0] else {
        panic!("the rejected head fences");
    };
    assert_eq!(doc.text(h.get(ast).span), "export let token = 1;");
}

#[test]
fn local_const_and_for_const_are_untouched() {
    let src = "function f(xs: Vec<int32>) -> nil {\n\
               \x20   const x = 1;\n\
               \x20   const (a, b) = (1, 2);\n\
               \x20   for (const t of xs) {\n\
               \x20       print(t);\n\
               \x20   }\n\
               }\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "clean parse: {diags:?}");
    assert!(doc.ast().is_clean());
}
