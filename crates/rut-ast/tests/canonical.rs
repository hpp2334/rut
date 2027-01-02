//! The raw-source law — the lexer parses the raw source in place and
//! never produces or owns a normalized copy. Every token/comment span
//! and line start indexes the raw text; one leading BOM is skipped as
//! trivia once, and `\n`/`\r\n`/lone `\r` are each one logical line
//! break. Decoded string values still spell a line break as `\n`.

mod common;

use rut_ast::lexer::token::Tok;
use rut_ast::{Doc, Interner};

#[test]
fn raw_text_is_the_artifact_and_tokens_span_it() {
    let src = "const x = 1;\nfunction f() -> nil {\n    return x;\n}\n".to_string();
    let doc = Doc::parse(src.clone(), &mut Interner::new());
    assert_eq!(doc.text(doc.span()), src, "Doc owns the untouched raw text");
    assert!(doc.ast().is_clean(), "{:?}", doc.ast().errors());
    let toks = doc.tokens_in(doc.span());
    let first = &toks[0];
    assert_eq!(
        &src[first.span.lo as usize..first.span.hi as usize],
        "const"
    );
}

#[test]
fn raw_crlf_and_lone_cr_are_logical_line_breaks_with_raw_spans() {
    let src = "let a = 1;\r\nlet b = a;\rlet c = b;\r\n";
    let (out, diags) = common::lex(src);
    assert!(diags.rows().is_empty(), "{:?}", diags.rows());
    let text = src;
    // spans slice the raw source exactly
    for t in &out.toks {
        assert!(t.span.hi as usize <= text.len());
        assert!(text.is_char_boundary(t.span.lo as usize));
        assert!(text.is_char_boundary(t.span.hi as usize));
        let _ = &text[t.span.lo as usize..t.span.hi as usize];
    }
    // line starts store raw offsets after each full logical break:
    // "let a = 1;" 10 bytes + CRLF 2 => 12; "let b = a;" 10 + CR 1 => 23
    assert_eq!(out.line_starts, vec![0, 12, 23, 35]);
    let lets: Vec<_> = out
        .toks
        .iter()
        .filter(|t| t.tok == Tok::Ident && &text[t.span.lo as usize..t.span.hi as usize] == "let")
        .collect();
    assert_eq!(lets.len(), 3);
    assert_eq!(
        lets[1].span.lo, 12,
        "token starts at the raw offset after CRLF"
    );
    assert_eq!(
        lets[2].span.lo, 23,
        "token starts at the raw offset after lone CR"
    );
}

#[test]
fn crlf_and_cr_in_literals_normalize_decoded_value_but_not_span() {
    let src = "r#\"a\r\nb\"#\r\nf#\"x\ry\"#";
    let (out, diags) = common::lex(src);
    assert!(diags.rows().is_empty(), "{:?}", diags.rows());
    let raw = match &out.toks[0].tok {
        Tok::RawStr(s) => s,
        other => panic!("expected RawStr, got {other:?}"),
    };
    assert_eq!(raw, "a\nb", "decoded raw value spells line breaks as \\n");
    assert_eq!(
        &src[out.toks[0].span.lo as usize..out.toks[0].span.hi as usize],
        "r#\"a\r\nb\"#",
        "the token span covers raw bytes including CR"
    );
    let Tok::FormattedString(f) = &out.toks[1].tok else {
        panic!("expected FormattedString, got {:?}", out.toks[1]);
    };
    let rut_ast::lexer::token::FPart::Lit(lit) = &f.parts[0] else {
        panic!("expected literal part: {f:?}");
    };
    assert_eq!(lit, "x\ny");
    assert_eq!(
        &src[out.toks[1].span.lo as usize..out.toks[1].span.hi as usize],
        "f#\"x\ry\"#"
    );
    assert_eq!(out.line_starts, vec![0, 6, 11, 16]);
}

#[test]
fn one_leading_bom_is_skipped_once_and_other_boms_diagnose_at_raw_spans() {
    let src = "\u{feff}let x = 1;\n";
    let (out, diags) = common::lex(src);
    assert!(diags.rows().is_empty(), "{:?}", diags.rows());
    assert_eq!(
        out.toks[0].span.lo, 3,
        "the first token starts after raw BOM"
    );
    assert_eq!(
        &src[out.toks[0].span.lo as usize..out.toks[0].span.hi as usize],
        "let"
    );

    let src = "\u{feff}\u{feff}let x = 1;\n";
    let (out, diags) = common::lex(src);
    assert_eq!(diags.rows().len(), 1, "{:?}", diags.rows());
    assert!(diags.rows()[0].message.contains("unexpected character"));
    assert_eq!(
        (diags.rows()[0].span.lo, diags.rows()[0].span.hi),
        (3, 6),
        "the second BOM diagnoses at its raw span"
    );
    assert!(out.toks.iter().all(|t| !(t.tok == Tok::Ident
        && src[t.span.lo as usize..t.span.hi as usize].contains('\u{feff}'))));

    let src = "let x = 1;\u{feff}let y = 2;\n";
    let p = "let x = 1;".len() as u32;
    let (_, diags) = common::lex(src);
    let d = diags
        .rows()
        .iter()
        .find(|d| d.message.contains("unexpected character"))
        .expect("mid-file BOM diagnoses");
    assert_eq!((d.span.lo, d.span.hi), (p, p + 3));
    assert_eq!(&src[d.span.lo as usize..d.span.hi as usize], "\u{feff}");
}

#[test]
fn comment_rows_measure_raw_line_breaks_and_attach_over_crlf_and_cr() {
    let src = "const a = 1;\r\n/// one\r\n/// two\rconst b = 2;\r";
    let (out, diags) = common::lex(src);
    assert!(diags.rows().is_empty(), "{:?}", diags.rows());
    assert_eq!(out.comments.len(), 2);
    // line comments stop before the raw line break and trim raw spaces/tabs
    assert_eq!(
        &src[out.comments[0].span.lo as usize..out.comments[0].span.hi as usize],
        "/// one"
    );
    assert_eq!(
        &src[out.comments[1].span.lo as usize..out.comments[1].span.hi as usize],
        "/// two"
    );
    // the same comment table carries attachment metadata
    assert!(out.comments[0].attachable && out.comments[1].attachable);
    // each logical CRLF / lone CR gap counts once
    assert_eq!(out.comments[0].nl_after, 1);
    assert_eq!(out.comments[1].nl_after, 1);
    let two_const = src.find("const b").unwrap() as u32;
    assert_eq!(out.comments[1].next_code, two_const);
    let doc = Doc::parse(src.to_string(), &mut Interner::new());
    assert!(doc.ast().is_clean(), "{:?}", doc.ast().errors());
    let ast = doc.ast();
    let items = ast.root().items(ast);
    let rut_ast::ItemRef::ModuleConst(h) = items[1] else {
        panic!("second const expected: {items:?}");
    };
    assert_eq!(
        h.get(ast)
            .doc
            .lines(doc.text(doc.span()))
            .collect::<Vec<_>>(),
        ["/ one", "/ two"]
    );
    assert_eq!(doc.line_of(two_const), 3);
}
