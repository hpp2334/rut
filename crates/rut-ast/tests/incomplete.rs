//! The Incomplete rung and the `self`/`Self` node kinds — the tree
//! always has a REAL node at the cursor: the parser emits the partial
//! shape (absent slots) where it used to fence, and the receiver/type
//! spellings are their own kinds. The verdicts here are the pins the
//! lsp consumers walk through (`node_at` → `ancestors` → `downcast`).

mod common;

use common::parse;
use rut_ast::lexer::span::Span;

use rut_ast::{AnyHandle, ExprRef, ItemRef, MethodNode, StmtRef, TreeIndex, TyRef};

fn let_init_of(src: &str) -> (rut_ast::Doc, ExprRef) {
    let (doc, diags) = parse(src);
    assert!(
        diags.is_empty(),
        "fixture must parse clean: {src:?} -> {diags:?}"
    );
    let ast = doc.ast();
    let init = first_let_init(ast);
    (doc, init)
}

/// the first `let` initializer, free fn or body method
fn first_let_init(ast: &rut_ast::Ast) -> ExprRef {
    for i in ast.root().items(ast) {
        match *i {
            ItemRef::Fn(h) => {
                let Some(fb) = h.get(ast).body else { continue };
                for s in &fb.get(ast).stmts {
                    if let StmtRef::Let(l) = s {
                        return l.get(ast).init;
                    }
                }
            }
            ItemRef::Struct(h) => {
                if let Some(e) = first_method_let(ast, &h.get(ast).methods) {
                    return e;
                }
            }
            _ => {}
        }
    }
    panic!("no fn/let in the module")
}

fn first_method_let(ast: &rut_ast::Ast, methods: &[rut_ast::MethodRef]) -> Option<ExprRef> {
    for m in methods {
        let rut_ast::MethodRef::Method(mh) = m else {
            continue;
        };
        let b = mh.get(ast).body?;
        for s in &b.get(ast).stmts {
            if let StmtRef::Let(l) = s {
                return Some(l.get(ast).init);
            }
        }
    }
    None
}

// ---- the self / Self node kinds ----

#[test]
fn self_is_its_own_expr_kind_not_a_path() {
    let (doc, init) = let_init_of(
        "struct C { r: int32; function m(self) -> int32 { let x = self.r; return x; } }\n",
    );
    let ast = doc.ast();
    let ExprRef::Field(f) = init else {
        panic!("field access expected")
    };
    let d = f.get(ast);
    assert!(matches!(d.recv, ExprRef::Self_(_)), "{:?}", d.recv);
    let ExprRef::Self_(s) = d.recv else {
        unreachable!()
    };
    let sd = s.get(ast);
    assert_eq!(doc.text(sd.span), "self");
}

#[test]
fn self_ty_is_its_own_type_kind() {
    let (doc, _) = let_init_of(
        "struct C { r: int32; function m(self) -> Self { let x = self.r; return x; } }\n",
    );
    let ast = doc.ast();
    for i in ast.root().items(ast) {
        if let ItemRef::Struct(h) = *i {
            for m in &h.get(ast).methods {
                let rut_ast::MethodRef::Method(mh) = m else {
                    continue;
                };
                let md = mh.get(ast);
                let Some(r) = md.ret else {
                    panic!("ret expected")
                };
                assert!(matches!(r, TyRef::Self_(_)), "{r:?}");
                assert_eq!(doc.text(r.span(ast)), "Self");
                return;
            }
        }
    }
    panic!("no struct in the module");
}

#[test]
fn self_literal_head_is_the_self_ty_kind() {
    let (doc, init) = let_init_of(
        "struct C { r: int32; function m(self) -> Self { let x = Self { r: 1 }; return x.r; } }\n",
    );
    let ast = doc.ast();
    let ExprRef::Record(s) = init else {
        panic!("record literal expected: {:?}", init)
    };
    assert!(matches!(s.get(ast).ty, TyRef::Self_(_)));
}

