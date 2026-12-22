//! Corpus conformance — the runnable example projects
//! (`examples/**`), the playground classics (`demo/src/examples/`),
//! the stdlib (`rut/**`), and the bench workloads: every `*.rut` in
//! the repo parses with zero diags — one grammar, every file.
//! Together they are the parser's conformance suite.
//!
//! The file also carries the grammar-law pins that rode the v1
//! corpus.rs (restored from port-pending at phase 4, names and laws
//! intact, re-expressed over the slot enums). Two laws from the
//! deferred file already live elsewhere and are not duplicated here:
//! the depth budget pins in `deep.rs`, and the dump-through-format
//! round-trip in `rut-fmt`'s corpus test — the fmt lane owns it, since
//! rut-ast cannot dev-depend on rut-fmt without a cycle.

mod common;

use common::{first_fn_body, parse};

use rut_ast::{FieldRef, ItemRef, MethodRef, ParamRef, StmtRef, TyRef, Vis};

fn corpus() -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let roots = [
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../demo/src/examples"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../rut"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../benches/workloads"),
    ];
    let mut stack = roots.to_vec();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().map(|x| x == "rut").unwrap_or(false) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

#[test]
fn corpus_parses_clean() {
    let files = corpus();
    assert!(!files.is_empty(), "the corpus roots must exist");
    let mut failures = Vec::new();
    for f in &files {
        let Ok(src) = std::fs::read_to_string(f) else {
            continue;
        };
        let (doc, diags) = common::parse(&src);
        let ast = doc.ast();
        if !diags.is_empty() {
            let first = &diags[0];
            failures.push(format!("{}:{}: {}", f.display(), first.span.lo, first.msg));
            continue;
        }
        // the tree itself must be sound: every item slot resolves
        let _ = ast.root().items(ast).len();
    }
    assert!(
        failures.is_empty(),
        "{} of {} corpus files failed:\n{}",
        failures.len(),
        files.len(),
        failures.join("\n")
    );
}

#[test]
fn enum_member_values_are_gone() {
    // `= int` after a member no longer parses: one "expected `,` or `}`"
    // diag pointing at the `=`, no cascade, and the enum still collects
    // its members — the stray run skips to `,` or the closing `}` (a
    // broken member region may leave an Error slot beside the survivors;
    // the count here is the LIVE members)
    for (src, want_members) in [("enum T { a = 1 }", 1), ("enum E { A = 1, B }", 2)] {
        let (doc, diags) = parse(src);
        let ast = doc.ast();
        assert_eq!(diags.len(), 1, "one diag, no cascade: {src} -> {diags:?}");
        assert!(
            diags[0].msg.contains("expected `,` or `}`, found `=`"),
            "want the member-value diag, got: {diags:?}"
        );
        let items = ast.root().items(ast);
        let Some(ItemRef::Enum(h)) = items.iter().find(|i| matches!(i, ItemRef::Enum(_))) else {
            panic!("enum item still parses: {diags:?}")
        };
        let members = &h.get(ast).members;
        let live = members.iter().filter(|m| !m.is_error()).count();
        assert_eq!(live, want_members, "{src}: members: {members:?}");
    }
}

#[test]
fn the_reserved_trio_are_ordinary_identifiers() {
    // the lexer's hard-ban trio (`private`/`void`/`in`) retired: the
    // words are plain identifiers now — they lex and parse clean,
    // like the retired 13 before them
    for (label, src) in [
        (
            "binding",
            "fn f() -> nil { let private = 1; let void = private; let x = void; }",
        ),
        ("fn name", "fn in() -> nil { }"),
        ("struct name", "struct void { pub n: i32 }"),
        (
            "method call",
            "fn f() -> nil { let m = 1; let k = m.private(m); }",
        ),
        (
            "decl param",
            "pub host fn del(private: opaque, in: bytes) -> any;",
        ),
    ] {
        let (_, diags) = parse(src);
        assert!(
            diags.is_empty(),
            "{label}: reserved-trio word drew a diag: {diags:?}"
        );
    }
}

#[test]
fn interface_is_reserved_and_trait_is_not() {
    // `interface` moved from the lexer's hard-ban list to the parser's
    // reserved table (it gates record-literal/lambda reads of the
    // word); `trait` is an ordinary identifier again — it lexes and
    // parses clean everywhere
    assert!(rut_ast::parser::is_reserved_kw("interface"));
    let src = "fn f() -> nil { let trait = 1; let y = trait; }";
    let (_, diags) = parse(src);
    assert!(
        diags.is_empty(),
        "`trait` must lex and parse as an identifier: {diags:?}"
    );
    // ...and `interface` no longer hard-errors at lex — the word flows
    // through the parser like any identifier token
    let src = "fn f() -> nil { let x = interface; }";
    let (_, diags) = parse(src);
    assert!(
        !diags.iter().any(|d| d.msg.contains("reserved word")),
        "`interface` must not be a lexer hard-ban anymore: {diags:?}"
    );
}

#[test]
fn where_is_an_ordinary_identifier() {
    // `where` left even the removal lane: the word is an ordinary
    // identifier — it names bindings, params, and fns clean; a stray
    // `where` in a signature position hits the ordinary error ladder
    // (no tailored skip arm anymore)
    assert!(!rut_ast::parser::is_reserved_kw("where"));
    let src = "fn f() -> nil { let where = 1; let y = where; }";
    let (_, diags) = parse(src);
    assert!(
        diags.is_empty(),
        "`where` must parse as an ident: {diags:?}"
    );
    let src = "fn where(where: i32) -> i32 { return where; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "`where` names a fn + param: {diags:?}");
}

#[test]
fn extern_is_an_ordinary_identifier() {
    // `extern` left the reserved table with its refusal arm: the word
    // is a plain identifier now
    assert!(!rut_ast::parser::is_reserved_kw("extern"));
    let src = "fn f() -> nil { let extern = 1; let y = extern; }";
    let (_, diags) = parse(src);
    assert!(
        diags.is_empty(),
        "`extern` must lex and parse as an identifier: {diags:?}"
    );
}

