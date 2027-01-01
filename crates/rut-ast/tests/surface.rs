//! The host-row grammar in the one mode: any module may declare the
//! rows the runtime binds beside ordinary source (`pub host fn
//! string_len(s: string) -> int32;`), and `intrinsic primitive <boot>
//! { .. }` is the ambient boot vocabulary — a TOP-LEVEL item, ambient
//! by kind, taking no visibility and no modifiers. A bodyless `pub fn`
//! is builtin's compiler-lowered intrinsic surface: legal spelling in
//! every file (the checker gates the plain fn).
//! `builtin`/`prelude` are gone.

mod common;

use common::parse;

use rut_ast::{AstPrinter, FieldRef, ItemRef, Linkage, MethodRef, Vis};

const FN_SURFACE: &str = "\
// the string natives, declared where the host binds them
export host function string_len(s: string) -> int32;
export host function string_slice(s: string, from: int32, to: int32) -> string;
";

#[test]
fn host_fn_parses() {
    let (doc, diags) = parse(FN_SURFACE);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2);
    // ONE NODE PER KIND: the crossing `host fn` row IS an FnNode —
    // linkage rides the modifier chain, the body stays `None` (the
    // row's body the embedder binds)
    let ItemRef::Fn(h) = items[0] else {
        panic!("expected a Fn item, got {:?}", items[0]);
    };
    let d = h.get(ast);
    assert_eq!(d.linkage(), Linkage::Host);
    assert_eq!(doc.text(d.name.span), "string_len");
    assert_eq!(d.params.len(), 1);
    assert!(
        d.body.is_none(),
        "a `host fn` signature is bodiless: {:?}",
        d.body
    );
    assert!(d.closed, "the `;` closed the signature");
    assert_eq!(d.vis(), Vis::Pub);
}

#[test]
fn surface_modifiers_are_spanned_nodes_and_the_span_starts_at_the_first() {
    // span law v3.1 for items: the span starts at the item's FIRST
    // token and every modifier rides the node as a spanned child in
    // source order.
    let src = "export host async function fetch(u: string) -> bytes;\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);

    let ItemRef::Fn(ch) = items[0] else {
        panic!("expected a Fn item, got {:?}", items[0]);
    };
    let c = ch.get(ast);
    assert_eq!(c.span.lo, src.find("export host").unwrap() as u32);
    assert_eq!(
        c.modifiers.len(),
        3,
        "export + host + async, in source order"
    );
    assert!(matches!(
        c.modifiers[0].kind,
        rut_ast::ModKind::Export(Vis::Pub)
    ));
    assert_eq!(c.modifiers[0].span.text(src), "export");
    assert!(matches!(c.modifiers[1].kind, rut_ast::ModKind::Host));
    assert_eq!(c.modifiers[1].span.text(src), "host");
    assert!(matches!(c.modifiers[2].kind, rut_ast::ModKind::Async));
    assert_eq!(c.linkage(), Linkage::Host);
    assert!(c.is_async());
    assert!(
        c.span.text(src).starts_with("export host async function"),
        "the span covers the whole prefix: {}",
        c.span.text(src)
    );
}

#[test]
fn namespace_rows_parse_beside_host_rows() {
    // the module tree's rows: `export * as NAME from "…";` parses
    // beside the host rows in any file — the vis rides the edge
    // (`export * as net from "./net";` is the cross-package shape the
    // tree law reads)
    let src = "\
export * as net from \"./net\";
export * as helper from \"./helper\";
export host function legacy_ping() -> boolean;
";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 3, "one item per line: {items:?}");
    let edge = |i: usize| match items[i] {
        ItemRef::Import(h) => {
            let d = h.get(ast);
            let rut_ast::ImportClause::Namespace(name) = &d.clause else {
                panic!("a namespace clause at {i}, got {:?}", d.clause);
            };
            (d.vis(), doc.text(name.span).to_string())
        }
        k => panic!("expected an import edge at {i}, got {k:?}"),
    };
    assert_eq!(edge(0), (Vis::Pub, "net".to_string()));
    assert_eq!(edge(1), (Vis::Pub, "helper".to_string()));
    let ItemRef::Fn(h) = items[2] else {
        panic!("expected a Fn after the edges, got {:?}", items[2]);
    };
    let d = h.get(ast);
    assert_eq!(
        d.vis(),
        Vis::Pub,
        "`export host function` keeps its export beside the rows"
    );
    assert_eq!(d.linkage(), Linkage::Host);
    assert_eq!(doc.text(d.name.span), "legacy_ping");
}

