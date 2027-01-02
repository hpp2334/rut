//! The one item-head derivation table law: one derivation in
//! `parser/head.rs`, no second keyword table, every head/boundary
//! consumer asks it, and the balanced recovery never splits a body at
//! an inner `;` or a bare contextual word.

mod common;

use common::parse;

use rut_ast::ItemRef;

fn parser_source(name: &str) -> String {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src/parser")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

#[test]
fn one_item_head_table_and_no_retired_tables() {
    let item = parser_source("head.rs");
    for needle in [
        "pub(crate) fn item_head(&self) -> ItemHead",
        "pub(crate) enum ItemHeadKind",
        "pub(crate) enum ItemHead",
        "pub(crate) fn is_block_boundary(self) -> bool",
        "pub(crate) fn word(self) -> &'static str",
        "pub(crate) fn decl_message(self) -> &'static str",
    ] {
        assert!(item.contains(needle), "item.rs missing `{needle}`");
    }
    for variant in [
        "Import",
        "Export",
        "Const",
        "Type",
        "Enum",
        "Struct",
        "Interface",
        "Fn",
        "AsyncFn",
        "OfferFn",
        "HostFn",
        "HostAsyncFn",
        "IntrinsicFn",
        "IntrinsicStruct",
        "IntrinsicPrimitive",
        "PublicScoped",
        "ModuleLet",
        "StatementKeyword",
        "PrimitiveRefused",
    ] {
        assert!(
            item.contains(&format!("    {variant},")),
            "ItemHeadKind missing `{variant}`"
        );
    }
    let all = [
        "head.rs",
        "generics.rs",
        "recover.rs",
        "tables.rs",
        "specifier.rs",
        "frame/mod.rs",
        "frame/module.rs",
        "frame/export.rs",
        "frame/import.rs",
        "frame/alias.rs",
        "frame/const_.rs",
        "frame/enum_.rs",
        "frame/struct_.rs",
        "frame/interface.rs",
        "frame/function.rs",
        "frame/method.rs",
        "frame/surface.rs",
        "frame/primitive.rs",
        "frame/type_body.rs",
        "frame/params.rs",
        "frame/block.rs",
        "frame/stmt.rs",
        "frame/if_.rs",
        "frame/when.rs",
        "frame/pattern.rs",
        "frame/type_.rs",
        "frame/expr.rs",
        "frame/atom.rs",
        "frame/lambda.rs",
        "frame/fstring.rs",
    ]
    .into_iter()
    .map(parser_source)
    .collect::<Vec<_>>()
    .join("\n");
    assert!(
        !all.contains("starts_module_item"),
        "the retired duplicate head table must be gone"
    );
    assert!(
        !all.contains("item_start_word"),
        "the retired word table must be gone"
    );
    // one item_head definition, asked from the dispatch/boundary doors
    assert_eq!(
        all.matches("fn item_head(&self)").count(),
        1,
        "exactly one item_head derivation"
    );
    assert!(item.matches("fn classify_item").count() == 1);
    assert!(item.matches("fn classify_export").count() == 1);
    assert!(
        item.contains("self.item_head()"),
        "the boundary doors (at_decl_head / decl_head_kind) ask the one table"
    );
    assert!(
        parser_source("recover.rs").contains("self.at_decl_head()"),
        "the item sync boundary asks the one table"
    );
    let block = parser_source("frame/block.rs");
    let stmt = parser_source("frame/stmt.rs");
    assert!(
        block.contains("p.at_decl_head()") && stmt.contains("p.decl_head_kind()"),
        "BlockFrame::next_stmt / declaration refusal ask the one table"
    );
    assert!(
        !stmt.contains("starts_module_item"),
        "frame/block.rs must not ask a duplicate table"
    );
}

#[test]
fn declaration_heads_dispatch_through_the_one_table() {
    let clean = [
        "function f() -> nil { }\n",
        "async function f() -> nil { }\n",
        "offer function main() -> nil { }\n",
        "host function f() -> int32;\n",
        "host async function f() -> int32;\n",
        "intrinsic function f() -> nil;\n",
        "intrinsic struct S { function m(self) -> nil; }\n",
        "intrinsic primitive p { function f(self) -> nil; }\n",
        "export host function f() -> int32;\n",
        "export host async function f() -> int32;\n",
        "export async function f() -> int32 { return 0; }\n",
        "export intrinsic function f() -> nil;\n",
        "export intrinsic struct S { }\n",
        "struct S { x: int32 }\n",
        "interface I { function m(self) -> nil; }\n",
        "enum E { A }\n",
        "type T = int32;\n",
        "const C: int32 = 1;\n",
        "import { A } from \"ink\";\n",
        "export { A } from \"ink\";\n",
    ];
    for src in clean {
        let (_, diags) = parse(src);
        assert!(diags.is_empty(), "`{src}` must parse clean: {diags:?}");
    }
    // `public(..)` at item head: the same generic member-dial refusal
    // as bare `public` — no scope() bypass, declaration still parses
    let (doc, diags) = parse("public(mod) type T = int32;\n");
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(
        diags[0].message,
        "`public` marks a struct member — a top-level declaration is exported with `export`"
    );
    assert!(matches!(
        doc.ast().root().items(doc.ast())[0],
        ItemRef::Error(_)
    ));
    assert!(matches!(
        doc.ast().root().items(doc.ast())[1],
        ItemRef::Alias(_)
    ));
    // bare `public` is the member-dial refusal
    let (_, diags) = parse("public function f() -> nil { }\n");
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(
        diags[0].message,
        "`public` marks a struct member — a top-level declaration is exported with `export`"
    );
}

#[test]
fn bare_contextual_words_are_not_heads_and_bare_host_is_refused() {
    // bare `host` is not a declaration head — no SurfaceFrame
    let (doc, diags) = parse("host;\nfunction after() -> int32 { return 1; }\n");
    assert_eq!(diags.len(), 1, "one bare-host row: {diags:?}");
    assert_eq!(diags[0].message, "expected a declaration, found `host`");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "fence + following item: {items:?}");
    assert!(matches!(items[0], ItemRef::Error(_)));
    assert!(matches!(items[1], ItemRef::Fn(_)));

    // `offer`/`async` without `function` are unknown heads, not
    // lookaheads into a declaration
    for word in ["offer", "async"] {
        let src = format!("{word};\nfunction after() -> int32 {{ return 1; }}\n");
        let (doc, diags) = parse(&src);
        assert_eq!(diags.len(), 1, "one `{word}` row: {diags:?}");
        assert_eq!(
            diags[0].message,
            format!("expected a declaration, found `{word}`")
        );
        let ast = doc.ast();
        let items = ast.root().items(ast);
        assert_eq!(items.len(), 2, "{word}: fence + item: {items:?}");
        assert!(matches!(items[1], ItemRef::Fn(_)));
    }
}

