//! The borrowed-token-cursor law (L1): the parser reads one immutable
//! token window (`&[Token]`), models a split `>>` with pending virtual
//! cursor state (never rewriting the stream), and advances span-only.

mod common;

use common::{first_fn_body, let_init, parse};

use rut_ast::lexer::lexer::lex_normalized;
use rut_ast::lexer::source::Edit;
use rut_ast::lexer::span::Span;
use rut_ast::lexer::token::Tok;
use rut_ast::{AstPrinter, Doc, ExprRef, Interner, ItemRef, TyRef};

fn doc(src: &str) -> Doc {
    Doc::parse(src.to_string(), &mut Interner::new())
}

fn clean(src: &str) -> Doc {
    let (doc, diags) = parse(src);
    assert!(diags.is_empty(), "`{src}` must parse clean: {diags:?}");
    doc
}

fn module_const_ty(doc: &Doc, index: usize) -> TyRef {
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let ItemRef::ModuleConst(h) = items[index] else {
        panic!("item {index} is not a module const: {:?}", items[index]);
    };
    h.get(ast).ty.expect("a typed module const")
}

#[test]
fn record_turbofish_literal_keeps_exact_head_and_argument_spans() {
    let src = "function f() { let r = a::Box::<int32> { v: 1 }; }";
    let doc = clean(src);
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let init = let_init(ast, body);
    let ExprRef::Record(rh) = init else {
        panic!("expected a record literal, got {init:?}");
    };
    let rec = rh.get(ast);
    assert_eq!(doc.text(rec.span), "a::Box::<int32> { v: 1 }");
    let TyRef::Path(th) = rec.ty else {
        panic!("expected a path head");
    };
    let path = th.get(ast);
    let lo = src.find("a::Box").unwrap() as u32;
    let hi = lo + "a::Box::<int32>".len() as u32;
    assert_eq!(path.span, Span::new(lo, hi), "the head's exact span");
    let names: Vec<&str> = path.segs.iter().map(|s| doc.text(s.name.span)).collect();
    assert_eq!(names, ["a", "Box"]);
    assert_eq!(doc.text(path.segs[1].generics[0].span(ast)), "int32");
    assert_eq!(rec.fields.len(), 1);
}

#[test]
fn nested_shr_closers_consume_two_virtual_gts_with_exact_spans() {
    let src = "function f() { let x = Box::<Box<int32>>(nil); }";
    let doc = clean(src);
    let ast = doc.ast();
    let body = first_fn_body(ast);
    let init = let_init(ast, body);
    let ExprRef::Call(ch) = init else {
        panic!("expected a call, got {init:?}");
    };
    let ExprRef::Path(ph) = ch.get(ast).callee else {
        panic!("expected a path callee");
    };
    let path = ph.get(ast);
    assert_eq!(doc.text(path.span), "Box::<Box<int32>>");
    let first_gt = src.find(">>").unwrap() as u32;
    assert_eq!(
        path.span.hi,
        first_gt + 2,
        "the outer `>` is the second half of the split `Shr`"
    );
    let inner = path.segs[0].generics[0];
    let TyRef::Path(inner_h) = inner else {
        panic!("expected a nested path argument");
    };
    let inner_path = inner_h.get(ast);
    assert_eq!(doc.text(inner_path.span), "Box<int32>");
    assert_eq!(
        inner_path.span.hi,
        first_gt + 1,
        "the inner `>` is the first half of the split `Shr`"
    );
    assert_eq!(doc.text(inner_path.segs[0].name.span), "Box");
    assert_eq!(doc.text(inner_path.segs[0].generics[0].span(ast)), "int32");
}

