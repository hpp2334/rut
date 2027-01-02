//! The one entry's own gate — the pinned law fixtures from the plan
//! (ast-v2-typed-arenas.md, P1): the recovery ladder's three homes,
//! the flat/positional error views, the fail-fast read (`Doc::parse`
//! answers one tree; `ast.errors().first()` is the "a diag means
//! stop" verdict), docs-at-allocation, and the span×src join.
//! `Doc::parse` is the only parse entry.

use rut_ast::Doc;
use rut_ast::Interner;
use rut_ast::{ExprRef, FieldRef, ItemRef, MemberRef, ParamRef, StmtRef};

#[test]
fn the_first_diag_is_the_fail_fast_read() {
    // clean source: zero rows, and zero rows imply clean
    let doc = Doc::parse(
        "function main() -> nil {\n}\n".to_string(),
        &mut Interner::new(),
    );
    assert!(doc.ast().errors().is_empty());
    assert!(doc.ast().is_clean());

    // broken source: the FIRST diag is the fail-fast verdict
    let err = Doc::parse(
        "function main( -> nil {\n    let = ;\n}\n".to_string(),
        &mut Interner::new(),
    )
    .ast()
    .errors()
    .first()
    .cloned()
    .expect("fail-fast must stop at the first diag");
    assert!(!err.message.is_empty());

    // an unclosed brace is a diagnostic too: the first row refuses the source
    let err = Doc::parse(
        "offer function main() {\n    let x = 1;\n".to_string(),
        &mut Interner::new(),
    )
    .ast()
    .errors()
    .first()
    .cloned()
    .expect("the unclosed block carries its row");
    assert!(err.message.contains('}'), "{err:?}");
    assert!(err.message.contains("end of file"), "{err:?}");
}

// ---- the FENCED fixture: identity damage + the lex tier ----

#[test]
fn fenced_fixture_three_homes() {
    let src = concat!(
        "import { sqrt } from \"calc\";\n",
        "\n",
        "offer function main() -> nil {\n",
        "    let y = sqrt(2.0);\n",
        "    let = ;\n", // E1: broken STMT inside a good fn
        "    let z = 1;\n",
        "}\n",
        "\n",
        "function ( -> int64 {\n", // E2: `function (` is no declaration head (the one-head law)
        "    return 0;\n",
        "}\n",
        "\n",
        "/* never closed\n", // E3: LEX — unterminated comment
    );
    let doc = Doc::parse(src.to_string(), &mut Interner::new());
    let ast = doc.ast();

    assert!(!ast.is_clean());
    // the flat view carries every row, lex first
    let msgs: Vec<&str> = ast.errors().iter().map(|d| d.message.as_str()).collect();
    assert!(
        msgs.iter()
            .any(|m| m.contains("unterminated block comment")),
        "lex row present: {msgs:?}"
    );
    assert!(
        msgs.iter()
            .any(|m| m.contains("expected a declaration, found `function`")),
        "the nameless fn's row — `function (` is no declaration head: {msgs:?}"
    );
    assert!(
        !msgs.iter().any(|m| m.contains("expected a function name")),
        "the retired nameless-fn identity-damage row is gone: {msgs:?}"
    );

    // positional view: the three homes
    let items = ast.root().items(ast);
    let kinds: Vec<&str> = items
        .iter()
        .map(|i| match i {
            ItemRef::Import(_) => "import",
            ItemRef::Fn(_) => "function",
            ItemRef::Error(_) => "error",
            _ => "other",
        })
        .collect();
    // [0] the pre-seeded lex row, then the salvage, then the fence:
    // the balanced recovery consumes the whole nameless declaration
    // (params, body and its own `}`) as ONE fence — no inner `;` ever
    // strands a second `}` at module scope
    assert_eq!(
        kinds,
        vec!["error", "import", "function", "error"],
        "{kinds:?}"
    );

    // the good fn was salvaged WHOLE — its broken stmt is an in-block hole
    let ItemRef::Fn(fh) = items[2] else { panic!() };
    let f = fh.get(ast);
    let stmt_kinds: Vec<&str> = f
        .body
        .expect("the salvaged fn keeps its body")
        .get(ast)
        .stmts
        .iter()
        .map(|s| match s {
            StmtRef::Let(_) => "let",
            StmtRef::Error(_) => "error",
            _ => "other",
        })
        .collect();
    assert_eq!(stmt_kinds, vec!["let", "error", "let"], "{stmt_kinds:?}");

    // the nameless fn's ErrorNode: span covers the whole balanced
    // declaration, diags ride
    let ItemRef::Error(eh) = items[3] else {
        panic!()
    };
    let e = eh.get(ast);
    assert!(!e.diags.is_empty());
    assert!(
        e.span.text(doc.text(doc.span())).starts_with("function ("),
        "the fence covers the whole construct: {:?}",
        e.span.text(doc.text(doc.span()))
    );

    // the lex row's root-level home: pre-seeded, span at EOF
    let ItemRef::Error(lx) = items[0] else {
        panic!()
    };
    assert!(lx
        .get(ast)
        .span
        .text(doc.text(doc.span()))
        .contains("never closed"));
}

