//! `host`/`builtin` surface decls: `.d.rut` declares the
//! host functions/structs the runtime binds and the engine builtin
//! contracts — `host fn string_len(s: str) -> i32;`, `prelude builtin
//! primitive opaque { .. }`. Parses in declaration mode only; the
//! removed `host primitive` falls to the ordinary after-`host` error,
//! and `builtin` has TWO strict spellings — `prelude builtin`
//! (ambient) and `pub builtin` (import-gated); the bare keyword
//! diagnoses.

mod common;

use common::parse;
use rut_ast::parser::Mode;
use rut_ast::{ItemRef, Linkage, Vis};

const FN_SURFACE: &str = "\
// the string natives, declared where the host binds them
pub host fn string_len(s: str) -> i32;
prelude builtin fn own<T>(x: T) -> T;
";

#[test]
fn host_fn_parses() {
    let (doc, diags) = parse(FN_SURFACE, Mode::Decl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2);
    // ONE NODE PER KIND: the crossing `host fn` row IS an FnNode —
    // linkage rides the modifier chain, the body stays `None` (the
    // parse mode gated it)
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
    let ItemRef::Fn(h2) = items[1] else {
        panic!("expected a Fn item, got {:?}", items[1]);
    };
    let d2 = h2.get(ast);
    assert!(
        matches!(d2.linkage(), Linkage::Builtin { ambient: true }),
        "`prelude builtin fn` is the ambient builtin linkage: {:?}",
        d2.linkage()
    );
    assert_eq!(d2.generics.len(), 1, "builtin fn keeps its generics");
}

#[test]
fn surface_modifiers_are_spanned_nodes_and_the_span_starts_at_the_first() {
    // span law v3.1 for items: the span starts at the item's FIRST
    // token and every modifier rides the node as a spanned child in
    // source order. `prelude builtin` is ONE Builtin modifier covering
    // both tokens; `pub builtin` spells Pub + Builtin { ambient: false }.
    let src = "prelude builtin fn own<T>(x: T) -> T;\n\
               pub builtin fn take<T>(x: T) -> T;\n\
               pub host async fn fetch(u: str) -> bytes;\n";
    let (doc, diags) = parse(src, Mode::Decl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);

    let ItemRef::Fn(ah) = items[0] else {
        panic!("expected a Fn item, got {:?}", items[0]);
    };
    let a = ah.get(ast);
    let a_lo = src.find("prelude").unwrap() as u32;
    assert_eq!(a.span.lo, a_lo, "the span starts at `prelude`");
    assert_eq!(a.modifiers.len(), 1, "prelude builtin — one modifier");
    let rut_ast::ModKind::Builtin { ambient } = a.modifiers[0].kind else {
        panic!("a builtin modifier, got {:?}", a.modifiers[0].kind);
    };
    assert!(ambient);
    assert_eq!(
        a.modifiers[0].span.text(src),
        "prelude builtin",
        "the modifier covers both tokens"
    );
    assert!(matches!(a.linkage(), Linkage::Builtin { ambient: true }));
    assert_eq!(a.vis(), Vis::Self_);
    assert!(!a.is_async());

    let ItemRef::Fn(bh) = items[1] else {
        panic!("expected a Fn item, got {:?}", items[1]);
    };
    let b = bh.get(ast);
    let b_lo = src.find("pub builtin").unwrap() as u32;
    assert_eq!(b.span.lo, b_lo);
    assert_eq!(b.modifiers.len(), 2, "pub + builtin, in source order");
    assert!(matches!(
        b.modifiers[0].kind,
        rut_ast::ModKind::Pub(Vis::Pub)
    ));
    assert_eq!(b.modifiers[0].span.text(src), "pub");
    let rut_ast::ModKind::Builtin { ambient } = b.modifiers[1].kind else {
        panic!("a builtin modifier, got {:?}", b.modifiers[1].kind);
    };
    assert!(!ambient, "`pub builtin` is the import-gated spelling");
    assert_eq!(b.modifiers[1].span.text(src), "builtin");
    assert!(matches!(b.linkage(), Linkage::Builtin { ambient: false }));
    assert_eq!(b.vis(), Vis::Pub);

    let ItemRef::Fn(ch) = items[2] else {
        panic!("expected a Fn item, got {:?}", items[2]);
    };
    let c = ch.get(ast);
    assert_eq!(c.span.lo, src.find("pub host").unwrap() as u32);
    assert_eq!(c.modifiers.len(), 3, "pub + host + async, in source order");
    assert!(matches!(c.modifiers[1].kind, rut_ast::ModKind::Host));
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
fn mod_decls_parse_in_decl_files() {
    // the host surface tree's edges: `pub? mod NAME;` parses in a
    // `.d.rut` (Mode::Decl) exactly as in a body file — the vis rides
    // the declaring edge (`pub mod net;` is the cross-package shape
    // the tree law reads), and the rows around it keep parsing
    let src = "\
pub mod net;
mod helper;
pub host fn legacy_ping() -> bool;
";
    let (doc, diags) = parse(src, Mode::Decl);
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
fn builtin_trait_spelling_is_the_ordinary_kind_error() {
    // the removed spelling hits the ordinary expected-arm error —
    // `trait` is an ordinary identifier and no recovery arm mints a
    // builtin type anymore
    let src = "prelude builtin trait Index<T> {\n    fn len(self) -> i32;\n}\n";
    let (doc, diags) = parse(src, Mode::Decl);
    let ast = doc.ast();
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("`builtin` spells its kind")),
        "the stray kind word draws the kind error: {diags:?}"
    );
    // the whole item fences — no builtin-type recovery
    let items = ast.root().items(ast);
    assert!(
        items.iter().any(|i| matches!(i, ItemRef::Error(_))),
        "the item fences as an Error, got {:?}",
        items
    );
}

