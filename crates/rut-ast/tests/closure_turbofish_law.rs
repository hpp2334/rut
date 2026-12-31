//! The keyword-headed closure and turbofish generic law.
//!
//! Closures are `function (params) (-> Type)? { ... }` only; `=>` lexes
//! as `Eq` then `Gt` and no balancing scan remains. Value-position
//! generic arguments require the `::<...>` marker; type and pattern
//! positions keep direct `<...>`. Old value spellings parse as ordinary
//! comparison expressions, never as generics.

mod common;

use common::{first_fn_body, let_init, parse};

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::lexer::lex_normalized;
use rut_ast::lexer::token::Tok;
use rut_ast::{Ast, AstPrinter, Doc, ExprRef, ItemRef, PatRef, PathSeg, StmtRef, TyRef};

fn expr_of(expr: &str) -> (Doc, ExprRef, Vec<Diag>) {
    let src = format!("function f() -> nil {{ let x = {expr}; }}");
    let (doc, diags) = parse(&src);
    let e = let_init(doc.ast(), first_fn_body(doc.ast()));
    (doc, e, diags)
}

fn clean_expr(expr: &str) -> (Doc, ExprRef) {
    let (doc, e, diags) = expr_of(expr);
    assert!(diags.is_empty(), "`{expr}` must parse clean: {diags:?}");
    (doc, e)
}

/// A readable spelling of a type argument (names + nested generics),
/// enough to pin the exact generic arguments a path/type node carries.
fn ty_label(doc: &Doc, ty: TyRef) -> String {
    let ast = doc.ast();
    match ty {
        TyRef::Path(h) => {
            let mut out = String::new();
            for (i, seg) in h.get(ast).segs.iter().enumerate() {
                if i > 0 {
                    out.push_str("::");
                }
                out.push_str(doc.text(seg.name.span));
                if !seg.generics.is_empty() {
                    out.push('<');
                    let args: Vec<String> =
                        seg.generics.iter().map(|&g| ty_label(doc, g)).collect();
                    out.push_str(&args.join(", "));
                    out.push('>');
                }
            }
            out
        }
        TyRef::Array(h) => format!("[{}]", ty_label(doc, h.get(ast).elem)),
        TyRef::Opt(h) => format!("?{}", ty_label(doc, h.get(ast).inner)),
        TyRef::Tuple(h) => {
            let elems: Vec<String> = h.get(ast).elems.iter().map(|&t| ty_label(doc, t)).collect();
            format!("({})", elems.join(", "))
        }
        TyRef::Self_(_) => "Self".to_string(),
        TyRef::Fn(_) => "function".to_string(),
        TyRef::Union(_) => "union".to_string(),
        TyRef::Error(_) => "<error>".to_string(),
    }
}

fn seg_generics(doc: &Doc, seg: &PathSeg) -> Vec<String> {
    seg.generics.iter().map(|&g| ty_label(doc, g)).collect()
}

fn no_lambda(doc: &Doc) -> bool {
    !AstPrinter::json_of(doc).contains("\"kind\":\"Lambda\"")
}

fn no_generics(doc: &Doc) -> bool {
    !AstPrinter::json_of(doc).contains("\"generics\":")
}

#[test]
fn fat_arrow_is_not_a_token() {
    let (toks, diags, _, _) = lex_normalized("=>", false);
    assert!(diags.is_empty(), "lexer diags: {diags:?}");
    let kinds: Vec<&Tok> = toks.iter().map(|t| &t.tok).collect();
    assert_eq!(kinds, [&Tok::Eq, &Tok::Gt, &Tok::Eof]);

    let (toks, diags, _, _) = lex_normalized("->", false);
    assert!(diags.is_empty(), "lexer diags: {diags:?}");
    let kinds: Vec<&Tok> = toks.iter().map(|t| &t.tok).collect();
    assert_eq!(kinds, [&Tok::Arrow, &Tok::Eof]);
}