// ---- the Incomplete rung ----

#[test]
fn a_missing_member_is_a_partial_method_node_at_the_cursor() {
    // `let x = obj.` — the member is being typed: the tree keeps the
    // METHOD shape with an absent member, the span covers the partial
    // region, and one diag still reports the gap
    let src = "function f(obj: C) -> int32 { let x = obj.; return 0; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "the member gap is still one diag");
    assert!(diags[0].message.contains("member name"), "{:?}", diags);
    let ast = doc.ast();
    let index = TreeIndex::build(ast);
    for i in ast.root().items(ast) {
        if let ItemRef::Fn(h) = *i {
            let Some(fb) = h.get(ast).body else { continue };
            if let StmtRef::Let(l) = fb.get(ast).stmts[0] {
                let ExprRef::Method(m) = l.get(ast).init else {
                    panic!("partial method expected: {:?}", l.get(ast).init)
                };
                let d = m.get(ast);
                assert!(d.member.is_none(), "the member slot is absent");
                assert!(d.rparen.is_none());
                // the span covers `obj.` — the consumer probe is the
                // byte BEFORE the cursor (the last typed byte): the
                // dot's own byte lands the walk on the partial node
                let dot = src.find("obj.").map(|i| i as u32 + 4).unwrap();
                let at = index.node_at(dot - 1).expect("a real node at the cursor");
                assert!(at.is::<MethodNode>(), "{:?}", at.kind);
                assert!(ast.is_incomplete(at));
                return;
            }
        }
    }
    panic!("no fn/let in the module");
}

// ---- the member law: a member name rides its dot's line ----

/// the shared shape: the rung init of the FIRST let, the fn's stmt
/// list, and the dot's own byte (the consumer's cursor probe).
/// `recv_dot` is the receiver-plus-dot spelling to locate (`"obj."`)
fn trailing_dot_rung(
    src: &str,
    recv_dot: &str,
) -> (rut_ast::Doc, Vec<rut_ast::lexer::diag::Diag>, u32) {
    let (doc, diags) = parse(src);
    let ast = doc.ast();
    let index = TreeIndex::build(ast);
    let Some(ItemRef::Fn(h)) = ast.root().items(ast).first() else {
        panic!("function expected")
    };
    let fb = h.get(ast).body.expect("the body parsed");
    let StmtRef::Let(l) = &fb.get(ast).stmts[0] else {
        panic!("let expected, got {:?}", fb.get(ast).stmts[0])
    };
    let ExprRef::Method(m) = l.get(ast).init else {
        panic!("partial method expected: {:?}", l.get(ast).init)
    };
    assert!(
        m.get(ast).member.is_none(),
        "the member slot is absent: {:?}",
        m.get(ast).member
    );
    let dot = src
        .find(recv_dot)
        .map(|i| i as u32 + recv_dot.len() as u32 - 1)
        .unwrap();
    let at = index.node_at(dot).expect("a real node at the dot");
    assert!(at.is::<MethodNode>(), "{:?}", at.kind);
    (doc, diags, dot)
}

#[test]
fn a_member_at_column_zero_on_the_next_line_is_refused_at_the_dot() {
    // The line predicate includes a line start exactly at `member_lo`:
    // a member name at column 0 of the next line is off the dot's line
    // exactly like the indented shape.
    for sep in ["\n", "\r\n", "\r"] {
        for member in ["z", " z", "    z"] {
            let src = format!("function f() -> nil {{ let x = y.{sep}{member}; }}");
            let (doc, diags) = parse(&src);
            assert_eq!(diags.len(), 2, "{src:?}: {diags:?}");
            let dot = src.find('.').unwrap() as u32;
            assert_eq!(
                diags[0].message, "a member name must stay on its '.''s line",
                "{src:?}: {diags:?}"
            );
            assert_eq!(diags[0].span, Span::new(dot, dot + 1), "{src:?}");
            assert_eq!(
                diags[1].message, "expected `;`, found `z`",
                "{src:?}: {diags:?}"
            );
            let _ = doc;
        }
    }

    // The same-line shape still parses clean.
    let src = "function f() -> nil { let x = y.z; }";
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ItemRef::Fn(fh) = ast.root().items(ast)[0] else {
        panic!("fn expected");
    };
    let fb = fh.get(ast).body.expect("body");
    let StmtRef::Let(binding) = fb.get(ast).stmts[0] else {
        panic!("let expected");
    };
    let ExprRef::Field(field) = binding.get(ast).init else {
        panic!("field access expected");
    };
    assert_eq!(doc.text(field.get(ast).name.span), "z");
}