#[test]
fn tuple_array_and_generic_type_closers_keep_exact_spans() {
    let src = "\
const a: Box<Box<int32>> = nil;
const b: [Box<Box<int32>>] = nil;
const c: ([int32], Box<Box<int32>>) = nil;
";
    let doc = clean(src);
    let ast = doc.ast();

    // nested generic path in type position: a split `>>` closer
    let a = module_const_ty(&doc, 0);
    assert_eq!(
        a.span(ast),
        Span::new(
            src.find("Box<").unwrap() as u32,
            src.find("Box<Box<int32>>").unwrap() as u32 + "Box<Box<int32>>".len() as u32
        )
    );
    let TyRef::Path(ah) = a else {
        panic!("expected a path type");
    };
    assert_eq!(doc.text(ah.get(ast).span), "Box<Box<int32>>");
    let TyRef::Path(inner_h) = ah.get(ast).segs[0].generics[0] else {
        panic!("expected nested generic argument");
    };
    assert_eq!(doc.text(inner_h.get(ast).span), "Box<int32>");

    // array type wrapping the nested generic
    let b = module_const_ty(&doc, 1);
    let TyRef::Array(bh) = b else {
        panic!("expected an array type");
    };
    assert_eq!(doc.text(b.span(ast)), "[Box<Box<int32>>]");
    assert_eq!(doc.text(bh.get(ast).elem.span(ast)), "Box<Box<int32>>");

    // tuple type carrying an array element beside the nested generic
    let c = module_const_ty(&doc, 2);
    let TyRef::Tuple(ch) = c else {
        panic!("expected a tuple type");
    };
    assert_eq!(doc.text(c.span(ast)), "([int32], Box<Box<int32>>)");
    let elems = &ch.get(ast).elems;
    assert_eq!(doc.text(elems[0].span(ast)), "[int32]");
    assert_eq!(doc.text(elems[1].span(ast)), "Box<Box<int32>>");
}

#[test]
fn parse_window_leaves_the_lexed_token_stream_unchanged() {
    let src = "\
function f() {
    let x = Box::<Box<int32>>(nil);
    let r = a::Box::<int32> { v: 1 };
}
";
    let (lexed, lex_diags, _, _) = lex_normalized(src, false);
    assert!(lex_diags.is_empty(), "lexer diags: {lex_diags:?}");
    let doc = clean(src);
    assert_eq!(
        doc.tokens_in(doc.span()),
        lexed.as_slice(),
        "the parse window must not clone, rewrite, or insert tokens"
    );
    // the stream still carries the single lexed `Shr`, never two `Gt`s
    assert_eq!(
        doc.tokens_in(doc.span())
            .iter()
            .filter(|t| t.tok == Tok::Shr)
            .count(),
        1,
        "`>>` stays one Shr token in the document stream"
    );
}

#[test]
fn nested_closer_edit_equals_cold_parse() {
    let old =
        "function f() { let x = Box::<Box<int32>>(nil); let r = a::Box::<int32> { v: 1 }; }\n";
    let new = old
        .replace("Box<int32>>", "Box<uint64>>")
        .replace("v: 1", "v: 2");
    let mut edited = doc(old);
    edited.edit(Edit::between(old, &new), &mut Interner::new());
    let cold = doc(&new);
    assert_eq!(
        edited.tokens_in(edited.span()),
        cold.tokens_in(cold.span()),
        "edited token stream ≡ cold lex"
    );
    assert_eq!(
        AstPrinter::json_of(&edited),
        AstPrinter::json_of(&cold),
        "edited tree ≡ cold parse"
    );
    assert_eq!(
        edited.ast().errors(),
        cold.ast().errors(),
        "edited panel ≡ cold"
    );
    assert!(edited.ast().errors().is_empty());
}

#[test]
fn corpus_parses_clean_and_a_representative_edit_equals_cold() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let rel = "pkgs/flow/rut/src/index.rut";
    let old = std::fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let mut d = doc(&old);
    assert!(
        d.ast().errors().is_empty(),
        "{rel} must parse clean: {:?}",
        d.ast().errors()
    );
    let new = format!("{old}\nfunction token_cursor_probe() -> int32 {{ return 42; }}\n");
    d.edit(Edit::between(&old, &new), &mut Interner::new());
    let cold = doc(&new);
    assert_eq!(
        d.tokens_in(d.span()),
        cold.tokens_in(cold.span()),
        "the edit window keeps the token stream ≡ cold"
    );
    assert_eq!(AstPrinter::json_of(&d), AstPrinter::json_of(&cold));
    assert_eq!(d.ast().errors(), cold.ast().errors());
    assert!(d.ast().errors().is_empty());
}

