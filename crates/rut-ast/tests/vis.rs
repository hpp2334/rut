//! `public` visibility on members: the member dial (`public`,
//! `public(pkg)`), the repealed `public(super)` spelling draws the
//! ordinary scope error (``expected `pkg` in public(..)``), and the
//! dropped `private` keyword is an ordinary identifier — it names
//! bindings and fns clean. A type body declares its fields first,
//! then its methods.

mod common;

use common::parse;

use rut_ast::{AstPrinter, FieldRef, ItemRef, Linkage, MethodRef, Vis};

#[test]
fn member_pub_scopes_parse() {
    let src = "\
struct Widget {
    public w: float32;
    public(pkg) g: float32;
    public(pkg) spare: int32;
    plain: int32;                       // unannotated = the module-private default

    public function new() -> Self { return Self { w: 0, g: 0, spare: 0, plain: 0 }; }
    public function size(self) -> float32 { return self.w * self.g; }
    public(pkg) function reset(self) -> nil { self.plain = 0; }
    public(pkg) function tint(self) -> int32 { return self.spare; }
    function secret(self) -> int32 { return self.plain; }
}
";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Struct(ch) = items[0] else {
        panic!("expected a struct, got {:?}", items[0]);
    };
    let fields = ch.get(ast).fields.clone();
    let methods = ch.get(ast).methods.clone();
    let field_vis = |r: FieldRef, want: Option<Vis>| {
        let FieldRef::Field(fh) = r else {
            panic!("a field, got {r:?}");
        };
        assert_eq!(fh.get(ast).vis(), want);
    };
    field_vis(fields[0], Some(Vis::Pub));
    field_vis(fields[1], Some(Vis::Pkg));
    field_vis(fields[2], Some(Vis::Pkg));
    field_vis(fields[3], None);
    let method_vis = |i: usize| {
        let MethodRef::Method(mh) = methods[i] else {
            panic!("a method, got {:?}", methods[i]);
        };
        mh.get(ast).vis()
    };
    assert_eq!(method_vis(0), Some(Vis::Pub));
    assert_eq!(method_vis(1), Some(Vis::Pub));
    assert_eq!(method_vis(2), Some(Vis::Pkg));
    assert_eq!(method_vis(3), Some(Vis::Pkg));
    assert_eq!(method_vis(4), None);
}

#[test]
fn member_pub_mod_self_are_the_ordinary_scope_error() {
    // the paren spellings are repealed — each draws the ordinary
    // scope error, and the member still parses (the default)
    // so the tail stays sane
    let (_, diags) = parse("struct C { public(mod) n: int32; public(self) m: int32; }");
    assert_eq!(diags.len(), 2, "one diag per repealed spelling: {diags:?}");
    assert!(
        diags
            .iter()
            .all(|d| d.message == "expected `pkg` in public(..)"),
        "each diag is the ordinary scope error: {diags:?}"
    );
}

#[test]
fn member_pub_combines_with_modifiers() {
    // `public` + `async` on a body method; `static` fields parse (the
    // checker owns the "no static fields" diagnostic)
    let src = "\
struct Sink {
    public static CAP: int32 = 4;

    public async function later(self) -> nil { }
}
";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Struct(ch) = items[0] else {
        panic!("expected a struct, got {:?}", items[0]);
    };
    let FieldRef::Field(fh) = ch.get(ast).fields[0] else {
        panic!("a field");
    };
    let fd = fh.get(ast);
    assert_eq!(fd.vis(), Some(Vis::Pub));
    assert!(fd.is_static());
    let MethodRef::Method(mh) = ch.get(ast).methods[0] else {
        panic!("a method");
    };
    let md = mh.get(ast);
    assert_eq!(md.vis(), Some(Vis::Pub));
    assert!(md.is_async());
}