#[test]
fn the_modifier_chain_carries_the_linkage() {
    // the node accessors derive OFF the chain: `linkage()` answers the
    // spelled crossing row; `vis()` stays the SPELLED view — the row
    // keeps exactly the vis it spells
    let (doc, diags) = parse("host function c() -> int32;\nexport function d() -> int32 { 0 }\n");
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let row = |i: usize| -> (Linkage, Vis) {
        let ItemRef::Fn(h) = items[i] else {
            panic!("expected a fn decl at {i}, got {:?}", items[i]);
        };
        let f = h.get(ast);
        (f.linkage(), f.vis())
    };
    assert_eq!(
        row(0),
        (Linkage::Host, Vis::Self_),
        "the host row keeps its spelled vis"
    );
    assert_eq!(
        row(1),
        (Linkage::Plain, Vis::Pub),
        "a plain fn: Plain linkage, spelled pub"
    );

    // a source struct has no linkage word — Plain
    let (doc, diags) = parse("struct E { }\nexport struct F { }\n");
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Struct(h) = items[1] else {
        panic!("expected the struct, got {:?}", items[1]);
    };
    let c = h.get(ast);
    assert_eq!(c.linkage(), Linkage::Plain);
    assert_eq!(c.vis(), Vis::Pub);
}

// ---- the primitive item (ambient by kind) ----

const PRIMITIVES: &str = "\
intrinsic primitive string {
    function length(self) -> int32;
    function from_code(n: uint32) -> string;
    function join(parts: [string]) -> string;
}

intrinsic primitive bytes {
    function length(self) -> int32;
    function zeroed(n: int32) -> bytes;
}

intrinsic primitive float64 {
    function sqrt(self) -> float64;
    function pow(self, y: float64) -> float64;
    function signum(self) -> float64;
}
";

#[test]
fn primitive_parses_as_a_top_level_item() {
    let (doc, diags) = parse(PRIMITIVES);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 3);
    let ItemRef::Primitive(h) = items[0] else {
        panic!("expected a Primitive item, got {:?}", items[0]);
    };
    let d = h.get(ast);
    assert_eq!(doc.text(d.name.span), "string");
    assert_eq!(d.members.len(), 3, "the members ride the members list");
    assert_eq!(
        d.span.lo,
        PRIMITIVES.find("intrinsic").unwrap() as u32,
        "the item span starts at the engine-linkage keyword"
    );
    assert!(
        d.span
            .text(PRIMITIVES)
            .starts_with("intrinsic primitive string"),
        "the span covers the spelling: {}",
        d.span.text(PRIMITIVES)
    );
    assert!(
        d.body_span.text(PRIMITIVES).starts_with('{'),
        "the body span covers the braces: {}",
        d.body_span.text(PRIMITIVES)
    );
    let ItemRef::Primitive(h2) = items[1] else {
        panic!("expected a Primitive item, got {:?}", items[1]);
    };
    assert_eq!(doc.text(h2.get(ast).name.span), "bytes");
    assert_eq!(h2.get(ast).members.len(), 2);
    let ItemRef::Primitive(h3) = items[2] else {
        panic!("expected a Primitive item, got {:?}", items[2]);
    };
    let f = h3.get(ast);
    assert_eq!(doc.text(f.name.span), "float64");
    assert_eq!(f.members.len(), 3, "the float body parses like any other");
    let rut_ast::MethodRef::Method(mh) = f.members[0] else {
        panic!("expected a method, got {:?}", f.members[0]);
    };
    assert_eq!(doc.text(mh.get(ast).name.span), "sqrt");
}

