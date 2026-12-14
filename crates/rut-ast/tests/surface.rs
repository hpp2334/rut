//! The host-row grammar in the one mode: any module may declare the
//! rows the runtime binds beside ordinary source (`pub host fn
//! string_len(s: str) -> i32;`), and `intrinsic primitive <boot>
//! { .. }` is the ambient boot vocabulary — a TOP-LEVEL item, ambient
//! by kind, taking no visibility and no modifiers. A bodyless `pub fn`
//! is builtin's compiler-lowered intrinsic surface: legal spelling in
//! every file (the checker gates the plain fn).
//! `builtin`/`prelude` are gone.

mod common;

use common::parse;

use rut_ast::{AstPrinter, ItemRef, Linkage, Vis};

const FN_SURFACE: &str = "\
// the string natives, declared where the host binds them
pub host fn string_len(s: str) -> i32;
pub host fn string_slice(s: str, from: i32, to: i32) -> str;
";

#[test]
fn host_fn_parses() {
    let (doc, diags) = parse(FN_SURFACE);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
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
    assert_eq!(ast.name(d.name.ident), "string_len");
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
    let src = "pub host async fn fetch(u: str) -> bytes;\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);

    let ItemRef::Fn(ch) = items[0] else {
        panic!("expected a Fn item, got {:?}", items[0]);
    };
    let c = ch.get(ast);
    assert_eq!(c.span.lo, src.find("pub host").unwrap() as u32);
    assert_eq!(c.modifiers.len(), 3, "pub + host + async, in source order");
    assert!(matches!(
        c.modifiers[0].kind,
        rut_ast::ModKind::Pub(Vis::Pub)
    ));
    assert_eq!(c.modifiers[0].span.text(src), "pub");
    assert!(matches!(c.modifiers[1].kind, rut_ast::ModKind::Host));
    assert_eq!(c.modifiers[1].span.text(src), "host");
    assert!(matches!(c.modifiers[2].kind, rut_ast::ModKind::Async));
    assert_eq!(c.linkage(), Linkage::Host);
    assert!(c.is_async());
    assert!(
        c.span.text(src).starts_with("pub host async fn"),
        "the span covers the whole prefix: {}",
        c.span.text(src)
    );
}

#[test]
fn mod_decls_parse_beside_host_rows() {
    // the module tree's edges: `pub? mod NAME;` parses beside the
    // host rows in any file — the vis rides the declaring edge
    // (`pub mod net;` is the cross-package shape the tree law reads)
    let src = "\
pub mod net;
mod helper;
pub host fn legacy_ping() -> bool;
";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 3, "one item per line: {items:?}");
    let edge = |i: usize| match items[i] {
        ItemRef::ModDecl(h) => {
            let d = h.get(ast);
            (d.vis(), ast.name(d.name.ident).to_string())
        }
        k => panic!("expected a mod decl at {i}, got {k:?}"),
    };
    assert_eq!(edge(0), (Vis::Pub, "net".to_string()));
    assert_eq!(edge(1), (Vis::Self_, "helper".to_string()));
    let ItemRef::Fn(h) = items[2] else {
        panic!("expected a Fn after the edges, got {:?}", items[2]);
    };
    let d = h.get(ast);
    assert_eq!(
        d.vis(),
        Vis::Pub,
        "`pub host fn` keeps its pub beside mod edges"
    );
    assert_eq!(d.linkage(), Linkage::Host);
    assert_eq!(ast.name(d.name.ident), "legacy_ping");
}