#[test]
fn a_reserved_head_after_a_trailing_dot_is_the_rung_and_the_follower_parses_whole() {
    // `obj.` at end-of-line, the follower's head `const` on the next
    // line — the reserved refusal fires (the binding_name precedent:
    // a reserved word never names a member) and the follower keeps its
    // head. The old grammar swallowed `const` as the member name and
    // re-shaped the statement below into an Assign
    let src =
        "function f(obj: C) -> int32 {\n    let x = obj.\n    const y = 1;\n    return x;\n}\n";
    let (doc, diags, _) = trailing_dot_rung(src, "obj.");
    assert_eq!(diags.len(), 2, "{diags:?}");
    assert_eq!(
        diags[0].message, "expected a member name, found `const`",
        "the reserved refusal, spanned at the keyword"
    );
    let kw = src.find("const").unwrap() as u32;
    assert_eq!(
        diags[0].span,
        Span::new(kw, kw + 5),
        "the reserved refusal, spanned at the keyword"
    );
    assert_eq!(
        diags[1].message, "expected `;`, found `const`",
        "the honest `;` gap of the statement being typed"
    );
    // the follower statement parsed whole: a `const` binding, then the
    // return
    let ast = doc.ast();
    let stmts = &ast
        .root()
        .items(ast)
        .first()
        .and_then(|i| match *i {
            ItemRef::Fn(h) => h.get(ast).body,
            _ => None,
        })
        .expect("the body parsed")
        .get(ast)
        .stmts;
    let StmtRef::Let(follow) = &stmts[1] else {
        panic!("the follower lost its head: {:?}", stmts[1])
    };
    assert!(follow.get(ast).is_const);
    assert!(matches!(&stmts[2], StmtRef::Return(_)), "{:?}", stmts[2]);
}

#[test]
fn an_ident_led_follower_after_a_trailing_dot_is_the_rung_named_at_the_dot() {
    // the ident-led follower (`log.info(..)` below): the line refusal
    // names the law, SPANNED AT THE DOT — the old grammar swallowed
    // `log` cleanly (zero diags, still no completion)
    let src =
        "function f(obj: C) -> int32 {\n    let x = obj.\n    log.info(\"hi\");\n    return x;\n}\n";
    let (doc, diags, dot) = trailing_dot_rung(src, "obj.");
    assert_eq!(diags.len(), 2, "{diags:?}");
    assert_eq!(
        diags[0].span,
        Span::new(dot, dot + 1),
        "the diag sits at the dot"
    );
    assert_eq!(
        diags[0].message,
        "a member name must stay on its '.''s line"
    );
    // the follower statement parsed whole — the member call with its
    // head AND its member
    let ast = doc.ast();
    let stmts = &ast
        .root()
        .items(ast)
        .first()
        .and_then(|i| match *i {
            ItemRef::Fn(h) => h.get(ast).body,
            _ => None,
        })
        .expect("the body parsed")
        .get(ast)
        .stmts;
    let StmtRef::Expr(follow) = &stmts[1] else {
        panic!("the follower lost its head: {:?}", stmts[1])
    };
    let ExprRef::Method(call) = follow else {
        panic!("the member call expected: {follow:?}")
    };
    let member = call.get(ast).member.expect("the follower kept its member");
    assert_eq!(doc.text(member.span), "info");
}