// ---- the RECOVERED fixture: part damage → member slots ----

#[test]
fn recovered_fixture_member_slots() {
    let src = concat!(
        "function f(x: , y: int64) -> int64 {\n", // broken PARAM beside a good one
        "    return y;\n",
        "}\n",
        "\n",
        "struct Pt {\n",
        "    x: int64;\n",
        "    :: float64;\n", // broken FIELD beside good ones
        "    y: int64;\n",
        "}\n",
    );
    let doc = Doc::parse(src.to_string(), &mut Interner::new());
    let ast = doc.ast();
    assert!(!ast.is_clean());

    let items = ast.root().items(ast);
    // the fn ALLOCATED despite its broken param
    let ItemRef::Fn(fh) = items[0] else {
        panic!("the fn must survive part damage: {:?}", items.len())
    };
    let f = fh.get(ast);
    let param_kinds: Vec<&str> = f
        .params
        .iter()
        .map(|p| match p {
            ParamRef::Param(_) => "param",
            ParamRef::SelfParam(_) => "self",
            ParamRef::Error(_) => "error",
        })
        .collect();
    assert_eq!(param_kinds, vec!["error", "param"], "{param_kinds:?}");

    // the struct ALLOCATED with its field hole beside the survivors
    let ItemRef::Struct(ch) = items[1] else {
        panic!()
    };
    let c = ch.get(ast);
    let field_kinds: Vec<&str> = c
        .fields
        .iter()
        .map(|f| match f {
            FieldRef::Field(_) => "field",
            FieldRef::Error(_) => "error",
        })
        .collect();
    assert_eq!(
        field_kinds,
        vec!["field", "error", "field"],
        "{field_kinds:?}"
    );
}

#[test]
fn enum_members_fence_in_the_list() {
    let src = "enum Color {\n    Red,\n    3,\n    Green,\n}\n";
    let doc = Doc::parse(src.to_string(), &mut Interner::new());
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Enum(eh) = items[0] else {
        panic!()
    };
    let kinds: Vec<&str> = eh
        .get(ast)
        .members
        .iter()
        .map(|m| match m {
            MemberRef::Member(_) => "member",
            MemberRef::Error(_) => "error",
        })
        .collect();
    assert_eq!(kinds, vec!["member", "error", "member"], "{kinds:?}");
    assert!(!ast.is_clean());
}

#[test]
fn over_cap_source_is_one_row_and_a_shallow_fenced_tree() {
    // over MAX_DEPTH: the FIRST diag is the one root cause ...
    let src = format!("const x = {}1{};\n", "(".repeat(100), ")".repeat(100));
    let err = Doc::parse(src.clone(), &mut Interner::new())
        .ast()
        .errors()
        .first()
        .cloned()
        .expect("the over-deep source carries its row");
    assert_eq!(err.message, "nesting too deep", "{err:?}");

    // ... while recovery still returns a shallow fenced tree, one row,
    // no ancestor `expected an expression` cascade.
    let doc = Doc::parse(src, &mut Interner::new());
    let ast = doc.ast();
    assert!(!ast.is_clean());
    let diags = ast.errors();
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.message == "nesting too deep")
            .count(),
        1,
        "one depth row: {diags:?}"
    );
    assert!(
        !diags
            .iter()
            .any(|d| d.message.contains("expected an expression")),
        "no cascade: {diags:?}"
    );
    let items = ast.root().items(ast);
    assert!(
        items.len() <= 2,
        "the root stays shallow (lex fence + item): {items:?}"
    );
    let fenced = items.iter().any(|it| match it {
        ItemRef::Error(_) => true,
        ItemRef::ModuleConst(h) => matches!(h.get(ast).init, ExprRef::Error(_)),
        _ => false,
    });
    assert!(
        fenced,
        "the over-deep construct is a fence, not a deep tree"
    );
    let _ = rut_ast::AstPrinter::json_of(&doc);
}

// ---- docs at allocation + the span×src join ----