#[test]
fn retired_reservations_are_ordinary_identifiers() {
    // the 13 absence-phrased reservations retired: the words are plain
    // identifiers now — they parse clean, and the old
    // hard lex errors (`switch`, `match`, `null`, `var`, `delete`,
    // `any`, …) are gone. `let x = null;` degrades to an
    // unresolved-name error at RESOLUTION, not a lex/parse diag.
    for (label, src) in [
        ("binding", "fn f() -> nil { let null = 5; let var = null; }"),
        ("fn name", "fn match() -> nil { }"),
        ("struct name", "struct var { pub n: i32 }"),
        (
            "method call",
            "fn f() -> nil { let m = 1; let k = m.delete(m); }",
        ),
        (
            "with ident",
            "fn f() -> nil { let with = 1; let with2 = with; }",
        ),
        (
            "decl param + answer",
            "pub host fn del(m: opaque, k: bytes) -> any;",
        ),
    ] {
        let (_, diags) = parse(src);
        assert!(
            diags.is_empty(),
            "{label}: retired reservation drew a diag: {diags:?}"
        );
    }
}

#[test]
fn const_is_a_reserved_head_not_an_identifier() {
    // `mut`'s seat in the table went to `const`: a binding head now, so
    // a BINDING may not be NAMED `const` — `let const = ..` and a
    // const-named destructure member eat the generic parse error (the
    // retired reservations stay identifiers; see the test above). In
    // EXPRESSION position `const` degrades to an unresolved-name error
    // at resolution, like `null` — not a parse diag.
    for (label, src) in [
        ("let const binding", "fn f() -> nil { let const = 1; }"),
        (
            "const destructure member",
            "fn f() -> nil { let (const, b) = (1, 2); }",
        ),
        (
            "const loop var",
            "fn f(xs: Vec<i32>) -> nil { for (let const of xs) { } }",
        ),
    ] {
        let (_, diags) = parse(src);
        assert!(!diags.is_empty(), "{label}: must refuse: {diags:?}");
    }
    // the keyword itself parses as the head, in every shape
    for src in [
        "fn f() -> nil { const x = 1; }",
        "fn f() -> nil { const (a, b) = (1, 2); }",
        "fn f() -> nil { const x: i32 = 1; }",
        "fn f(xs: Vec<i32>) -> nil { for (const t of xs) { } }",
    ] {
        let (_, diags) = parse(src);
        assert!(diags.is_empty(), "`{src}` must parse clean: {diags:?}");
    }
}

#[test]
fn fstring_holes_allow_string_arguments() {
    // corpus-driven (closures-generics.rut L32): hole termination is
    // brace-based, so string literals lex fine inside holes — the
    // "bind it first" stays a style note, not a lex error
    let src =
        "fn f() -> nil { let name = Option.some(\"x\"); print(f\"n={name.unwrap_or(\"?\")}\"); }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn tuples_parse_and_destructure() {
    // tuples are records with numeric fields
    let src = "fn f() -> nil { let x = (1, 2); let (a, b) = x; let n = x.0; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    // a one-element paren is still a grouping, not a tuple
    let src = "fn f() -> nil { let x = (1); }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn pointers_and_nil_parse() {
    // `?T` types, the `nil` literal
    let src = "fn f() -> nil { let p: ?i32 = 7; if (p != nil) { } }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    // anonymous closures: `fn (params) { .. }` — no arrow
    let src = "fn f() -> nil { let g = fn (a: i32) -> bool { return a > 0; }; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn nil_is_the_empty_type_and_value() {
    // v1.2: `unit` is gone; `nil` names the empty type and its value
    let src = "fn f() -> nil { let u: nil = nil; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn empty_parens_are_the_ordinary_error() {
    // v1.2 repealed `()` both ways — now through the ORDINARY ladder:
    // the value arm says "expected an expression", the type arm
    // "expected a type name" (the empty type/value is `nil`)
    let (_, diags) = parse("fn f() -> nil { let x = (); }");
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected an expression")),
        "`()` value diag is the ordinary error: {diags:?}"
    );
    let (_, diags) = parse("fn f() -> () { }");
    assert!(
        diags.iter().any(|d| d.msg.contains("expected a type name")),
        "`()` type diag is the ordinary error: {diags:?}"
    );
    let (_, diags) = parse("fn f() -> nil { let x: () = nil; }");
    assert!(
        diags.iter().any(|d| d.msg.contains("expected a type name")),
        "`()` annotation diag is the ordinary error: {diags:?}"
    );
}

