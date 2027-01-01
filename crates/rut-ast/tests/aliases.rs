//! Type aliases, union bounds, and inline `requires`: parse
//! shapes, the stray-`where` ordinary ladder, misplaced bounds
//! rejected, dumper output, and generic refusal of `public(..)` at an item head.

mod common;

use common::parse;

use rut_ast::{AstPrinter, ItemRef, MethodRef, TyRef, Vis};

#[test]
fn alias_parses_transparent_shape() {
    let src = "type Meters = int64;\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Alias(h) = items[0] else {
        panic!("expected an alias");
    };
    let d = h.get(ast);
    assert_eq!(d.vis(), Vis::Self_);
    assert_eq!(doc.text(d.name.span), "Meters");
    let TyRef::Path(t) = d.target else {
        panic!("expected a path target");
    };
    assert_eq!(doc.text(t.get(ast).segs[0].name.span), "int64");
}

#[test]
fn union_alias_parses_ty_union() {
    let src = "type Num = int32 | string;\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Alias(h) = items[0] else {
        panic!("expected an alias");
    };
    let TyRef::Union(u) = h.get(ast).target else {
        panic!("expected a union target");
    };
    let elems = &u.get(ast).elems;
    assert_eq!(elems.len(), 2);
    let names: Vec<&str> = elems
        .iter()
        .map(|&e| match e {
            TyRef::Path(ph) => doc.text(ph.get(ast).segs[0].name.span),
            _ => panic!("expected path members"),
        })
        .collect();
    assert_eq!(names, vec!["int32", "string"]);
}

#[test]
fn alias_target_kinds_parse() {
    // a nullable target, a generic target, a chain — all single targets
    let src = "\
type Box = Vec;
type Row = [?int32];
";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2);
    for it in items {
        assert!(matches!(it, ItemRef::Alias(_)));
    }
}

#[test]
fn inline_requires_on_fn_parses() {
    // one bound, single member
    let src = "interface Show { function show(self) -> string; }\nfunction tagged<T requires Show>(x: T) -> string { return \"\"; }\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Fn(fh) = items[1] else {
        panic!("expected a fn");
    };
    let f = fh.get(ast);
    assert_eq!(f.bounds.len(), 1);
    assert_eq!(doc.text(f.bounds[0].0.span), "T");
    let TyRef::Path(t) = f.bounds[0].1 else {
        panic!("expected a path bound");
    };
    assert_eq!(doc.text(t.get(ast).segs[0].name.span), "Show");
}

#[test]
fn inline_union_bound_and_multiple_params_parse() {
    // a union bound spanning two members, plus an unbounded generic
    let src = "function f<A, T requires int32 | string, B>(x: T) -> int32 { return 0; }\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Fn(fh) = items[0] else {
        panic!("expected a fn");
    };
    let f = fh.get(ast);
    assert_eq!(
        f.generics.len(),
        3,
        "A, T, B all collected: {:?}",
        f.generics
    );
    assert_eq!(f.bounds.len(), 1);
    let TyRef::Union(u) = f.bounds[0].1 else {
        panic!("expected a union bound");
    };
    assert_eq!(u.get(ast).elems.len(), 2);
}

#[test]
fn inline_requires_on_method_parses() {
    let src = "\
interface Enc { function enc(self) -> bytes; }
struct Widget {
    function wrap<T requires Enc>(self, x: T) -> bytes { return x.enc(); }
}
";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Struct(ch) = items[1] else {
        panic!("expected a struct");
    };
    let MethodRef::Method(mh) = ch.get(ast).methods[0] else {
        panic!("expected a method");
    };
    let md = mh.get(ast);
    assert_eq!(md.bounds.len(), 1);
    assert_eq!(doc.text(md.bounds[0].0.span), "T");
}

#[test]
fn stray_where_is_the_ordinary_error_ladder() {
    // `where` is an ordinary identifier — no tailored skip arm; a
    // stray clause in signature position hits the ordinary expected-X
    // errors and the parse resyncs (termination is the contract)
    let src = "interface D { function d(self) -> uint64; }\nfunction load<T>(v: string) -> T where T requires D { panic(\"x\"); }\n";
    let (_, diags) = parse(src);
    assert!(
        !diags.is_empty() && !diags.iter().any(|d| d.message.contains("where clause")),
        "stray where fails through the ordinary ladder: {diags:?}"
    );
    // bodiless position too
    let src2 = "interface D { function d(self) -> uint64; }\ninterface Tr { function m<T>(self) -> int32 where T requires D; }\n";
    let (_, diags2) = parse(src2);
    assert!(
        !diags2.is_empty(),
        "stray where on a method fails: {diags2:?}"
    );
}

#[test]
fn misplaced_bounds_are_rejected() {
    // struct generics take `requires` (the admission
    // bounds); interface / builtin-struct generics reject them
    let src = "interface Tr<T requires D> { }";
    let full = format!("interface D {{ function d(self) -> uint64; }}\n{src}\n");
    let (_, diags) = parse(&full);
    assert!(
        diags.iter().any(|d| d
            .message
            .contains("`interface` generic parameters take no `requires` bounds")),
        "interface bounds stay rejected: {diags:?}"
    );
    // a bounded struct is legal — `requires` rides the struct head
    let (_, diags) =
        parse("interface D { function d(self) -> uint64; }\nstruct Bt<T requires D> { }\n");
    assert!(diags.is_empty(), "a bounded struct is legal: {diags:?}");

    // the old `prelude builtin struct` spelling is now the ordinary
    // unknown-declaration error
    let (_, diags) = parse("prelude builtin struct Bt<T requires D> { }");
    assert!(
        diags.iter().any(|d| d
            .message
            .contains("expected a declaration, found `prelude`")),
        "the prelude spelling draws the ordinary error: {diags:?}"
    );
}