#[test]
fn member_modifiers_are_spanned_nodes_and_the_span_starts_at_the_first() {
    // span law v3.1: a decl's span starts at its FIRST source token —
    // the leading modifier when one is spelled, `function` otherwise —
    // and every modifier rides the node as a spanned child in source
    // order (the flags a checker asks for are the node's own derived
    // accessors)
    let src =
        "struct C { public static ready: boolean;\n    public async function drop_it(self) { }\n}\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Struct(ch) = items[0] else {
        panic!("expected a struct, got {:?}", items[0]);
    };
    let FieldRef::Field(fh) = ch.get(ast).fields[0] else {
        panic!("a field");
    };
    let fd = fh.get(ast);
    let field_lo = src.find("public static").unwrap() as u32;
    assert_eq!(
        fd.span.lo, field_lo,
        "the field span starts at its first modifier"
    );
    assert_eq!(fd.modifiers.len(), 2, "public + static, in source order");
    let rut_ast::ModKind::Public(v) = fd.modifiers[0].kind else {
        panic!("a public modifier, got {:?}", fd.modifiers[0].kind);
    };
    assert_eq!(v, Vis::Pub);
    assert_eq!(fd.modifiers[0].span.text(src), "public");
    assert!(matches!(fd.modifiers[1].kind, rut_ast::ModKind::Static));
    assert_eq!(fd.modifiers[1].span.text(src), "static");
    assert!(fd.is_static() && fd.vis() == Some(Vis::Pub));

    let MethodRef::Method(mh) = ch.get(ast).methods[0] else {
        panic!("a method");
    };
    let md = mh.get(ast);
    let m_lo = src.find("public async").unwrap() as u32;
    assert_eq!(
        md.span.lo, m_lo,
        "the method span starts at its first modifier, never at `function`"
    );
    assert!(
        md.span.text(src).starts_with("public async function"),
        "the span covers the whole member prefix: {}",
        md.span.text(src)
    );
    assert_eq!(md.modifiers.len(), 2, "public, async — source order");
    let rut_ast::ModKind::Public(v) = md.modifiers[0].kind else {
        panic!("a public modifier, got {:?}", md.modifiers[0].kind);
    };
    assert_eq!(v, Vis::Pub);
    assert_eq!(md.modifiers[0].span.text(src), "public");
    assert!(matches!(md.modifiers[1].kind, rut_ast::ModKind::Async));
    assert_eq!(md.modifiers[1].span.text(src), "async");
    assert!(md.vis() == Some(Vis::Pub) && md.is_async());

    let (_, diags) = parse("struct C { [disposal] function m(self) { } }");
    assert!(
        !diags.is_empty(),
        "bracket marker syntax is no longer grammar: {diags:?}"
    );
}

#[test]
fn member_const_field_parses_beside_pub() {
    // the const field law's grammar seat: `const` rides the field's
    // modifier chain in source order — a spanned child beside `public` —
    // and the accessor derives from the nodes, never stored
    let src = "struct P { public const x: int32; }";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Struct(ch) = items[0] else {
        panic!("expected a struct, got {:?}", items[0]);
    };
    let FieldRef::Field(fh) = ch.get(ast).fields[0] else {
        panic!("a field, got {:?}", ch.get(ast).fields[0]);
    };
    let fd = fh.get(ast);
    let field_lo = src.find("public const").unwrap() as u32;
    assert_eq!(
        fd.span.lo, field_lo,
        "the field span starts at its first modifier"
    );
    assert_eq!(fd.modifiers.len(), 2, "public + const, in source order");
    let rut_ast::ModKind::Public(v) = fd.modifiers[0].kind else {
        panic!("a public modifier, got {:?}", fd.modifiers[0].kind);
    };
    assert_eq!(v, Vis::Pub);
    assert_eq!(fd.modifiers[0].span.text(src), "public");
    assert!(matches!(fd.modifiers[1].kind, rut_ast::ModKind::Const));
    assert_eq!(fd.modifiers[1].span.text(src), "const");
    assert!(fd.is_const(), "the const dial derives from the nodes");
    assert_eq!(fd.vis(), Some(Vis::Pub));
}