#[test]
fn docs_ride_the_tree_and_views_borrow() {
    let src = "// adds one\nfunction inc(x: int64) -> int64 { x + 1 }\n";
    let doc = Doc::parse(src.to_string(), &mut Interner::new());
    let ast = doc.ast();
    let text = doc.text(doc.span());
    let items = ast.root().items(ast);
    let ItemRef::Fn(h) = items[0] else { panic!() };
    let f = h.get(ast);
    assert_eq!(
        f.doc.lines(text).collect::<Vec<_>>(),
        vec![" adds one"],
        "the ordinary comment interior keeps its leading space"
    );
    // the name verdict — recorded, not recovered
    assert_eq!(f.name.span.text(text), "inc");
    // spans are exact: the fn ends at its own `}`
    assert!(f.span.text(text).ends_with("}"), "{:?}", f.span.text(text));

    // docs are ALWAYS on (the editor law baked into the parse lane):
    // a second parse of the same source attaches the same chain
    let doc2 = Doc::parse(src.to_string(), &mut Interner::new());
    let ItemRef::Fn(h2) = doc2.ast().root().items(doc2.ast())[0] else {
        panic!()
    };
    assert_eq!(
        h2.get(doc2.ast())
            .doc
            .lines(doc2.text(doc2.span()))
            .collect::<Vec<_>>(),
        vec![" adds one"],
        "the chain is deterministic across parses"
    );
    assert!(doc2.ast().is_clean());
}

#[test]
fn the_doc_owns_the_raw_text() {
    // raw input is preserved byte-for-byte; spans index the raw text
    // (including lone CR line breaks) and line geometry is raw-offset
    let raw = "function main() -> nil {\r}\r\n";
    let doc = Doc::parse(raw.to_string(), &mut Interner::new());
    assert_eq!(doc.text(doc.span()), raw, "raw text preserved verbatim");
    assert!(doc.ast().is_clean(), "{:?}", doc.ast().errors());
    let items = doc.ast().root().items(doc.ast());
    assert_eq!(items.len(), 1, "{items:?}");
    let ItemRef::Fn(h) = items[0] else { panic!() };
    let f = h.get(doc.ast());
    assert_eq!(
        f.span.text(raw),
        "function main() -> nil {\r}",
        "the fn span slices raw bytes including the lone CR"
    );
    let brace = raw.find('}').unwrap() as u32;
    let len = raw.len() as u32;
    assert_eq!(doc.line_of(brace), 1, "the lone CR opens line 2");
    assert_eq!(doc.line_of(len), 2, "the CRLF opens the empty last line");
    assert_eq!(doc.text(doc.line_span(0)), "function main() -> nil {\r");
    assert_eq!(doc.text(doc.line_span(1)), "}\r\n");
    assert_eq!(doc.line_span(2), rut_ast::lexer::span::Span::new(len, len));
}

#[test]
fn broken_init_is_a_slot_not_a_lost_let() {
    // `let a = 2 + ;` — the LET survives; only the missing RHS is the hole
    let doc = Doc::parse(
        "function f() -> nil {\n    let a = 2 + ;\n    let b = 1;\n}\n".to_string(),
        &mut Interner::new(),
    );
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Fn(h) = items[0] else { panic!() };
    let stmts = &h
        .get(ast)
        .body
        .expect("the fn keeps its body")
        .get(ast)
        .stmts;
    let StmtRef::Let(lh) = stmts[0] else {
        panic!("the let survived")
    };
    let l = lh.get(ast);
    // the plan's recovered shape: the Binary completed — only its
    // missing RHS is the hole
    match l.init {
        ExprRef::Binary(bh) => {
            assert!(
                matches!(bh.get(ast).rhs, ExprRef::Error(_)),
                "the rhs is the hole: {:?}",
                bh.get(ast).rhs
            );
        }
        ref e => panic!("the let survived with its binary: {e:?}"),
    }
    assert!(matches!(stmts[1], StmtRef::Let(_)));
}

// ---- the raw-source law: CRLF is preserved with raw spans ----

/// A runnable fixture — a comment, a module const, a string literal, a
/// call: the equivalence must cover docs, token text, and spans.
const EQUIV_SRC: &str = concat!(
    "// the answer\n",
    "const ANSWER = 42;\n",
    "\n",
    "offer function main() -> nil {\n",
    "    let s = \"hi\";\n",
    "    print(s);\n",
    "}\n",
);

/// the tree AND every node span, as data — the JSON carries the
/// span pair per node, so equal renders mean equal trees AND spans
fn tree_spans(doc: &Doc) -> String {
    rut_ast::AstPrinter::json_of(doc)
}