#[test]
fn a_zero_member_primitive_parses() {
    // an empty body stays legal grammar (boolean/nil declare no members
    // in builtin)
    let (doc, diags) = parse("intrinsic primitive float64 { }\n");
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Primitive(h) = items[0] else {
        panic!("expected a Primitive item, got {:?}", items[0]);
    };
    assert!(h.get(ast).members.is_empty());
}

#[test]
fn primitive_records_its_generics() {
    let (doc, diags) = parse("intrinsic primitive map<K, V> { function length(self) -> int32; }");
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Primitive(h) = items[0] else {
        panic!("expected a Primitive item, got {:?}", items[0]);
    };
    let generics: Vec<&str> = h
        .get(ast)
        .generics
        .iter()
        .map(|g| doc.text(g.span))
        .collect();
    assert_eq!(generics, ["K", "V"], "the parameter list is recorded");
}

#[test]
fn primitive_generics_take_no_bounds() {
    let (_, diags) =
        parse("intrinsic primitive map<K requires int32, V> { function length(self) -> int32; }");
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("take no `requires` bounds")),
        "a primitive generic takes no bounds (the interface lane): {diags:?}"
    );
}

#[test]
fn primitive_takes_no_visibility_and_no_modifiers() {
    // `export primitive` is the ordinary export error, not a surface row
    let (_, diags) = parse("export primitive string { function length(self) -> int32; }");
    assert!(
        diags.iter().any(|d| d
            .message
            .contains("`export` must precede a declaration, found `primitive`")),
        "`export primitive` draws the ordinary export error: {diags:?}"
    );
    // `async primitive` — `async` only combines with `function`
    let (_, diags) = parse("async primitive string { function length(self) -> int32; }");
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("expected a declaration, found `async`")),
        "`async primitive` is no spelling: {diags:?}"
    );
}

#[test]
fn prelude_and_builtin_are_the_ordinary_unknown_declaration_errors() {
    // the old surface keywords left the grammar: each is an ordinary
    // identifier at module scope
    for (src, want) in [
        (
            "prelude builtin primitive string { function length(self) -> int32; }",
            "expected a declaration, found `prelude`",
        ),
        (
            "prelude builtin struct Option<T> { function some(v: T) -> Self; }",
            "expected a declaration, found `prelude`",
        ),
        (
            "builtin primitive string { function length(self) -> int32; }",
            "expected a declaration, found `builtin`",
        ),
        (
            "export builtin function own<T>(x: T) -> T;",
            "`export` must precede a declaration, found `builtin`",
        ),
    ] {
        let (_, diags) = parse(src);
        assert!(
            diags.iter().any(|d| d.message.contains(want)),
            "expected `{want}` for `{src}`: {diags:?}"
        );
    }
}

#[test]
fn prelude_is_contextual() {
    // `prelude` is a legal identifier in expression position
    let (_, diags) = parse("function f() -> int32 { let prelude = 3; return prelude; }");
    assert!(
        diags.is_empty(),
        "`prelude` must stay a legal identifier: {diags:?}"
    );
    // ...and `prelude fn` is NOT a declaration form
    let (_, diags) = parse("prelude fn f() -> int32 { return 0; }");
    assert!(
        diags.iter().any(|d| d
            .message
            .contains("expected a declaration, found `prelude`")),
        "`prelude` must diagnose at module scope: {diags:?}"
    );
}

// ---- the intrinsic linkage (the engine package's rows) ----

const INTRINSIC_SURFACE: &str = "\
export intrinsic function panic(message: string) -> nil;
intrinsic primitive string {
    function length(self) -> int32;
}
export intrinsic struct StackTrace {
    public function length(self) -> int32;
}
";