fn source_of(rel: &str) -> String {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn parser_source_never_mutates_or_copies_the_token_window() {
    let mod_rs = source_of("parser/mod.rs");
    let doc_rs = source_of("document.rs");

    // `parse_item_window` takes a borrowed slice and owns no copy
    let start = mod_rs
        .find("pub(crate) fn parse_item_window(")
        .expect("parse_item_window exists");
    let end = mod_rs[start..]
        .find("\n/// One enriched comment row")
        .map(|i| start + i)
        .expect("the function's closing boundary");
    let window_fn = &mod_rs[start..end];
    assert!(
        window_fn.contains("toks: &[Token]"),
        "parse_item_window must take `&[Token]`"
    );
    assert!(
        !window_fn.contains("&mut Vec<Token>"),
        "parse_item_window must not take `&mut Vec<Token>`"
    );
    for forbidden in [
        ".clone()",
        ".to_vec()",
        "std::mem::take(toks)",
        "*toks =",
        "toks.insert",
        "window.clone",
    ] {
        assert!(
            !window_fn.contains(forbidden),
            "parse_item_window must not contain `{forbidden}`"
        );
    }

    // `expect_gt` models `>>` in pending cursor state, never by rewriting
    let gt_start = mod_rs
        .find("pub(crate) fn expect_gt(&mut self)")
        .expect("expect_gt exists");
    let gt_end = mod_rs[gt_start..]
        .find("\n    // ---- diags/fencing")
        .map(|i| gt_start + i)
        .expect("expect_gt's closing boundary");
    let expect_gt = &mod_rs[gt_start..gt_end];
    assert!(
        expect_gt.contains("pending"),
        "expect_gt holds a pending Gt"
    );
    assert!(
        !expect_gt.contains(".toks[") && !expect_gt.contains(".insert("),
        "expect_gt must never mutate the token slice"
    );

    // no parser source mutates the token stream (assignment or insert)
    for name in [
        "parser/mod.rs",
        "parser/frame.rs",
        "parser/item.rs",
        "parser/expr.rs",
        "parser/stmt.rs",
        "parser/ty.rs",
    ] {
        let src = source_of(name);
        for forbidden in [
            ".toks.insert(",
            ".toks.push(",
            ".toks.remove(",
            ".toks.drain(",
            ".toks.extend(",
            ".toks.truncate(",
            ".toks.swap(",
            ".toks.clear(",
        ] {
            assert!(
                !src.contains(forbidden),
                "{name} must not contain `{forbidden}`"
            );
        }
        for (at, _) in src.match_indices(".toks[") {
            if let Some(close) = src[at..].find(']') {
                let after = src[at + close + 1..].trim_start();
                assert!(
                    !after.starts_with('='),
                    "{name} assigns into the token stream at byte {at}"
                );
            }
        }
    }

    // the callers pass borrowed slices, never a cloned window
    let call_start = doc_rs
        .find("let (items, parse_diags, overflow_at) = parse_item_window(")
        .expect("cold parse call");
    assert!(
        doc_rs[call_start..].starts_with(
            "let (items, parse_diags, overflow_at) = parse_item_window(\n            &toks,"
        ),
        "the cold parse borrows `&toks`"
    );
    assert!(
        doc_rs.contains("let window = &self.toks[window_from..];"),
        "the edit lane borrows the dirty tail slice"
    );
    for forbidden in [
        "self.toks[window_from..].to_vec()",
        "window.clone",
        "parse_item_window(\n            &mut window",
        "&mut toks,",
    ] {
        assert!(
            !doc_rs.contains(forbidden),
            "document.rs must not contain `{forbidden}`"
        );
    }
}