#[test]
fn a_same_line_member_parses_exactly_as_before_the_law() {
    // the control: same-line members keep today's shapes, and a
    // receiver on an earlier line is NOT the mid-typing edge — the
    // predicate compares the member to its DOT, never to the receiver
    let (doc, diags) = parse(
        "function f(obj: C) -> int32 {\n    let a = obj.field;\n    let b = obj\n        .method();\n    return a;\n}\n",
    );
    assert!(diags.is_empty(), "same-line members parse clean: {diags:?}");
    let ast = doc.ast();
    let body = ast
        .root()
        .items(ast)
        .first()
        .and_then(|i| match *i {
            ItemRef::Fn(h) => h.get(ast).body,
            _ => None,
        })
        .expect("the body parsed");
    let stmts = &body.get(ast).stmts;
    let StmtRef::Let(a) = &stmts[0] else {
        panic!("let expected")
    };
    let ExprRef::Field(field) = a.get(ast).init else {
        panic!("field access expected: {:?}", a.get(ast).init)
    };
    assert_eq!(doc.text(field.get(ast).name.span), "field");
    let StmtRef::Let(b) = &stmts[1] else {
        panic!("let expected")
    };
    let ExprRef::Method(call) = b.get(ast).init else {
        panic!("member call expected: {:?}", b.get(ast).init)
    };
    let d = call.get(ast);
    let member = d.member.expect("the chained member parses");
    assert_eq!(doc.text(member.span), "method");
    assert!(d.rparen.is_some(), "the call closed");
    assert!(!ast.is_incomplete(call.any()));
}

#[test]
fn the_tuple_index_rides_the_same_line_predicate() {
    // `.0` on its dot's line parses exactly as before the law …
    let (doc, diags) =
        parse("function f(t: (int32, int32)) -> int32 {\n    let a = t.0;\n    return a;\n}\n");
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let stmts = &ast
        .root()
        .items(ast)
        .first()
        .and_then(|i| match *i {
            ItemRef::Fn(h) => h.get(ast).body,
            _ => None,
        })
        .expect("the body parsed")
        .get(ast)
        .stmts;
    let StmtRef::Let(l) = &stmts[0] else {
        panic!("let expected")
    };
    let ExprRef::Field(field) = l.get(ast).init else {
        panic!("tuple index expected: {:?}", l.get(ast).init)
    };
    assert_eq!(doc.text(field.get(ast).name.span), "0");

    // the index NAME is the TOKEN's own slice (verbatim): the member
    // records the int token's span, so the printer/formatter render
    // the written digits — `007` stays `007` where the interner used
    // to re-render the decoded integer as `7`
    let (doc, diags) =
        parse("function f(t: (int32, int32)) -> int32 {\n    let a = t.007;\n    return a;\n}\n");
    assert!(diags.is_empty(), "{diags:?}");
    let ast = doc.ast();
    let ExprRef::Field(field) = (match &ast
        .root()
        .items(ast)
        .first()
        .and_then(|i| match *i {
            ItemRef::Fn(h) => h.get(ast).body,
            _ => None,
        })
        .expect("the body parsed")
        .get(ast)
        .stmts[0]
    {
        StmtRef::Let(l) => l.get(ast).init,
        other => panic!("tuple index expected: {other:?}"),
    }) else {
        panic!("tuple index expected")
    };
    assert_eq!(
        doc.text(field.get(ast).name.span),
        "007",
        "the member renders its TOKEN slice, verbatim"
    );

    // … and a later-line index is the same mid-typing shape: the rung,
    // the index never swallowed, the diag at the dot
    let src =
        "function f(t: (int32, int32)) -> int32 {\n    let a = t.\n    0;\n    return a;\n}\n";
    let (doc, diags, dot) = trailing_dot_rung(src, "t.");
    assert_eq!(diags.len(), 2, "{diags:?}");
    assert_eq!(diags[0].span, Span::new(dot, dot + 1));
    assert_eq!(
        diags[0].message,
        "a member name must stay on its '.''s line"
    );
    let ast = doc.ast();
    let stmts = &ast
        .root()
        .items(ast)
        .first()
        .and_then(|i| match *i {
            ItemRef::Fn(h) => h.get(ast).body,
            _ => None,
        })
        .expect("the body parsed")
        .get(ast)
        .stmts;
    // the `0` stayed a statement of its own
    let StmtRef::Expr(zero) = &stmts[1] else {
        panic!("the index was swallowed: {:?}", stmts[1])
    };
    assert_eq!(doc.text(zero.span(ast)), "0");
    assert!(matches!(&stmts[2], StmtRef::Return(_)), "{:?}", stmts[2]);
}