#[test]
fn intrinsic_surface_parses_and_derives_linkage() {
    let (doc, diags) = parse(INTRINSIC_SURFACE);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 3);

    let ItemRef::Fn(fh) = items[0] else {
        panic!("expected a Fn item, got {:?}", items[0]);
    };
    let f = fh.get(ast);
    assert_eq!(f.linkage(), Linkage::Intrinsic);
    assert_eq!(f.vis(), Vis::Pub, "the spelled pub dial survives");
    assert!(f.body.is_none(), "an intrinsic fn carries no body");
    assert_eq!(doc.text(f.name.span), "panic");
    assert!(
        f.modifiers
            .iter()
            .any(|m| matches!(m.kind, rut_ast::ModKind::Intrinsic)),
        "the linkage is a spanned modifier: {:?}",
        f.modifiers
    );

    let ItemRef::Primitive(ph) = items[1] else {
        panic!("expected a Primitive item, got {:?}", items[1]);
    };
    let p = ph.get(ast);
    assert_eq!(doc.text(p.name.span), "string");
    assert_eq!(p.members.len(), 1);
    assert!(
        p.span
            .text(INTRINSIC_SURFACE)
            .starts_with("intrinsic primitive string"),
        "the span covers the whole spelling: {}",
        p.span.text(INTRINSIC_SURFACE)
    );

    let ItemRef::Struct(sh) = items[2] else {
        panic!("expected a Struct item, got {:?}", items[2]);
    };
    let s = sh.get(ast);
    assert_eq!(s.linkage(), Linkage::Intrinsic);
    assert_eq!(s.vis(), Vis::Pub);
    assert!(s.fields.is_empty(), "the layout belongs to the engine");
    assert_eq!(s.methods.len(), 1);
    for m in &s.methods {
        let MethodRef::Method(mh) = *m else {
            panic!("a real member: {m:?}");
        };
        assert!(mh.get(ast).body.is_none(), "every member is bodiless");
    }
}

#[test]
fn intrinsic_keeps_the_private_dial() {
    // the intrinsic linkage is not a visibility: the unannotated row
    // stays module-private
    let (doc, diags) = parse("intrinsic function helper() -> nil;\n");
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let ItemRef::Fn(h) = ast.root().items(ast)[0] else {
        panic!("expected a Fn item");
    };
    let f = h.get(ast);
    assert_eq!(f.linkage(), Linkage::Intrinsic);
    assert_eq!(f.vis(), Vis::Self_, "unannotated stays module-private");
}

#[test]
fn bare_primitive_names_the_intrinsic_spelling() {
    let (_, diags) = parse("primitive string { fn length(self) -> int32; }");
    assert!(
        diags.iter().any(|d| d
            .message
            .contains("spell `intrinsic primitive <name> { .. }`")),
        "the bare primitive miss names the one spelling: {diags:?}"
    );
}

#[test]
fn intrinsic_struct_refuses_fields_and_member_bodies() {
    let (doc, diags) = parse("intrinsic struct Future<T> { hidden: opaque; }");
    let ast = doc.ast();
    assert!(
        diags.iter().any(|d| d
            .message
            .contains("layout is the engine's — declare no fields")),
        "a field must diagnose: {diags:?}"
    );
    // the struct survives; the refused field is a recovery HOLE, never a
    // real field
    let ItemRef::Struct(h) = ast.root().items(ast)[0] else {
        panic!("expected a Struct item");
    };
    let s = h.get(ast);
    assert_eq!(s.fields.len(), 1);
    assert!(
        matches!(s.fields[0], FieldRef::Error(_)),
        "the refused field is a fence"
    );

    let (doc, diags) =
        parse("intrinsic struct S { public function f(self) -> int32 { return 0; } }");
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("engine-implemented — no body")),
        "a member body must diagnose: {diags:?}"
    );
    let ast = doc.ast();
    let ItemRef::Struct(h) = ast.root().items(ast)[0] else {
        panic!("expected a Struct item");
    };
    assert_eq!(h.get(ast).methods.len(), 1, "the member survives bodiless");
    let MethodRef::Method(mh) = h.get(ast).methods[0] else {
        panic!("the member survives bodiless");
    };
    assert!(mh.get(ast).body.is_none());
}