const BUILTIN_SURFACE: &str = "\
prelude builtin class Option<T> {
    fn some(v: T) -> Self;
    fn is_some(self) -> bool;
}
";

#[test]
fn builtin_ty_parses() {
    let (doc, diags) = parse(BUILTIN_SURFACE, Mode::Decl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 1);
    // ONE NODE PER KIND: the `builtin class` row IS a ClassNode — the
    // linkage rides the modifier chain
    let ItemRef::Class(h) = items[0] else {
        panic!("expected a Class item, got {:?}", items[0]);
    };
    let d = h.get(ast);
    assert_eq!(ast.name(d.name.ident), "Option");
    assert_eq!(d.generics.len(), 1);
    assert_eq!(d.methods.len(), 2, "the members ride the methods list");
    assert!(
        matches!(d.linkage(), Linkage::Builtin { ambient: true }),
        "the builtin linkage derives off the chain: {:?}",
        d.linkage()
    );
    assert!(d.ambient(), "`prelude builtin` is ambient");
}

#[test]
fn builtin_requires_a_kind_word() {
    // builtin decls spell their kind — `prelude builtin primitive` /
    // `prelude builtin class`; a
    // bare `builtin Name { .. }` is diagnosed
    let (_, diags) = parse(
        "prelude builtin Option<T> { fn some(v: T) -> Self; }",
        Mode::Decl,
    );
    assert!(
        diags.iter().any(|d| d.msg.contains("spells its kind")),
        "a kind-less `builtin` decl must be diagnosed: {diags:?}"
    );
}

#[test]
fn zero_member_builtin_bodies_parse() {
    // an empty member contract is legal — e.g. a marker trait or a type
    // whose members are entirely compiler-lowered and invisible
    let (doc, diags) = parse("prelude builtin class Mark<T> { }", Mode::Decl);
    let ast = doc.ast();
    assert!(
        diags.is_empty(),
        "zero-member builtin class must parse clean: {diags:?}"
    );
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 1);
    let ItemRef::Class(h) = items[0] else {
        panic!("expected a Class item, got {:?}", items[0]);
    };
    assert!(h.get(ast).methods.is_empty());

    // the `trait` kind word is gone: the spelling hits the ordinary
    // expected-arm error and the item fences
    let (doc, diags) = parse("prelude builtin trait Mark { }", Mode::Decl);
    let ast = doc.ast();
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("`builtin` spells its kind")),
        "the stray kind word draws the kind error: {diags:?}"
    );
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 1);
    assert!(matches!(items[0], ItemRef::Error(_)));
}

