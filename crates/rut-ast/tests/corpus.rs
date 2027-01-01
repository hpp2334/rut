//! Corpus conformance — the runnable example projects
//! (`examples/**`), the playground classics (`demo/src/examples/`),
//! the stdlib (`pkgs/**`), the engine surface
//! (`crates/rut-driver/builtin/**`), and the bench workloads: every
//! `*.rut` in the repo parses with zero diags — one grammar, every
//! file. Together they are the parser's conformance suite.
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

use rut_ast::{
    spec_kind, FieldRef, ItemRef, MemberRef, MethodRef, ParamRef, SpecKind, StmtRef, TyRef, Vis,
};

fn corpus() -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let roots = [
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../demo/src/examples"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../pkgs"),
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/rut-driver/builtin"),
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
            failures.push(format!(
                "{}:{}: {}",
                f.display(),
                first.span.lo,
                first.message
            ));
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
            diags[0].message.contains("expected `,` or `}`, found `=`"),
            "want the member-value diag, got: {diags:?}"
        );
        let items = ast.root().items(ast);
        let Some(ItemRef::Enum(h)) = items.iter().find(|i| matches!(i, ItemRef::Enum(_))) else {
            panic!("enum item still parses: {diags:?}")
        };
        let members = &h.get(ast).members;
        let live = members
            .iter()
            .filter(|m| matches!(**m, MemberRef::Member(_)))
            .count();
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
            "function f() -> nil { let private = 1; let void = private; let x = void; }",
        ),
        ("function name", "function in() -> nil { }"),
        ("struct name", "struct void { public n: int32 }"),
        (
            "method call",
            "function f() -> nil { let m = 1; let k = m.private(m); }",
        ),
        (
            "decl param",
            "export host function del(private: opaque, in: bytes) -> any;",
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
    let src = "function f() -> nil { let trait = 1; let y = trait; }";
    let (_, diags) = parse(src);
    assert!(
        diags.is_empty(),
        "`trait` must lex and parse as an identifier: {diags:?}"
    );
    // ...and `interface` no longer hard-errors at lex — the word flows
    // through the parser like any identifier token
    let src = "function f() -> nil { let x = interface; }";
    let (_, diags) = parse(src);
    assert!(
        !diags.iter().any(|d| d.message.contains("reserved word")),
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
    let src = "function f() -> nil { let where = 1; let y = where; }";
    let (_, diags) = parse(src);
    assert!(
        diags.is_empty(),
        "`where` must parse as an ident: {diags:?}"
    );
    let src = "function where(where: int32) -> int32 { return where; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "`where` names a fn + param: {diags:?}");
}

#[test]
fn extern_is_an_ordinary_identifier() {
    // `extern` left the reserved table with its refusal arm: the word
    // is a plain identifier now
    assert!(!rut_ast::parser::is_reserved_kw("extern"));
    let src = "function f() -> nil { let extern = 1; let y = extern; }";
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
        (
            "binding",
            "function f() -> nil { let null = 5; let var = null; }",
        ),
        ("function name", "function match() -> nil { }"),
        ("struct name", "struct var { public n: int32 }"),
        (
            "method call",
            "function f() -> nil { let m = 1; let k = m.delete(m); }",
        ),
        (
            "with ident",
            "function f() -> nil { let with = 1; let with2 = with; }",
        ),
        (
            "decl param + answer",
            "export host function del(m: opaque, k: bytes) -> any;",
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
        (
            "let const binding",
            "function f() -> nil { let const = 1; }",
        ),
        (
            "const destructure member",
            "function f() -> nil { let (const, b) = (1, 2); }",
        ),
        (
            "const loop var",
            "function f(xs: Vec<int32>) -> nil { for (let const of xs) { } }",
        ),
    ] {
        let (_, diags) = parse(src);
        assert!(!diags.is_empty(), "{label}: must refuse: {diags:?}");
    }
    // the keyword itself parses as the head, in every shape
    for src in [
        "function f() -> nil { const x = 1; }",
        "function f() -> nil { const (a, b) = (1, 2); }",
        "function f() -> nil { const x: int32 = 1; }",
        "function f(xs: Vec<int32>) -> nil { for (const t of xs) { } }",
    ] {
        let (_, diags) = parse(src);
        assert!(diags.is_empty(), "`{src}` must parse clean: {diags:?}");
    }
}

#[test]
fn fstring_interpolations_hold_one_reference() {
    // The grammar is `Interpolation := '{' Trivia* Reference Trivia* '}'`
    // with `Reference := 'self' | Path`. An expression is a syntax error,
    // diagnosed once at the offending token and never accepted.
    const HOLDS_ONE: &str = "an interpolation holds one reference — write {name}";
    for (src, bad) in [
        ("function f() -> nil { let s = f\"a={1 2} b\"; }", "1"),
        (
            "function f() -> nil { let s = f\"a={1 + 2 nosuchthing(} b\"; }",
            "1",
        ),
        (
            "function f() -> nil { let s = f\"a={x; no_such_fn(); 2} b\"; }",
            ";",
        ),
        ("function f() -> nil { let s = f\"a={x + 1} b\"; }", "+"),
    ] {
        let want = src.find(bad).expect("the offending token is in the source") as u32;
        let (_, diags) = parse(src);
        assert_eq!(diags.len(), 1, "{src}: one diagnostic: {diags:?}");
        assert_eq!(diags[0].message, HOLDS_ONE, "{src}: {diags:?}");
        assert_eq!(
            diags[0].span.lo, want,
            "{src}: anchored at the offending token"
        );
    }
    // References parse clean: a bare name, `self`, and `::` paths.
    for src in [
        "function f() -> nil { let n = f\"{x}\"; }",
        "function f() -> nil { let n = f\"{self}\"; }",
        "function f() -> nil { let n = f\"{a::B}\"; }",
    ] {
        let (_, diags) = parse(src);
        assert!(diags.is_empty(), "`{src}` must parse clean: {diags:?}");
    }
}

#[test]
fn fstring_nested_quotes_close_interpolation_then_cascade_at_parser() {
    // Plan B: a quote inside an interpolation closes the interpolation
    // window (missing `}`) and the enclosing level-0 format closes at the
    // same quote; the remainder lexes at root, so the parser reports the
    // missing `}` at `{` plus the root-level cascade rows, never a nested
    // literal token inside the interpolation.
    const MISSING_CLOSE: &str = "expected '}' to close interpolation";
    for src in [
        "function f() -> nil { let n = f\"{ \"x\" }\"; }",
        "function f() -> nil { let n = f\"{r\"x\"}\"; }",
    ] {
        let lex = rut_ast::lexer::lexer::Lexer::new(src).run();
        assert!(
            lex.diags.is_empty(),
            "{src}: the lexer emits no interpolation tokenization row: {:?}",
            lex.diags
        );
        let brace = src.find("f\"{").expect("the format opener") as u32 + 2;
        let (_, diags) = parse(src);
        assert!(diags.len() > 1, "{src}: expected a cascade: {diags:?}");
        assert_eq!(diags[0].message, MISSING_CLOSE, "{src}: {diags:?}");
        assert_eq!(
            (diags[0].span.lo, diags[0].span.hi),
            (brace, brace + 1),
            "{src}: anchored at `{{`"
        );
    }
}

#[test]
fn fstring_unmatched_brace_is_refused() {
    const UNMATCHED: &str = "unmatched `}` in format string — write `}}` for a literal brace";
    let src = "function f() -> nil { let n = f\"a}b\"; }";
    let at = (src.find("a}b").expect("the braced text") + 1) as u32;
    let (_, diags) = parse(src);
    assert!(
        diags
            .iter()
            .any(|d| d.message == UNMATCHED && d.span.lo == at),
        "expected the lone-`}}` row at byte {at}, got {diags:?}"
    );
    let (_, diags) = parse("function f() -> nil { let n = f\"a}}b\"; }");
    assert!(diags.is_empty(), "`}}}}` stays literal: {diags:?}");
}

#[test]
fn tuples_parse_and_destructure() {
    // tuples are records with numeric fields
    let src = "function f() -> nil { let x = (1, 2); let (a, b) = x; let n = x.0; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    // a one-element paren is still a grouping, not a tuple
    let src = "function f() -> nil { let x = (1); }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn pointers_and_nil_parse() {
    // `?T` types, the `nil` literal
    let src = "function f() -> nil { let p: ?int32 = 7; if (p != nil) { } }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    // anonymous closures: `fn (params) { .. }` — no arrow
    let src = "function f() -> nil { let g = function (a: int32) -> boolean { return a > 0; }; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn nil_is_the_empty_type_and_value() {
    // v1.2: `unit` is gone; `nil` names the empty type and its value
    let src = "function f() -> nil { let u: nil = nil; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn empty_parens_are_the_ordinary_error() {
    // v1.2 repealed `()` both ways — now through the ORDINARY ladder:
    // the value arm says "expected an expression", the type arm
    // "expected a type name" (the empty type/value is `nil`)
    let (_, diags) = parse("function f() -> nil { let x = (); }");
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("expected an expression")),
        "`()` value diag is the ordinary error: {diags:?}"
    );
    let (_, diags) = parse("function f() -> () { }");
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("expected a type name")),
        "`()` type diag is the ordinary error: {diags:?}"
    );
    let (_, diags) = parse("function f() -> nil { let x: () = nil; }");
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("expected a type name")),
        "`()` annotation diag is the ordinary error: {diags:?}"
    );
}