#[test]
fn bracket_array_and_async_parse() {
    // `[T]` is the array type spelling
    let src = "fn f(xs: [i32]) -> i32 { return xs.len(); }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    // `async fn` — the async spelling
    let src = "async fn tick() -> nil { }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    // the fn type with an omitted return is `nil`
    let src = "fn run(f: fn(i32)) -> nil { f(1); }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn repeat_and_address_of_parse() {
    // `[v; n]` — a VALUE and a count; no type-in-expression form
    let src = "fn f() -> nil { let a: [i32] = [0; 8]; let b: [?i32] = [nil; 8]; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    // the count is a full expression
    let src = "fn f(n: i32) -> nil { let a: [f64] = [1.5; n * 2 + 1]; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    // bindings share — a `T` widens into `?T`, no `&` needed
    let src = "fn f() -> nil { let p: ?i32 = 7; let q: ?Point = Point { x: 1 }; let y: i32 = p; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    // binary `&` and `*` still parse
    let src = "fn f(a: i32, b: i32) -> i32 { return a & b; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    let src = "fn f(a: i32, b: i32) -> i32 { return a * b; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn nullable_types_parse() {
    // user ruling: `?` is the ONE nullable spelling — prefix,
    // binding the following type TERM. `[?T]` is `[T | nil]` (nullable
    // ELEMENT — TyArray(TyOpt)), while `?[T]` is `[T] | nil` (nullable
    // ARRAY — TyOpt(TyArray)); `??T` chains, `?[?T]` nests the other way.
    let src = "fn f(a: [?i32], b: ?[i32], c: ??i32, d: ?[?i32]) -> ?i32 { return a[0]; }";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Fn(fh) = *items
        .iter()
        .find(|i| matches!(i, ItemRef::Fn(_)))
        .expect("fn")
    else {
        unreachable!()
    };
    let d = fh.get(ast);
    let param_ty = |i: usize| -> Option<TyRef> {
        match d.params[i] {
            ParamRef::Param(h) => h.get(ast).ty,
            ref p => panic!("param {i}, got {p:?}"),
        }
    };
    // `[?i32]` — the array OUTSIDE, the nullable on the ELEMENT
    let TyRef::Array(t0) = param_ty(0).unwrap() else {
        panic!("`[?i32]` must be TyArray(TyOpt), got {:?}", param_ty(0));
    };
    assert!(
        matches!(t0.get(ast).elem, TyRef::Opt(_)),
        "the element carries the `?`"
    );
    // `?[i32]` — the nullable OUTSIDE, the array inside
    let TyRef::Opt(t1) = param_ty(1).unwrap() else {
        panic!("`?[i32]` must be TyOpt(TyArray), got {:?}", param_ty(1));
    };
    assert!(
        matches!(t1.get(ast).inner, TyRef::Array(_)),
        "the array is the payload"
    );
    // `??i32` chains — Opt(Opt(path))
    let TyRef::Opt(t2) = param_ty(2).unwrap() else {
        panic!("`??i32` must be TyOpt, got {:?}", param_ty(2));
    };
    assert!(
        matches!(t2.get(ast).inner, TyRef::Opt(_)),
        "the chain nests"
    );
    // `?[?i32]` — both at once: Opt(Array(Opt))
    let TyRef::Opt(t3) = param_ty(3).unwrap() else {
        panic!("`?[?i32]` must be TyOpt, got {:?}", param_ty(3));
    };
    let inner3 = t3.get(ast).inner;
    let TyRef::Array(t3in) = inner3 else {
        panic!("the payload is the array, got {inner3:?}");
    };
    assert!(
        matches!(t3in.get(ast).elem, TyRef::Opt(_)),
        "the element is nullable"
    );
    // the return keeps the same rule
    let Some(r) = d.ret else {
        panic!("`-> ?i32` must be TyOpt");
    };
    assert!(
        matches!(r, TyRef::Opt(_)),
        "`-> ?i32` must be TyOpt, got {r:?}"
    );
    // `?` composes with generics and fn types
    let src = "fn f(v: Vec<?Point>) -> fn(?i32) -> ?str { panic(\"\"); }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    // each union member carries its own `?` — prefix, before the member
    let src = "type U = ?i32 | ?str;";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn the_postfix_nullable_spelling_is_an_ordinary_error() {
    // the user ruling: `T?` / `[T]?` no longer parse — a trailing `?`
    // after a completed type hits the ordinary error ladder (no
    // tailored arm, no recovery): every spelling draws a diag and the
    // compile fails
    for src in [
        "fn f(p: i32?) -> nil { }",
        "fn f(p: [i32]?) -> nil { }",
        "fn f() -> [i32]? { return nil; }",
        "type U = i32? | str?;",
    ] {
        let (_, diags) = parse(src);
        assert!(
            !diags.is_empty() && !diags.iter().any(|d| d.msg.contains("removed")),
            "`{src}` must fail through the ordinary ladder: {diags:?}"
        );
    }
}

#[test]
fn the_postfix_question_expression_is_an_ordinary_error() {
    // the same ruling in expression position: `x?` parses `x`, then
    // the trailing `?` hits the enclosing frame — the ordinary ladder
    // (no tailored arm, no removal sermon)
    for src in [
        "fn f() -> nil { let x = 1?; }",
        "fn f() -> nil { let x = f()?; }",
        "fn f() -> nil { return x?; }",
    ] {
        let (_, diags) = parse(src);
        assert!(
            !diags.is_empty() && !diags.iter().any(|d| d.msg.contains("removed")),
            "`{src}` must fail through the ordinary ladder: {diags:?}"
        );
    }
}

#[test]
fn removed_pointer_spellings_are_ordinary_errors() {
    // `*T` in type position and `&x` / `*x` in expression position
    // fall to the ordinary prefix errors — no tailored removal diags
    let (_, diags) = parse("fn f(p: *i32) -> nil { }");
    assert!(
        diags.iter().any(|d| d.msg.contains("expected a type name")),
        "`*T` should hit the ordinary type error: {diags:?}"
    );
    let (_, diags) = parse("fn f() -> nil { let p: ?i32 = &7; }");
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected an expression")),
        "`&x` should hit the ordinary expression error: {diags:?}"
    );
    let (_, diags) = parse("fn f() -> nil { let p: ?i32 = 7; let y: i32 = *p; }");
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected an expression")),
        "`*x` should hit the ordinary expression error: {diags:?}"
    );
}

#[test]
fn the_array_name_is_gone_from_the_grammar() {
    // the `Array` name is removed — the type is `[T]`, construction is
    // `[v; n]`; `[]` stays the empty list literal
    let src = "fn f() -> nil { let a: [i32] = []; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
}

// ---- file modules: mod decls, use paths, vis forms ----

#[test]
fn mod_decls_parse_with_vis_variants() {
    // `pub? mod NAME;` — a declaration only; the body lives in the
    // sibling `NAME/mod.rut`
    let src = "\
mod layout;
pub mod widget;
pub(pkg) mod ui;
pub(super) mod internal;
";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert!(diags.is_empty(), "expected a clean parse: {diags:?}");
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 4, "one decl per line: {items:?}");
    let decl = |i: usize| match items[i] {
        ItemRef::ModDecl(h) => {
            let d = h.get(ast);
            (d.vis(), doc.text(d.name.span).to_string())
        }
        k => panic!("expected a mod decl at {i}, got {k:?}"),
    };
    assert_eq!(decl(0), (Vis::Self_, "layout".to_string()));
    assert_eq!(decl(1), (Vis::Pub, "widget".to_string()));
    assert_eq!(decl(2), (Vis::Pkg, "ui".to_string()));
    assert_eq!(decl(3), (Vis::Super, "internal".to_string()));
}