#[test]
fn identifier_use_of_type_like_words_is_not_a_head() {
    // `implement Foo` in the head clause is a type name, not a head
    let src = "struct C implement Foo { x: int32 }\n";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "`implement Foo` is a clause: {diags:?}");

    // `type`/`offer`/`host` name bindings/methods when not at a head
    let src = "function f() -> nil { let type = 1; let offer = type; let intrinsic = offer; }\n";
    let (_, diags) = parse(src);
    assert!(
        diags.is_empty(),
        "contextual names remain identifiers: {diags:?}"
    );
    let src = "struct S { public type: int32; public offer: int32; }\n";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "contextual field names: {diags:?}");
}

#[test]
fn item_resync_balances_nested_declarations_and_never_stops_at_inner_semis() {
    let src = "class Foo {\n    function m(self) {\n        let x = 1;\n        let y = 2;\n    }\n}\nfunction after() -> int32 { return 7; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one class row: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "fence + following item: {items:?}");
    let ItemRef::Error(h) = items[0] else {
        panic!("class fences");
    };
    let text = h.get(ast).span.text(doc.text(doc.span()));
    assert!(
        text.starts_with("class Foo") && text.ends_with('}'),
        "the fence consumed the whole balanced body, got {text:?}"
    );
    assert!(
        text.contains("let y = 2;"),
        "inner semicolons stay inside the fence"
    );
    assert!(matches!(items[1], ItemRef::Fn(_)));

    // a malformed declaration followed by a balanced nested declaration
    let src = "class A { public x: int32; }\nstruct B { y: int32 }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one class row: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "fence + struct: {items:?}");
    assert!(matches!(items[0], ItemRef::Error(_)));
    assert!(matches!(items[1], ItemRef::Struct(_)));
}