const HOST_STRUCT: &str = "\
pub host struct Location {
    file: str,
    line: i32,
    col: i32,
}
";

#[test]
fn host_struct_parses() {
    let (doc, diags) = parse(HOST_STRUCT, Mode::Decl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 1);
    // ONE NODE PER KIND: the `host struct` row IS a StructNode — the
    // linkage rides the modifier chain
    let ItemRef::Struct(h) = items[0] else {
        panic!("expected a Struct item, got {:?}", items[0]);
    };
    let d = h.get(ast);
    assert_eq!(ast.name(d.name.ident), "Location");
    assert_eq!(d.fields.len(), 3);
    assert!(d.methods.is_empty(), "a host struct carries fields only");
    assert_eq!(d.linkage(), Linkage::Host);
}

#[test]
fn host_struct_members_are_fields_only() {
    // methods and initializers are rejected: the shape is the whole
    // surface, the host constructs the record
    let (_, diags) = parse("host struct L { fn f(self) -> i32; }", Mode::Decl);
    assert!(
        diags.iter().any(|d| d.msg.contains("fields only")),
        "a method must be diagnosed: {diags:?}"
    );
    let (_, diags) = parse("host struct L { x: i32 = 0, }", Mode::Decl);
    assert!(
        diags.iter().any(|d| d.msg.contains("no initializers")),
        "an initializer must be diagnosed: {diags:?}"
    );
}

#[test]
fn decl_mode_struct_fields_carry_no_initializers() {
    // the mode gates the body: USER struct fields parse initializer
    // slots (the `x: i32 = 0` shape), so a declaration file — which
    // computes nothing — diagnoses the initializer; the parse stays in
    // sync (the node carries the field, the panel carries the diag)
    let (doc, diags) = parse(
        "pub struct Pair {\n    fst: i32 = 0;\n    snd: i32;\n}",
        Mode::Decl,
    );
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("no initializers") && d.msg.contains("computes nothing")),
        "a Decl-mode initializer must diagnose: {diags:?}"
    );
    // the parse stays in sync: both fields ride the struct
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Struct(h) = items[0] else {
        panic!("expected the struct, got {:?}", items[0]);
    };
    assert_eq!(h.get(ast).fields.len(), 2);

    // the same initializer is FINE in an implementation file
    let (_, diags) = parse(
        "pub struct Pair {\n    fst: i32 = 0;\n    snd: i32;\n}",
        Mode::Impl,
    );
    assert!(
        diags.is_empty(),
        "an Impl-mode struct initializer is ordinary: {diags:?}"
    );
}

#[test]
fn the_modifier_chain_carries_the_linkage() {
    // the node accessors derive OFF the chain: `linkage()`/`ambient()`
    // answer the spelled crossing row; `vis()` stays the SPELLED view —
    // the vis LAW (linkage Builtin/Host ⇒ `Vis::Pub`) is the
    // consumer views' one accessor branch, never a second node shape
    let (doc, diags) = parse(
        "prelude builtin class A { }\npub builtin class B { }\nhost struct C { x: i32; }\nclass D { }\npub class E { }\n",
        Mode::Decl,
    );
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    let row = |i: usize| -> (Linkage, bool, Vis) {
        let h = items[i].any();
        if let Some(c) = h.downcast::<rut_ast::ClassNode>() {
            let c = c.get(ast);
            return (c.linkage(), c.ambient(), c.vis());
        }
        if let Some(s) = h.downcast::<rut_ast::StructNode>() {
            let s = s.get(ast);
            return (s.linkage(), s.ambient(), s.vis());
        }
        panic!("expected a type decl at {i}, got {:?}", items[i]);
    };
    assert_eq!(
        row(0),
        (Linkage::Builtin { ambient: true }, true, Vis::Self_),
        "`prelude builtin class`: ambient builtin, spelled vis"
    );
    assert_eq!(
        row(1),
        (Linkage::Builtin { ambient: false }, false, Vis::Pub),
        "`pub builtin class`: the import-gated row, spelled pub"
    );
    assert_eq!(
        row(2),
        (Linkage::Host, false, Vis::Self_),
        "`host struct`: the host row, spelled vis"
    );
    assert_eq!(
        row(3),
        (Linkage::Plain, false, Vis::Self_),
        "a plain class: Plain linkage, the module-private default"
    );
    assert_eq!(row(4), (Linkage::Plain, false, Vis::Pub));
}