#[test]
fn use_paths_split_path_and_names() {
    // the leaf brace list / single name split off the mod path;
    // path[0] is always the package
    let (doc, diags) = parse("use pkg::A::B::{C, D};\n");
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let items = ast.root().items(ast);
    match items[0] {
        ItemRef::Use(h) => {
            let u = h.get(ast);
            let segs: Vec<&str> = u.path.iter().map(|s| doc.text(s.span)).collect();
            let nms: Vec<&str> = u.names.iter().map(|n| doc.text(n.span)).collect();
            assert_eq!(segs, vec!["pkg", "A", "B"], "the mod path");
            assert_eq!(nms, vec!["C", "D"], "the leaf names");
        }
        k => panic!("expected a use item, got {k:?}"),
    }
    // the single-name leaf: the LAST segment pops into names
    let (doc, diags) = parse("use pkg::A::B::C;\n");
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let items = ast.root().items(ast);
    match items[0] {
        ItemRef::Use(h) => {
            let u = h.get(ast);
            let segs: Vec<&str> = u.path.iter().map(|s| doc.text(s.span)).collect();
            assert_eq!(segs, vec!["pkg", "A", "B"]);
            assert_eq!(u.names.len(), 1);
            assert_eq!(doc.text(u.names[0].span), "C");
        }
        k => panic!("expected a use item, got {k:?}"),
    }
}

#[test]
fn flat_uses_degenerate_to_the_package_path() {
    // `use pkg::{A, B};` / `use pkg::A;` — behavior identical to the
    // flat grammar: path = [pkg]
    for (src, want_names) in [
        ("use pkg::{A, B};\n", vec!["A", "B"]),
        ("use pkg::A;\n", vec!["A"]),
    ] {
        let (doc, diags) = parse(src);
        let ast = doc.ast();
        assert!(diags.is_empty(), "{src}: {diags:?}");
        let items = ast.root().items(ast);
        match items[0] {
            ItemRef::Use(h) => {
                let u = h.get(ast);
                assert_eq!(u.path.len(), 1, "{src}: the degenerate path");
                assert_eq!(doc.text(u.path[0].span), "pkg");
                let nms: Vec<&str> = u.names.iter().map(|n| doc.text(n.span)).collect();
                assert_eq!(nms, want_names, "{src}");
            }
            k => panic!("{src}: expected a use item, got {k:?}"),
        }
    }
}

#[test]
fn use_with_an_empty_leaf_diagnoses() {
    // `use pkg::A::B;` imports nothing — mods are not values. One diag
    // naming the fix; the item still parses (recovery).
    let (doc, diags) = parse("use pkg::A::B;\n");
    let ast = doc.ast();
    assert_eq!(diags.len(), 1, "one diag, no cascade: {diags:?}");
    assert!(
        diags[0].msg.contains("imports nothing")
            && diags[0].msg.contains("spell a name at the leaf"),
        "the empty-leaf diag names the fix: {diags:?}"
    );
    let items = ast.root().items(ast);
    match items[0] {
        ItemRef::Use(h) => {
            let u = h.get(ast);
            let segs: Vec<&str> = u.path.iter().map(|s| doc.text(s.span)).collect();
            assert_eq!(segs, vec!["pkg", "A", "B"], "the spelled path survives");
            assert!(u.names.is_empty(), "nothing was imported");
        }
        k => panic!("expected a use item, got {k:?}"),
    }
}

/// The refusal sentence — the law, byte-for-byte (the parser's
/// `STAR_MSG`): a use names its leaves; the star is no leaf.
const STAR_MSG: &str =
    "there is no `*` in a `use` — a `use` names its leaves (`use pkg::{ A, B }`)";

#[test]
fn a_star_at_the_use_leaf_is_refused_at_the_star() {
    // the flat star — at the leaf, under either visibility: ONE diag at
    // the star, the walked path kept whole, no leaf, the group absent,
    // the node the frame's partial rung (incomplete)
    for (src, want_path, want_pub) in [
        ("use pkg::*;\n", vec!["pkg"], false),
        ("use pkg::a::*;\n", vec!["pkg", "a"], false),
        ("use pkg::a::b::*;\n", vec!["pkg", "a", "b"], false),
        ("pub use pkg::*;\n", vec!["pkg"], true),
        ("pub use builtin::*;\n", vec!["builtin"], true),
    ] {
        let (doc, diags) = parse(src);
        let ast = doc.ast();
        assert_eq!(diags.len(), 1, "{src}: one diag, no cascade: {diags:?}");
        assert_eq!(diags[0].msg, STAR_MSG, "{src}: the law's sentence");
        assert_eq!(
            diags[0].span.lo,
            src.find('*').unwrap() as u32,
            "{src}: the diag sits at the star"
        );
        let items = ast.root().items(ast);
        match items[0] {
            ItemRef::Use(h) => {
                let u = h.get(ast);
                let segs: Vec<&str> = u.path.iter().map(|s| doc.text(s.span)).collect();
                assert_eq!(segs, want_path, "{src}: the walked path survives");
                assert!(u.names.is_empty(), "{src}: the star is no leaf");
                assert!(u.group.is_none(), "{src}: no brace group was spelled");
                assert_eq!(u.vis() == Vis::Pub, want_pub, "{src}: the vis");
            }
            k => panic!("{src}: expected a use item, got {k:?}"),
        }
    }
    // the item survives beside its neighbours — never a fence
    let src = "use pkg::*;\nfn f() -> nil { }\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert_eq!(diags.len(), 1, "one diag: {diags:?}");
    assert_eq!(diags[0].msg, STAR_MSG);
    let items = ast.root().items(ast);
    assert!(
        items.len() >= 2 && matches!(items[0], ItemRef::Use(_)),
        "the use survives: {items:?}"
    );
    assert!(
        matches!(items[1], ItemRef::Fn(_)),
        "the fn survives: {items:?}"
    );
    assert!(
        !items.iter().any(|i| matches!(i, ItemRef::Error(_))),
        "no fence: {items:?}"
    );
}

/// The top-level use law's two sentences — the parser's `USE_SCOPE_MSG`
/// and `PUB_SCOPE_MSG`, byte for byte: a `use` (the import, and its
/// `pub use` re-export) declares at module scope.
const USE_SCOPE_MSG: &str =
    "`use` is a top-level declaration — imports and re-exports live at the top of a file, not inside a body";