#[test]
fn a_missing_generic_close_is_the_lt_opener_row_and_the_next_let_survives() {
    let src =
        "function f() {\n    let m = map::<string, int32;\n    let y = 2;\n    return y;\n}\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one located row: {diags:?}");
    let lt = src.find("::<").unwrap() as u32 + 2;
    assert_eq!(diags[0].span, Span::new(lt, lt + 1));
    assert_eq!(diags[0].message, "expected '>' to close type arguments");
    let ast = doc.ast();
    let body = ast
        .root()
        .items(ast)
        .first()
        .and_then(|i| match *i {
            ItemRef::Fn(h) => h.get(ast).body,
            _ => None,
        })
        .expect("the body parsed");
    let stmts = &body.get(ast).stmts;
    // THE let rung: the failed init keeps the binding — a real
    // `LetStmt` whose init is the Error slot
    let StmtRef::Let(h) = &stmts[0] else {
        panic!("the let keeps its node: {:?}", stmts[0]);
    };
    assert!(
        matches!(h.get(ast).init, ExprRef::Error(_)),
        "the init is the Error slot: {:?}",
        h.get(ast).init
    );
    let StmtRef::Let(next) = &stmts[1] else {
        panic!("the next let must survive: {:?}", stmts[1]);
    };
    assert_eq!(doc.text(next.get(ast).name.span), "y");
}

#[test]
fn an_unclosed_call_records_the_absent_rparen() {
    let src = "function f(g: function(int32) -> int32) -> int32 { let x = g(1; return 0; }\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "the missing `)` is still one diag");
    let ast = doc.ast();
    for i in ast.root().items(ast) {
        if let ItemRef::Fn(h) = *i {
            let Some(fb) = h.get(ast).body else { continue };
            if let StmtRef::Let(l) = fb.get(ast).stmts[0] {
                let ExprRef::Call(c) = l.get(ast).init else {
                    panic!("call expected: {:?}", l.get(ast).init)
                };
                let d = c.get(ast);
                assert_eq!(d.args.len(), 1);
                assert!(d.rparen.is_none(), "the closer is absent");
                assert!(ast.is_incomplete(c.any()));
                return;
            }
        }
    }
    panic!("no fn/let in the module");
}

#[test]
fn a_closed_call_is_complete_with_the_rparen_span() {
    let (doc, init) = let_init_of(
        "function f(g: function(int32) -> int32) -> int32 { let x = g(1); return x; }\n",
    );
    let ast = doc.ast();
    let ExprRef::Call(c) = init else {
        panic!("call expected")
    };
    let d = c.get(ast);
    let rp = d.rparen.expect("the closer's span");
    assert_eq!(doc.text(rp), ")");
    assert!(!ast.is_incomplete(c.any()));
}