#[test]
fn the_modifier_chain_carries_the_linkage() {
    // the node accessors derive OFF the chain: `linkage()` answers the
    // spelled crossing row; `vis()` stays the SPELLED view — the row
    // keeps exactly the vis it spells
    let (doc, diags) = parse("host fn c() -> i32;\npub fn d() -> i32 { 0 }\n");
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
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
    let (doc, diags) = parse("struct E { }\npub struct F { }\n");
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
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
intrinsic primitive str {
    fn len(self) -> i32;
    fn from_code(n: u32) -> str;
    fn join(parts: [str]) -> str;
}

intrinsic primitive bytes {
    fn len(self) -> i32;
    fn zeroed(n: i32) -> bytes;
}

intrinsic primitive f64 {
    fn sqrt(self) -> f64;
    fn pow(self, y: f64) -> f64;
    fn signum(self) -> f64;
}
";

#[test]
fn primitive_parses_as_a_top_level_item() {
    let (doc, diags) = parse(PRIMITIVES);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 3);
    let ItemRef::Primitive(h) = items[0] else {
        panic!("expected a Primitive item, got {:?}", items[0]);
    };
    let d = h.get(ast);
    assert_eq!(ast.name(d.name.ident), "str");
    assert_eq!(d.members.len(), 3, "the members ride the members list");
    assert_eq!(
        d.span.lo,
        PRIMITIVES.find("intrinsic").unwrap() as u32,
        "the item span starts at the engine-linkage keyword"
    );
    assert!(
        d.span
            .text(PRIMITIVES)
            .starts_with("intrinsic primitive str"),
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
    assert_eq!(ast.name(h2.get(ast).name.ident), "bytes");
    assert_eq!(h2.get(ast).members.len(), 2);
    let ItemRef::Primitive(h3) = items[2] else {
        panic!("expected a Primitive item, got {:?}", items[2]);
    };
    let f = h3.get(ast);
    assert_eq!(ast.name(f.name.ident), "f64");
    assert_eq!(f.members.len(), 3, "the float body parses like any other");
    let rut_ast::MethodRef::Method(mh) = f.members[0] else {
        panic!("expected a method, got {:?}", f.members[0]);
    };
    assert_eq!(ast.name(mh.get(ast).name.ident), "sqrt");
}

#[test]
fn a_zero_member_primitive_parses() {
    // an empty body stays legal grammar (bool/nil declare no members
    // in builtin)
    let (doc, diags) = parse("intrinsic primitive f64 { }\n");
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Primitive(h) = items[0] else {
        panic!("expected a Primitive item, got {:?}", items[0]);
    };
    assert!(h.get(ast).members.is_empty());
}

#[test]
fn primitive_records_its_generics() {
    let (doc, diags) = parse("intrinsic primitive map<K, V> { fn len(self) -> i32; }");
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Primitive(h) = items[0] else {
        panic!("expected a Primitive item, got {:?}", items[0]);
    };
    let generics: Vec<&str> = h.get(ast).generics.iter().map(|&g| ast.name(g)).collect();
    assert_eq!(generics, ["K", "V"], "the parameter list is recorded");
}

#[test]
fn primitive_generics_take_no_bounds() {
    let (_, diags) = parse("intrinsic primitive map<K requires i32, V> { fn len(self) -> i32; }");
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("take no `requires` bounds")),
        "a primitive generic takes no bounds (the interface lane): {diags:?}"
    );
}

#[test]
fn primitive_takes_no_visibility_and_no_modifiers() {
    // `pub primitive` is the ordinary pub error, not a surface row
    let (_, diags) = parse("pub primitive str { fn len(self) -> i32; }");
    assert!(
        diags.iter().any(|d| d
            .msg
            .contains("`pub` must precede a declaration, found `primitive`")),
        "`pub primitive` draws the ordinary pub error: {diags:?}"
    );
    // `async primitive` — `async` only combines with `fn`
    let (_, diags) = parse("async primitive str { fn len(self) -> i32; }");
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected a declaration, found `async`")),
        "`async primitive` is no spelling: {diags:?}"
    );
}

#[test]
fn prelude_and_builtin_are_the_ordinary_unknown_declaration_errors() {
    // the old surface keywords left the grammar: each is an ordinary
    // identifier at module scope
    for (src, want) in [
        (
            "prelude builtin primitive str { fn len(self) -> i32; }",
            "expected a declaration, found `prelude`",
        ),
        (
            "prelude builtin struct Option<T> { fn some(v: T) -> Self; }",
            "expected a declaration, found `prelude`",
        ),
        (
            "builtin primitive str { fn len(self) -> i32; }",
            "expected a declaration, found `builtin`",
        ),
        (
            "pub builtin fn own<T>(x: T) -> T;",
            "`pub` must precede a declaration, found `builtin`",
        ),
    ] {
        let (_, diags) = parse(src);
        assert!(
            diags.iter().any(|d| d.msg.contains(want)),
            "expected `{want}` for `{src}`: {diags:?}"
        );
    }
}