#[test]
fn member_const_field_carries_its_initializer() {
    // the declared initializer is the const field's one writer — it
    // rides the node unchanged, exactly as on an ordinary field
    let src = "struct P { const x: int32 = 1; }";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Struct(ch) = items[0] else {
        panic!("expected a struct, got {:?}", items[0]);
    };
    let FieldRef::Field(fh) = ch.get(ast).fields[0] else {
        panic!("a field, got {:?}", ch.get(ast).fields[0]);
    };
    let fd = fh.get(ast);
    assert!(fd.is_const());
    let i = fd.init.expect("the initializer rides the node");
    assert_eq!(i.span(ast).text(src), "1", "the initializer unchanged");
}

#[test]
fn const_fn_in_a_type_body_is_diagnosed() {
    // methods may not carry `const` — there is no `const fn`; the
    // refusal mirrors the `static fn` family
    let (_, diags) = parse("struct C { const function f(self) -> int32 { return 0; } }");
    assert_eq!(diags.len(), 1, "one diag: {diags:?}");
    assert!(
        diags[0]
            .message
            .contains("there is no `const function` — const rides fields, not methods"),
        "{diags:?}"
    );
}

#[test]
fn const_field_without_a_name_recovers_as_a_field_error() {
    // `const }` — the modifier parses, the missing name/ty fences the
    // member: an ErrorNode beside the survivors, the body stays sane
    let (doc, diags) = parse("struct P { const }");
    assert!(
        !diags.is_empty(),
        "the bare `const` must diagnose: {diags:?}"
    );
    let ast = doc.ast();
    let ItemRef::Struct(ch) = ast.root().items(ast)[0] else {
        panic!("expected a struct, got {:?}", ast.root().items(ast)[0]);
    };
    assert_eq!(ch.get(ast).fields.len(), 1);
    assert!(
        ch.get(ast).fields[0].is_error(),
        "the field slot is the error fence"
    );
}

#[test]
fn const_field_dump_carries_the_const_flag() {
    // the dump exposes the const dial beside the static flag
    let (doc, diags) = parse("struct P { static cap: int32 = 2; public const x: int32 = 1; }");
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let json = AstPrinter::json_of(&doc);
    assert!(json.contains("\"const\":true"), "{json}");
    assert!(json.contains("\"static\":true"), "{json}");
}

#[test]
fn private_is_an_ordinary_identifier() {
    // the lexer's hard-ban retired: `private` is a plain identifier —
    // it names bindings and fns clean
    let (_, diags) = parse("function f() -> nil { let private = 1; let y = private; }");
    assert!(
        diags.is_empty(),
        "`private` must parse as an identifier: {diags:?}"
    );
    let (_, diags) = parse("function private() -> nil { }");
    assert!(diags.is_empty(), "`private` names a fn: {diags:?}");
}

#[test]
fn pub_scope_rejects_unknown_scope() {
    // the scope diagnostic fires on a body method exactly as on a
    // field — the member still parses
    let (_, diags) = parse("struct C { public(crate) function m(self) -> nil { } }");
    assert!(
        diags
            .iter()
            .any(|d| d.message == "expected `pkg` in public(..)"),
        "unknown scope must be diagnosed: {diags:?}"
    );
}

#[test]
fn body_methods_parse_clean() {
    // the member-home law: a type body declares its methods
    let (doc, diags) = parse("struct C { function m(self) -> nil { } }");
    assert!(diags.is_empty(), "body methods must parse: {diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(ch) = ast.root().items(ast)[0] else {
        panic!("expected a struct");
    };
    assert_eq!(ch.get(ast).methods.len(), 1);
}

#[test]
fn implement_is_not_an_item() {
    // `implement` is the struct head's clause only — at module scope
    // one tailored row names the struct-head fix, and the line is
    // fenced without a cascade
    let src =
        "struct T { public x: int32 } implement I for T;\nfunction after() -> int32 { return 1; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "exactly one `implement` row: {diags:?}");
    assert_eq!(
        diags[0].message,
        "`implement` is not a declaration — attach it to the struct head: `struct T implement I`",
        "the tailored implement sentence"
    );
    assert_eq!(diags[0].span.lo, src.rfind("implement").unwrap() as u32);
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert!(
        items.iter().any(|i| matches!(i, ItemRef::Fn(_))),
        "the following fn survives: {items:?}"
    );
}