#[test]
fn bracket_array_and_async_parse() {
    // `[T]` is the array type spelling
    let src = "function f(xs: [int32]) -> int32 { return xs.length(); }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    // `async fn` — the async spelling
    let src = "async function tick() -> nil { }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    // the fn type with an omitted return is `nil`
    let src = "function run(f: function(int32)) -> nil { f(1); }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn repeat_and_address_of_parse() {
    // `[v; n]` — a VALUE and a count; no type-in-expression form
    let src = "function f() -> nil { let a: [int32] = [0; 8]; let b: [?int32] = [nil; 8]; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    // the count is a full expression
    let src = "function f(n: int32) -> nil { let a: [float64] = [1.5; n * 2 + 1]; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    // bindings share — a `T` widens into `?T`, no `&` needed
    let src =
        "function f() -> nil { let p: ?int32 = 7; let q: ?Point = Point { x: 1 }; let y: int32 = p; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    // binary `&` and `*` still parse
    let src = "function f(a: int32, b: int32) -> int32 { return a & b; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    let src = "function f(a: int32, b: int32) -> int32 { return a * b; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn nullable_types_parse() {
    // user ruling: `?` is the ONE nullable spelling — prefix,
    // binding the following type TERM. `[?T]` is `[T | nil]` (nullable
    // ELEMENT — TyArray(TyOpt)), while `?[T]` is `[T] | nil` (nullable
    // ARRAY — TyOpt(TyArray)); `??T` chains, `?[?T]` nests the other way.
    let src =
        "function f(a: [?int32], b: ?[int32], c: ??int32, d: ?[?int32]) -> ?int32 { return a[0]; }";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Fn(fh) = *items
        .iter()
        .find(|i| matches!(i, ItemRef::Fn(_)))
        .expect("function")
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
    // `[?int32]` — the array OUTSIDE, the nullable on the ELEMENT
    let TyRef::Array(t0) = param_ty(0).unwrap() else {
        panic!("`[?int32]` must be TyArray(TyOpt), got {:?}", param_ty(0));
    };
    assert!(
        matches!(t0.get(ast).elem, TyRef::Opt(_)),
        "the element carries the `?`"
    );
    // `?[int32]` — the nullable OUTSIDE, the array inside
    let TyRef::Opt(t1) = param_ty(1).unwrap() else {
        panic!("`?[int32]` must be TyOpt(TyArray), got {:?}", param_ty(1));
    };
    assert!(
        matches!(t1.get(ast).inner, TyRef::Array(_)),
        "the array is the payload"
    );
    // `??int32` chains — Opt(Opt(path))
    let TyRef::Opt(t2) = param_ty(2).unwrap() else {
        panic!("`??int32` must be TyOpt, got {:?}", param_ty(2));
    };
    assert!(
        matches!(t2.get(ast).inner, TyRef::Opt(_)),
        "the chain nests"
    );
    // `?[?int32]` — both at once: Opt(Array(Opt))
    let TyRef::Opt(t3) = param_ty(3).unwrap() else {
        panic!("`?[?int32]` must be TyOpt, got {:?}", param_ty(3));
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
        panic!("`-> ?int32` must be TyOpt");
    };
    assert!(
        matches!(r, TyRef::Opt(_)),
        "`-> ?int32` must be TyOpt, got {r:?}"
    );
    // `?` composes with generics and fn types
    let src = "function f(v: Vec<?Point>) -> function(?int32) -> ?string { panic(\"\"); }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    // each union member carries its own `?` — prefix, before the member
    let src = "type U = ?int32 | ?string;";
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
        "function f(p: int32?) -> nil { }",
        "function f(p: [int32]?) -> nil { }",
        "function f() -> [int32]? { return nil; }",
        "type U = int32? | string?;",
    ] {
        let (_, diags) = parse(src);
        assert!(
            !diags.is_empty() && !diags.iter().any(|d| d.message.contains("removed")),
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
        "function f() -> nil { let x = 1?; }",
        "function f() -> nil { let x = f()?; }",
        "function f() -> nil { return x?; }",
    ] {
        let (_, diags) = parse(src);
        assert!(
            !diags.is_empty() && !diags.iter().any(|d| d.message.contains("removed")),
            "`{src}` must fail through the ordinary ladder: {diags:?}"
        );
    }
}

#[test]
fn removed_pointer_spellings_are_ordinary_errors() {
    // `*T` in type position and `&x` / `*x` in expression position
    // fall to the ordinary prefix errors — no tailored removal diags
    let (_, diags) = parse("function f(p: *int32) -> nil { }");
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("expected a type name")),
        "`*T` should hit the ordinary type error: {diags:?}"
    );
    let (_, diags) = parse("function f() -> nil { let p: ?int32 = &7; }");
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("expected an expression")),
        "`&x` should hit the ordinary expression error: {diags:?}"
    );
    let (_, diags) = parse("function f() -> nil { let p: ?int32 = 7; let y: int32 = *p; }");
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("expected an expression")),
        "`*x` should hit the ordinary expression error: {diags:?}"
    );
}