#[test]
fn prelude_is_contextual() {
    // `prelude` is a legal identifier in expression position
    let (_, diags) = parse("fn f() -> i32 { let prelude = 3; return prelude; }");
    assert!(
        diags.is_empty(),
        "`prelude` must stay a legal identifier: {diags:?}"
    );
    // ...and `prelude fn` is NOT a declaration form
    let (_, diags) = parse("prelude fn f() -> i32 { return 0; }");
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected a declaration, found `prelude`")),
        "`prelude` must diagnose at module scope: {diags:?}"
    );
}

// ---- the intrinsic linkage (the engine package's rows) ----

const INTRINSIC_SURFACE: &str = "\
pub intrinsic fn panic(msg: str) -> nil;
intrinsic primitive str {
    fn len(self) -> i32;
}
pub intrinsic struct StackTrace {
    pub fn len(self) -> i32;
}
";

#[test]
fn intrinsic_surface_parses_and_derives_linkage() {
    let (doc, diags) = parse(INTRINSIC_SURFACE);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 3);

    let ItemRef::Fn(fh) = items[0] else {
        panic!("expected a Fn item, got {:?}", items[0]);
    };
    let f = fh.get(ast);
    assert_eq!(f.linkage(), Linkage::Intrinsic);
    assert_eq!(f.vis(), Vis::Pub, "the spelled pub dial survives");
    assert!(f.body.is_none(), "an intrinsic fn carries no body");
    assert_eq!(ast.name(f.name.ident), "panic");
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
    assert_eq!(ast.name(p.name.ident), "str");
    assert_eq!(p.members.len(), 1);
    assert!(
        p.span
            .text(INTRINSIC_SURFACE)
            .starts_with("intrinsic primitive str"),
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
        let m = m.as_method().expect("a real member");
        assert!(m.get(ast).body.is_none(), "every member is bodiless");
    }
}

#[test]
fn intrinsic_keeps_the_private_dial() {
    // the intrinsic linkage is not a visibility: the unannotated row
    // stays module-private
    let (doc, diags) = parse("intrinsic fn helper() -> nil;\n");
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ItemRef::Fn(h) = ast.root().items(ast)[0] else {
        panic!("expected a Fn item");
    };
    let f = h.get(ast);
    assert_eq!(f.linkage(), Linkage::Intrinsic);
    assert_eq!(f.vis(), Vis::Self_, "unannotated stays module-private");
}

#[test]
fn bare_primitive_names_the_intrinsic_spelling() {
    let (_, diags) = parse("primitive str { fn len(self) -> i32; }");
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("spell `intrinsic primitive <name> { .. }`")),
        "the bare primitive miss names the one spelling: {diags:?}"
    );
}

#[test]
fn intrinsic_struct_refuses_fields_and_member_bodies() {
    let (doc, diags) = parse("intrinsic struct Future<T> { hidden: opaque; }");
    let ast = doc.ast();
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("layout is the engine's — declare no fields")),
        "a field must diagnose: {diags:?}"
    );
    // the struct survives; the refused field is a recovery HOLE, never a
    // real field
    let ItemRef::Struct(h) = ast.root().items(ast)[0] else {
        panic!("expected a Struct item");
    };
    let s = h.get(ast);
    assert_eq!(s.fields.len(), 1);
    assert!(s.fields[0].is_error(), "the refused field is a fence");
    assert!(s.fields[0].as_field().is_none());

    let (doc, diags) = parse("intrinsic struct S { pub fn f(self) -> i32 { return 0; } }");
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("engine-implemented — no body")),
        "a member body must diagnose: {diags:?}"
    );
    let ast = doc.ast();
    let ItemRef::Struct(h) = ast.root().items(ast)[0] else {
        panic!("expected a Struct item");
    };
    assert_eq!(h.get(ast).methods.len(), 1, "the member survives bodiless");
    assert!(h.get(ast).methods[0]
        .as_method()
        .unwrap()
        .get(ast)
        .body
        .is_none());
}

#[test]
fn intrinsic_member_body_with_statements_does_not_strand_the_struct() {
    // the refused body is swallowed whole — a statement `;` must not
    // strand the member's `}` and hoist the next member to module scope
    let src = "intrinsic struct S {\n    fn a(self) -> i32 { let x = 1; return x; }\n    fn b(self) -> bool;\n}\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("engine-implemented — no body")),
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
        let m = m.as_method().expect("a real member");
        assert!(m.get(ast).body.is_none(), "every member stays bodiless");
    }
}