#[test]
fn interface_default_body_is_one_row_and_does_not_cascade() {
    // interfaces declare signatures only: a default body is one row at
    // its `{`, the balanced body is swallowed, the interface survives
    // bodiless, and the following item parses clean
    let src = "interface Shape { function area(self) -> int32 { return 1; } function name(self) -> string; }\nfunction after() -> int32 { return 2; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one default-body row: {diags:?}");
    assert_eq!(
        diags[0].message,
        "interfaces declare method signatures — no body/default implementations"
    );
    let body_brace =
        (src.find("area").unwrap() + src[src.find("area").unwrap()..].find('{').unwrap()) as u32;
    assert_eq!(diags[0].span.lo, body_brace);
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "interface + following fn: {items:?}");
    let ItemRef::Interface(ih) = items[0] else {
        panic!("expected the interface survivor: {items:?}");
    };
    let methods = &ih.get(ast).methods;
    assert_eq!(methods.len(), 2, "both signatures survive: {methods:?}");
    assert!(
        methods.iter().all(|m| m
            .as_method()
            .map(|m| m.get(ast).body.is_none())
            .unwrap_or(true)),
        "no interface method carries a body"
    );
    assert!(matches!(items[1], ItemRef::Fn(_)));
}

#[test]
fn free_function_marker_is_one_row_and_fences_the_decorated_decl() {
    let src = "[disposal] function close(self, cx: DisposalContext) { }\nfunction after() -> int32 { return 3; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one free-marker row: {diags:?}");
    assert_eq!(
        diags[0].message,
        "`[disposal]` marks an inherent member — engine contracts are declared on a struct's own body, never a free function"
    );
    let marker_lo = src.find("[disposal]").unwrap() as u32;
    assert_eq!(diags[0].span.lo, marker_lo);
    assert_eq!(
        diags[0].span.hi,
        marker_lo + "[disposal]".len() as u32,
        "marker diagnostics span the bracket-inclusive marker"
    );
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "fence + following fn: {items:?}");
    assert!(matches!(items[0], ItemRef::Error(_)));
    assert!(matches!(items[1], ItemRef::Fn(_)));
}

#[test]
fn interface_bodies_accept_async_and_no_self_sigs() {
    let src = "interface T {\n\
        function area(self) -> float64;\n\
        async function poll(self) -> boolean;\n\
        function yield_now(cx: uint32);\n\
    }";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Interface(ih) = items[0] else {
        panic!("expected an interface, got {:?}", items[0]);
    };
    let methods = &ih.get(ast).methods;
    let MethodRef::Method(a) = methods[1] else {
        panic!("a method, got {:?}", methods[1]);
    };
    assert!(a.get(ast).is_async());
    let MethodRef::Method(b) = methods[2] else {
        panic!("a method, got {:?}", methods[2]);
    };
    assert!(!b.get(ast).is_async());
}

#[test]
fn struct_body_methods_attach() {
    let src = "struct P { public x: int32; function new(x: int32) -> Self { return Self { x: x }; } }         interface Show { function show(self) -> string; }         struct Q { public y: int32; function show(self) -> string { return \"\"; } }";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Struct(ch) = items[0] else {
        panic!("expected a struct, got {:?}", items[0]);
    };
    assert_eq!(ch.get(ast).methods.len(), 1);
    assert!(matches!(items[2], ItemRef::Struct(_)));
}

#[test]
fn interface_vis_parses_into_the_item() {
    // the interface carries its own visibility — members carry none
    let src = "export interface Show {\n\
        function show(self) -> string;\n\
    }";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Interface(ih) = items[0] else {
        panic!("expected an interface, got {:?}", items[0]);
    };
    let d = ih.get(ast);
    assert_eq!(d.vis(), Vis::Pub);
    assert_eq!(doc.text(d.name.span), "Show");
    assert_eq!(d.methods.len(), 1);
}