#[test]
fn a_member_call_keeps_its_member_when_only_the_args_fail() {
    // `obj.m(` — the member parsed, the args never will: the partial
    // METHOD shape carries the member for the resolver doors
    let src = "function f(obj: C) -> int32 { let x = obj.m(; return 0; }\n";
    let (doc, diags) = parse(src);
    assert!(!diags.is_empty(), "the arg gap is diagnosed");
    let ast = doc.ast();
    for i in ast.root().items(ast) {
        if let ItemRef::Fn(h) = *i {
            let Some(fb) = h.get(ast).body else { continue };
            if let StmtRef::Let(l) = fb.get(ast).stmts[0] {
                let ExprRef::Method(m) = l.get(ast).init else {
                    panic!("partial method expected: {:?}", l.get(ast).init)
                };
                let d = m.get(ast);
                let member = d.member.expect("the member parsed");
                assert_eq!(doc.text(member.span), "m");
                assert_eq!(doc.text(member.span), "m");
                assert!(d.rparen.is_none());
                assert!(ast.is_incomplete(m.any()));
                return;
            }
        }
    }
    panic!("no fn/let in the module");
}

#[test]
fn an_unclosed_import_list_is_a_partial_edge() {
    // the edge at the typing edge — the partial rung keeps the names
    // typed so far, `closed` false, never a fence
    let src = "import { A, \nlet ok = 1;\n";
    let (doc, diags) = parse(src);
    assert!(!diags.is_empty(), "the missing closer is diagnosed");
    let ast = doc.ast();
    let index = TreeIndex::build(ast);
    let items = ast.root().items(ast);
    let Some(ItemRef::Import(u)) = items.iter().find(|i| matches!(i, ItemRef::Import(_))) else {
        panic!("partial edge expected, items: {items:?}")
    };
    let d = u.get(ast);
    let rut_ast::ImportClause::Named(names) = &d.clause else {
        panic!("a named clause, got {:?}", d.clause);
    };
    assert_eq!(doc.text(names[0].name.span), "A");
    assert!(!d.closed);
    assert!(ast.is_incomplete(u.any()));
    // the cursor probe (the byte before the typing edge) lands on the
    // node — the consumer convention `node_at(pos - 1)`
    let pos = src.find('\n').unwrap() as u32;
    let at = index.node_at(pos - 1).expect("a real node at the cursor");
    assert!(
        index.ancestors(at).any(|h| h.is::<rut_ast::ImportNode>()),
        "the edge is an ancestor of the cursor: {:?}",
        at.kind
    );
}

#[test]
fn closed_edges_are_complete() {
    let parse_clean = |src: &str| {
        let (doc, diags) = parse(src);
        assert!(diags.is_empty(), "{src:?} -> {diags:?}");
        doc
    };
    let d = parse_clean("import { A, B } from \"p\";\n");
    let ast = d.ast();
    for i in ast.root().items(ast) {
        if let ItemRef::Import(u) = *i {
            assert!(!ast.is_incomplete(u.any()));
            assert!(u.get(ast).closed, "the list closed");
        }
    }
    let d = parse_clean("import * as grid from \"@/layout/grid\";\n");
    let ast = d.ast();
    for i in ast.root().items(ast) {
        if let ItemRef::Import(u) = *i {
            assert!(!ast.is_incomplete(u.any()));
            assert!(u.get(ast).closed);
        }
    }
}

#[test]
fn a_refused_star_is_the_partial_rung() {
    // the bare `*` takes the frame's partial rung: the edge kept, no
    // binding, the node INCOMPLETE — and a real node sits at the star
    // for the cursor's walk (the consumer convention `node_at(pos - 1)`)
    let src = "import * from \"p\";\n";
    let (doc, diags) = parse(src);
    assert_eq!(diags.len(), 1, "one diag: {diags:?}");
    let ast = doc.ast();
    let index = TreeIndex::build(ast);
    let items = ast.root().items(ast);
    let Some(ItemRef::Import(u)) = items.iter().find(|i| matches!(i, ItemRef::Import(_))) else {
        panic!("a partial edge expected, items: {items:?}")
    };
    assert!(
        ast.is_incomplete(u.any()),
        "the star is no clause: incomplete"
    );
    let star = src.find('*').unwrap() as u32;
    let at = index.node_at(star).expect("a real node at the star");
    assert!(
        index.ancestors(at).any(|h| h.is::<rut_ast::ImportNode>()),
        "the edge is an ancestor of the star: {:?}",
        at.kind
    );
    // inside a brace list the star is skipped and the list closes —
    // the node is COMPLETE
    for src in [
        "import { * } from \"p\";\n",
        "import { A, * } from \"p\";\n",
    ] {
        let (doc, diags) = parse(src);
        assert_eq!(diags.len(), 1, "{src}: one diag: {diags:?}");
        let ast = doc.ast();
        let items = ast.root().items(ast);
        let Some(ItemRef::Import(u)) = items.iter().find(|i| matches!(i, ItemRef::Import(_)))
        else {
            panic!("{src}: an edge expected, items: {items:?}")
        };
        assert!(
            !ast.is_incomplete(u.any()),
            "{src}: the list closed, so the edge is complete"
        );
    }
}