const PUB_SCOPE_MSG: &str =
    "`pub` marks a top-level declaration — exports and re-exports live at the top of a file, not inside a body";

#[test]
fn a_use_at_a_statement_head_is_refused_once_and_the_body_survives() {
    // the statement grammar refuses the head: ONE diag at the keyword's
    // own span, the line fenced IN the block, and the body's other
    // statements parse whole — the module scope never sees the line
    for (src, head, msg, want) in [
        (
            "fn f() {\n    use pkg::{ A };\n    let x = 1;\n    return;\n}\n",
            "use",
            USE_SCOPE_MSG,
            vec!["Error", "Let", "Return"],
        ),
        (
            "fn f() {\n    pub use pkg::A;\n    let x = 1;\n    return;\n}\n",
            "pub",
            PUB_SCOPE_MSG,
            vec!["Error", "Let", "Return"],
        ),
        // the flat leaf, no brace group — the resync lands past the `;`
        (
            "fn f() {\n    use pkg::A;\n    let x = 1;\n}\n",
            "use",
            USE_SCOPE_MSG,
            vec!["Error", "Let"],
        ),
        // a `pub`-led declaration that is no use at all: the export
        // head is refused the same way
        (
            "fn f() {\n    pub const y: i32 = 1;\n    let x = 1;\n}\n",
            "pub",
            PUB_SCOPE_MSG,
            vec!["Error", "Let"],
        ),
        // the bare heads — nothing follows the keyword yet
        ("fn f() { use; }\n", "use", USE_SCOPE_MSG, vec!["Error"]),
        ("fn f() { use }\n", "use", USE_SCOPE_MSG, vec!["Error"]),
        ("fn f() { pub; }\n", "pub", PUB_SCOPE_MSG, vec!["Error"]),
        ("fn f() { pub }\n", "pub", PUB_SCOPE_MSG, vec!["Error"]),
        // the unterminated line — the brace group never closes
        ("fn f() { use pkg::{\n", "use", USE_SCOPE_MSG, vec!["Error"]),
    ] {
        let (doc, diags) = parse(src);
        let ast = doc.ast();
        assert_eq!(diags.len(), 1, "{src:?}: one diag, no cascade: {diags:?}");
        assert_eq!(diags[0].msg, msg, "{src:?}: the law's sentence");
        let at = src.rfind(head).unwrap() as u32;
        assert_eq!(diags[0].span.lo, at, "{src:?}: the diag sits at the head");
        assert_eq!(diags[0].span.hi, at + 3, "{src:?}: the keyword's own span");
        let items = ast.root().items(ast);
        assert!(
            items.len() == 1 && matches!(items[0], ItemRef::Fn(_)),
            "{src:?}: the module scope stays clean: {items:?}"
        );
        let stmts = &first_fn_body(ast).get(ast).stmts;
        let kinds: Vec<&str> = stmts.iter().map(|s| kind(s)).collect();
        assert_eq!(kinds, want, "{src:?}: the body's statements");
    }
}

/// a statement's kind word — the test's own Debug-free spelling
fn kind(s: &StmtRef) -> &'static str {
    match s {
        StmtRef::Error(_) => "Error",
        StmtRef::Let(_) => "Let",
        StmtRef::Return(_) => "Return",
        StmtRef::If(_) => "If",
        StmtRef::Expr(_) => "Expr",
        _ => "other",
    }
}

#[test]
fn two_refused_heads_in_one_body_are_two_diags() {
    // one refusal PER head — the law is keyed by site, never latched
    let src = "fn f() {\n    use pkg::A;\n    pub use pkg::B;\n    let x = 1;\n}\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    let msgs: Vec<&str> = diags.iter().map(|d| d.msg.as_str()).collect();
    assert_eq!(msgs, vec![USE_SCOPE_MSG, PUB_SCOPE_MSG]);
    let stmts = &first_fn_body(ast).get(ast).stmts;
    assert_eq!(stmts.len(), 3, "{stmts:?}");
    assert!(matches!(stmts[0], StmtRef::Error(_)), "{stmts:?}");
    assert!(matches!(stmts[1], StmtRef::Error(_)), "{stmts:?}");
    assert!(matches!(stmts[2], StmtRef::Let(_)), "{stmts:?}");
}

#[test]
fn a_use_in_a_nested_block_is_fenced_in_that_block() {
    // every block is a statement list of its own: the fence lands in
    // the block that spelled the head, and the outer body keeps its
    // statements whole
    let src =
        "fn f() {\n    if (true) { use pkg::A; }\n    let g = fn () { pub use pkg::B; };\n    \
               while (false) { use pkg::C; }\n    async { pub use pkg::D; };\n}\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    let msgs: Vec<&str> = diags.iter().map(|d| d.msg.as_str()).collect();
    assert_eq!(
        msgs,
        vec![USE_SCOPE_MSG, PUB_SCOPE_MSG, USE_SCOPE_MSG, PUB_SCOPE_MSG],
        "one per head, in source order"
    );
    let stmts = &first_fn_body(ast).get(ast).stmts;
    assert_eq!(
        stmts.len(),
        4,
        "the outer body's four statements: {stmts:?}"
    );
    assert!(
        !stmts.iter().any(|s| matches!(s, StmtRef::Error(_))),
        "no fence at the outer level: {stmts:?}"
    );
}

#[test]
fn a_use_in_a_method_body_is_refused_once_and_the_method_survives() {
    // a body method's block is a statement list like any other
    let src = "struct S {\n    a: i32,\n    fn m(self) {\n        use pkg::A;\n \
                   let x = 1;\n    }\n}\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert_eq!(diags.len(), 1, "one diag, no cascade: {diags:?}");
    assert_eq!(diags[0].msg, USE_SCOPE_MSG);
    assert_eq!(diags[0].span.lo, src.rfind("use").unwrap() as u32);
    let ItemRef::Struct(s) = ast.root().items(ast)[0] else {
        panic!("the struct survives");
    };
    let d = s.get(ast);
    assert_eq!(d.fields.len(), 1, "{:?}", d.fields);
    let MethodRef::Method(m) = d.methods[0] else {
        panic!("the method survives: {:?}", d.methods);
    };
    let stmts = &m.get(ast).body.expect("the method's body").get(ast).stmts;
    assert_eq!(stmts.len(), 2, "{stmts:?}");
    assert!(matches!(stmts[0], StmtRef::Error(_)), "{stmts:?}");
    assert!(matches!(stmts[1], StmtRef::Let(_)), "{stmts:?}");
}