#[test]
fn item_modifiers_are_spanned_nodes_and_the_span_starts_at_the_first() {
    // span law v3.1 for items: an item's span starts at its FIRST
    // source token — the leading modifier when one is spelled, the
    // keyword otherwise — and every modifier rides the node as a
    // spanned child in source order (the flags a checker asks for are
    // the node's own derived accessors)
    let src = "export async function tick() -> boolean { return true; }\n\
               offer function main() -> nil { }\n\
               export(pkg) { A } from \"ink\";\n\
               export * as net from \"./net\";\n\
               function bare() -> nil { }";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);

    let ItemRef::Fn(fh) = items[0] else {
        panic!("expected a fn, got {:?}", items[0]);
    };
    let f = fh.get(ast);
    let f_lo = src.find("export async").unwrap() as u32;
    assert_eq!(f.span.lo, f_lo, "the fn span starts at its first modifier");
    assert_eq!(f.modifiers.len(), 2, "export + async, in source order");
    let rut_ast::ModKind::Export(v) = f.modifiers[0].kind else {
        panic!("an export modifier, got {:?}", f.modifiers[0].kind);
    };
    assert_eq!(v, Vis::Pub);
    assert_eq!(f.modifiers[0].span.text(src), "export");
    assert!(matches!(f.modifiers[1].kind, rut_ast::ModKind::Async));
    assert_eq!(f.modifiers[1].span.text(src), "async");
    assert!(f.vis() == Vis::Pub && f.is_async() && !f.is_offer());

    let ItemRef::Fn(eh) = items[1] else {
        panic!("expected a fn, got {:?}", items[1]);
    };
    let e = eh.get(ast);
    let e_lo = src.find("offer function").unwrap() as u32;
    assert_eq!(e.span.lo, e_lo, "the offer function starts at `offer`");
    assert_eq!(e.modifiers.len(), 1, "offer alone");
    assert!(matches!(e.modifiers[0].kind, rut_ast::ModKind::Offer));
    assert_eq!(e.modifiers[0].span.text(src), "offer");
    assert!(e.is_offer() && !e.is_async() && e.vis() == Vis::Self_);

    let ItemRef::Import(uh) = items[2] else {
        panic!("expected an import edge, got {:?}", items[2]);
    };
    let u = uh.get(ast);
    let u_lo = src.find("export(pkg)").unwrap() as u32;
    assert_eq!(u.span.lo, u_lo, "the edge span covers the scoped export");
    assert_eq!(u.modifiers.len(), 1);
    let rut_ast::ModKind::Export(v) = u.modifiers[0].kind else {
        panic!("an export modifier, got {:?}", u.modifiers[0].kind);
    };
    assert_eq!(v, Vis::Pkg, "the scoped vis rides the modifier payload");
    assert_eq!(u.modifiers[0].span.text(src), "export(pkg)");
    assert_eq!(u.vis(), Vis::Pkg);

    // the namespace re-export: Pub, the span at its `export`
    let ItemRef::Import(ph) = items[3] else {
        panic!("expected an import edge, got {:?}", items[3]);
    };
    let pd = ph.get(ast);
    assert_eq!(pd.span.lo, src.find("export * as").unwrap() as u32);
    assert_eq!(pd.vis(), Vis::Pub);
    // a bare item starts at its keyword
    let ItemRef::Fn(sh) = items[4] else {
        panic!("expected a fn, got {:?}", items[4]);
    };
    let sd = sh.get(ast);
    assert_eq!(
        sd.span.lo,
        src.find("function bare").unwrap() as u32,
        "a bare item starts at its keyword"
    );
    assert!(sd.modifiers.is_empty());
    assert_eq!(sd.vis(), Vis::Self_, "the unannotated default");
}

#[test]
fn entry_is_an_ordinary_identifier_and_offer_is_contextual() {
    // the offer law: `entry` is back to being an ordinary identifier
    // everywhere — `entry fn` is a parse error (`offer fn` is the one
    // host-callable modifier), and both `entry` and `offer` name
    // bindings, params, and fns clean when not spelling the modifier
    let broken = "entry fn main() { }\n";
    let (_, diags) = parse(broken);
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("expected a declaration, found `entry`")),
        "`entry fn` no longer parses: {diags:?}"
    );

    let src = "\
function entry() -> int32 {
    let entry = 1;
    let offer = entry;
    return offer;
}
";
    let (_, diags) = parse(src);
    assert!(
        diags.is_empty(),
        "`entry`/`offer` are plain names: {diags:?}"
    );
}