#[test]
fn the_array_name_is_gone_from_the_grammar() {
    // the `Array` name is removed — the type is `[T]`, construction is
    // `[v; n]`; `[]` stays the empty list literal
    let src = "function f() -> nil { let a: [int32] = []; }";
    let (_, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
}

// ---- import edges: clauses, specifiers, vis forms, the scope law ----

/// P5 — the namespace clause's law, byte-for-byte: a `*` without its
/// `as` name is no clause at all.
const STAR_MSG: &str = "a `*` names a namespace — `import * as name from \"…\"`";

/// P1/P2 — the top-level law's two sentences, byte for byte: an
/// `import` edge (and its `export … from` re-export) declares at
/// module scope.
const IMPORT_SCOPE_MSG: &str =
    "`import` is a top-level declaration — imports and re-exports live at the top of a file, not inside a body";
const EXPORT_SCOPE_MSG: &str =
    "`export` marks a top-level declaration — exports and re-exports live at the top of a file, not inside a body";

/// P3/P3b — `public` is a MEMBER modifier only.
const PUBLIC_ITEM_MSG: &str =
    "`public` marks a struct member — a top-level declaration is exported with `export`";
const PUBLIC_STMT_MSG: &str = "`public` marks a struct member — not a statement";

/// The opener-owns-closer law's row for a consumed `{` whose closer never
/// landed.
const UNCLOSED_BRACE_MSG: &str = "unclosed `{` — expected `}` before end of file";

#[test]
fn import_edges_parse_their_clauses() {
    // the edge grammar: a named clause (with optional `as` aliases —
    // the LOCAL name is what the file binds), the namespace clause,
    // and the empty list (binds nothing, reaches the file). `as` and
    // `from` are contextual — they name imports clean.
    let (doc, diags) = parse("import { C, D } from \"ink\";\n");
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Import(h) = items[0] else {
        panic!("expected an import edge, got {:?}", items[0]);
    };
    let d = h.get(ast);
    let rut_ast::ImportClause::Named(names) = &d.clause else {
        panic!("a named clause, got {:?}", d.clause);
    };
    let nms: Vec<&str> = names.iter().map(|n| doc.text(n.name.span)).collect();
    assert_eq!(nms, vec!["C", "D"], "the imported names");
    let locals: Vec<&str> = d.local_names().map(|n| doc.text(n.span)).collect();
    assert_eq!(locals, vec!["C", "D"], "no alias: the local IS the name");
    assert_eq!(d.spec.text, "ink", "the decoded specifier");
    assert_eq!(
        doc.text(d.spec.span),
        "\"ink\"",
        "the raw span keeps the quotes"
    );
    assert!(d.closed, "the list closed");
    assert!(d.modifiers.is_empty(), "a plain import rides no modifier");
    assert!(d.vis() == Vis::Self_, "import is the private edge");

    // the alias: `a as b` binds `b`
    let (doc, diags) = parse("import { encode_utf8 as enc } from \"builtin\";\n");
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let ItemRef::Import(h) = ast.root().items(ast)[0] else {
        panic!("expected an import edge");
    };
    let d = h.get(ast);
    let rut_ast::ImportClause::Named(names) = &d.clause else {
        panic!("a named clause, got {:?}", d.clause);
    };
    assert_eq!(doc.text(names[0].name.span), "encode_utf8");
    let alias = names[0].alias.as_ref().expect("the alias");
    assert_eq!(doc.text(alias.span), "enc");
    let locals: Vec<&str> = d.local_names().map(|n| doc.text(n.span)).collect();
    assert_eq!(locals, vec!["enc"], "the LOCAL name is what the file binds");

    // the namespace clause: `* as name`
    let (doc, diags) = parse("import * as grid from \"@/layout/grid\";\n");
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let ItemRef::Import(h) = ast.root().items(ast)[0] else {
        panic!("expected an import edge");
    };
    let d = h.get(ast);
    let rut_ast::ImportClause::Namespace(name) = &d.clause else {
        panic!("a namespace clause, got {:?}", d.clause);
    };
    assert_eq!(doc.text(name.span), "grid", "the namespace name");
    let locals: Vec<&str> = d.local_names().map(|n| doc.text(n.span)).collect();
    assert_eq!(
        locals,
        vec!["grid"],
        "the namespace name is the local binding"
    );
    assert_eq!(d.spec.text, "@/layout/grid");

    // the empty list: binds nothing, reaches the file — clean parse
    let (doc, diags) = parse("import { } from \"ink\";\n");
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let ItemRef::Import(h) = ast.root().items(ast)[0] else {
        panic!("expected an import edge");
    };
    let d = h.get(ast);
    let rut_ast::ImportClause::Named(names) = &d.clause else {
        panic!("a named clause, got {:?}", d.clause);
    };
    assert!(names.is_empty(), "nothing was imported");
    assert!(d.closed, "the empty list closed");

    // `as` and `from` are contextual: they name imports clean
    let (doc, diags) = parse("import { as, from } from \"ink\";\n");
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let ItemRef::Import(h) = ast.root().items(ast)[0] else {
        panic!("expected an import edge");
    };
    let rut_ast::ImportClause::Named(names) = &h.get(ast).clause else {
        panic!("a named clause");
    };
    let nms: Vec<&str> = names.iter().map(|n| doc.text(n.name.span)).collect();
    assert_eq!(
        nms,
        vec!["as", "from"],
        "the contextual words are ordinary names"
    );
}

#[test]
fn import_edges_split_clause_and_specifier() {
    // the clause and the specifier are the edge's two halves; the
    // specifier's decoded text satisfies spec_kind, its raw span keeps
    // the quotes (the verbatim door), and the span law ends the edge
    // at its own `;`
    let src = "import { C, D } from \"@/a/b\";\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Import(h) = items[0] else {
        panic!("expected an import edge, got {:?}", items[0]);
    };
    let d = h.get(ast);
    assert_eq!(d.spec.text, "@/a/b", "the decoded specifier");
    assert_eq!(
        doc.text(d.spec.span),
        "\"@/a/b\"",
        "the raw slice keeps the quotes"
    );
    assert_eq!(
        d.spec.span.lo,
        src.find('"').unwrap() as u32,
        "the raw span starts at the quote"
    );
    let rut_ast::ImportClause::Named(names) = &d.clause else {
        panic!("a named clause");
    };
    assert_eq!(names.len(), 2);
    assert_eq!(doc.text(names[0].name.span), "C");
    assert_eq!(doc.text(names[1].name.span), "D");
    // the span law: the edge ends at its own `;`
    let semi = src.rfind(';').unwrap() as u32;
    assert_eq!(d.span.hi, semi + 1, "the edge ends at its `;`");
}

#[test]
fn export_edges_parse_with_the_reexport_vis() {
    // one node, both keywords: `import` is the private edge, the
    // `export … from` spellings re-export. The keyword is the
    // spelling of the visibility; the span starts at the item's FIRST
    // token — `export(pkg)` when spelled, `import` otherwise.
    for (src, want_vis) in [
        ("export { A } from \"ink\";\n", Vis::Pub),
        ("export(pkg) { A } from \"ink\";\n", Vis::Pkg),
        ("export * as x from \"ink\";\n", Vis::Pub),
        ("import { A } from \"ink\";\n", Vis::Self_),
    ] {
        let (doc, diags) = parse(src);
        let ast = doc.ast();
        assert!(diags.is_empty(), "{src}: {diags:?}");
        let items = ast.root().items(ast);
        let ItemRef::Import(h) = items[0] else {
            panic!("{src}: expected an import edge, got {:?}", items[0]);
        };
        let d = h.get(ast);
        assert_eq!(d.vis(), want_vis, "{src}: the edge's vis");
        // span law v3.1: the span starts at the item's first token
        let want_head = match want_vis {
            Vis::Pub => "export",
            Vis::Pkg => "export(pkg)",
            Vis::Self_ => "import",
        };
        let text = &src[d.span.lo as usize..];
        assert!(
            text.starts_with(want_head),
            "{src}: the span starts at its first token: {text}"
        );
    }
    // the scoped re-export rides the Export modifier as a spanned
    // child; `export(pkg)` spells Pkg
    let src = "export(pkg) * as x from \"ink\";\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let ItemRef::Import(h) = ast.root().items(ast)[0] else {
        panic!("expected an import edge");
    };
    let d = h.get(ast);
    assert_eq!(d.vis(), Vis::Pkg);
    assert_eq!(d.modifiers.len(), 1, "the export modifier rides the node");
    let rut_ast::ModKind::Export(v) = d.modifiers[0].kind else {
        panic!("an export modifier, got {:?}", d.modifiers[0].kind);
    };
    assert_eq!(v, Vis::Pkg, "the scoped vis rides the modifier payload");
    assert_eq!(doc.text(d.modifiers[0].span), "export(pkg)");
    assert_eq!(
        d.modifiers[0].span.lo, d.span.lo,
        "the span starts at `export(pkg)`"
    );
}