#[test]
fn the_items_around_a_refused_use_survive() {
    // the old cascade killed the fn's block and swallowed the file's
    // tail at module scope (the next fn parsed as a fence, silently);
    // now the line is the fn's own fence and nothing else moves
    let src = "use pkg::A;\nfn f() { use pkg::A; }\nfn g() { return 1; }\nuse pkg::B;\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].msg, USE_SCOPE_MSG);
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 4, "{items:?}");
    assert!(matches!(items[0], ItemRef::Use(_)), "{items:?}");
    assert!(matches!(items[1], ItemRef::Fn(_)), "{items:?}");
    assert!(matches!(items[2], ItemRef::Fn(_)), "{items:?}");
    assert!(matches!(items[3], ItemRef::Use(_)), "{items:?}");
}

#[test]
fn a_use_clause_in_a_struct_body_is_refused_once_and_the_members_survive() {
    // the struct body's field grammar would misread the clause as a
    // field named `use` (four diags, none naming the law); the clause
    // — `use` and its package name — is refused ONCE at the keyword and
    // fenced in the field list; the members around it parse whole
    for src in [
        "struct S {\n    use pkg::{ A };\n    a: i32,\n    fn m(self) { }\n}\n",
        // the `pub` is consumed as the member modifier; the clause's
        // head is the `use`
        "struct S {\n    pub use pkg::A;\n    a: i32,\n}\n",
        "struct S {\n    a: i32,\n    use pkg::A;\n    fn m(self) { }\n}\n",
        "struct S {\n    use pkg::{\n",
        "struct S { use pkg; }\n",
    ] {
        let (_, diags) = parse(src);
        assert_eq!(diags.len(), 1, "{src:?}: one diag, no cascade: {diags:?}");
        assert_eq!(diags[0].msg, USE_SCOPE_MSG, "{src:?}: the law's sentence");
        assert_eq!(
            diags[0].span.lo,
            src.rfind("use").unwrap() as u32,
            "{src:?}: the diag sits at the head"
        );
    }
    // two clauses, two refusals
    let (doc, diags) = parse("struct S {\n    use pkg::A;\n    use pkg::B;\n    a: i32,\n}\n");
    assert_eq!(diags.len(), 2, "{diags:?}");
    // the field list: the fence, then the surviving field
    let ast = doc.ast();
    let ItemRef::Struct(s) = ast.root().items(ast)[0] else {
        panic!("the struct survives");
    };
    let d = s.get(ast);
    assert_eq!(d.fields.len(), 3, "{:?}", d.fields);
    assert!(matches!(d.fields[0], FieldRef::Error(_)), "{:?}", d.fields);
    assert!(matches!(d.fields[1], FieldRef::Error(_)), "{:?}", d.fields);
    assert!(matches!(d.fields[2], FieldRef::Field(_)), "{:?}", d.fields);
}

#[test]
fn a_field_named_use_is_no_clause() {
    // the refusal reads a use CLAUSE (`use` and the package name after
    // it) — a field merely NAMED `use` stays a field, and a bare `use`
    // missing its type is the ordinary field error
    for src in ["struct S { use: i32 }\n", "struct S { pub use: i32 }\n"] {
        let (_, diags) = parse(src);
        assert!(diags.is_empty(), "{src:?}: {diags:?}");
    }
    let (_, diags) = parse("struct S { use; }\n");
    assert!(
        diags.iter().all(|d| d.msg != USE_SCOPE_MSG),
        "no law diag without a clause: {diags:?}"
    );
}

#[test]
fn a_use_in_expression_position_is_still_a_name() {
    // the law refuses the STATEMENT HEAD only — `use` in expression
    // position stays the ordinary path the checker resolves (and
    // refuses); the binding-name and member laws are untouched
    for src in ["fn f() { let x = use; }\n", "fn f() { return use; }\n"] {
        let (_, diags) = parse(src);
        assert!(diags.is_empty(), "{src:?}: {diags:?}");
    }
    let (_, diags) = parse("fn f() { let use = 1; }\n");
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert!(
        diags[0].msg.contains("expected a binding name"),
        "{diags:?}"
    );
}

#[test]
fn a_star_in_a_brace_list_is_refused_and_skipped() {
    // the brace star — refused at the star and skipped as a list
    // member: the idents on both sides survive, the group closes, the
    // node is COMPLETE, and the item behind the list survives
    for (src, want_path, want_names, want_group, want_pub) in [
        (
            "use pkg::{ A, * };\n",
            vec!["pkg"],
            vec!["A"],
            "{ A, * }",
            false,
        ),
        (
            "use pkg::{ *, B };\n",
            vec!["pkg"],
            vec!["B"],
            "{ *, B }",
            false,
        ),
        (
            "use pkg::{ A, *, B };\n",
            vec!["pkg"],
            vec!["A", "B"],
            "{ A, *, B }",
            false,
        ),
        ("use pkg::{ * };\n", vec!["pkg"], Vec::new(), "{ * }", false),
        (
            "use pkg::a::{ A, * };\n",
            vec!["pkg", "a"],
            vec!["A"],
            "{ A, * }",
            false,
        ),
        (
            "use pkg::a::{ * };\n",
            vec!["pkg", "a"],
            Vec::new(),
            "{ * }",
            false,
        ),
        (
            "pub use pkg::{ * };\n",
            vec!["pkg"],
            Vec::new(),
            "{ * }",
            true,
        ),
    ] {
        let (doc, diags) = parse(src);
        let ast = doc.ast();
        assert_eq!(diags.len(), 1, "{src}: one diag, no cascade: {diags:?}");
        assert_eq!(diags[0].msg, STAR_MSG, "{src}: the law's sentence");
        assert_eq!(
            diags[0].span.lo,
            src.find('*').unwrap() as u32,
            "{src}: the diag sits at the star"
        );
        let items = ast.root().items(ast);
        match items[0] {
            ItemRef::Use(h) => {
                let u = h.get(ast);
                let segs: Vec<&str> = u.path.iter().map(|s| doc.text(s.span)).collect();
                assert_eq!(segs, want_path, "{src}: the walked path survives");
                let nms: Vec<&str> = u.names.iter().map(|n| doc.text(n.span)).collect();
                assert_eq!(nms, want_names, "{src}: the idents around the star");
                let g = u.group.expect("the brace group is stamped");
                assert_eq!(doc.text(g), want_group, "{src}: the list as spelled");
                assert!(!ast.is_incomplete(h.any()), "{src}: the group closes");
                assert_eq!(u.vis() == Vis::Pub, want_pub, "{src}: the vis");
            }
            k => panic!("{src}: expected a use item, got {k:?}"),
        }
        assert!(
            !items.iter().any(|i| matches!(i, ItemRef::Error(_))),
            "{src}: the item behind the list survives: {items:?}"
        );
    }
}