#[test]
fn intrinsic_member_body_with_statements_does_not_strand_the_struct() {
    // the refused body is swallowed whole — a statement `;` must not
    // strand the member's `}` and hoist the next member to module scope
    let src = "intrinsic struct S {\n    function a(self) -> int32 { let x = 1; return x; }\n    function b(self) -> boolean;\n}\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("engine-implemented — no body")),
        "the body must diagnose: {diags:?}"
    );
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 1, "no member is hoisted: {items:?}");
    assert!(
        !items.iter().any(|i| matches!(i, ItemRef::Fn(_))),
        "no top-level fn: {items:?}"
    );
    assert!(
        !items.iter().any(|i| matches!(i, ItemRef::Error(_))),
        "the struct's own `}}` is not stranded: {items:?}"
    );
    let ItemRef::Struct(h) = items[0] else {
        panic!("expected a Struct item, got {:?}", items[0]);
    };
    let s = h.get(ast);
    assert_eq!(s.methods.len(), 2, "both members survive: {:?}", s.methods);
    for m in &s.methods {
        let MethodRef::Method(mh) = *m else {
            panic!("a real member: {m:?}");
        };
        assert!(mh.get(ast).body.is_none(), "every member stays bodiless");
    }
}

#[test]
fn intrinsic_struct_field_skip_is_one_diag_and_one_fence() {
    // a comma inside a generic type belongs to the type, not the member
    // list — one `declare no fields` diag and one recovery hole
    let (doc, diags) = parse("intrinsic struct S { x: map<string, int32>; }");
    assert_eq!(
        diags
            .iter()
            .filter(|d| d
                .message
                .contains("layout is the engine's — declare no fields"))
            .count(),
        1,
        "exactly one field diag: {diags:?}"
    );
    let ast = doc.ast();
    let ItemRef::Struct(h) = ast.root().items(ast)[0] else {
        panic!("expected a Struct item");
    };
    let s = h.get(ast);
    assert_eq!(s.fields.len(), 1);
    assert!(matches!(s.fields[0], FieldRef::Error(_)));
}

#[test]
fn intrinsic_primitive_takes_no_visibility_or_modifiers() {
    // the boot vocabulary is ambient by kind — `export` (or any modifier)
    // must not be silently dropped
    for src in [
        "export intrinsic primitive string { function length(self) -> int32; }",
        "export(pkg) intrinsic primitive string { }",
    ] {
        let (_, diags) = parse(src);
        assert!(
            diags.iter().any(|d| d
                .message
                .contains("ambient by kind — it takes no visibility or modifiers")),
            "`{src}` must be refused: {diags:?}"
        );
    }
    // the one legal spelling stays clean
    let (_, diags) = parse("intrinsic primitive string { function length(self) -> int32; }");
    assert!(
        diags.is_empty(),
        "the intrinsic spelling is clean: {diags:?}"
    );
}

#[test]
fn intrinsic_fn_takes_generics_like_its_launcher_rows() {
    // the launcher rows are generic intrinsics (`completer<T>`) — the
    // grammar accepts the generic head; the collector gates the linkage
    // to the engine package
    let (_, diags) = parse("intrinsic function own<T>(x: T) -> T;");
    assert!(diags.is_empty(), "a generic intrinsic fn parses: {diags:?}");
}