#[test]
fn export_marks_top_level_items() {
    // `export` is the FIRST modifier of a root item — exactly where
    // `pub` sat: the decl set is function/async/host/intrinsic
    // function, const, struct, enum, interface, type (never `offer`)
    for src in [
        "export async function tick() -> boolean { return true; }\n",
        "export function f() -> nil { }\n",
        "export host function read() -> string;\n",
        "export host async function poll() -> boolean;\n",
        "export intrinsic function open() -> nil;\n",
        "export intrinsic struct S { }\n",
        "export const CAP: int32 = 4;\n",
        "export type Meters = int64;\n",
        "export struct P { x: int32 }\n",
        "export enum E { A, B }\n",
        "export interface Show { function show(self) -> string; }\n",
    ] {
        let (doc, diags) = parse(src);
        let ast = doc.ast();
        assert!(diags.is_empty(), "{src}: {diags:?}");
        let items = ast.root().items(ast);
        assert_eq!(items.len(), 1, "{src}: one item");
        assert!(
            !matches!(items[0], ItemRef::Error(_)),
            "{src}: the item survives: {:?}",
            items[0]
        );
    }
    // `export` never precedes `offer` — the offer function is the
    // program's own entry, not an export
    let (_, diags) = parse("export offer function main() { }\n");
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("`export` must precede a declaration")),
        "export before a non-declaration diagnoses: {diags:?}"
    );
}