#[test]
fn an_empty_brace_list_on_a_walked_path_is_a_leaf_less_use() {
    // a spelled brace group IS the leaf, empty or not: the pop guard
    // runs for the brace-less spellings only — an empty list at any
    // depth parses clean, binds nothing, and invents nothing
    for (src, want_path, want_group) in [
        ("use pkg::a::{ };\n", vec!["pkg", "a"], "{ }"),
        ("use pkg::a::b::{ };\n", vec!["pkg", "a", "b"], "{ }"),
    ] {
        let (doc, diags) = parse(src);
        let ast = doc.ast();
        assert!(
            diags.is_empty(),
            "{src}: a leaf-less use is clean: {diags:?}"
        );
        let items = ast.root().items(ast);
        match items[0] {
            ItemRef::Use(h) => {
                let u = h.get(ast);
                let segs: Vec<&str> = u.path.iter().map(|s| doc.text(s.span)).collect();
                assert_eq!(segs, want_path, "{src}: the walked path survives whole");
                assert!(u.names.is_empty(), "{src}: no leaf was invented");
                let g = u.group.expect("the group is stamped");
                assert_eq!(doc.text(g), want_group, "{src}");
                assert!(!ast.is_incomplete(h.any()), "{src}: a group is a leaf");
            }
            k => panic!("{src}: expected a use item, got {k:?}"),
        }
    }
}

#[test]
fn pub_use_parses_with_the_reexport_vis() {
    // `pub use` — the re-export tool: the use grammar is unchanged
    // beneath the modifier (brace lists, paths, the single-name leaf),
    // the vis rides the node. Plain `use` stays `Vis::Self_`.
    for (src, want_vis) in [
        ("pub use pkg::{A, B};\n", Vis::Pub),
        ("pub use pkg::A::B::C;\n", Vis::Pub),
        ("pub(super) use pkg::{A};\n", Vis::Super),
        ("pub(pkg) use pkg::A;\n", Vis::Pkg),
        ("use pkg::{A};\n", Vis::Self_),
    ] {
        let (doc, diags) = parse(src);
        let ast = doc.ast();
        assert!(diags.is_empty(), "{src}: {diags:?}");
        let items = ast.root().items(ast);
        match items[0] {
            ItemRef::Use(h) => {
                let u = h.get(ast);
                assert_eq!(u.vis(), want_vis, "{src}: the re-export vis");
                // span law v3.1: the span starts at the item's FIRST
                // token — the `pub`/`pub(..)` modifier when one is
                // spelled, `use` otherwise
                let want_head = match want_vis {
                    Vis::Pub => "pub use",
                    Vis::Super => "pub(super) use",
                    Vis::Pkg => "pub(pkg) use",
                    Vis::Self_ => "use",
                };
                let text = u.span.text(src);
                assert!(
                    text.starts_with(want_head),
                    "{src}: the span starts at its first token: {text}"
                );
            }
            k => panic!("{src}: expected a use item, got {k:?}"),
        }
    }
    // a `pub use` rides any file (a module may re-export)
    let (doc, diags) = parse("pub use builtin::{ opaque };\n");
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    match ast.root().items(ast)[0] {
        ItemRef::Use(h) => assert_eq!(h.get(ast).vis(), Vis::Pub),
        k => panic!("expected a use item, got {k:?}"),
    }
}

#[test]
fn inline_mod_blocks_are_an_ordinary_error() {
    // no inline `mod { }` blocks in implementation files — the body
    // lives in `NAME/mod.rut`. A stray block is the ordinary
    // `expected `;`` error at the decl; the decl survives and the
    // block fences (the tail behind it is the resync's cost — the
    // ordinary ladder's, no tailored skip arm anymore). In DECL files
    // the inline form is legal current syntax.
    let src = "mod W { fn f() -> nil { } }\nfn g() -> nil { }\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert!(
        !diags.is_empty() && !diags.iter().any(|d| d.msg.contains("gone")),
        "the stray block fails through the ordinary ladder: {diags:?}"
    );
    let items = ast.root().items(ast);
    assert!(matches!(items[0], ItemRef::ModDecl(_)), "the decl survives");
    assert!(
        items.iter().any(|i| matches!(i, ItemRef::Error(_))),
        "the block fences: {:?}",
        items
    );
}

#[test]
fn pub_mod_and_pub_self_are_the_ordinary_scope_error() {
    // the paren spellings hit the ordinary pub(..) scope error (the
    // same one `pub(crate)` draws); the bare default and the widened
    // forms keep parsing
    let (doc, diags) = parse("pub(mod) type T = i64;\n");
    let ast = doc.ast();
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected `super` or `pkg` in pub(..)")),
        "{diags:?}"
    );
    assert!(matches!(ast.root().items(ast)[0], ItemRef::Alias(_)));
    let (_, diags) = parse("pub(self) mod m;");
    assert!(
        diags
            .iter()
            .any(|d| d.msg.contains("expected `super` or `pkg` in pub(..)")),
        "{diags:?}"
    );
    // the surviving set: `pub(super)`, `pub(pkg)`, `pub`
    let (doc, diags) = parse("pub(super) mod a;\npub(pkg) mod b;\npub mod c;\n");
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let vis = |i: usize| match items[i] {
        ItemRef::ModDecl(h) => h.get(ast).vis(),
        _ => panic!("expected a mod decl"),
    };
    assert_eq!(vis(0), Vis::Super);
    assert_eq!(vis(1), Vis::Pkg);
    assert_eq!(vis(2), Vis::Pub);
}

