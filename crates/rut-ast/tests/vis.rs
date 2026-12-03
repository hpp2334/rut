//! `pub` visibility on members: the scoped forms parse on
//! class fields and on inherent impl methods (`pub(super)`,
//! `pub(pkg)`), the repealed `pub(mod)`/`pub(self)` spellings
//! draw the ordinary pub error (``expected `super` or `pkg` in
//! pub(..)``), structs reject the dial, and the dropped `private`
//! keyword is an ordinary identifier — it names bindings and fns
//! clean. Struct bodies are FIELDS ONLY — their methods live in `impl`
//! blocks; a class body may declare its fields and methods inline.

mod common;

use common::parse;
use rut_ast::parser::Mode;
use rut_ast::{FieldRef, ItemRef, MethodRef, TyRef, Vis};

#[test]
fn member_pub_scopes_parse() {
    let src = "\
class Widget {
    pub w: f32;
    pub(pkg) g: f32;
    pub(super) spare: i32;
    plain: i32;                       // unannotated = the module-private default
}

impl Widget {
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
    let ItemRef::Class(ch) = items[0] else {
        panic!("expected a class, got {:?}", items[0]);
    };
    let fields = ch.get(ast).fields.clone();
    let ItemRef::Impl(ih) = items[1] else {
        panic!("expected an impl block, got {:?}", items[1]);
    };
    let methods = ih.get(ast).methods.clone();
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
    let (_, diags) = parse("class C { pub(mod) n: i32; pub(self) m: i32; }", Mode::Impl);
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
    // `pub` + `async` on an inherent impl method; `static` fields parse
    // (the checker owns the "no static fields" diagnostic)
    let src = "\
class Sink {
    pub static CAP: i32 = 4;
}

impl Sink {
    pub async fn later(self) -> nil { }
}
";
    let (doc, diags) = parse(src, Mode::Impl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Class(ch) = items[0] else {
        panic!("expected a class, got {:?}", items[0]);
    };
    let FieldRef::Field(fh) = ch.get(ast).fields[0] else {
        panic!("a field");
    };
    let fd = fh.get(ast);
    assert_eq!(fd.vis(), Some(Vis::Pub));
    assert!(fd.is_static());
    let ItemRef::Impl(ih) = items[1] else {
        panic!("expected an impl block, got {:?}", items[1]);
    };
    let MethodRef::Method(mh) = ih.get(ast).methods[0] else {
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
    let src = "class C { pub static ready: bool; }\n\
               impl C {\n    [disposal] pub async fn drop_it(self) { }\n}\n";
    let (doc, diags) = parse(src, Mode::Impl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Class(ch) = items[0] else {
        panic!("expected a class, got {:?}", items[0]);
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

    let ItemRef::Impl(ih) = items[1] else {
        panic!("expected an impl block, got {:?}", items[1]);
    };
    let MethodRef::Method(mh) = ih.get(ast).methods[0] else {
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
fn struct_rejects_member_pub() {
    // struct members are always public — no visibility dial
    let (_, diags) = parse("struct P { pub x: i32; }", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("structs have no field visibility")),
        "member pub must be diagnosed in a struct: {diags:?}"
    );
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
    // the `fn` member itself is now a body error, but the scope
    // diagnostic still fires first (methods live in impls)
    let (_, diags) = parse("class C { pub(crate) fn m(self) -> nil { } }", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected `super` or `pkg` in pub(..)")),
        "unknown scope must be diagnosed: {diags:?}"
    );
}

#[test]
fn struct_body_methods_are_a_hard_error() {
    // struct bodies are fields-only — a `fn` member diagnoses
    let (_, diags) = parse("struct C { fn m(self) -> nil { } }", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("methods live in `impl` blocks")),
        "struct body methods must diagnose: {diags:?}"
    );
}

#[test]
fn class_body_methods_parse_inline() {
    // a class is ordinary source: its members may live in the body
    // (`core`'s source classes do) — fields and methods alike
    let src = "\
class Gauge {
    n: i32;
    fn from(n: i32) -> Gauge { return Gauge { n: n }; }
    pub fn len(self) -> i32 { return self.n; }
}
";
    let (doc, diags) = parse(src, Mode::Impl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Class(h) = items[0] else {
        panic!("expected a class, got {:?}", items[0]);
    };
    let d = h.get(ast);
    assert_eq!(d.fields.len(), 1);
    assert_eq!(d.methods.len(), 2, "both methods ride the class");
    for m in &d.methods {
        let MethodRef::Method(mh) = m else {
            panic!("expected a method, got {m:?}");
        };
        assert!(
            mh.get(ast).body.is_some(),
            "an inline class method keeps its body"
        );
    }
}

#[test]
fn bodyless_impl_is_rejected() {
    // exactly one braced impl form — the grammar has no `for` branch,
    // so `impl I for T;` is the missing-`{` shape
    let (_, diags) = parse("struct T { x: i32 } impl I for T;", Mode::Impl);
    assert!(
        diags.iter().any(|d| d.msg.contains("expected `{`")),
        "a bodyless impl must diagnose: {diags:?}"
    );
}

// the `impl I for T { .. }` visibility law (trait impl methods ride the
// trait's visibility) died with trait impls — structural satisfaction
// has no registration form to gate.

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
fn inherent_impl_is_the_one_form() {
    let src = "struct P { x: i32 } \
        impl P { fn new(x: i32) -> Self { return Self { x: x }; } } \
        interface Show { fn show(self) -> str; } \
        impl P { fn show(self) -> str { return \"\"; } }";
    let (doc, diags) = parse(src, Mode::Impl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Impl(ih) = items[1] else {
        panic!("expected an inherent impl, got {:?}", items[1]);
    };
    let TyRef::Path(t) = ih.get(ast).target else {
        panic!("expected a path target, got {:?}", ih.get(ast).target);
    };
    assert_eq!(ast.name(t.get(ast).segs[0].name.ident), "P");
    assert!(matches!(items[3], ItemRef::Impl(_)));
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
               entry fn main() -> nil { }\n\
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
    assert!(f.vis() == Vis::Pub && f.is_async() && !f.entry());

    let ItemRef::Fn(eh) = items[1] else {
        panic!("expected a fn, got {:?}", items[1]);
    };
    let e = eh.get(ast);
    let e_lo = src.find("entry fn").unwrap() as u32;
    assert_eq!(e.span.lo, e_lo, "the entry fn starts at `entry`");
    assert_eq!(e.modifiers.len(), 1, "entry alone");
    assert!(matches!(e.modifiers[0].kind, rut_ast::ModKind::Entry));
    assert_eq!(e.modifiers[0].span.text(src), "entry");
    assert!(e.entry() && !e.is_async() && e.vis() == Vis::Self_);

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
    let (_, diags) = parse("interface I { [iterable] fn it(self) -> i32; }", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("marks an inherent impl member")),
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
