//! The borrowed-token-cursor law (L1): the parser reads one immutable
//! token window (`&[Token]`), models a split `>>` with pending virtual
//! cursor state (never rewriting the stream), and advances span-only.

mod common;

use common::{first_fn_body, let_init, parse};

use rut_ast::lexer::span::Span;
use rut_ast::lexer::token::Tok;
use rut_ast::{Doc, ExprRef, Interner, ItemRef, TyRef};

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
    let (out, diags) = common::lex(src);
    assert!(diags.rows().is_empty(), "lexer diags: {:?}", diags.rows());
    let doc = clean(src);
    assert_eq!(
        doc.tokens_in(doc.span()),
        out.toks.as_slice(),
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
fn corpus_parses_clean() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let rel = "pkgs/flow/rut/src/index.rut";
    let src = std::fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
    let d = doc(&src);
    assert!(
        d.ast().errors().is_empty(),
        "{rel} must parse clean: {:?}",
        d.ast().errors()
    );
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

    // the one engine entry is the constructor and the verb: no free
    // entry function, no store swap, no throwaway root
    for forbidden in ["parse_item_window(", "fn parse_tree(", "mem::replace(ast"] {
        for (name, src) in [("parser/mod.rs", &mod_rs), ("document.rs", &doc_rs)] {
            assert!(
                !src.contains(forbidden),
                "{name} must not contain `{forbidden}`"
            );
        }
    }

    // `Parser::new` takes a borrowed slice and owns no copy — the one
    // constructor (law 13), its window a field
    let ctor_start = mod_rs
        .find("pub(crate) fn new(")
        .expect("Parser::new exists");
    let ctor_end = mod_rs[ctor_start..]
        .find("\n    }\n")
        .map(|i| ctor_start + i)
        .expect("the constructor's closing boundary");
    let ctor = &mod_rs[ctor_start..ctor_end];
    assert!(
        ctor.contains("toks: &'a [Token]"),
        "Parser::new must take `&'a [Token]`"
    );
    assert!(
        ctor.contains("comments: &'a [Comment]"),
        "Parser::new must borrow the comment table"
    );
    assert!(
        !ctor.contains("&mut Vec<Token>"),
        "Parser::new must not take `&mut Vec<Token>`"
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
            !ctor.contains(forbidden),
            "Parser::new must not contain `{forbidden}`"
        );
    }

    // the verb — `Parser::parse(self) -> Ast` — owns the fences, the
    // root and the panel; no second entry
    assert!(
        mod_rs.contains("pub(crate) fn parse(mut self) -> crate::Ast"),
        "the one verb is `Parser::parse(self) -> Ast`"
    );

    // `split_shr` models `>>` in pending cursor state, never by rewriting;
    // `expect_gt` delegates to it and never touches `self.cursor.`
    let shr_start = mod_rs
        .find("pub(crate) fn split_shr(&mut self) -> Span")
        .expect("split_shr exists");
    let shr_end = mod_rs[shr_start..]
        .find("\n    }\n")
        .map(|i| shr_start + i)
        .expect("split_shr's closing boundary");
    let split_shr = &mod_rs[shr_start..shr_end];
    assert!(
        split_shr.contains("pending"),
        "split_shr holds a pending Gt"
    );
    assert!(
        !split_shr.contains(".toks["),
        "split_shr must never mutate the token slice"
    );

    let gt_start = mod_rs
        .find("pub(crate) fn expect_gt(&mut self)")
        .expect("expect_gt exists");
    let gt_end = mod_rs[gt_start..]
        .find("\n    // ---- diags/fencing")
        .map(|i| gt_start + i)
        .expect("expect_gt's closing boundary");
    let expect_gt = &mod_rs[gt_start..gt_end];
    assert!(
        expect_gt.contains("self.split_shr()"),
        "expect_gt delegates `>>` to split_shr"
    );
    assert!(
        !expect_gt.contains("self.cursor."),
        "expect_gt must not touch the cursor directly"
    );

    // no parser source mutates the token stream (assignment or insert)
    let mut names = vec!["parser/mod.rs".to_string()];
    let parser_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/parser");
    let mut stack = vec![parser_dir.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("walk src/parser") {
            let path = entry.expect("parser dir entry").path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let rel = path
                    .strip_prefix(parser_dir.parent().expect("src dir"))
                    .expect("under src");
                names.push(rel.to_string_lossy().to_string());
            }
        }
    }
    names.sort();
    for name in &names {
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

    // the cold parse passes a borrowed slice, never a cloned window
    let call_at = doc_rs
        .find("let ast = Parser::new(")
        .expect("cold parse call");
    let call_tail = &doc_rs[call_at + "let ast = Parser::new(".len()..];
    assert!(
        call_tail.trim_start().starts_with("source.text(),"),
        "the cold parse passes the raw source slice"
    );
    assert!(
        call_tail.contains("&toks,"),
        "the cold parse borrows `&toks`"
    );
    for forbidden in ["window.clone", "&mut toks,"] {
        assert!(
            !doc_rs.contains(forbidden),
            "document.rs must not contain `{forbidden}`"
        );
    }
}