#[test]
fn mut_is_retired_an_ordinary_identifier_and_a_generic_error() {
    // the `mut` retirement pin (phase 9): `mut` left the keyword table
    // for `const`'s seat — the word is a PLAIN identifier now (a param,
    // a binding, a use all parse clean), and the old `let mut x` shape
    // degrades to the GENERIC head error (`expected =` — the parser
    // reads `mut` as the binding name, then trips on `x`), which never
    // names `mut` as a keyword or suggests removal. The const law pins
    // live in `loop_const.rs` and `const_is_a_reserved_head_not_an_
    // identifier` above.
    for (label, src) in [
        ("param named mut", "fn f(mut: i32) -> i32 { return mut; }"),
        ("binding named mut", "fn f() -> nil { let mut = 5; }"),
    ] {
        let (_, diags) = parse(src);
        assert!(diags.is_empty(), "{label}: `mut` drew a diag: {diags:?}");
    }
    let (_, diags) = parse("fn f() -> nil { let mut x = 1; }");
    assert!(
        !diags.is_empty(),
        "`let mut x` must refuse — `x` is a stray token after the name"
    );
    for d in &diags {
        assert!(
            !d.msg.contains("mut"),
            "the diag must stay generic, never name `mut`: {}",
            d.msg
        );
    }
}

#[test]
fn inf_is_the_infinity_float_literal() {
    // D2: ident `inf` in EXPRESSION position folds to the infinity
    // float literal (the `true`/`false` precedent — no lexer keyword),
    // f64 always (D1, the family end-to-end); `-inf` is unary
    // negation on it (folded at the const lowering), and `inf` as a
    // NAME stays a plain ident — only expression position folds
    use rut_ast::lexer::token::FloatSuffix;
    use rut_ast::{ExprRef, Lit, StmtRef, UnOp};

    let (doc, diags) = parse("fn f() -> nil { let a = inf; let b = -inf; }");
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let body = common::first_fn_body(ast);
    let stmts = body.get(ast).stmts.to_vec();
    let inf_lit = |e: ExprRef, what: &str| match e {
        ExprRef::Lit(lh) => match &lh.get(ast).lit {
            Lit::Float(bits, Some(FloatSuffix::F64)) => {
                assert_eq!(*bits, f64::INFINITY.to_bits(), "{what} carries inf bits");
            }
            l => panic!("{what} is the f64 infinity literal, got {l:?}"),
        },
        e => panic!("{what} folds to a literal, got {e:?}"),
    };
    match stmts[0] {
        StmtRef::Let(h) => inf_lit(h.get(ast).init, "`inf`"),
        s => panic!("expected a let, got {s:?}"),
    }
    match stmts[1] {
        StmtRef::Let(h) => match h.get(ast).init {
            ExprRef::Unary(uh) => {
                let u = uh.get(ast);
                assert_eq!(u.op, UnOp::Neg, "`-inf` is unary negation");
                inf_lit(u.expr, "`-inf`'s operand");
            }
            e => panic!("`-inf` is unary negation, got {e:?}"),
        },
        s => panic!("expected a let, got {s:?}"),
    }

    // `inf` as a NAME — a plain ident, zero diags (expression USE of
    // the name reads the literal; the binding itself is ordinary)
    let (doc, diags) = parse("fn f() -> nil { let inf = 1.0; }");
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let body = common::first_fn_body(ast);
    match body.get(ast).stmts[0] {
        StmtRef::Let(h) => assert_eq!(doc.text(h.get(ast).name.span), "inf"),
        s => panic!("expected a let named `inf`, got {s:?}"),
    }
}

#[test]
fn nan_is_the_nan_float_literal() {
    // `nan` is the `inf` twin: the identifier folds in EXPRESSION
    // position to the f64 NaN literal, `-nan` is ordinary unary
    // negation, and `nan` as a NAME stays a plain ident
    use rut_ast::lexer::token::FloatSuffix;
    use rut_ast::{ExprRef, Lit, StmtRef, UnOp};

    let (doc, diags) = parse("fn f() -> nil { let a = nan; let b = -nan; }");
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let body = common::first_fn_body(ast);
    let stmts = body.get(ast).stmts.to_vec();
    let nan_lit = |e: ExprRef, what: &str| match e {
        ExprRef::Lit(lh) => match &lh.get(ast).lit {
            Lit::Float(bits, Some(FloatSuffix::F64)) => {
                assert!(f64::from_bits(*bits).is_nan(), "{what} carries NaN bits");
            }
            l => panic!("{what} is the f64 NaN literal, got {l:?}"),
        },
        e => panic!("{what} folds to a literal, got {e:?}"),
    };
    match stmts[0] {
        StmtRef::Let(h) => nan_lit(h.get(ast).init, "`nan`"),
        s => panic!("expected a let, got {s:?}"),
    }
    match stmts[1] {
        StmtRef::Let(h) => match h.get(ast).init {
            ExprRef::Unary(uh) => {
                let u = uh.get(ast);
                assert_eq!(u.op, UnOp::Neg, "`-nan` is unary negation");
                nan_lit(u.expr, "`-nan`'s operand");
            }
            e => panic!("`-nan` is unary negation, got {e:?}"),
        },
        s => panic!("expected a let, got {s:?}"),
    }

    // `nan` as a NAME — a plain ident, zero diags
    let (doc, diags) = parse("fn f() -> nil { let nan = 1.0; }");
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let body = common::first_fn_body(ast);
    match body.get(ast).stmts[0] {
        StmtRef::Let(h) => assert_eq!(doc.text(h.get(ast).name.span), "nan"),
        s => panic!("expected a let named `nan`, got {s:?}"),
    }
}