#[test]
fn closures_are_keyword_headed_and_block_bodied() {
    for (expr, want_params) in [
        ("function (x: int32) -> int32 { x + 1 }", 1),
        ("function () -> nil { nil }", 0),
    ] {
        let (doc, e) = clean_expr(expr);
        let ast = doc.ast();
        let ExprRef::Lambda(lh) = e else {
            panic!("`{expr}` must parse as a lambda, got {e:?}");
        };
        let l = lh.get(ast);
        assert_eq!(l.params.len(), want_params, "`{expr}` params");
        assert!(l.ret.is_some(), "`{expr}` keeps its return type");
        assert!(
            matches!(l.body, ExprRef::Block(_)),
            "`{expr}` is block-bodied"
        );
    }
}

#[test]
fn arrow_spelling_is_ordinary_syntax_never_a_lambda() {
    for expr in ["(x: int32) => x", "x => x", "(x: int32) => { x }"] {
        let (doc, _, diags) = expr_of(expr);
        assert!(!diags.is_empty(), "`{expr}` must diagnose: clean parse");
        assert!(no_lambda(&doc), "`{expr}` must not build a LambdaNode");
    }
}

#[test]
fn parens_are_grouping_and_tuple_never_lambda() {
    let (_, e) = clean_expr("(a)");
    assert!(matches!(e, ExprRef::Path(_)), "(a) is a grouping");

    let (_, e) = clean_expr("(a, b)");
    assert!(matches!(e, ExprRef::Tuple(_)), "(a, b) is a tuple");

    let (doc, _, diags) = expr_of("()");
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("expected an expression")),
        "() is the ordinary expression error: {diags:?}"
    );
    assert!(no_lambda(&doc), "() never builds a LambdaNode");
}

#[test]
fn turbofish_head_call_pins_head_generics() {
    let (doc, e) = clean_expr("Box::<int32>(1)");
    let ast = doc.ast();
    let ExprRef::Call(ch) = e else {
        panic!("expected a call, got {e:?}");
    };
    let ExprRef::Path(ph) = ch.get(ast).callee else {
        panic!("expected a path callee, got {:?}", ch.get(ast).callee);
    };
    let segs = &ph.get(ast).segs;
    assert_eq!(segs.len(), 1);
    assert_eq!(doc.text(segs[0].name.span), "Box");
    assert_eq!(seg_generics(&doc, &segs[0]), ["int32"]);
}

#[test]
fn turbofish_array_generic_argument() {
    let (doc, e) = clean_expr("decode_json::<[DocRow]>(doc)");
    let ast = doc.ast();
    let ExprRef::Call(ch) = e else {
        panic!("expected a call, got {e:?}");
    };
    let ExprRef::Path(ph) = ch.get(ast).callee else {
        panic!("expected a path callee");
    };
    let segs = &ph.get(ast).segs;
    assert_eq!(doc.text(segs[0].name.span), "decode_json");
    assert_eq!(seg_generics(&doc, &segs[0]), ["[DocRow]"]);
}

#[test]
fn turbofish_later_path_segment() {
    let (doc, e) = clean_expr("reflect::Value::of::<int32>(5)");
    let ast = doc.ast();
    let ExprRef::Call(ch) = e else {
        panic!("expected a call, got {e:?}");
    };
    let ExprRef::Path(ph) = ch.get(ast).callee else {
        panic!("expected a path callee");
    };
    let segs = &ph.get(ast).segs;
    let names: Vec<String> = segs
        .iter()
        .map(|s| doc.text(s.name.span).to_string())
        .collect();
    assert_eq!(names, ["reflect", "Value", "of"]);
    assert!(seg_generics(&doc, &segs[0]).is_empty());
    assert!(seg_generics(&doc, &segs[1]).is_empty());
    assert_eq!(seg_generics(&doc, &segs[2]), ["int32"]);
}

#[test]
fn turbofish_method_generics() {
    let (doc, e) = clean_expr("v.get::<int32>()");
    let ast = doc.ast();
    let ExprRef::Method(mh) = e else {
        panic!("expected a method call, got {e:?}");
    };
    let m = mh.get(ast);
    assert_eq!(
        m.member.map(|n| doc.text(n.span).to_string()),
        Some("get".to_string())
    );
    let gens: Vec<String> = m.generics.iter().map(|&g| ty_label(&doc, g)).collect();
    assert_eq!(gens, ["int32"]);
    assert!(m.args.is_empty());
}