#[test]
fn intrinsic_dump_carries_the_linkage() {
    let (doc, diags) = parse(INTRINSIC_SURFACE);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let text = AstPrinter::text_of(&doc);
    assert!(text.contains("Fn panic"), "the fn node: {text}");
    assert!(
        text.contains("linkage: intrinsic"),
        "the fn/struct dump names the linkage: {text}"
    );
    assert!(
        text.contains("Primitive string"),
        "the primitive node: {text}"
    );
    let json = AstPrinter::json_of(&doc);
    assert!(
        json.contains("\"intrinsic\""),
        "the linkage on the wire: {json}"
    );
}

// ---- the bodiless fn ----

#[test]
fn bodiless_signatures_parse_clean() {
    // the plain `;` signature: the legal spelling in every file (the
    // checker gates the bodyless *plain* fn).
    let (doc, diags) = parse("export function freeze(v: bytes) -> bytes;\n");
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Fn(fh) = items[0] else {
        panic!("expected the free fn, got {:?}", items[0]);
    };
    let f = fh.get(ast);
    assert_eq!(doc.text(f.name.span), "freeze");
    // the bodiless spelling carries NO body (`Option::None`)
    assert!(
        f.body.is_none(),
        "the `;` signature is bodiless: {:?}",
        f.body
    );
    assert!(f.closed, "the `;` closed the signature");

    // and the builtin intrinsic shape — the same grammar
    let (doc, diags) = parse("export function panic(message: string) -> nil;\n");
    let ast = doc.ast();
    assert!(
        diags.is_empty(),
        "a builtin intrinsic signature must parse clean: {diags:?}"
    );
    let items = ast.root().items(ast);
    let ItemRef::Fn(fh) = items[0] else {
        panic!("expected the free fn, got {:?}", items[0]);
    };
    let f = fh.get(ast);
    assert!(f.body.is_none(), "the intrinsic is bodiless: {:?}", f.body);
    assert!(f.closed, "the `;` closed the signature");
}

// ---- host syntax ----

#[test]
fn host_fn_type_params_parse_and_value_signatures_stay_concrete() {
    // a host row MAY declare type parameters (the compiler's own
    // lane: each crosses as its linked id, prepended to the argv) —
    // the parse is clean. A type parameter spelled in the VALUE
    // signature is the crossing refusal, and that gate is the row
    // lowering's, not the parser's.
    let (doc, diags) = parse("export host function downcast<T>(o: opaque) -> Option<T>;");
    assert!(
        diags.is_empty(),
        "a declared type parameter parses clean: {diags:?}"
    );
    let ast = doc.ast();
    let ItemRef::Fn(h) = ast.root().items(ast)[0] else {
        panic!("expected the host fn row");
    };
    let d = h.get(ast);
    assert_eq!(d.generics.len(), 1, "the type parameter rides the decl");
}

// ---- the host future lane: `pub host async fn` ----

const ASYNC_HOST_FN: &str = "\
export host async function fetch(u: string) -> bytes;
export host function tick() -> int32;
";

#[test]
fn host_async_fn_parses() {
    let (doc, diags) = parse(ASYNC_HOST_FN);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2);
    let ItemRef::Fn(h) = items[0] else {
        panic!("expected a Fn item, got {:?}", items[0]);
    };
    let d = h.get(ast);
    assert_eq!(d.linkage(), Linkage::Host);
    assert!(d.is_async(), "the async marker must land on the decl");
    assert_eq!(doc.text(d.name.span), "fetch");
    assert_eq!(d.params.len(), 1);
    assert!(d.ret.is_some());
    assert!(d.body.is_none(), "the crossing signature is bodiless");
    // the sync lane keeps its flag down
    let ItemRef::Fn(h2) = items[1] else {
        panic!("expected a Fn item, got {:?}", items[1]);
    };
    assert!(!h2.get(ast).is_async());
}