#[test]
fn host_fn_generics_are_rejected() {
    // host fn signatures are concrete — a generic parameter
    // has no shape the boundary could check
    let (_, diags) = parse(
        "pub host fn downcast<T>(o: opaque) -> Option<T>;",
        Mode::Decl,
    );
    assert!(
        diags.iter().any(|d| d.msg.contains("concrete")),
        "generic host fn must be diagnosed: {diags:?}"
    );
}

// ---- the host future lane (phase 4): `pub host async fn` ----

const ASYNC_HOST_FN: &str = "\
pub host async fn fetch(u: str) -> bytes;
pub host fn tick() -> i32;
";

#[test]
fn host_async_fn_parses() {
    let (doc, diags) = parse(ASYNC_HOST_FN, Mode::Decl);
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
fn host_async_fn_generics_are_rejected_with_the_same_words() {
    // the async lane crosses concretely like its sync twin — the
    // generic refusal is the same diagnostic
    let (_, diags) = parse("pub host async fn fetch<T>(u: T) -> T;", Mode::Decl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("concrete") && d.msg.contains("generic parameters")),
        "generic async host fn must be diagnosed: {diags:?}"
    );
}

#[test]
fn host_async_fn_is_decl_only() {
    // Mode-Impl misuse lands in the same diagnostic family as every
    // other decl keyword
    let (_, diags) = parse("pub host async fn fetch(u: str) -> bytes;", Mode::Impl);
    assert!(
        diags.iter().any(|d| d.msg.contains("belong in a `.d.rut`")),
        "impl mode must reject `host async fn`: {diags:?}"
    );
}

#[test]
fn host_async_fn_terminates_on_malformed() {
    for src in [
        "pub host async",
        "pub host async fetch(u: str) -> bytes;",
        "pub host async fn",
        "pub host async fn f(",
    ] {
        let (_, diags) = parse(src, Mode::Decl);
        let _ = diags.len(); // termination is the contract
    }
}

#[test]
fn builtin_impl_spelling_is_dead() {
    // the one-surface law: every engine-implemented member declares on
    // its type's OWN body — `builtin impl <prim> { .. }` is no
    // grammar. The `builtin` frame refuses at the kind word
    let (_, diags) = parse(
        "prelude builtin impl i32 {\n\
         \x20   fn wrapping_add(self, y: i32) -> i32;\n\
         }",
        Mode::Decl,
    );
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("`builtin` spells its kind")),
        "a `builtin impl` spelling must diagnose: {diags:?}"
    );
    // an implementation file refuses the whole surface family first
    // (the mode gate fires before the kind word)
    let (_, diags) = parse(
        "prelude builtin impl i32 { fn abs(self) -> i32; }",
        Mode::Impl,
    );
    assert!(
        diags.iter().any(|d| d.msg.contains("belong in a `.d.rut`")),
        "builtin impl in a .rut must be diagnosed: {diags:?}"
    );
}

const BUILTIN_PRIMITIVE: &str = "\
prelude builtin primitive opaque {
    fn new<T>(v: T) -> Self;
    fn downcast<T>(o: Self) -> ?T;
}
";