#[test]
fn the_crlf_twin_preserves_raw_text_and_spans() {
    let crlf = EQUIV_SRC.replace('\n', "\r\n");
    assert!(crlf.contains("\r\n"), "the twin is really CRLF");
    let lf = Doc::parse(EQUIV_SRC.to_string(), &mut Interner::new());
    let twin = Doc::parse(crlf.clone(), &mut Interner::new());
    assert!(lf.ast().is_clean(), "{:?}", lf.ast().errors());
    assert!(twin.ast().is_clean(), "{:?}", twin.ast().errors());
    // raw CRLF is the artifact: the Doc text is the raw input, never the
    // LF original
    assert_eq!(twin.text(twin.span()), crlf);
    assert_ne!(twin.text(twin.span()), lf.text(lf.span()));
    // the token/tree shape is the same program, but its raw spans are not
    // falsely equated with the LF twin's spans
    let twin_toks: Vec<_> = twin.tokens_in(twin.span()).iter().map(|t| &t.tok).collect();
    let lf_toks: Vec<_> = lf.tokens_in(lf.span()).iter().map(|t| &t.tok).collect();
    assert_eq!(twin_toks, lf_toks, "same token spelling sequence");
    assert_eq!(
        twin.ast().root().items(twin.ast()).len(),
        lf.ast().root().items(lf.ast()).len()
    );
    assert_ne!(
        tree_spans(&twin),
        tree_spans(&lf),
        "raw CRLF offsets shift spans; never the LF spans"
    );
    // spans index the raw text: the const's exact raw slice and a token
    // after CRLF at its raw byte offset
    let items = twin.ast().root().items(twin.ast());
    let ItemRef::ModuleConst(h) = items[0] else {
        panic!()
    };
    assert_eq!(
        h.get(twin.ast()).span.text(twin.text(twin.span())),
        "const ANSWER = 42;",
        "the const ends at its own `;` in raw text"
    );
    let fn_lo = crlf.find("function main").unwrap() as u32;
    let toks = twin.tokens_in(rut_ast::lexer::span::Span::new(fn_lo, fn_lo + 8));
    assert!(
        toks.iter()
            .any(|t| t.span.lo == fn_lo && t.span.text(&crlf) == "function"),
        "the token after CRLF spans its raw offset: {toks:?}"
    );
}

#[test]
fn a_lone_cr_is_one_raw_line_break() {
    // a lone CR (no following LF) is one raw line break: the raw text is
    // preserved, the parse is clean, and the raw line geometry/lines
    // match the CR breaks
    let lone = "function f() -> nil {\r    return 1;\r}\r";
    let doc = Doc::parse(lone.to_string(), &mut Interner::new());
    assert!(doc.ast().is_clean(), "{:?}", doc.ast().errors());
    assert_eq!(doc.text(doc.span()), lone, "raw lone-CR text preserved");
    let items = doc.ast().root().items(doc.ast());
    let ItemRef::Fn(h) = items[0] else { panic!() };
    assert_eq!(
        h.get(doc.ast()).span.text(lone),
        "function f() -> nil {\r    return 1;\r}",
        "the fn span slices raw bytes and ends at its own closing brace"
    );
    let ret = lone.find("return").unwrap() as u32;
    let close = lone.find('}').unwrap() as u32;
    let len = lone.len() as u32;
    assert_eq!(doc.line_of(ret), 1, "the first lone CR opens line 2");
    assert_eq!(doc.line_of(close), 2, "the second lone CR opens line 3");
    assert_eq!(doc.line_of(len), 3, "the trailing lone CR opens line 4");
    assert_eq!(doc.text(doc.line_span(0)), "function f() -> nil {\r");
    assert_eq!(doc.text(doc.line_span(1)), "    return 1;\r");
    assert_eq!(doc.text(doc.line_span(2)), "}\r");
    assert_eq!(doc.line_span(3), rut_ast::lexer::span::Span::new(len, len));
    // same token spelling sequence as the LF twin (only raw offsets differ)
    let lf = Doc::parse(
        "function f() -> nil {\n    return 1;\n}\n".to_string(),
        &mut Interner::new(),
    );
    let lone_toks: Vec<_> = doc.tokens_in(doc.span()).iter().map(|t| &t.tok).collect();
    let lf_toks: Vec<_> = lf.tokens_in(lf.span()).iter().map(|t| &t.tok).collect();
    assert_eq!(lone_toks, lf_toks);
    assert_eq!(
        tree_spans(&doc),
        tree_spans(&lf),
        "single-byte lone-CR and LF breaks give identical node offsets while raw text differs"
    );
}
