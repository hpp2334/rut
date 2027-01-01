//! The declaration/item recovery law: one located row per malformed
//! declaration head, the balanced remainder consumed through the one
//! recovery transaction, and the following item parsed clean.

mod common;

use common::parse;

use rut_ast::{FieldRef, ItemRef, MethodRef};

fn fence_text(doc: &rut_ast::Doc, h: rut_ast::Handle<rut_ast::ErrorNode>) -> &str {
    h.get(doc.ast()).span.text(doc.text(doc.span()))
}

#[test]
fn class_is_one_generic_row_and_fences_the_balanced_body() {
    let src = "class Foo {\n    public x: int32;\n    function get(self) -> int32 { return self.x; }\n}\nfunction after() -> int32 { return 7; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one class row: {diags:?}");
    assert_eq!(diags[0].message, "expected a declaration, found `class`");
    assert_eq!(diags[0].span.lo, 0, "the row sits at the class keyword");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "fence + following item: {items:?}");
    let ItemRef::Error(h) = items[0] else {
        panic!("the refused class fences: {items:?}");
    };
    assert_eq!(
        fence_text(&doc, h),
        "class Foo {\n    public x: int32;\n    function get(self) -> int32 { return self.x; }\n}",
        "the fence covers the whole balanced body"
    );
    let ItemRef::Fn(fh) = items[1] else {
        panic!("the following fn survives: {items:?}");
    };
    assert_eq!(doc.text(fh.get(ast).name.span), "after");
}

#[test]
fn use_is_one_generic_row_and_consumes_its_line() {
    let src = "use Foo from \"x\";\nfunction after() -> int32 { return 1; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one use row: {diags:?}");
    assert_eq!(diags[0].message, "expected a declaration, found `use`");
    assert_eq!(diags[0].span.lo, 0);
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "fence + following item: {items:?}");
    let ItemRef::Error(h) = items[0] else {
        panic!("the use head fences");
    };
    assert_eq!(fence_text(&doc, h), "use Foo from \"x\";");
    assert!(matches!(items[1], ItemRef::Fn(_)));
}

#[test]
fn implement_is_one_generic_row_and_consumes_its_line() {
    let src = "implement Shape for Point;\nfunction after() -> int32 { return 9; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one implement row: {diags:?}");
    assert_eq!(
        diags[0].message,
        "expected a declaration, found `implement`"
    );
    assert_eq!(diags[0].span.lo, 0);
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "fence + following item: {items:?}");
    let ItemRef::Error(h) = items[0] else {
        panic!("the implement head fences");
    };
    assert_eq!(fence_text(&doc, h), "implement Shape for Point;");
    assert!(matches!(items[1], ItemRef::Fn(_)));
}

#[test]
fn typo_and_stray_brace_are_one_generic_row_each() {
    let src = "struc Foo { x: int32 }\nfunction after() -> int32 { return 1; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one typo row: {diags:?}");
    assert_eq!(diags[0].message, "expected a declaration, found `struc`");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "fence + following item: {items:?}");
    assert!(matches!(items[0], ItemRef::Error(_)));
    assert!(matches!(items[1], ItemRef::Fn(_)));

    let src = "}\nfunction after() -> int32 { return 1; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one stray-brace row: {diags:?}");
    assert_eq!(diags[0].message, "expected a declaration, found `}`");
    assert_eq!(diags[0].span.lo, 0);
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "fence + following item: {items:?}");
    assert!(matches!(items[0], ItemRef::Error(_)));
    assert!(matches!(items[1], ItemRef::Fn(_)));
}

#[test]
fn module_let_and_statement_keywords_keep_their_rows() {
    let src = "let token = 1;\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one module-let row: {diags:?}");
    assert!(
        diags[0]
            .message
            .contains("module constant is declared with `const`"),
        "{}",
        diags[0].message
    );
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Error(h) = items[0] else {
        panic!("module let fences");
    };
    assert_eq!(fence_text(&doc, h), "let token = 1;");

    let src = "for (e of items) { work(e); }\nfunction after() -> int32 { return 1; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one statement-keyword row: {diags:?}");
    assert_eq!(
        diags[0].message,
        "statements are not allowed at module scope — modules contain declarations only"
    );
    assert_eq!(diags[0].span.lo, 0);
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "fence + following item: {items:?}");
    assert!(matches!(items[0], ItemRef::Error(_)));
    assert!(matches!(items[1], ItemRef::Fn(_)));
}