#[test]
fn builtin_primitive_int_parses() {
    // the numerics re-spell: the integer widths declare their numeric
    // methods on their OWN primitive bodies — `i32` parses as a plain
    // ident (primitive names are contextual), bodiless `self`
    // receivers, tuple returns allowed (`checked_*`)
    let src = "prelude builtin primitive i32 {\n\
               \x20   fn wrapping_add(self, y: i32) -> i32;\n\
               \x20   fn wrapping_shl(self, n: i32) -> i32;\n\
               \x20   fn checked_add(self, y: i32) -> (i32, bool);\n\
               }";
    let (doc, diags) = parse(src, Mode::Decl);
    let ast = doc.ast();
    assert!(
        diags.is_empty(),
        "builtin primitive i32 must parse cleanly: {diags:?}"
    );
    let items = ast.root().items(ast).to_vec();
    let ItemRef::Primitive(h) = items[0] else {
        panic!("expected a Primitive item, got {:?}", items[0]);
    };
    let d = h.get(ast);
    assert_eq!(ast.name(d.name.ident), "i32");
    assert_eq!(d.members.len(), 3);
    assert!(
        d.ambient(),
        "`prelude builtin` is the ambient spelling: {:?}",
        d.ambient()
    );
}

#[test]
fn builtin_primitive_parses() {
    // builtin-surface phase 1: the boot primitives' surface statement —
    // `builtin primitive <name> { .. }`, never a class. BOTH statics on
    // the erasure primitive live on it.
    let (doc, diags) = parse(BUILTIN_PRIMITIVE, Mode::Decl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 1);
    let ItemRef::Primitive(h) = items[0] else {
        panic!("expected a Primitive item, got {:?}", items[0]);
    };
    let d = h.get(ast);
    assert_eq!(ast.name(d.name.ident), "opaque");
    assert_eq!(
        d.members.len(),
        2,
        "`new` and `downcast` are both on the primitive"
    );
}

#[test]
fn builtin_primitive_takes_no_generics() {
    let (_, diags) = parse(
        "prelude builtin primitive str<T> { fn len(self) -> i32; }",
        Mode::Decl,
    );
    assert!(
        diags.iter().any(|d| d.msg.contains("no type arguments")),
        "a primitive takes no type arguments: {diags:?}"
    );
}

#[test]
fn the_two_builtin_spellings_parse_clean() {
    // TWO strict spellings: `prelude builtin` binds ambient, `pub
    // builtin` is the import-gated form. Both parse cleanly and both
    // keep the full builtin grammar (fn / class / impl / primitive).
    let (doc, diags) = parse("prelude builtin fn own<T>(x: T) -> T;", Mode::Decl);
    let ast = doc.ast();
    assert!(
        diags.is_empty(),
        "`prelude builtin fn` must parse clean: {diags:?}"
    );
    let items = ast.root().items(ast);
    let ItemRef::Fn(h) = items[0] else {
        panic!("expected a Fn item, got {:?}", items[0]);
    };
    assert!(
        matches!(h.get(ast).linkage(), Linkage::Builtin { ambient: true }),
        "`prelude builtin` is the ambient spelling: {:?}",
        h.get(ast).linkage()
    );

    let (doc, diags) = parse("pub builtin fn own<T>(x: T) -> T;", Mode::Decl);
    let ast = doc.ast();
    assert!(
        diags.is_empty(),
        "`pub builtin fn` must parse clean: {diags:?}"
    );
    let items = ast.root().items(ast);
    let ItemRef::Fn(h) = items[0] else {
        panic!("expected a Fn item, got {:?}", items[0]);
    };
    assert!(
        matches!(h.get(ast).linkage(), Linkage::Builtin { ambient: false }),
        "`pub builtin` is the import-gated spelling: {:?}",
        h.get(ast).linkage()
    );

    // the kind words compose with both spellings (`trait` is no kind
    // word — it is an ordinary identifier now)
    for src in [
        "pub builtin class opaque { fn new<T>(v: T) -> Self; }",
        "prelude builtin primitive opaque { fn downcast<T>(o: Self) -> ?T; }",
    ] {
        let (_, diags) = parse(src, Mode::Decl);
        assert!(diags.is_empty(), "`{src}` must parse clean: {diags:?}");
    }
    // `impl` is no kind word — the spelling diagnoses like a bare one
    let (_, diags) = parse("pub builtin impl i32 { fn abs(self) -> i32; }", Mode::Decl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("`builtin` spells its kind")),
        "the dead `builtin impl` spelling draws the kind error: {diags:?}"
    );
    let (_, diags) = parse("pub builtin trait Mark { }", Mode::Decl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("`builtin` spells its kind")),
        "the stray kind word draws the kind error: {diags:?}"
    );
}

