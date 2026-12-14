//! `pub` visibility on members: the scoped forms parse on
//! struct fields and on body methods (`pub(super)`, `pub(pkg)`), the
//! repealed `pub(mod)`/`pub(self)` spellings draw the ordinary pub
//! error (``expected `super` or `pkg` in pub(..)``), and the field dial
//! field dial, and the dropped `private` keyword is an ordinary
//! identifier — it names bindings and fns clean. A type body declares
//! its fields first, then its methods.

mod common;

use common::parse;
use rut_ast::parser::Mode;
use rut_ast::{AstPrinter, FieldRef, ItemRef, Linkage, MethodRef, Vis};

#[test]
fn member_pub_scopes_parse() {
    let src = "\
struct Widget {
    pub w: f32;
    pub(pkg) g: f32;
    pub(super) spare: i32;
    plain: i32;                       // unannotated = the module-private default

    pub fn new() -> Self { return Self { w: 0, g: 0, spare: 0, plain: 0 }; }
    pub fn size(self) -> f32 { return self.w * self.g; }
    pub(super) fn reset(self) -> nil { self.plain = 0; }
    pub(pkg) fn tint(self) -> i32 { return self.spare; }
    fn secret(self) -> i32 { return self.plain; }
}
";
    let (doc, diags) = parse(src, Mode::Impl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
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
    field_vis(fields[2], Some(Vis::Super));
    field_vis(fields[3], None);
    let method_vis = |i: usize| {
        let MethodRef::Method(mh) = methods[i] else {
            panic!("a method, got {:?}", methods[i]);
        };
        mh.get(ast).vis()
    };
    assert_eq!(method_vis(0), Some(Vis::Pub));
    assert_eq!(method_vis(1), Some(Vis::Pub));
    assert_eq!(method_vis(2), Some(Vis::Super));
    assert_eq!(method_vis(3), Some(Vis::Pkg));
    assert_eq!(method_vis(4), None);
}

#[test]
fn member_pub_mod_self_are_the_ordinary_scope_error() {
    // the paren spellings are repealed — each draws the ordinary
    // pub(..) scope error, and the member still parses (the default)
    // so the tail stays sane
    let (_, diags) = parse(
        "struct C { pub(mod) n: i32; pub(self) m: i32; }",
        Mode::Impl,
    );
    assert_eq!(diags.len(), 2, "one diag per repealed spelling: {diags:?}");
    assert!(
        diags
            .iter()
            .all(|d| d.msg.contains("expected `super` or `pkg` in pub(..)")),
        "each diag is the ordinary scope error: {diags:?}"
    );
}