#[test]
fn complete_kinds_answer_not_incomplete() {
    let (doc, _) = let_init_of(
        "function f(g: function(int32) -> int32) -> int32 { let x = g(1); return x; }\n",
    );
    let ast = doc.ast();
    let index = TreeIndex::build(ast);
    // the module spine: nothing incomplete in a clean tree
    let h: AnyHandle = ast.root().any();
    let mut seen = 0u32;
    for a in index.ancestors(h) {
        seen += 1;
        assert!(!ast.is_incomplete(a), "{:?} is incomplete", a.kind);
    }
    assert!(seen > 0);
}

// ---- the opener-owns-closer law: open braces stay incomplete AND diagnose ----

const UNCLOSED_BRACE_MSG: &str = "unclosed `{` — expected `}` before end of file";

fn assert_unclosed_diag(src: &str, opener: u32) {
    let (_, diags) = parse(src);
    assert!(!diags.is_empty(), "{src:?}: must diagnose");
    let row = diags
        .iter()
        .find(|d| d.message == UNCLOSED_BRACE_MSG)
        .unwrap_or_else(|| panic!("{src:?}: missing unclosed-brace row: {diags:?}"));
    assert!(row.message.contains('}'), "{row:?}");
    assert!(row.message.contains("end of file"), "{row:?}");
    assert_eq!(
        (row.span.lo, row.span.hi),
        (opener, opener + 1),
        "{src:?}: anchored at the opener"
    );
    let fail = rut_ast::Doc::parse(src.to_string(), &mut rut_ast::Interner::new());
    assert!(
        !fail.ast().errors().is_empty(),
        "{src:?}: fail-fast refuses the source"
    );
}

#[test]
fn an_unclosed_block_at_eof_is_diagnosed_and_still_incomplete() {
    let src = "offer function main() {\n    let x = 1;\n";
    let opener = src.find('{').unwrap() as u32;
    assert_unclosed_diag(src, opener);

    let (doc, _) = parse(src);
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Fn(h) = items[0] else {
        panic!("the fn survives: {items:?}");
    };
    let body = h.get(ast).body.expect("the partial body");
    assert!(!body.get(ast).closed, "EOF did not close the block");
    assert!(ast.is_incomplete(body.any()));

    // the clean closed counterpart stays diag-free
    let closed = "offer function main() {\n    let x = 1;\n}\n";
    let (_, diags) = parse(closed);
    assert!(diags.is_empty(), "closed counterpart clean: {diags:?}");
}

#[test]
fn an_unclosed_struct_body_at_eof_is_diagnosed_and_still_incomplete() {
    let src = "struct S {\n    x: int32;\n";
    let opener = src.find('{').unwrap() as u32;
    assert_unclosed_diag(src, opener);

    let (doc, _) = parse(src);
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Struct(h) = items[0] else {
        panic!("the struct survives: {items:?}");
    };
    assert!(!h.get(ast).closed, "EOF did not close the body");
    assert!(ast.is_incomplete(h.any()));

    let closed = "struct S {\n    x: int32;\n}\n";
    let (_, diags) = parse(closed);
    assert!(diags.is_empty(), "closed counterpart clean: {diags:?}");
}