#[test]
fn field_recovery_fences_one_field_and_keeps_the_next() {
    // reserved `host` field: one row at host, then the next field
    let src = "struct S { public host: int32; next: int32; }";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one host field row: {diags:?}");
    let host_at = src.find("host").unwrap() as u32;
    assert_eq!(diags[0].span.lo, host_at);
    assert_eq!(diags[0].message, "expected a field name, found `host`");
    let ast = doc.ast();
    let ItemRef::Struct(sh) = ast.root().items(ast)[0] else {
        panic!("struct survives");
    };
    let fields = &sh.get(ast).fields;
    assert_eq!(fields.len(), 2, "{fields:?}");
    assert!(matches!(fields[0], FieldRef::Error(_)));
    let FieldRef::Field(next) = fields[1] else {
        panic!("the next field survives: {:?}", fields[1]);
    };
    assert_eq!(doc.text(next.get(ast).name.span), "next");

    // comma-separated field: the comma boundary keeps the next field
    let src = "struct S { host: int32, next: int32 }";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one host field row: {diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(sh) = ast.root().items(ast)[0] else {
        panic!("struct survives");
    };
    let fields = &sh.get(ast).fields;
    assert_eq!(fields.len(), 2, "comma keeps the next field: {fields:?}");
    assert!(matches!(fields[0], FieldRef::Error(_)));
    assert!(matches!(fields[1], FieldRef::Field(_)));

    // non-ident field: one row, the next field survives
    let src = "struct S { 3; next: int32 }";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one bad field row: {diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(sh) = ast.root().items(ast)[0] else {
        panic!("struct survives");
    };
    let fields = &sh.get(ast).fields;
    assert_eq!(fields.len(), 2, "{fields:?}");
    assert!(matches!(fields[0], FieldRef::Error(_)));
    assert!(matches!(fields[1], FieldRef::Field(_)));

    // missing `:`: one row, the next field survives
    let src = "struct S { x 7; next: int32 }";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one missing-colon row: {diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(sh) = ast.root().items(ast)[0] else {
        panic!("struct survives");
    };
    let fields = &sh.get(ast).fields;
    assert_eq!(fields.len(), 2, "{fields:?}");
    assert!(matches!(fields[0], FieldRef::Error(_)));
    assert!(matches!(fields[1], FieldRef::Field(_)));
}

#[test]
fn enum_payload_recovery_keeps_later_variants_and_members() {
    let src = "struct Holder { public e: E; }\nenum E { A, Move { x: int32, y: int32 }, Quit }\nfunction after() -> int32 { return 1; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one payload row: {diags:?}");
    assert_eq!(
        diags[0].message,
        "enums declare variants only — no data payloads"
    );
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 3, "holder + enum + fn: {items:?}");
    let ItemRef::Enum(eh) = items[1] else {
        panic!("enum survives");
    };
    assert_eq!(
        eh.get(ast).members.len(),
        3,
        "payload did not split the list"
    );
    assert!(matches!(items[2], ItemRef::Fn(_)));
}

#[test]
fn method_host_and_interface_member_recovery_keep_following_members() {
    let src = "struct S { function host(self) -> int32 { return 0; } function ok(self) -> int32 { return 1; } }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one method-name row: {diags:?}");
    assert_eq!(diags[0].message, "expected a method name, found `host`");
    let ast = doc.ast();
    let ItemRef::Struct(sh) = ast.root().items(ast)[0] else {
        panic!("struct survives");
    };
    let methods = &sh.get(ast).methods;
    assert_eq!(methods.len(), 2, "{methods:?}");
    assert!(matches!(methods[0], MethodRef::Error(_)));
    assert!(matches!(methods[1], MethodRef::Method(_)));

    let src = "interface I { x: int32; function ok(self) -> int32; }\nfunction after() -> int32 { return 1; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one interface-member row: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "interface + fn: {items:?}");
    let ItemRef::Interface(ih) = items[0] else {
        panic!("interface survives");
    };
    assert!(
        ih.get(ast)
            .methods
            .iter()
            .any(|m| matches!(m, MethodRef::Method(_))),
        "the following signature survives: {:?}",
        ih.get(ast).methods
    );
    assert!(matches!(items[1], ItemRef::Fn(_)));
}

#[test]
fn self_annotation_is_one_row_and_the_signature_continues() {
    for src in [
        "struct S { function m(self: int32, x: int32) -> int32 { return x; } }\nfunction after() -> int32 { return 1; }\n",
        "function f(self: int32, x: int32) -> int32 { return x; }\nfunction after() -> int32 { return 1; }\n",
    ] {
        let (doc, diags) = parse(src);
        assert_eq!(diags.len(), 1, "{src:?}: one self row: {diags:?}");
        assert_eq!(
            diags[0].message,
            "`self` is the receiver and takes no type annotation",
            "{src:?}"
        );
        let self_at = src.find("self").unwrap() as u32;
        assert_eq!(diags[0].span.lo, self_at, "{src:?}");
        let ast = doc.ast();
        let items = ast.root().items(ast);
        assert_eq!(items.len(), 2, "{src:?}: container + fn: {items:?}");
        assert!(matches!(items[1], ItemRef::Fn(_)));
    }
}