#[test]
fn intrinsic_struct_field_skip_is_one_diag_and_one_fence() {
    // a comma inside a generic type belongs to the type, not the member
    // list — one `declare no fields` diag and one recovery hole
    let (doc, diags) = parse("intrinsic struct S { x: map<str, i32>; }");
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.msg.contains("layout is the engine's — declare no fields"))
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
    assert!(s.fields[0].is_error());
    assert!(s.fields[0].as_field().is_none());
}

#[test]
fn intrinsic_primitive_takes_no_visibility_or_modifiers() {
    // the boot vocabulary is ambient by kind — `pub` (or any modifier)
    // must not be silently dropped
    for src in [
        "pub intrinsic primitive str { fn len(self) -> i32; }",
        "pub(super) intrinsic primitive str { }",
    ] {
        let (_, diags) = parse(src);
        assert!(
            diags.iter().any(|d| d
                .msg
                .contains("ambient by kind — it takes no visibility or modifiers")),
            "`{src}` must be refused: {diags:?}"
        );
    }
    // the one legal spelling stays clean
    let (_, diags) = parse("intrinsic primitive str { fn len(self) -> i32; }");
    assert!(
        diags.is_empty(),
        "the intrinsic spelling is clean: {diags:?}"
    );
}

#[test]
fn intrinsic_fn_refuses_generics() {
    let (_, diags) = parse("intrinsic fn own<T>(x: T) -> T;");
    assert!(
        diags.iter().any(|d| d
            .msg
            .contains("generic parameters cannot cross the engine boundary")),
        "an intrinsic fn takes no generics: {diags:?}"
    );
}

#[test]
fn intrinsic_dump_carries_the_linkage() {
    let (doc, diags) = parse(INTRINSIC_SURFACE);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let text = AstPrinter::text_of(ast, INTRINSIC_SURFACE);
    assert!(text.contains("Fn panic"), "the fn node: {text}");
    assert!(
        text.contains("linkage: intrinsic"),
        "the fn/struct dump names the linkage: {text}"
    );
    assert!(text.contains("Primitive str"), "the primitive node: {text}");
    let json = AstPrinter::json_of(ast);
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
    let (doc, diags) = parse("pub fn freeze(v: bytes) -> bytes;\n");
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Fn(fh) = items[0] else {
        panic!("expected the free fn, got {:?}", items[0]);
    };
    let f = fh.get(ast);
    assert_eq!(ast.name(f.name.ident), "freeze");
    // the bodiless spelling carries NO body (`Option::None`)
    assert!(
        f.body.is_none(),
        "the `;` signature is bodiless: {:?}",
        f.body
    );
    assert!(f.closed, "the `;` closed the signature");

    // and the builtin intrinsic shape — the same grammar
    let (doc, diags) = parse("pub fn panic(msg: str) -> nil;\n");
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
    let (doc, diags) = parse("pub host fn downcast<T>(o: opaque) -> Option<T>;");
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
pub host async fn fetch(u: str) -> bytes;
pub host fn tick() -> i32;
";

#[test]
fn host_async_fn_parses() {
    let (doc, diags) = parse(ASYNC_HOST_FN);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2);
    let ItemRef::Fn(h) = items[0] else {
        panic!("expected a Fn item, got {:?}", items[0]);
    };
    let d = h.get(ast);
    assert_eq!(d.linkage(), Linkage::Host);
    assert!(d.is_async(), "the async marker must land on the decl");
    assert_eq!(ast.name(d.name.ident), "fetch");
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
    let (_, diags) = parse("pub host async fn fetch<T>(u: str) -> ?opaque;");
    assert!(
        diags.is_empty(),
        "a declared type parameter parses clean: {diags:?}"
    );
}

#[test]
fn host_rows_parse_in_an_ordinary_body_file() {
    // `host` is a legal modifier in every `.rut` file: the sync and
    // async rows parse clean beside ordinary source
    let (_, diags) = parse("pub host async fn fetch(u: str) -> bytes;");
    assert!(
        diags.is_empty(),
        "`host async fn` parses in an ordinary body file: {diags:?}"
    );
    let (doc, diags) = parse("host fn string_len(s: str) -> i32;");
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
        "pub host async",
        "pub host async fetch(u: str) -> bytes;",
        "pub host async fn",
        "pub host async fn f(",
    ] {
        let (_, diags) = parse(src);
        let _ = diags.len(); // termination is the contract
    }
}