#[test]
fn an_unclosed_interface_body_at_eof_is_diagnosed_and_still_incomplete() {
    let src = "interface I {\n    function m(self);\n";
    let opener = src.find('{').unwrap() as u32;
    assert_unclosed_diag(src, opener);

    let (doc, _) = parse(src);
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Interface(h) = items[0] else {
        panic!("the interface survives: {items:?}");
    };
    assert!(!h.get(ast).closed, "EOF did not close the body");
    assert!(ast.is_incomplete(h.any()));

    let closed = "interface I {\n    function m(self);\n}\n";
    let (_, diags) = parse(closed);
    assert!(diags.is_empty(), "closed counterpart clean: {diags:?}");
}

#[test]
fn an_unclosed_intrinsic_struct_body_at_eof_is_diagnosed_and_still_incomplete() {
    let src = "intrinsic struct S {\n    function m(self) -> int32;\n";
    let opener = src.find('{').unwrap() as u32;
    assert_unclosed_diag(src, opener);

    let (doc, _) = parse(src);
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Struct(h) = items[0] else {
        panic!("the intrinsic struct survives: {items:?}");
    };
    assert!(!h.get(ast).closed, "EOF did not close the body");
    assert!(ast.is_incomplete(h.any()));

    let closed = "intrinsic struct S {\n    function m(self) -> int32;\n}\n";
    let (_, diags) = parse(closed);
    assert!(diags.is_empty(), "closed counterpart clean: {diags:?}");
}

#[test]
fn an_unclosed_intrinsic_primitive_body_at_eof_is_diagnosed_and_still_incomplete() {
    let src = "intrinsic primitive map<K, V> {\n    function length(self) -> int32;\n";
    let opener = src.find('{').unwrap() as u32;
    assert_unclosed_diag(src, opener);

    let (doc, _) = parse(src);
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::Primitive(h) = items[0] else {
        panic!("the primitive survives: {items:?}");
    };
    assert!(!h.get(ast).closed, "EOF did not close the body");
    assert!(ast.is_incomplete(h.any()));

    let closed = "intrinsic primitive map<K, V> {\n    function length(self) -> int32;\n}\n";
    let (_, diags) = parse(closed);
    assert!(diags.is_empty(), "closed counterpart clean: {diags:?}");
}

#[test]
fn nested_unclosed_if_yields_one_diagnostic_per_opener() {
    let src = "offer function main() {\n    if (true) {\n        let x = 1;\n";
    let (doc, diags) = parse(src);
    let unclosed: Vec<_> = diags
        .iter()
        .filter(|d| d.message == UNCLOSED_BRACE_MSG)
        .collect();
    assert_eq!(unclosed.len(), 2, "one row per opener: {diags:?}");
    let openers: Vec<u32> = src.match_indices('{').map(|(i, _)| i as u32).collect();
    for row in unclosed {
        assert_eq!(row.span.hi, row.span.lo + 1);
        assert!(
            openers.contains(&row.span.lo),
            "row at an opener: {:?}",
            row.span
        );
    }
    // both blocks stay incomplete
    let ast = doc.ast();
    let ItemRef::Fn(h) = ast.root().items(ast)[0] else {
        panic!()
    };
    let outer = h.get(ast).body.expect("the fn body");
    assert!(!outer.get(ast).closed);
    assert!(ast.is_incomplete(outer.any()));
    let inner = outer.get(ast).stmts.iter().find_map(|s| match s {
        StmtRef::If(i) => Some(i.get(ast).then),
        _ => None,
    });
    let inner = inner.expect("the if branch survives");
    assert!(!inner.get(ast).closed);
    assert!(ast.is_incomplete(inner.any()));

    let closed = "offer function main() {\n    if (true) {\n        let x = 1;\n    }\n}\n";
    let (_, diags) = parse(closed);
    assert!(diags.is_empty(), "closed counterpart clean: {diags:?}");
}