#[test]
fn function_is_spelled_as_declaration_type_and_closure() {
    // `function` wherever `fn` was: the declaration, the function
    // TYPE, and the anonymous closure
    let (doc, diags) = parse(
        "function twice(f: function(int32) -> int32, x: int32) -> int32 { return f(f(x)); }\n\
         offer function main() -> nil { let t = twice(function (n: int32) -> int32 { return n * 2; }, 1); }\n",
    );
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let items = ast.root().items(ast);
    assert!(matches!(items[0], ItemRef::Fn(_)), "{items:?}");
    assert!(matches!(items[1], ItemRef::Fn(_)), "{items:?}");
    // the anonymous closure is an expression: a block-bodied function
    let (_, diags) =
        parse("function f() -> nil { let g = function (a: int32, b: int32) { return a + b; }; }\n");
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn public_marks_members_and_pub_is_an_ordinary_identifier() {
    // the member dial spells `public`/`public(pkg)`; `pub` is an
    // ordinary identifier — a field named `pub` parses
    let src = "\
struct Widget {
    public w: float32;
    public(pkg) g: float32;
    plain: int32;                       // unannotated = the file-private default
    pub: int32;                         // `pub` is a NAME now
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
    let field_vis = |r: FieldRef, want: Option<Vis>| {
        let FieldRef::Field(fh) = r else {
            panic!("a field, got {r:?}");
        };
        assert_eq!(fh.get(ast).vis(), want);
    };
    field_vis(fields[0], Some(Vis::Pub));
    field_vis(fields[1], Some(Vis::Pkg));
    field_vis(fields[2], None);
    field_vis(fields[3], None);
    // and `pub` names bindings and fns clean
    let (_, diags) =
        parse("function f() -> nil { let pub = 1; let y = pub; }\nfunction pub() -> nil { }\n");
    assert!(
        diags.is_empty(),
        "`pub` must parse as an identifier: {diags:?}"
    );
}

#[test]
fn implement_is_the_head_clause_and_impl_is_an_ordinary_identifier() {
    // the struct head names its interfaces with `implement`;
    // `implement` (like `impl` before it) is head-contextual — it
    // names bindings clean away from a struct head
    let (doc, diags) =
        parse("struct P implement Shape { x: int32 }\nstruct Q implement A, B { y: int32 }\n");
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let items = ast.root().items(ast);
    assert!(matches!(items[0], ItemRef::Struct(_)), "{items:?}");
    assert!(matches!(items[1], ItemRef::Struct(_)), "{items:?}");
    let (_, diags) = parse(
        "function f() -> nil { let implement = 1; let impl = 2; let y = implement + impl; }\n",
    );
    assert!(
        diags.is_empty(),
        "`implement`/`impl` are plain names: {diags:?}"
    );
}

#[test]
fn fn_is_an_ordinary_identifier() {
    // `fn` left the keyword table for `function`'s seat — the word
    // names bindings, params, and fns clean
    let (_, diags) = parse(
        "function f(fn: int32) -> int32 { let fn2 = fn; return fn2; }\n\
         function g() -> nil { let fn = 1; }\n",
    );
    assert!(
        diags.is_empty(),
        "`fn` must parse as an identifier: {diags:?}"
    );
    let (doc, diags) = parse("function fn() -> int32 { return 1; }\n");
    let ast = doc.ast();
    assert!(diags.is_empty(), "`fn` names a function: {diags:?}");
    let ItemRef::Fn(h) = ast.root().items(ast)[0] else {
        panic!("expected a function");
    };
    assert_eq!(doc.text(h.get(ast).name.span), "fn");
}

#[test]
fn public_at_an_item_head_and_export_at_a_member_are_refused() {
    // `public` is a MEMBER modifier only: at a module-item head it is
    // refused naming `export` (P3); at a statement head it is refused
    // as no statement (P3b). `export` at a member position is refused
    // by the same top-level law as at a statement head (P2).
    let (_, diags) = parse("public function f() -> nil { }\n");
    assert!(
        diags.iter().any(|d| d.message == PUBLIC_ITEM_MSG),
        "public at an item head draws P3: {diags:?}"
    );
    let (_, diags) = parse("function f() { public const y: int32 = 1; }\n");
    assert!(
        diags.iter().any(|d| d.message == PUBLIC_STMT_MSG),
        "public at a statement head draws P3b: {diags:?}"
    );
    let (_, diags) = parse("struct S { export function m(self) { } }\n");
    assert!(
        diags.iter().any(|d| d.message == EXPORT_SCOPE_MSG),
        "export at a member position draws P2: {diags:?}"
    );
    let (_, diags) = parse("public type T = int64;\n");
    assert!(
        diags.iter().any(|d| d.message == PUBLIC_ITEM_MSG),
        "public before any decl draws P3: {diags:?}"
    );
}

#[test]
fn a_bare_star_is_refused() {
    // P5 — a `*` without its `as`: ONE diag at the star, the edge
    // kept, no binding invented, the item beside it survives
    for src in ["import * from \"ink\";\n", "export * from \"ink\";\n"] {
        let (doc, diags) = parse(src);
        let ast = doc.ast();
        assert_eq!(diags.len(), 1, "{src}: one diag, no cascade: {diags:?}");
        assert_eq!(diags[0].message, STAR_MSG, "{src}: the law's sentence");
        assert_eq!(
            diags[0].span.lo,
            src.find('*').unwrap() as u32,
            "{src}: the diag sits at the star"
        );
        let items = ast.root().items(ast);
        assert!(
            matches!(items[0], ItemRef::Import(_)),
            "{src}: the edge survives: {items:?}"
        );
    }
    // the edge survives beside its neighbours — never a fence
    let src = "import * from \"ink\";\nfunction f() -> nil { }\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert_eq!(diags.len(), 1, "one diag: {diags:?}");
    assert_eq!(diags[0].message, STAR_MSG);
    let items = ast.root().items(ast);
    assert!(
        items.len() >= 2 && matches!(items[0], ItemRef::Import(_)),
        "the edge survives: {items:?}"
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

#[test]
fn an_import_at_a_statement_head_is_refused_once_and_the_body_survives() {
    // the statement grammar refuses the heads: ONE diag at the
    // keyword's own span, the line fenced IN the block, and the
    // body's other statements parse whole — module scope never sees
    // the line
    for (src, head, msg, want) in [
        (
            "function f() {\n    import { A } from \"ink\";\n    let x = 1;\n    return;\n}\n",
            "import",
            IMPORT_SCOPE_MSG,
            vec!["Error", "Let", "Return"],
        ),
        (
            "function f() {\n    export { A } from \"ink\";\n    let x = 1;\n    return;\n}\n",
            "export",
            EXPORT_SCOPE_MSG,
            vec!["Error", "Let", "Return"],
        ),
        (
            "function f() {\n    export * as x from \"ink\";\n    let x = 1;\n}\n",
            "export",
            EXPORT_SCOPE_MSG,
            vec!["Error", "Let"],
        ),
        // the namespace clause at a statement head
        (
            "function f() {\n    import * as x from \"ink\";\n    let x = 1;\n}\n",
            "import",
            IMPORT_SCOPE_MSG,
            vec!["Error", "Let"],
        ),
        // a `public`-led declaration: the member dial is no statement
        // head (P3b)
        (
            "function f() {\n    public const y: int32 = 1;\n    let x = 1;\n}\n",
            "public",
            PUBLIC_STMT_MSG,
            vec!["Error", "Let"],
        ),
        // the bare heads — nothing follows the keyword yet
        (
            "function f() { import; }\n",
            "import",
            IMPORT_SCOPE_MSG,
            vec!["Error"],
        ),
        (
            "function f() { import }\n",
            "import",
            IMPORT_SCOPE_MSG,
            vec!["Error"],
        ),
        (
            "function f() { export; }\n",
            "export",
            EXPORT_SCOPE_MSG,
            vec!["Error"],
        ),
        (
            "function f() { export }\n",
            "export",
            EXPORT_SCOPE_MSG,
            vec!["Error"],
        ),
        (
            "function f() { public; }\n",
            "public",
            PUBLIC_STMT_MSG,
            vec!["Error"],
        ),
        (
            "function f() { public }\n",
            "public",
            PUBLIC_STMT_MSG,
            vec!["Error"],
        ),
    ] {
        let (doc, diags) = parse(src);
        let ast = doc.ast();
        assert_eq!(diags.len(), 1, "{src:?}: one diag, no cascade: {diags:?}");
        assert_eq!(diags[0].message, msg, "{src:?}: the law's sentence");
        let at = src.rfind(head).unwrap() as u32;
        assert_eq!(diags[0].span.lo, at, "{src:?}: the diag sits at the head");
        assert_eq!(
            diags[0].span.hi,
            at + head.len() as u32,
            "{src:?}: the keyword's own span"
        );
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

#[test]
fn specifier_shapes() {
    // the specifier law's table — the one validation, on the decoded
    // text, asked once by the grammar at the literal
    let ok = [
        ("@", SpecKind::Root),
        ("@/a/b/c", SpecKind::FromRoot),
        ("./a", SpecKind::Relative),
        ("../a/c", SpecKind::Relative),
        ("./", SpecKind::Relative),
        ("ink", SpecKind::Bare),
        ("builtin", SpecKind::Bare),
    ];
    for (text, want) in ok {
        assert_eq!(spec_kind(text), Ok(want), "{text}");
    }
    for bad in ["", "nope rut", "a:b", "/abs", "pkg/"] {
        let err = spec_kind(bad).unwrap_err();
        assert!(
            err.contains("an import specifier is"),
            "{bad}: the Err names the four shapes: {err}"
        );
    }
    // and the parser pins the same table at the specifier's span: a
    // malformed literal draws P8 — spec_kind's Err, once
    let src = "import { A } from \"nope rut\";\n";
    let (_, diags) = parse(src);
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(
        diags[0].message,
        spec_kind("nope rut").unwrap_err(),
        "P8 is the Err"
    );
    assert_eq!(
        diags[0].span.lo,
        src.find('"').unwrap() as u32,
        "the diag sits at the literal"
    );
}

#[test]
fn an_edge_missing_its_pieces_diagnoses() {
    // P9 — the edge's pieces, each refused once at the piece that is
    // missing; the fixed-text rows are byte pins, the {found} rows
    // pin the sentence's head
    for (src, want) in [
        (
            "import { A } \"ink\";\n",
            "expected `from` before the specifier",
        ),
        (
            "import { A } from ink;\n",
            "expected an import specifier (a string literal)",
        ),
        ("import { , } from \"ink\";\n", "expected an imported name"),
        (
            "import * as from \"ink\";\n",
            "expected a namespace name after `as`",
        ),
        (
            "import { A as } from \"ink\";\n",
            "expected an alias after `as`",
        ),
    ] {
        let (_, diags) = parse(src);
        assert!(!diags.is_empty(), "{src:?}: the missing piece is diagnosed");
        assert!(
            diags[0].message.starts_with(want),
            "{src:?}: {}: {:?}",
            want,
            diags[0].message
        );
    }
    // the trailing comma is legal clause shape
    let (_, diags) = parse("import { A, } from \"ink\";\n");
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn an_unclosed_import_list_is_a_partial_edge() {
    // the edge's partial rung: the list being typed is a real node at
    // the cursor, `closed` false — never a fence
    let src = "import { A, B, \n";
    let (doc, diags) = parse(src);
    assert!(!diags.is_empty(), "the missing closer is diagnosed");
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Import(h) = items[0] else {
        panic!("the partial edge expected, items: {items:?}");
    };
    let d = h.get(ast);
    assert!(!d.closed, "the list is open");
    let rut_ast::ImportClause::Named(names) = &d.clause else {
        panic!("a named clause, got {:?}", d.clause);
    };
    let nms: Vec<&str> = names.iter().map(|n| doc.text(n.name.span)).collect();
    assert_eq!(nms, vec!["A", "B"], "the names typed so far ride the node");
    assert!(
        ast.is_incomplete(h.any()),
        "the node is the frame's partial rung"
    );
    assert!(
        !items.iter().any(|i| matches!(i, ItemRef::Error(_))),
        "never a fence: {items:?}"
    );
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
    let src = "function f() {\n    import { A } from \"ink\";\n    export { B } from \"ink\";\n    let x = 1;\n}\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    let msgs: Vec<&str> = diags.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(msgs, vec![IMPORT_SCOPE_MSG, EXPORT_SCOPE_MSG]);
    let stmts = &first_fn_body(ast).get(ast).stmts;
    assert_eq!(stmts.len(), 3, "{stmts:?}");
    assert!(matches!(stmts[0], StmtRef::Error(_)), "{stmts:?}");
    assert!(matches!(stmts[1], StmtRef::Error(_)), "{stmts:?}");
    assert!(matches!(stmts[2], StmtRef::Let(_)), "{stmts:?}");
}

#[test]
fn an_import_in_a_nested_block_is_fenced_in_that_block() {
    // every block is a statement list of its own: the fence lands in
    // the block that spelled the head, and the outer body keeps its
    // statements whole
    let src =
        "function f() {\n    if (true) { import { A } from \"ink\"; }\n    let g = function () { export { B } from \"ink\"; };\n    \
               while (false) { import { C } from \"ink\"; }\n    async { export { D } from \"ink\"; };\n}\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    let msgs: Vec<&str> = diags.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(
        msgs,
        vec![
            IMPORT_SCOPE_MSG,
            EXPORT_SCOPE_MSG,
            IMPORT_SCOPE_MSG,
            EXPORT_SCOPE_MSG
        ],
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
fn an_import_in_a_method_body_is_refused_once_and_the_method_survives() {
    // a body method's block is a statement list like any other
    let src =
        "struct S {\n    a: int32,\n    function m(self) {\n        import { A } from \"ink\";\n \
                   let x = 1;\n    }\n}\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert_eq!(diags.len(), 1, "one diag, no cascade: {diags:?}");
    assert_eq!(diags[0].message, IMPORT_SCOPE_MSG);
    assert_eq!(diags[0].span.lo, src.rfind("import").unwrap() as u32);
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
fn the_items_around_a_refused_import_survive() {
    // the old cascade killed the fn's block and swallowed the file's
    // tail at module scope (the next fn parsed as a fence, silently);
    // now the line is the fn's own fence and nothing else moves
    let src = "import { A } from \"ink\";\nfunction f() { import { A } from \"ink\"; }\nfunction g() { return 1; }\nimport { B } from \"ink\";\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].message, IMPORT_SCOPE_MSG);
    let items = ast.root().items(ast);
    assert_eq!(items.len(), 4, "{items:?}");
    assert!(matches!(items[0], ItemRef::Import(_)), "{items:?}");
    assert!(matches!(items[1], ItemRef::Fn(_)), "{items:?}");
    assert!(matches!(items[2], ItemRef::Fn(_)), "{items:?}");
    assert!(matches!(items[3], ItemRef::Import(_)), "{items:?}");
}

#[test]
fn an_import_clause_in_a_struct_body_is_refused_once_and_the_members_survive() {
    // the struct body's field grammar would misread the clause as a
    // field (four diags, none naming the law); the clause — the
    // keyword and its specifier — is refused ONCE at the keyword and
    // fenced in the field list; the members around it parse whole
    for (src, msg, head) in [
        (
            "struct S {\n    import { A } from \"ink\";\n    a: int32,\n    function m(self) { }\n}\n",
            IMPORT_SCOPE_MSG,
            "import",
        ),
        // the member keyword is refused by the top-level law
        (
            "struct S {\n    export { A } from \"ink\";\n    a: int32,\n}\n",
            EXPORT_SCOPE_MSG,
            "export",
        ),
        (
            "struct S {\n    a: int32,\n    import { A } from \"ink\";\n    function m(self) { }\n}\n",
            IMPORT_SCOPE_MSG,
            "import",
        ),
        ("struct S { import; }\n", IMPORT_SCOPE_MSG, "import"),
    ] {
        let (_, diags) = parse(src);
        assert_eq!(diags.len(), 1, "{src:?}: one diag, no cascade: {diags:?}");
        assert_eq!(diags[0].message, msg, "{src:?}: the law's sentence");
        assert_eq!(
            diags[0].span.lo,
            src.rfind(head).unwrap() as u32,
            "{src:?}: the diag sits at the head"
        );
    }
    // the unterminated line — the import refusal plus the struct's own
    // missing closer (the opener-owns-closer law)
    let src = "struct S {\n    import {\n";
    let (_, diags) = parse(src);
    assert_eq!(diags.len(), 2, "two truthful rows: {diags:?}");
    assert_eq!(diags[0].message, IMPORT_SCOPE_MSG);
    let brace = src.find('{').unwrap() as u32;
    assert_eq!(diags[1].message, UNCLOSED_BRACE_MSG, "{diags:?}");
    assert_eq!((diags[1].span.lo, diags[1].span.hi), (brace, brace + 1));
    // two clauses, two refusals
    let (doc, diags) =
        parse("struct S {\n    import { A } from \"ink\";\n    import { B } from \"ink\";\n    a: int32,\n}\n");
    assert_eq!(diags.len(), 2, "{diags:?}");
    // the field list: the fences, then the surviving field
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
    // the refusal reads an import CLAUSE (`import` plus its clause) —
    // a field merely NAMED `use` (or `from`) stays a field: the words
    // are ordinary identifiers now, and a bare `use` missing its type
    // is the ordinary field error
    for src in [
        "struct S { use: int32 }\n",
        "struct S { public use: int32 }\n",
        "struct S { from: int32 }\n",
    ] {
        let (_, diags) = parse(src);
        assert!(diags.is_empty(), "{src:?}: {diags:?}");
    }
    let (_, diags) = parse("struct S { use; }\n");
    assert!(
        diags.iter().all(|d| d.message != IMPORT_SCOPE_MSG),
        "no law diag without a clause: {diags:?}"
    );
}

#[test]
fn use_in_expression_position_is_still_a_name() {
    // the law refuses the STATEMENT HEAD only — `use` in expression
    // position stays the ordinary path the checker resolves (and
    // refuses); the binding-name law is gone with the keyword: `use`
    // names a binding clean
    for src in [
        "function f() { let x = use; }\n",
        "function f() { return use; }\n",
        "function f() { let use = 1; }\n",
    ] {
        let (_, diags) = parse(src);
        assert!(diags.is_empty(), "{src:?}: {diags:?}");
    }
}

#[test]
fn a_star_in_a_brace_list_is_refused_and_skipped() {
    // P5 inside a named list — refused at the star and skipped as a
    // list member: the idents on both sides survive, the list closes,
    // the node is COMPLETE, and the item behind the list survives
    for (src, want_names, want_vis) in [
        ("import { A, * } from \"ink\";\n", vec!["A"], Vis::Self_),
        ("import { *, B } from \"ink\";\n", vec!["B"], Vis::Self_),
        (
            "import { A, *, B } from \"ink\";\n",
            vec!["A", "B"],
            Vis::Self_,
        ),
        ("import { * } from \"ink\";\n", Vec::new(), Vis::Self_),
        ("export { * } from \"ink\";\n", Vec::new(), Vis::Pub),
    ] {
        let (doc, diags) = parse(src);
        let ast = doc.ast();
        assert_eq!(diags.len(), 1, "{src}: one diag, no cascade: {diags:?}");
        assert_eq!(diags[0].message, STAR_MSG, "{src}: the law's sentence");
        assert_eq!(
            diags[0].span.lo,
            src.find('*').unwrap() as u32,
            "{src}: the diag sits at the star"
        );
        let items = ast.root().items(ast);
        let ItemRef::Import(h) = items[0] else {
            panic!("{src}: expected an import edge, got {:?}", items[0]);
        };
        let d = h.get(ast);
        let rut_ast::ImportClause::Named(names) = &d.clause else {
            panic!("{src}: a named clause, got {:?}", d.clause);
        };
        let nms: Vec<&str> = names.iter().map(|n| doc.text(n.name.span)).collect();
        assert_eq!(nms, want_names, "{src}: the idents around the star");
        assert!(d.closed, "{src}: the list closes");
        assert!(!ast.is_incomplete(h.any()), "{src}: the node is complete");
        assert_eq!(d.vis(), want_vis, "{src}: the vis");
        assert!(
            !items.iter().any(|i| matches!(i, ItemRef::Error(_))),
            "{src}: the item behind the list survives: {items:?}"
        );
    }
}

#[test]
fn an_empty_list_binds_nothing_and_reaches_the_file() {
    // the empty clause IS the leaf-less edge: it parses clean under
    // both keywords, binds nothing, and invents nothing
    for (src, want_vis) in [
        ("import { } from \"ink\";\n", Vis::Self_),
        ("export { } from \"ink\";\n", Vis::Pub),
    ] {
        let (doc, diags) = parse(src);
        let ast = doc.ast();
        assert!(
            diags.is_empty(),
            "{src}: a leaf-less edge is clean: {diags:?}"
        );
        let items = ast.root().items(ast);
        let ItemRef::Import(h) = items[0] else {
            panic!("{src}: expected an import edge, got {:?}", items[0]);
        };
        let d = h.get(ast);
        let rut_ast::ImportClause::Named(names) = &d.clause else {
            panic!("{src}: a named clause, got {:?}", d.clause);
        };
        assert!(names.is_empty(), "{src}: no binding was invented");
        assert!(d.closed, "{src}: the empty list closed");
        assert!(!ast.is_incomplete(h.any()), "{src}: the edge is complete");
        assert_eq!(d.vis(), want_vis, "{src}");
    }
}

#[test]
fn use_and_mod_are_ordinary_identifiers() {
    // `use` left the reserved table for `import`'s seat; `mod` was
    // never reserved again — both name bindings, params, and fns
    // clean, and a head that spells them draws the ordinary
    // expected-decl error that names the word
    let (_, diags) = parse(
        "function f(use: int32, mod: int32) -> int32 { let a = use; let b = mod; return a + b; }\n\
         function g() -> nil { let use = 1; let mod = 2; }\n",
    );
    assert!(
        diags.is_empty(),
        "`use`/`mod` must parse as identifiers: {diags:?}"
    );
    let (doc, diags) =
        parse("function use() -> int32 { return 1; }\nfunction mod() -> int32 { return 2; }\n");
    let ast = doc.ast();
    assert!(diags.is_empty(), "`use`/`mod` name fns clean: {diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Fn(h) = items[0] else {
        panic!("expected a function");
    };
    assert_eq!(doc.text(h.get(ast).name.span), "use");
    // at an item head both `use` and `mod` keep the one generic
    // unknown-declaration row
    let src = "use W { }\n";
    let (_, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one generic `use` row: {diags:?}");
    assert_eq!(diags[0].message, "expected a declaration, found `use`");
    assert_eq!(diags[0].span.lo, 0, "the row sits at the `use` keyword");

    let src = "mod W { }\n";
    let (_, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one generic `mod` row: {diags:?}");
    assert_eq!(
        diags[0].message, "expected a declaration, found `mod`",
        "`mod` stays an ordinary identifier at an item head"
    );
}

#[test]
fn public_super_is_the_ordinary_scope_error() {
    // P4 — `public(..)` at an item head is the generic member-modifier
    // refusal (no scope parse at all); `export(super)` keeps the scope error
    for src in [
        "public(super) type T = int64;\n",
        "public(mod) type T = int64;\n",
    ] {
        let (_, diags) = parse(src);
        assert!(
            diags.iter().any(|d| d.message
                == "`public` marks a struct member — a top-level declaration is exported with `export`"),
            "{src:?}: {diags:?}"
        );
    }
    let (_, diags) = parse("export(super) { A } from \"ink\";\n");
    assert!(
        diags
            .iter()
            .any(|d| d.message == "expected `pkg` in export(..)"),
        "{diags:?}"
    );
    // the surviving dial: `public(pkg)` on a member
    let (_, diags) = parse("struct C { public(pkg) n: int32; }\n");
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn mut_is_retired_an_ordinary_identifier_with_generic_let_recovery() {
    // the `mut` retirement law: `mut` left the keyword table — it is a
    // PLAIN identifier everywhere (a param, a binding, a use all parse
    // clean); `let mut x = 1` goes through the generic expect-`=`
    // recovery at `x`, and the next statement still parses clean.
    for (label, src) in [
        (
            "param named mut",
            "function f(mut: int32) -> int32 { return mut; }",
        ),
        ("binding named mut", "function f() -> nil { let mut = 5; }"),
    ] {
        let (_, diags) = parse(src);
        assert!(diags.is_empty(), "{label}: `mut` drew a diag: {diags:?}");
    }
    let src = "function f() -> nil { let mut x = 1; let y = 2; }";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one generic `let mut` row: {diags:?}");
    assert_eq!(diags[0].message, "expected `=`, found `x`");
    let x_at = src.find("x =").unwrap() as u32;
    assert_eq!(
        diags[0].span.lo, x_at,
        "the row sits at the following token"
    );
    assert_eq!(diags[0].span.hi, x_at + 1);
    let ast = doc.ast();
    let ItemRef::Fn(fh) = ast.root().items(ast)[0] else {
        panic!("expected the fn survivor");
    };
    let body = fh.get(ast).body.expect("the fn body survives");
    let stmts = &body.get(ast).stmts;
    assert_eq!(stmts.len(), 2, "generic let + next let: {stmts:?}");
    let StmtRef::Let(first) = stmts[0] else {
        panic!("the binding named `mut` is the generic first let: {stmts:?}");
    };
    assert_eq!(doc.text(first.get(ast).name.span), "mut");
    assert!(matches!(stmts[1], StmtRef::Let(_)), "{stmts:?}");
}

#[test]
fn inf_is_the_infinity_float_literal() {
    // D2: ident `inf` in EXPRESSION position folds to the infinity
    // float literal (the `true`/`false` precedent — no lexer keyword),
    // float64 always (D1, the family end-to-end); `-inf` is unary
    // negation on it (folded at the const lowering), and `inf` as a
    // NAME stays a plain ident — only expression position folds
    use rut_ast::lexer::token::FloatSuffix;
    use rut_ast::{ExprRef, Lit, StmtRef, UnOp};

    let (doc, diags) = parse("function f() -> nil { let a = inf; let b = -inf; }");
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let body = common::first_fn_body(ast);
    let stmts = body.get(ast).stmts.to_vec();
    let inf_lit = |e: ExprRef, what: &str| match e {
        ExprRef::Lit(lh) => match &lh.get(ast).lit {
            Lit::Float(bits, Some(FloatSuffix::F64)) => {
                assert_eq!(*bits, f64::INFINITY.to_bits(), "{what} carries inf bits");
            }
            l => panic!("{what} is the float64 infinity literal, got {l:?}"),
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
    let (doc, diags) = parse("function f() -> nil { let inf = 1.0; }");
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
    // position to the float64 NaN literal, `-nan` is ordinary unary
    // negation, and `nan` as a NAME stays a plain ident
    use rut_ast::lexer::token::FloatSuffix;
    use rut_ast::{ExprRef, Lit, StmtRef, UnOp};

    let (doc, diags) = parse("function f() -> nil { let a = nan; let b = -nan; }");
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let body = common::first_fn_body(ast);
    let stmts = body.get(ast).stmts.to_vec();
    let nan_lit = |e: ExprRef, what: &str| match e {
        ExprRef::Lit(lh) => match &lh.get(ast).lit {
            Lit::Float(bits, Some(FloatSuffix::F64)) => {
                assert!(f64::from_bits(*bits).is_nan(), "{what} carries NaN bits");
            }
            l => panic!("{what} is the float64 NaN literal, got {l:?}"),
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
    let (doc, diags) = parse("function f() -> nil { let nan = 1.0; }");
    let ast = doc.ast();
    assert!(diags.is_empty(), "{diags:?}");
    let body = common::first_fn_body(ast);
    match body.get(ast).stmts[0] {
        StmtRef::Let(h) => assert_eq!(doc.text(h.get(ast).name.span), "nan"),
        s => panic!("expected a let named `nan`, got {s:?}"),
    }
}

// ---- EOF delimiter closure and module-item recovery ----

#[test]
fn eof_unclosed_braces_diagnose_every_affected_form() {
    let cases: &[(&str, &str, usize)] = &[
        (
            "function body",
            "offer function main() {\n    let x = 1;\n",
            1,
        ),
        (
            "method body",
            "struct S {\n    function m(self) {\n        let x = 1;\n",
            2,
        ),
        (
            "if block",
            "function f() {\n    if (true) {\n        let x = 1;\n",
            2,
        ),
        (
            "while block",
            "function f() {\n    while (true) {\n        let x = 1;\n",
            2,
        ),
        (
            "for-c block",
            "function f() {\n    for (let i = 0; i < 3; i += 1) {\n        let x = 1;\n",
            2,
        ),
        (
            "for-of block",
            "function f(xs: [int32]) {\n    for (let x of xs) {\n        let y = x;\n",
            2,
        ),
        (
            "when arm block",
            "function f(n: int32) -> int32 {\n    when (n) {\n        1 -> {\n            let x = 1;\n",
            2,
        ),
        (
            "expression if block",
            "function f() -> int32 {\n    let x = if (true) {\n        1\n",
            2,
        ),
        (
            "async block",
            "function f() -> nil {\n    let x = async {\n        let y = 1;\n",
            2,
        ),
        (
            "lambda block",
            "function f() -> nil {\n    let g = function () {\n        let y = 1;\n",
            2,
        ),
        ("struct body", "struct S {\n    x: int32;\n", 1),
        (
            "interface body",
            "interface I {\n    function m(self);\n",
            1,
        ),
        (
            "intrinsic struct body",
            "intrinsic struct S {\n    function m(self) -> int32;\n",
            1,
        ),
        (
            "intrinsic primitive body",
            "intrinsic primitive map<K, V> {\n    function length(self) -> int32;\n",
            1,
        ),
    ];
    for (label, src, want) in cases {
        let (_, diags) = parse(src);
        assert!(!diags.is_empty(), "{label}: must diagnose");
        let unclosed: Vec<_> = diags
            .iter()
            .filter(|d| d.message == UNCLOSED_BRACE_MSG)
            .collect();
        assert_eq!(
            unclosed.len(),
            *want,
            "{label}: one row per consumed opener: {diags:?}"
        );
        for d in unclosed {
            let lo = d.span.lo as usize;
            assert_eq!(
                src.as_bytes().get(lo),
                Some(&b'{'),
                "{label}: anchored at the opener: {d:?}"
            );
            assert_eq!(d.span.hi, d.span.lo + 1, "{label}: the opener's span");
        }
    }
}

#[test]
fn a_missing_opening_brace_does_not_add_a_closer_row() {
    let src = "intrinsic primitive map<K, V>\n";
    let (_, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one row, no second closer row: {diags:?}");
    assert!(diags[0].message.contains("expected `{`"), "{diags:?}");
    assert!(
        diags.iter().all(|d| d.message != UNCLOSED_BRACE_MSG),
        "no closer row for a missing opener: {diags:?}"
    );
}

#[test]
fn the_swallow_shape_diagnoses_line_one_and_parses_helper_cleanly() {
    let src =
        "offer function main() {\n    let x = 1;\n\noffer function helper() {\n    let y = 2;\n}\n";
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    assert_eq!(diags.len(), 1, "no line-4 cascade: {diags:?}");
    assert_eq!(diags[0].message, UNCLOSED_BRACE_MSG);
    let opener = src.find('{').unwrap() as u32;
    assert_eq!((diags[0].span.lo, diags[0].span.hi), (opener, opener + 1));
    assert!(
        !src[..opener as usize].contains('\n'),
        "the row sits on line 1"
    );
    let helper = src.find("helper").unwrap() as u32;
    assert!(
        diags.iter().all(|d| d.span.lo != helper),
        "no cascade at helper: {diags:?}"
    );

    let items = ast.root().items(ast);
    assert_eq!(items.len(), 2, "{items:?}");
    let ItemRef::Fn(main) = items[0] else {
        panic!("main expected: {:?}", items[0]);
    };
    let main_body = main.get(ast).body.expect("main keeps its body");
    assert!(!main_body.get(ast).closed, "main stays open");
    assert!(ast.is_incomplete(main_body.any()));
    let ItemRef::Fn(helper_fn) = items[1] else {
        panic!("helper must parse as a normal item: {:?}", items[1]);
    };
    let h = helper_fn.get(ast);
    assert_eq!(doc.text(h.name.span), "helper");
    assert!(h.closed, "helper is a clean closed item");
    assert!(!ast.is_incomplete(helper_fn.any()));
}

#[test]
fn every_module_item_head_closes_an_open_block_and_parses_cleanly() {
    let tails = [
        "offer function helper() -> nil { return; }\n",
        "function helper() -> nil { return; }\n",
        "async function helper() -> nil { return; }\n",
        "host function helper() -> int32;\n",
        "host async function helper() -> int32;\n",
        "intrinsic function helper() -> nil;\n",
        "intrinsic struct S { }\n",
        "intrinsic primitive p { function f(self) -> int32; }\n",
        "struct S { x: int32 }\n",
        "interface I { function m(self); }\n",
        "enum E { A }\n",
        "type T = int32;\n",
        "import { A } from \"ink\";\n",
        "export function helper() -> nil { return; }\n",
    ];
    for tail in tails {
        let src = format!("offer function main() {{\n    let x = 1;\n{tail}");
        let (doc, diags) = parse(&src);
        let ast = doc.ast();
        assert_eq!(diags.len(), 1, "{tail:?}: one opener row: {diags:?}");
        assert_eq!(diags[0].message, UNCLOSED_BRACE_MSG);
        let opener = src.find('{').unwrap() as u32;
        assert_eq!((diags[0].span.lo, diags[0].span.hi), (opener, opener + 1));
        let items = ast.root().items(ast);
        assert_eq!(items.len(), 2, "{tail:?}: main + the next item: {items:?}");
        assert!(matches!(items[0], ItemRef::Fn(_)), "{tail:?}");
        assert!(
            !matches!(items[1], ItemRef::Error(_)),
            "{tail:?}: the next declaration parses whole: {:?}",
            items[1]
        );
    }
}