#[test]
fn removed_forms_are_rejected() {
    // `host primitive` — the removed member-surface grammar
    let (_, diags) = parse("pub host primitive string { fn len(self) -> i32; }");
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected `fn` after `host`")),
        "`host primitive` must be diagnosed: {diags:?}"
    );
    // `host struct` is not grammar — the host surface frame accepts
    // `fn` and `async fn` only, so the ordinary miss answers
    let (_, diags) = parse("pub host struct Canvas { fn flush(self) -> nil; }");
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected `fn` after `host`, found `struct`")),
        "`host struct` must be diagnosed: {diags:?}"
    );
    // `extern` left the reserved table with its refusal arm: the word
    // is an ordinary identifier, so `pub extern fn` draws the ordinary
    // `pub` error
    let (_, diags) = parse("pub extern fn string_encode(s: str) -> bytes;");
    assert!(
        diags.iter().any(|d| d
            .msg
            .contains("`pub` must precede a declaration, found `extern`")),
        "`pub extern` draws the ordinary pub error: {diags:?}"
    );
}

#[test]
fn host_fn_terminates_on_malformed() {
    for src in [
        "host fn x(",
        "host fn",
        "host struct {",
        "host struct L {",
        "host struct L { x",
        "primitive",
        "primitive str {",
        "primitive str { fn len(",
        "intrinsic",
        "intrinsic fn",
        "intrinsic struct {",
        "intrinsic primitive str {",
        "intrinsic primitive str { fn len(",
    ] {
        let (_, diags) = parse(src);
        let _ = diags.len(); // termination is the contract
    }
}

/// The toolchain's surface files are conformance material: `rut/builtin`
/// is ordinary SOURCE, the host packages' `.d.rut` files are ordinary
/// files whose rows parse as legal host rows, and the corpus parses
/// clean like the examples do.
#[test]
fn std_surface_parses_clean() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../rut");
    assert!(
        root.join("builtin/src/mod.rut").exists(),
        "the builtin source tree landed"
    );
    // the capture entry is the type method, spelled in the engine
    // surface (the free `capture_stacktrace` fn does not exist)
    let stacktrace = std::fs::read_to_string(root.join("builtin/src/stacktrace.rut")).unwrap();
    let (doc, diags) = parse(&stacktrace);
    assert!(diags.is_empty(), "stacktrace.rut parses clean: {diags:?}");
    let printed = AstPrinter::text_of(doc.ast(), doc.text(doc.span()));
    assert!(printed.contains("MethodDecl capture"), "{printed}");

    let mut files = Vec::new();
    let mut stack = vec![root];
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
            failures.push(format!("{}: first = {}", f.display(), diags[0].msg));
        }
    }
    assert!(
        failures.is_empty(),
        "std surface regressions:\n{}",
        failures.join("\n")
    );
}

#[test]
fn inline_mod_blocks_refuse() {
    // ONE mod grammar: the inline `pub? mod NAME { .. }` block form is
    // GONE from the grammar. A stray block is the ordinary
    // ``expected `;` `` error.
    let src = "\
pub mod net {
    pub host fn connect(url: str) -> opaque;
}
mod solo {
    pub host fn ping() -> bool;
}
pub host fn legacy() -> bool;
";
    let (_, diags) = parse(src);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected `;`, found `{`")),
        "files refuse the block form with the ordinary error: {diags:?}"
    );

    // the file-form edge is the one spelling
    let (doc, diags) = parse("mod gone;\npub mod net;\n");
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2);
    let ItemRef::ModDecl(nh) = items[0] else {
        panic!("expected a ModDecl, got {:?}", items[0]);
    };
    let gone = nh.get(ast);
    assert_eq!(ast.name(gone.name.ident), "gone");
    assert_eq!(gone.vis(), Vis::Self_);
    let ItemRef::ModDecl(ph) = items[1] else {
        panic!("expected a ModDecl, got {:?}", items[1]);
    };
    assert_eq!(ast.name(ph.get(ast).name.ident), "net");
    assert_eq!(ph.get(ast).vis(), Vis::Pub);
}