#[test]
fn bare_builtin_is_an_ordinary_item_error() {
    // the bare keyword's recovery arm is gone: the word hits the
    // ordinary item error — only `prelude builtin` and `pub builtin`
    // spell the surface
    let (_, diags) = parse(
        "builtin fn assert(cond: bool, msg: str) -> nil;",
        Mode::Decl,
    );
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected a declaration, found `builtin`")),
        "bare `builtin` draws the ordinary item error: {diags:?}"
    );
}

#[test]
fn prelude_is_contextual() {
    // `prelude` is a legal identifier everywhere except directly
    // before `builtin`
    let (_, diags) = parse(
        "fn f() -> i32 { let prelude = 3; return prelude; }",
        Mode::Impl,
    );
    assert!(
        diags.is_empty(),
        "`prelude` must stay a legal identifier: {diags:?}"
    );
    // ...and `prelude fn` is NOT a declaration form
    let (_, diags) = parse("prelude fn f() -> i32 { return 0; }", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected a declaration, found `prelude`")),
        "`prelude` must diagnose when not before `builtin`: {diags:?}"
    );
}

#[test]
fn removed_forms_are_rejected() {
    // `host primitive` — the removed member-surface grammar
    let (_, diags) = parse(
        "pub host primitive string { fn len(self) -> i32; }",
        Mode::Decl,
    );
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected `fn` or `struct` after `host`")),
        "`host primitive` must be diagnosed: {diags:?}"
    );
    // `host class` — the same ordinary error as `host primitive`: the
    // after-`host` slot wants `fn` or `struct`
    let (_, diags) = parse(
        "pub host class Canvas { fn flush(self) -> nil; }",
        Mode::Decl,
    );
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected `fn` or `struct` after `host`")),
        "`host class` must be diagnosed: {diags:?}"
    );
    // `extern` left the reserved table with its refusal arm: the word
    // is an ordinary identifier, so `pub extern fn` draws the ordinary
    // `pub` error
    let (_, diags) = parse("pub extern fn string_encode(s: str) -> bytes;", Mode::Decl);
    assert!(
        diags.iter().any(|d| d
            .msg
            .contains("`pub` must precede a declaration, found `extern`")),
        "`pub extern` draws the ordinary pub error: {diags:?}"
    );
}

#[test]
fn host_fn_is_decl_only() {
    // `host`/`builtin` belong to `.d.rut`
    let (_, diags) = parse("host fn string_len(s: str) -> i32;", Mode::Impl);
    assert!(
        diags.iter().any(|d| d.msg.contains("belong in a `.d.rut`")),
        "impl mode must reject the surface keyword: {diags:?}"
    );
    let (_, diags) = parse("prelude builtin fn own<T>(x: T) -> T;", Mode::Impl);
    assert!(
        diags.iter().any(|d| d.msg.contains("belong in a `.d.rut`")),
        "impl mode must reject the surface keyword: {diags:?}"
    );
}

#[test]
fn host_fn_terminates_on_malformed() {
    for src in [
        "host fn x(",
        "host fn",
        "host class {",
        "host struct L {",
        "host struct L { x",
        "prelude builtin Option<T> {",
        "prelude builtin fn f(",
        "prelude builtin trait I {",
        "builtin fn f(",
        "builtin class C {",
        "extern fn f();",
    ] {
        let (_, diags) = parse(src, Mode::Decl);
        let _ = diags.len(); // termination is the contract
    }
}