#[test]
fn intrinsic_keeps_the_spelled_vis_dial() {
    // the intrinsic linkage is NOT a visibility: the spelled `export` and
    // the unannotated default both survive — the spelled dial is the
    // whole truth on every linkage
    let src = "export intrinsic function open() -> nil;\nintrinsic function closed() -> nil;\n\
               export intrinsic struct A { }\nintrinsic struct B { }\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let fn_row = |i: usize| match items[i] {
        ItemRef::Fn(h) => (h.get(ast).linkage(), h.get(ast).vis()),
        _ => panic!("expected a fn at {i}"),
    };
    assert_eq!(fn_row(0), (Linkage::Intrinsic, Vis::Pub));
    assert_eq!(fn_row(1), (Linkage::Intrinsic, Vis::Self_));
    let struct_row = |i: usize| match items[i] {
        ItemRef::Struct(h) => (h.get(ast).linkage(), h.get(ast).vis()),
        _ => panic!("expected a struct at {i}"),
    };
    assert_eq!(struct_row(2), (Linkage::Intrinsic, Vis::Pub));
    assert_eq!(struct_row(3), (Linkage::Intrinsic, Vis::Self_));
    // and the modifier node is a spanned child starting at `intrinsic`
    let ItemRef::Fn(h) = items[1] else {
        panic!("expected a fn");
    };
    let f = h.get(ast);
    let m = f
        .modifiers
        .iter()
        .find(|m| matches!(m.kind, rut_ast::ModKind::Intrinsic))
        .expect("the intrinsic modifier");
    assert_eq!(m.span.text(src), "intrinsic");
    assert_eq!(
        f.span.lo, m.span.lo,
        "the item span starts at its first token"
    );
}

#[test]
fn interface_member_pub_is_diagnosed() {
    // the interface's visibility rules govern — members take neither
    // `public` nor `export` (P10)
    let (_, diags) = parse("interface Show { public function show(self) -> string; }");
    assert!(
        diags.iter().any(|d| {
            d.message
            == "interface members carry no `public` or `export` — the interface's visibility rules"
        }),
        "member `public` must diagnose: {diags:?}"
    );
    let (_, diags) = parse("interface Show { export function show(self) -> string; }");
    assert!(
        diags.iter().any(|d| {
            d.message
            == "interface members carry no `public` or `export` — the interface's visibility rules"
        }),
        "member `export` must diagnose: {diags:?}"
    );
}

#[test]
fn interface_bracket_marker_is_an_ordinary_syntax_error() {
    // `[word]` is no member marker at all — the interface body refuses it
    // as an ordinary syntax error, never an inherent-member diagnostic
    let (_, diags) = parse("interface I { [disposal] function it(self) -> int32; }");
    assert!(
        !diags.is_empty(),
        "a bracket marker must be a parse error: {diags:?}"
    );
    assert!(
        diags
            .iter()
            .all(|d| !d.message.contains("marks an inherent member")),
        "the retired marker diagnostic must not appear: {diags:?}"
    );
}

#[test]
fn interface_non_fn_member_is_diagnosed() {
    // interfaces declare method signatures — nothing else
    let (_, diags) = parse("interface I { x: int32; }");
    assert!(
        diags.iter().any(
            |d| d.message.contains("interfaces declare method signatures")
                && d.message.contains("expected `function`")
        ),
        "a non-fn member must diagnose: {diags:?}"
    );
}

#[test]
fn interface_const_member_is_diagnosed() {
    // `const` rides fields, not interfaces — no new refusal code: the
    // word breaks the member loop and the terminal `— expected `fn``
    // refusal answers
    let (_, diags) = parse("interface I { const x: int32; }");
    assert!(
        diags.iter().any(
            |d| d.message.contains("interfaces declare method signatures")
                && d.message.contains("expected `function`")
        ),
        "an interface `const` member must diagnose: {diags:?}"
    );
}