#[test]
fn host_async_fn_type_params_parse_like_its_sync_twin() {
    // the async lane declares type parameters like its sync twin (the
    // compiler's own lane); a type parameter in the VALUE signature is
    // the crossing refusal — the row lowering's gate, not the
    // parser's
    let (_, diags) = parse("export host async function fetch<T>(u: string) -> ?opaque;");
    assert!(
        diags.is_empty(),
        "a declared type parameter parses clean: {diags:?}"
    );
}

#[test]
fn host_rows_parse_in_an_ordinary_body_file() {
    // `host` is a legal modifier in every `.rut` file: the sync and
    // async rows parse clean beside ordinary source
    let (_, diags) = parse("export host async function fetch(u: string) -> bytes;");
    assert!(
        diags.is_empty(),
        "`host async fn` parses in an ordinary body file: {diags:?}"
    );
    let (doc, diags) = parse("host function string_len(s: string) -> int32;");
    let ast = doc.ast();
    assert!(
        diags.is_empty(),
        "`host fn` parses in an ordinary body file: {diags:?}"
    );
    let ItemRef::Fn(h) = ast.root().items(ast)[0] else {
        panic!("expected a Fn item");
    };
    assert_eq!(h.get(ast).linkage(), Linkage::Host);
}

#[test]
fn host_async_fn_terminates_on_malformed() {
    for src in [
        "public host async",
        "public host async fetch(u: string) -> bytes;",
        "export host async function",
        "export host async function f(",
    ] {
        let (_, diags) = parse(src);
        let _ = diags.len(); // termination is the contract
    }
}

#[test]
fn removed_forms_are_rejected() {
    // bare `host` is not a declaration head — no SurfaceFrame
    let (_, diags) = parse("host primitive string { function len(self) -> int32; }");
    assert_eq!(diags.len(), 1, "one bare-host row: {diags:?}");
    assert_eq!(diags[0].message, "expected a declaration, found `host`");
    // `export host struct`: the table recognizes `host function` /
    // `host async function` only, so the ordinary export miss answers
    let (_, diags) = parse("export host struct Canvas { function flush(self) -> nil; }");
    assert!(
        diags.iter().any(|d| d
            .message
            .contains("`export` must precede a declaration, found `host`")),
        "`export host struct` must be diagnosed: {diags:?}"
    );
    // `extern` left the reserved table with its refusal arm: the word
    // is an ordinary identifier, so `export extern function` draws the
    // ordinary export error
    let (_, diags) = parse("export extern function string_encode(s: string) -> bytes;");
    assert!(
        diags.iter().any(|d| d
            .message
            .contains("`export` must precede a declaration, found `extern`")),
        "`export extern` draws the ordinary export error: {diags:?}"
    );
}

#[test]
fn host_fn_terminates_on_malformed() {
    for src in [
        "host function x(",
        "host function",
        "host struct {",
        "host struct L {",
        "host struct L { x",
        "primitive",
        "primitive string {",
        "primitive string { fn length(",
        "intrinsic",
        "intrinsic function",
        "intrinsic struct {",
        "intrinsic primitive string {",
        "intrinsic primitive string { function length(",
    ] {
        let (_, diags) = parse(src);
        let _ = diags.len(); // termination is the contract
    }
}