#[test]
fn struct_requires_parses_into_the_struct_frame() {
    // the bounded-gparam grammar extends to structs —
    // bounds land on the struct frame, the body still parses
    let src = "\
interface D { function d(self) -> uint64; }
struct Box<K requires D, V> {
    k: K;
    v: V;
}
";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Struct(ch) = items[1] else {
        panic!("expected a struct");
    };
    let c = ch.get(ast);
    assert_eq!(c.generics.len(), 2, "K, V both collected: {:?}", c.generics);
    assert_eq!(c.requires.len(), 1);
    assert_eq!(doc.text(c.requires[0].0.span), "K");
    let TyRef::Path(t) = c.requires[0].1 else {
        panic!("expected a path bound");
    };
    assert_eq!(doc.text(t.get(ast).segs[0].name.span), "D");
}

#[test]
fn struct_union_bound_and_unbounded_params_parse() {
    // a union bound on one param, an unbounded param after it — the
    // list continues through the absorbed bounds like the fn grammar
    let src = "struct C<A, T requires int32 | string, B> { v: T; }\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Struct(ch) = items[0] else {
        panic!("expected a struct");
    };
    let c = ch.get(ast);
    assert_eq!(
        c.generics.len(),
        3,
        "A, T, B all collected: {:?}",
        c.generics
    );
    assert_eq!(c.requires.len(), 1);
    let TyRef::Union(u) = c.requires[0].1 else {
        panic!("expected a union bound");
    };
    assert_eq!(u.get(ast).elems.len(), 2);
}

#[test]
fn dumper_renders_struct_requires() {
    let src =
        "interface D { function d(self) -> uint64; }\nstruct Box<K requires D, V> { k: K; v: V; }\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let text = AstPrinter::text_of(&doc);
    assert!(text.contains("Struct"), "struct node in the dump: {text}");
    assert!(
        text.contains("bounds:"),
        "requires field in the dump: {text}"
    );
}

#[test]
fn dumper_renders_alias_bounds_and_union() {
    let src = "export type Meters = int64;\ntype Num = int32 | string;\nfunction f<T requires int32 | string>(x: T) -> int32 { return 0; }\n";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let text = AstPrinter::text_of(&doc);
    assert!(
        text.contains("Alias Meters"),
        "alias node in the dump: {text}"
    );
    assert!(text.contains("TyUnion"), "union node in the dump: {text}");
    assert!(text.contains("bounds:"), "bounds field in the dump: {text}");
    let json = AstPrinter::json_of(&doc);
    assert!(json.contains("\"Alias\""), "alias kind on the wire: {json}");
}

#[test]
fn pub_scopes_parse_on_type_alias() {
    let src = "\
export type A = int64;
export(pkg) type C = int64;
type P = int64;
";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let expect = |i: usize| match items[i] {
        ItemRef::Alias(h) => h.get(ast).vis(),
        k => panic!("expected an alias, got {k:?}"),
    };
    assert_eq!(expect(0), Vis::Pub);
    assert_eq!(expect(1), Vis::Pkg);
    assert_eq!(expect(2), Vis::Self_);
}

#[test]
fn public_mod_at_item_head_is_the_generic_public_refusal() {
    // A scoped `public(..)` at an item head gets no scope-error bypass:
    // it is refused as a member modifier once per spelling, fenced as
    // an Error item, and the following alias parses at its default.
    let src = "public(mod) type B = int64;\npublic(self) type D = int64;\n";
    let (doc, diags) = parse(src);
    assert_eq!(
        diags.len(),
        2,
        "one generic refusal per spelling: {diags:?}"
    );
    assert!(
        diags.iter().all(|d| {
            d.message
            == "`public` marks a struct member — a top-level declaration is exported with `export`"
        }),
        "each diag is the generic public refusal: {diags:?}"
    );
    let ast = doc.ast();
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 4, "error fence + alias per line: {items:?}");
    for (i, name) in [(1usize, "B"), (3usize, "D")] {
        let ItemRef::Alias(h) = items[i] else {
            panic!("expected alias {name}, got {:?}", items[i]);
        };
        assert_eq!(doc.text(h.get(ast).name.span), name);
        assert_eq!(
            h.get(ast).vis(),
            Vis::Self_,
            "the default survives recovery"
        );
    }
    assert!(matches!(items[0], ItemRef::Error(_)));
    assert!(matches!(items[2], ItemRef::Error(_)));
}

#[test]
fn type_alias_parses_clean() {
    // `type` has no body — the alias is legal in every file
    let (_, diags) = parse("type Handle = int64;\n");
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
}

#[test]
fn where_is_no_longer_reserved() {
    // `where` left the reserved table — it is an ordinary
    // identifier again
    assert!(!rut_ast::parser::is_reserved_kw("where"));
}