#[test]
fn turbofish_record_literal_head() {
    let (doc, e) = clean_expr(r#"map::<string, int32>{ "a": 1 }"#);
    let ast = doc.ast();
    let ExprRef::Record(rh) = e else {
        panic!("expected a record literal, got {e:?}");
    };
    let TyRef::Path(th) = rh.get(ast).ty else {
        panic!("expected a path record head");
    };
    let segs = &th.get(ast).segs;
    assert_eq!(doc.text(segs[0].name.span), "map");
    assert_eq!(seg_generics(&doc, &segs[0]), ["string", "int32"]);
    assert_eq!(rh.get(ast).fields.len(), 1);
}

#[test]
fn turbofish_head_and_later_segment_together() {
    let (doc, e) = clean_expr("Option::<T>::Some(x)");
    let ast = doc.ast();
    let ExprRef::Call(ch) = e else {
        panic!("expected a call, got {e:?}");
    };
    let ExprRef::Path(ph) = ch.get(ast).callee else {
        panic!("expected a path callee");
    };
    let segs = &ph.get(ast).segs;
    assert_eq!(segs.len(), 2);
    assert_eq!(doc.text(segs[0].name.span), "Option");
    assert_eq!(seg_generics(&doc, &segs[0]), ["T"]);
    assert_eq!(doc.text(segs[1].name.span), "Some");
    assert!(seg_generics(&doc, &segs[1]).is_empty());
}

#[test]
fn turbofish_nested_angle_closers_split() {
    let (doc, e) = clean_expr("Box::<Box<int32>>(x)");
    let ast = doc.ast();
    let ExprRef::Call(ch) = e else {
        panic!("expected a call, got {e:?}");
    };
    let ExprRef::Path(ph) = ch.get(ast).callee else {
        panic!("expected a path callee");
    };
    let segs = &ph.get(ast).segs;
    assert_eq!(doc.text(segs[0].name.span), "Box");
    assert_eq!(seg_generics(&doc, &segs[0]), ["Box<int32>"]);
}

#[test]
fn old_value_generic_spelling_is_a_comparison_not_generics() {
    // `Box<int32>(1)` has no `::<` marker: `Box < int32` is a comparison
    // expression and no generic metadata lands on the value path. The
    // relational operator stays non-associative, so the following `>`
    // is the ordinary syntax error, never a generic closer.
    let (doc, e, diags) = expr_of("Box<int32>(1)");
    assert!(!diags.is_empty(), "the old spelling diagnoses: {diags:?}");
    assert!(no_generics(&doc), "no generic metadata for Box<int32>(1)");
    let ast = doc.ast();
    let ExprRef::Binary(bh) = e else {
        panic!("Box<int32>(1) must parse as a binary comparison, got {e:?}");
    };
    let b = bh.get(ast);
    assert_eq!(b.op, rut_ast::BinOp::Lt);
    let ExprRef::Path(lh) = b.lhs else {
        panic!("the comparison's left operand is the Box path");
    };
    let lhs_segs = &lh.get(ast).segs;
    assert_eq!(doc.text(lhs_segs[0].name.span), "Box");
    assert!(lhs_segs.iter().all(|s| s.generics.is_empty()));
    let ExprRef::Path(rh) = b.rhs else {
        panic!("the comparison's right operand is the int32 path");
    };
    let rhs_segs = &rh.get(ast).segs;
    assert_eq!(doc.text(rhs_segs[0].name.span), "int32");
    assert!(rhs_segs.iter().all(|s| s.generics.is_empty()));
}

#[test]
fn old_method_generic_spelling_records_no_generics() {
    let (doc, e, diags) = expr_of("v.get<int32>()");
    assert!(
        !diags.is_empty() || matches!(e, ExprRef::Binary(_) | ExprRef::Method(_)),
        "v.get<int32>() is ordinary syntax: {e:?} / {diags:?}"
    );
    assert!(
        no_generics(&doc),
        "v.get<int32>() must record no MethodNode/path generics"
    );
}

#[test]
fn old_record_generic_spelling_records_no_generics() {
    let (doc, e, diags) = expr_of(r#"map<string, int32>{ "a": 1 }"#);
    assert!(
        !diags.is_empty() || !matches!(e, ExprRef::Record(_)),
        "map<string, int32>{{..}} is no generic record literal: {e:?} / {diags:?}"
    );
    assert!(
        no_generics(&doc),
        "map<string, int32>{{..}} must record no head generics"
    );
}

#[test]
fn type_and_pattern_positions_keep_direct_angle_generics() {
    let (doc, diags) = parse("function f<T>(x: Box<T>) -> Box<T> { return x; }");
    let ast = doc.ast();
    assert!(
        diags.is_empty(),
        "type/decl generics parse clean: {diags:?}"
    );
    let items = ast.root().items(ast);
    let ItemRef::Fn(fh) = items[0] else {
        panic!("expected a fn item");
    };
    let f = fh.get(ast);
    assert_eq!(f.generics.len(), 1, "the declaration generic stays direct");
    let param_ty = match f.params[0] {
        rut_ast::ParamRef::Param(h) => h.get(ast).ty.expect("typed param"),
        ref p => panic!("expected a param, got {p:?}"),
    };
    assert_eq!(ty_label(&doc, param_ty), "Box<T>");
    let ret = f.ret.expect("return type");
    assert_eq!(ty_label(&doc, ret), "Box<T>");

    let (doc, diags) = parse("function g<T>(v: Foo<T>) -> T { when (v) { Foo<T> -> v } }");
    let ast = doc.ast();
    assert!(diags.is_empty(), "pattern generics parse clean: {diags:?}");
    let items = ast.root().items(ast);
    let ItemRef::Fn(fh) = items[0] else {
        panic!("expected a fn item");
    };
    let body = fh.get(ast).body.expect("body");
    let tail = body.get(ast).tail.expect("the when tail");
    let ExprRef::WhenExpr(wh) = tail else {
        panic!("expected a when tail, got {tail:?}");
    };
    let PatRef::Path(ph) = wh.get(ast).arms[0].get(ast).pats[0] else {
        panic!("expected a generic path pattern");
    };
    let segs = &ph.get(ast).segs;
    assert_eq!(doc.text(segs[0].name.span), "Foo");
    assert_eq!(seg_generics(&doc, &segs[0]), ["T"]);
}

#[test]
fn malformed_turbofish_reports_expected_gt() {
    let (_, diags) = parse("const x = Box::<int32");
    assert!(
        diags.iter().any(|d| d.message.contains("expected `>`")),
        "want the ordinary `expected `>`` diagnostic: {diags:?}"
    );
}

#[test]
fn explicit_generic_value_calls_still_parse_clean_across_shapes() {
    for src in [
        "Box::<int32>(1)",
        "Option::<int32>::Some(1)",
        "v.get::<int32>()",
        "map::<string, int32>{ \"a\": 1 }",
        "Box::<Box<int32>>(1)",
    ] {
        let (_, _, diags) = expr_of(src);
        assert!(diags.is_empty(), "`{src}` must parse clean: {diags:?}");
    }
}

#[test]
fn ast_type_surface_has_no_generic_recovery_metadata_for_old_spelling() {
    // A bare `Ident<...>` in value position is not a generic suffix: the
    // parsed tree's value paths stay generic-free even when the rest of
    // the statement diagnoses.
    let (doc, _, _) = expr_of("Box<int32>(1)");
    let ast: &Ast = doc.ast();
    let body = first_fn_body(ast);
    let StmtRef::Let(lh) = body.get(ast).stmts[0] else {
        panic!("expected a let statement");
    };
    let mut stack = vec![lh.get(ast).init];
    while let Some(e) = stack.pop() {
        if let ExprRef::Path(ph) = e {
            assert!(
                ph.get(ast).segs.iter().all(|s| s.generics.is_empty()),
                "a value path in `Box<int32>(1)` carries no generics"
            );
        }
        rut_ast::expr_children(ast, e, &mut |child| stack.push(child));
    }
}