/// The packages' surface files are conformance material: the engine
/// surface `crates/rut-driver/builtin/` is ordinary SOURCE (it lives
/// beside its carrier crate, not under `pkgs/`), the host packages'
/// `.d.rut` files are ordinary files whose rows parse as legal host
/// rows, and the corpus parses clean like the examples do.
#[test]
fn packages_surface_parses_clean() {
    let workspace = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let builtin = workspace.join("crates/rut-driver/builtin");
    assert!(
        builtin.join("src/index.rut").exists(),
        "the engine surface source tree landed beside its carrier"
    );
    // the capture entry is the type method, spelled in the engine
    // surface (the free `capture_stacktrace` fn does not exist)
    let stacktrace = std::fs::read_to_string(builtin.join("src/stacktrace.rut")).unwrap();
    let (doc, diags) = parse(&stacktrace);
    assert!(diags.is_empty(), "stacktrace.rut parses clean: {diags:?}");
    let printed = AstPrinter::text_of(&doc);
    assert!(printed.contains("MethodDecl capture"), "{printed}");

    let mut files = Vec::new();
    let mut stack = vec![workspace.join("pkgs"), builtin];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().map(|x| x == "rut").unwrap_or(false) {
                files.push(p);
            }
        }
    }
    files.sort();
    assert!(
        files.len() >= 3,
        "expected the std surface, found {}",
        files.len()
    );
    let mut failures = Vec::new();
    for f in &files {
        let src = std::fs::read_to_string(f).unwrap();
        let (_, diags) = parse(&src);
        if !diags.is_empty() {
            failures.push(format!("{}: first = {}", f.display(), diags[0].message));
        }
    }
    assert!(
        failures.is_empty(),
        "std surface regressions:\n{}",
        failures.join("\n")
    );
}

#[test]
fn mod_is_an_identifier_at_item_head() {
    // ONE mod grammar is gone entirely: `mod` is an ordinary
    // identifier again — a head that spells it (block form or not)
    // draws the ordinary expected-decl error naming the word, and a
    // `public`-led one draws the member-dial error (P3)
    let src = "\
mod net {
    public host function connect(url: string) -> opaque;
}
function bare() -> boolean { return true; }
";
    let (_, diags) = parse(src);
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("expected a declaration, found `mod`")),
        "`mod` is no item any more: {diags:?}"
    );
    let (_, diags) = parse("public mod net;\n");
    assert!(
        diags
            .iter()
            .any(|d| d.message == "`public` marks a struct member — a top-level declaration is exported with `export`"),
        "`public mod` draws P3: {diags:?}"
    );

    // the file-form edge is the one spelling
    let (doc, diags) = parse("\nexport * as net from \"./net\";\n");
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 1);
    let ItemRef::Import(nh) = items[0] else {
        panic!("expected an import edge, got {:?}", items[0]);
    };
    let row = nh.get(ast);
    assert_eq!(row.vis(), Vis::Pub);
    let rut_ast::ImportClause::Namespace(name) = &row.clause else {
        panic!("a namespace clause, got {:?}", row.clause);
    };
    assert_eq!(doc.text(name.span), "net");
}

#[test]
fn host_body_is_one_row_at_brace_and_stays_bodiless() {
    // sync and async host rows share the bodiless law: one row at the
    // `{`, the balanced body is swallowed, the row stays bodiless, and
    // the following item parses clean
    for (decl, async_row) in [
        (
            "export host function read(x: int32) -> int32 { return x; }\nfunction after() -> int32 { return 1; }\n",
            false,
        ),
        (
            "export host async function fetch(x: int32) -> int32 { return x; }\nfunction after() -> int32 { return 1; }\n",
            true,
        ),
    ] {
        let (doc, diags) = parse(decl);
        assert_eq!(diags.len(), 1, "{decl:?}: one host-body row: {diags:?}");
        assert_eq!(
            diags[0].message,
            "a host function is a bodiless declaration — delete its body, or declare an ordinary `function` with a body"
        );
        let brace = decl.find('{').unwrap() as u32;
        assert_eq!(diags[0].span.lo, brace, "the row sits at the body `{{`");
        let ast = doc.ast();
        let items = ast.root().items(ast);
        assert_eq!(items.len(), 2, "{decl:?}: row + following item: {items:?}");
        let ItemRef::Fn(h) = items[0] else {
            panic!("expected the host Fn item, got {:?}", items[0]);
        };
        let f = h.get(ast);
        assert!(f.body.is_none(), "the host row stays bodiless");
        assert_eq!(f.linkage(), Linkage::Host);
        assert_eq!(f.is_async(), async_row);
        assert!(matches!(items[1], ItemRef::Fn(_)), "following fn survives");
    }
}