/// `std/**/*.d.rut` is surface-conformance: the toolchain's declaration
/// files parse clean in Decl mode, like the corpus does for examples.
#[test]
fn std_surface_parses_clean() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../rut");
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
        let mode = if f.to_string_lossy().ends_with(".d.rut") {
            Mode::Decl
        } else {
            Mode::Impl
        };
        let (_, diags) = parse(&src, mode);
        if !diags.is_empty() {
            failures.push(format!("{}: first = {}", f.display(), diags[0].msg));
        }
    }
    assert!(files
        .iter()
        .any(|f| f.to_string_lossy().ends_with("core.d.rut")));
    assert!(
        failures.is_empty(),
        "std surface regressions:\n{}",
        failures.join("\n")
    );
}

#[test]
fn inline_mod_blocks_refuse_in_both_modes() {
    // wire 13 — ONE mod grammar, both modes: the inline
    // `pub? mod NAME { .. }` block form is GONE from the grammar. A
    // stray block is the ordinary ``expected `;` `` error — declaration
    // file or implementation file alike, the same refusal parity.
    let src = "\
pub mod net {
    pub host fn connect(url: str) -> opaque;
}
mod solo {
    pub host fn ping() -> bool;
}
pub host fn legacy() -> bool;
";
    for mode in [Mode::Decl, Mode::Impl] {
        let (_, diags) = parse(src, mode);
        assert!(
            diags
                .iter()
                .any(|d| d.msg.contains("expected `;`, found `{`")),
            "{mode:?} files refuse the block form with the ordinary error: {diags:?}"
        );
    }

    // the file-form edge is the one spelling, both modes
    let (doc, diags) = parse("mod gone;\npub mod net;\n", Mode::Decl);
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

#[test]
fn bodiless_signatures_parse_clean_in_decl_files() {
    // the declaration entry's fn spellings: a free fn signature and a
    // class's bodiless method signatures are DECLARATIONS (no bodies) —
    // they parse clean in Decl mode; the same shapes in an
    // implementation file keep today's diagnostics.
    let src = "\
pub class Flow<E> {
    drive: fn(fn(E) -> bool) -> nil;

    pub fn new(f: fn(fn(E) -> bool) -> nil) -> Self;
    pub fn map<R>(f: fn(E) -> R) -> Flow<R>;
}

pub fn freeze(v: Flow<u8>) -> bytes;

pub async fn tick() -> bool;

pub struct Pair {
    fst: i32;
    snd: i32;
}
";
    let (doc, diags) = parse(src, Mode::Decl);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 4, "{items:?}");
    // a struct stays fields-only (methods are classes' impl surface)
    let ItemRef::Struct(sh) = items[3] else {
        panic!("expected the struct, got {:?}", items[3]);
    };
    assert!(sh.get(ast).methods.is_empty());
    let ItemRef::Class(ch) = items[0] else {
        panic!("expected the class, got {:?}", items[0]);
    };
    assert_eq!(
        ch.get(ast).methods.len(),
        2,
        "the bodiless members ride the class"
    );
    let ItemRef::Fn(fh) = items[1] else {
        panic!("expected the free fn, got {:?}", items[1]);
    };
    let f = fh.get(ast);
    assert_eq!(ast.name(f.name.ident), "freeze");
    assert_eq!(f.generics.len(), 0);
    // the bodiless spelling carries NO body (`Option::None`) — the
    // mode gated it, no machine lowers it
    assert!(
        f.body.is_none(),
        "the Decl-mode signature is bodiless: {:?}",
        f.body
    );
    assert!(f.closed, "the `;` closed the signature");

    // implementation files keep the laws
    let (_, diags) = parse("pub fn f(x: i32) -> i32;", Mode::Impl);
    assert!(!diags.is_empty(), "a bodiless fn refuses in .rut");
    let (_, diags) = parse("class C {\n    pub fn m(self) -> C;\n}", Mode::Impl);
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("methods live in `impl` blocks")),
        "class members keep the impl-blocks law in .rut: {diags:?}"
    );
}