#[test]
fn member_pub_combines_with_modifiers() {
    // `pub` + `async` on a body method; `static` fields parse (the
    // checker owns the "no static fields" diagnostic)
    let src = "\
struct Sink {
    pub static CAP: i32 = 4;

    pub async fn later(self) -> nil { }
}
";
    let (doc, diags) = parse(src, Mode::Impl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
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
    // the leading modifier when one is spelled, `fn` otherwise — and
    // every modifier rides the node as a spanned child in source
    // order (the marker's span covers its brackets; the flags a
    // checker asks for are the node's own derived accessors)
    let src =
        "struct C { pub static ready: bool;\n    [disposal] pub async fn drop_it(self) { }\n}\n";
    let (doc, diags) = parse(src, Mode::Impl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Struct(ch) = items[0] else {
        panic!("expected a struct, got {:?}", items[0]);
    };
    let FieldRef::Field(fh) = ch.get(ast).fields[0] else {
        panic!("a field");
    };
    let fd = fh.get(ast);
    let field_lo = src.find("pub static").unwrap() as u32;
    assert_eq!(
        fd.span.lo, field_lo,
        "the field span starts at its first modifier"
    );
    assert_eq!(fd.modifiers.len(), 2, "pub + static, in source order");
    let rut_ast::ModKind::Pub(v) = fd.modifiers[0].kind else {
        panic!("a pub modifier, got {:?}", fd.modifiers[0].kind);
    };
    assert_eq!(v, Vis::Pub);
    assert_eq!(fd.modifiers[0].span.text(src), "pub");
    assert!(matches!(fd.modifiers[1].kind, rut_ast::ModKind::Static));
    assert_eq!(fd.modifiers[1].span.text(src), "static");
    assert!(fd.is_static() && fd.vis() == Some(Vis::Pub));

    let MethodRef::Method(mh) = ch.get(ast).methods[0] else {
        panic!("a method");
    };
    let md = mh.get(ast);
    let m_lo = src.find("[disposal]").unwrap() as u32;
    assert_eq!(
        md.span.lo, m_lo,
        "the method span starts at the bracket marker, never at `fn`"
    );
    assert!(
        md.span.text(src).starts_with("[disposal] pub async fn"),
        "the span covers the whole member prefix: {}",
        md.span.text(src)
    );
    assert_eq!(md.modifiers.len(), 3, "marker, pub, async — source order");
    let rut_ast::ModKind::Marker(word) = md.modifiers[0].kind else {
        panic!("a marker modifier, got {:?}", md.modifiers[0].kind);
    };
    assert_eq!(ast.name(word), "disposal");
    assert_eq!(
        md.modifiers[0].span.text(src),
        "[disposal]",
        "the marker's span covers the brackets"
    );
    assert_eq!(md.modifiers[1].span.text(src), "pub");
    assert_eq!(md.modifiers[2].span.text(src), "async");
    assert_eq!(
        md.marker(),
        Some(word),
        "the marker accessor derives from the nodes"
    );
    assert!(md.vis() == Some(Vis::Pub) && md.is_async());
}

#[test]
fn member_const_field_parses_beside_pub() {
    // the const field law's grammar seat: `const` rides the field's
    // modifier chain in source order — a spanned child beside `pub` —
    // and the accessor derives from the nodes, never stored
    let src = "struct P { pub const x: i32; }";
    let (doc, diags) = parse(src, Mode::Impl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Struct(ch) = items[0] else {
        panic!("expected a struct, got {:?}", items[0]);
    };
    let FieldRef::Field(fh) = ch.get(ast).fields[0] else {
        panic!("a field, got {:?}", ch.get(ast).fields[0]);
    };
    let fd = fh.get(ast);
    let field_lo = src.find("pub const").unwrap() as u32;
    assert_eq!(
        fd.span.lo, field_lo,
        "the field span starts at its first modifier"
    );
    assert_eq!(fd.modifiers.len(), 2, "pub + const, in source order");
    let rut_ast::ModKind::Pub(v) = fd.modifiers[0].kind else {
        panic!("a pub modifier, got {:?}", fd.modifiers[0].kind);
    };
    assert_eq!(v, Vis::Pub);
    assert!(matches!(fd.modifiers[1].kind, rut_ast::ModKind::Const));
    assert_eq!(fd.modifiers[1].span.text(src), "const");
    assert!(fd.is_const(), "the const dial derives from the nodes");
    assert_eq!(fd.vis(), Some(Vis::Pub));
}

#[test]
fn member_const_field_carries_its_initializer() {
    // the declared initializer is the const field's one writer — it
    // rides the node unchanged, exactly as on an ordinary field
    let src = "struct P { const x: i32 = 1; }";
    let (doc, diags) = parse(src, Mode::Impl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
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
    let (_, diags) = parse(
        "struct C { const fn f(self) -> i32 { return 0; } }",
        Mode::Impl,
    );
    assert_eq!(diags.len(), 1, "one diag: {diags:?}");
    assert!(
        diags[0]
            .msg
            .contains("there is no `const fn` — const rides fields, not methods"),
        "{diags:?}"
    );
}

#[test]
fn const_field_without_a_name_recovers_as_a_field_error() {
    // `const }` — the modifier parses, the missing name/ty fences the
    // member: an ErrorNode beside the survivors, the body stays sane
    let (doc, diags) = parse("struct P { const }", Mode::Impl);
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
    let (doc, diags) = parse(
        "struct P { static cap: i32 = 2; pub const x: i32 = 1; }",
        Mode::Impl,
    );
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let json = AstPrinter::json_of(ast);
    assert!(json.contains("\"const\":true"), "{json}");
    assert!(json.contains("\"static\":true"), "{json}");
}

#[test]
fn private_is_an_ordinary_identifier() {
    // the lexer's hard-ban retired: `private` is a plain identifier —
    // it names bindings and fns clean
    let (_, diags) = parse(
        "fn f() -> nil { let private = 1; let y = private; }",
        Mode::Impl,
    );
    assert!(
        diags.is_empty(),
        "`private` must parse as an identifier: {diags:?}"
    );
    let (_, diags) = parse("fn private() -> nil { }", Mode::Impl);
    assert!(diags.is_empty(), "`private` names a fn: {diags:?}");
}

#[test]
fn pub_scope_rejects_unknown_scope() {
    // the scope diagnostic fires on a body method exactly as on a
    // field — the member still parses
    let (_, diags) = parse("struct C { pub(crate) fn m(self) -> nil { } }", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected `super` or `pkg` in pub(..)")),
        "unknown scope must be diagnosed: {diags:?}"
    );
}

#[test]
fn body_methods_parse_clean() {
    // the member-home law: a type body declares its methods
    let (doc, diags) = parse("struct C { fn m(self) -> nil { } }", Mode::Impl);
    assert!(diags.is_empty(), "body methods must parse: {diags:?}");
    let ast = doc.ast();
    let ItemRef::Struct(ch) = ast.root().items(ast)[0] else {
        panic!("expected a struct");
    };
    assert_eq!(ch.get(ast).methods.len(), 1);
}

#[test]
fn impl_is_not_an_item() {
    // `impl` left the grammar — the word is an ordinary identifier at
    // module scope, so the item dispatcher draws its expected-decl
    // diagnostic
    let (_, diags) = parse("struct T { pub x: i32 } impl I for T;", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected a declaration, found `impl`")),
        "`impl` is no item any more: {diags:?}"
    );
}

#[test]
fn interface_bodies_accept_async_and_no_self_sigs() {
    let src = "interface T {\n\
        fn area(self) -> f64;\n\
        async fn poll(self) -> bool;\n\
        fn yield_now(cx: u32);\n\
    }";
    let (doc, diags) = parse(src, Mode::Impl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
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
    let src = "struct P { pub x: i32; fn new(x: i32) -> Self { return Self { x: x }; } }         interface Show { fn show(self) -> str; }         struct Q { pub y: i32; fn show(self) -> str { return \"\"; } }";
    let (doc, diags) = parse(src, Mode::Impl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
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
    let src = "pub interface Show {\n\
        fn show(self) -> str;\n\
    }";
    let (doc, diags) = parse(src, Mode::Impl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Interface(ih) = items[0] else {
        panic!("expected an interface, got {:?}", items[0]);
    };
    let d = ih.get(ast);
    assert_eq!(d.vis(), Vis::Pub);
    assert_eq!(ast.name(d.name.ident), "Show");
    assert_eq!(d.methods.len(), 1);
}

#[test]
fn item_modifiers_are_spanned_nodes_and_the_span_starts_at_the_first() {
    // span law v3.1 for items: an item's span starts at its FIRST
    // source token — the leading modifier when one is spelled, the
    // keyword otherwise — and every modifier rides the node as a
    // spanned child in source order (the flags a checker asks for are
    // the node's own derived accessors)
    let src = "pub async fn tick() -> bool { return true; }\n\
               offer fn main() -> nil { }\n\
               pub(super) use pkg::{A};\n\
               pub mod net;\n\
               mod solo;\n";
    let (doc, diags) = parse(src, Mode::Impl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);

    let ItemRef::Fn(fh) = items[0] else {
        panic!("expected a fn, got {:?}", items[0]);
    };
    let f = fh.get(ast);
    let f_lo = src.find("pub async").unwrap() as u32;
    assert_eq!(f.span.lo, f_lo, "the fn span starts at its first modifier");
    assert_eq!(f.modifiers.len(), 2, "pub + async, in source order");
    let rut_ast::ModKind::Pub(v) = f.modifiers[0].kind else {
        panic!("a pub modifier, got {:?}", f.modifiers[0].kind);
    };
    assert_eq!(v, Vis::Pub);
    assert_eq!(f.modifiers[0].span.text(src), "pub");
    assert!(matches!(f.modifiers[1].kind, rut_ast::ModKind::Async));
    assert_eq!(f.modifiers[1].span.text(src), "async");
    assert!(f.vis() == Vis::Pub && f.is_async() && !f.is_offer());

    let ItemRef::Fn(eh) = items[1] else {
        panic!("expected a fn, got {:?}", items[1]);
    };
    let e = eh.get(ast);
    let e_lo = src.find("offer fn").unwrap() as u32;
    assert_eq!(e.span.lo, e_lo, "the offer fn starts at `offer`");
    assert_eq!(e.modifiers.len(), 1, "offer alone");
    assert!(matches!(e.modifiers[0].kind, rut_ast::ModKind::Offer));
    assert_eq!(e.modifiers[0].span.text(src), "offer");
    assert!(e.is_offer() && !e.is_async() && e.vis() == Vis::Self_);

    let ItemRef::Use(uh) = items[2] else {
        panic!("expected a use, got {:?}", items[2]);
    };
    let u = uh.get(ast);
    let u_lo = src.find("pub(super)").unwrap() as u32;
    assert_eq!(u.span.lo, u_lo, "the use span covers the scoped pub");
    assert_eq!(u.modifiers.len(), 1);
    let rut_ast::ModKind::Pub(v) = u.modifiers[0].kind else {
        panic!("a pub modifier, got {:?}", u.modifiers[0].kind);
    };
    assert_eq!(v, Vis::Super, "the scoped vis rides the modifier payload");
    assert_eq!(u.modifiers[0].span.text(src), "pub(super)");
    assert_eq!(u.vis(), Vis::Super);

    let ItemRef::ModDecl(ph) = items[3] else {
        panic!("expected a mod decl, got {:?}", items[3]);
    };
    let pd = ph.get(ast);
    assert_eq!(pd.span.lo, src.find("pub mod").unwrap() as u32);
    assert_eq!(pd.vis(), Vis::Pub);
    let ItemRef::ModDecl(sh) = items[4] else {
        panic!("expected a mod decl, got {:?}", items[4]);
    };
    let sd = sh.get(ast);
    assert_eq!(
        sd.span.lo,
        src.find("mod solo").unwrap() as u32,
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
    let (_, diags) = parse(broken, Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected a declaration, found `entry`")),
        "`entry fn` no longer parses: {diags:?}"
    );

    let src = "\
fn entry() -> i32 {
    let entry = 1;
    let offer = entry;
    return offer;
}
";
    let (_, diags) = parse(src, Mode::Impl);
    assert!(
        diags.is_empty(),
        "`entry`/`offer` are plain names: {diags:?}"
    );
}

#[test]
fn intrinsic_keeps_the_spelled_vis_dial() {
    // the intrinsic linkage is NOT a visibility: the spelled `pub` and
    // the unannotated default both survive; only `host` forces pub
    let src = "pub intrinsic fn open() -> nil;\nintrinsic fn closed() -> nil;\n\
               pub intrinsic struct A { }\nintrinsic struct B { }\n";
    let (doc, diags) = parse(src, Mode::Impl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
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
    // the interface's visibility rules govern — members take no `pub`
    let (_, diags) = parse("interface Show { pub fn show(self) -> str; }", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("interface members carry no `pub`")),
        "member `pub` must diagnose: {diags:?}"
    );
}

#[test]
fn interface_member_marker_is_diagnosed() {
    // `[marker]` is an inherent-impl spelling — never an interface's
    let (_, diags) = parse("interface I { [disposal] fn it(self) -> i32; }", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("marks an inherent member")),
        "an interface-body marker must diagnose: {diags:?}"
    );
}

#[test]
fn interface_non_fn_member_is_diagnosed() {
    // interfaces declare method signatures — nothing else
    let (_, diags) = parse("interface I { x: i32; }", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("interfaces declare method signatures")
                && d.msg.contains("expected `fn`")),
        "a non-fn member must diagnose: {diags:?}"
    );
}

#[test]
fn interface_const_member_is_diagnosed() {
    // `const` rides fields, not interfaces — no new refusal code: the
    // word breaks the member loop and the terminal `— expected `fn``
    // refusal answers
    let (_, diags) = parse("interface I { const x: i32; }", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("interfaces declare method signatures")
                && d.msg.contains("expected `fn`")),
        "an interface `const` member must diagnose: {diags:?}"
    );
}
