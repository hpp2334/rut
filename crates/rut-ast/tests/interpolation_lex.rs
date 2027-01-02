//! The interpolation token shape under plan B — `FPart::Interpolation(
//! InterpolationTok { span, tokens })`: a brace-inclusive span and
//! ordinary code tokens only (no synthetic `EOF`, comments/newlines as
//! trivia). The lexer never tokenizes a nested literal/string inside an
//! interpolation; a `"` closes the interpolation window without consuming
//! the quote and the enclosing format body resumes on that quote.

mod common;

use rut_ast::lexer::diag::DIAG_MAX;
use rut_ast::lexer::span::Span;
use rut_ast::lexer::token::{FPart, FormattedStringTok, Tok, Token};
use rut_ast::Doc;
use rut_ast::Interner;

fn fstr_of(src: &str) -> (FormattedStringTok, usize) {
    let (out, budget) = common::lex(src);
    let toks = out.toks;
    let diags = budget.rows();
    let fs: Vec<&FormattedStringTok> = toks
        .iter()
        .filter_map(|t| match &t.tok {
            Tok::FormattedString(f) => Some(f),
            _ => None,
        })
        .collect();
    assert_eq!(fs.len(), 1, "{src:?}: expected one format literal");
    (fs[0].clone(), diags.len())
}

fn interp_of(f: &FormattedStringTok) -> &rut_ast::lexer::token::InterpolationTok {
    f.parts
        .iter()
        .find_map(|p| match p {
            FPart::Interpolation(it) => Some(it),
            FPart::Lit(_) => None,
        })
        .expect("one interpolation")
}

fn token_texts<'a>(src: &'a str, toks: &[Token]) -> Vec<&'a str> {
    toks.iter()
        .map(|t| &src[t.span.lo as usize..t.span.hi as usize])
        .collect()
}

#[test]
fn interpolation_span_is_brace_inclusive_and_tokens_are_ordinary() {
    let src = "f\"x={ a } y\"";
    let (f, d) = fstr_of(src);
    assert_eq!(d, 0);
    let interp = interp_of(&f);
    let open = src.find('{').unwrap() as u32;
    let close = src.find('}').unwrap() as u32;
    assert_eq!(
        (interp.span.lo, interp.span.hi),
        (open, close + 1),
        "the interpolation span includes both braces"
    );
    assert_eq!(
        interp.tokens.len(),
        1,
        "one ordinary token, no synthetic EOF: {:?}",
        interp.tokens
    );
    let tok = &interp.tokens[0];
    assert_eq!(tok.tok, Tok::Ident, "{:?}", tok);
    assert_eq!(&src[tok.span.lo as usize..tok.span.hi as usize], "a");
    let a = src.find('a').unwrap() as u32;
    assert_eq!((tok.span.lo, tok.span.hi), (a, a + 1));
    assert!(
        interp.tokens.iter().all(|t| t.tok != Tok::Eof),
        "never a synthetic EOF token"
    );
    let lits: Vec<&str> = f
        .parts
        .iter()
        .filter_map(|p| match p {
            FPart::Lit(s) => Some(s.as_str()),
            FPart::Interpolation(_) => None,
        })
        .collect();
    assert_eq!(lits, ["x=", " y"]);
}

#[test]
fn comments_and_newlines_are_trivia_at_levels() {
    for (src, want_diags) in [
        ("f\"{a /* c */}\"", 0),
        ("f\"{ x /* } { */ }\"", 0),
        ("f#\"{a /* one\ntwo */}\"#", 0),
        ("f#\"{ x\n/* multi\nline */ }\"#", 0),
    ] {
        let (f, d) = fstr_of(src);
        assert_eq!(d, want_diags, "{src:?}: {d} diags");
        let interp = interp_of(&f);
        assert_eq!(
            interp.tokens.len(),
            1,
            "{src:?}: comments are trivia, the reference is the only token: {:?}",
            interp.tokens
        );
        assert_eq!(interp.tokens[0].tok, Tok::Ident);
        let name = &src[interp.tokens[0].span.lo as usize..interp.tokens[0].span.hi as usize];
        assert!(name == "x" || name == "a", "{name:?}");
    }
}

#[test]
fn valid_paths_and_r_f_words_inside_interpolation_are_ordinary_tokens() {
    for (src, want) in [
        ("f\"{r}\"", vec!["r"]),
        ("f\"{f}\"", vec!["f"]),
        ("f\"{a::r}\"", vec!["a", "::", "r"]),
        ("f\"{x::f}\"", vec!["x", "::", "f"]),
        ("f\"{a::B::r}\"", vec!["a", "::", "B", "::", "r"]),
    ] {
        let (out, budget) = common::lex(src);
        let toks = out.toks;
        let diags = budget.rows();
        assert!(diags.is_empty(), "{src:?}: {diags:?}");
        assert_eq!(toks.len(), 2, "{src:?}: {toks:?}");
        let Tok::FormattedString(f) = &toks[0].tok else {
            panic!("{src:?}: expected one format literal, got {toks:?}");
        };
        let interp = interp_of(f);
        assert_eq!(
            token_texts(src, &interp.tokens),
            want,
            "{src:?}: r/f are ordinary identifiers in a path"
        );
        assert!(
            interp
                .tokens
                .iter()
                .all(|t| matches!(t.tok, Tok::Ident | Tok::Colon2)),
            "{src:?}: only path tokens inside the interpolation: {:?}",
            interp.tokens
        );
        let wrapped = format!("function f() -> nil {{ let s = {src}; let after = 1; }}");
        let doc = Doc::parse(wrapped, &mut Interner::new());
        assert!(
            doc.ast().errors().is_empty(),
            "{src:?}: valid path interpolation parses clean: {:?}",
            doc.ast().errors()
        );
    }
}

#[test]
fn quote_ends_interpolation_at_any_depth() {
    for (src, fs_span, interp_span, tokens) in [
        ("f\"{\"", (0, 4), (2, 3), vec![]),
        ("f\"{ \"", (0, 5), (2, 3), vec![]),
        ("f\"{ /* c */ \"", (0, 13), (2, 3), vec![]),
        ("f#\"{\"#", (0, 6), (3, 4), vec![]),
        ("f\"{x\"", (0, 5), (2, 4), vec!["x"]),
        ("f\"{ { x \"", (0, 9), (2, 7), vec!["{", "x"]),
    ] {
        let (out, diags) = common::lex(src);
        assert!(diags.rows().is_empty(), "{src:?}: {:?}", diags.rows());
        assert_eq!(out.toks.len(), 2, "{src:?}: {:?}", out.toks);
        let Tok::FormattedString(f) = &out.toks[0].tok else {
            panic!("{src:?}: expected one format literal, got {:?}", out.toks);
        };
        assert_eq!(
            (out.toks[0].span.lo, out.toks[0].span.hi),
            fs_span,
            "{src:?}: the format closes at the quote"
        );
        let interp = interp_of(f);
        assert_eq!(
            (interp.span.lo, interp.span.hi),
            interp_span,
            "{src:?}: the unterminated interpolation anchors at `{{`"
        );
        assert_eq!(token_texts(src, &interp.tokens), tokens, "{src:?}");
        assert!(
            interp.tokens.iter().all(|t| !matches!(
                t.tok,
                Tok::Str(_) | Tok::RawStr(_) | Tok::FormattedString(_)
            )),
            "{src:?}: no nested literal token in the interpolation: {:?}",
            interp.tokens
        );
        assert_eq!(out.toks[1].tok, Tok::Eof);
    }
}

#[test]
fn quote_recovery_leaves_following_source_to_root_lexing() {
    // Comment and spacing after the recovered quote lex at root; no
    // terminator peek exists.
    let src = "f\"{\" /* c */; let after=1; }";
    let (out, diags) = common::lex(src);
    assert!(diags.rows().is_empty(), "{:?}", diags.rows());
    let Tok::FormattedString(f) = &out.toks[0].tok else {
        panic!("expected format literal: {:?}", out.toks);
    };
    assert_eq!((out.toks[0].span.lo, out.toks[0].span.hi), (0, 4));
    let interp = interp_of(f);
    assert_eq!((interp.span.lo, interp.span.hi), (2, 3));
    assert!(interp.tokens.is_empty());
    assert_eq!(out.comments.len(), 1, "{:?}", out.comments);
    assert_eq!(
        &src[out.comments[0].span.lo as usize..out.comments[0].span.hi as usize],
        "/* c */"
    );
    assert_eq!(
        token_texts(src, &out.toks[1..]),
        vec![";", "let", "after", "=", "1", ";", "}", ""]
    );

    let src = "f\"{\"    ;";
    let (out, diags) = common::lex(src);
    assert!(diags.rows().is_empty(), "{:?}", diags.rows());
    assert_eq!((out.toks[0].span.lo, out.toks[0].span.hi), (0, 4));
    assert_eq!(token_texts(src, &out.toks[1..]), vec![";", ""]);

    // `f"{x" "y"` ends the format and leaves the following plain string
    // to root lexing.
    let src = "f\"{x\" \"y\"";
    let (out, diags) = common::lex(src);
    assert!(diags.rows().is_empty(), "{:?}", diags.rows());
    assert_eq!(
        out.toks
            .iter()
            .map(|t| (&t.tok, t.span.lo, t.span.hi))
            .collect::<Vec<_>>(),
        vec![
            (
                &Tok::FormattedString(FormattedStringTok {
                    parts: vec![FPart::Interpolation(
                        rut_ast::lexer::token::InterpolationTok {
                            span: Span::new(2, 4),
                            tokens: vec![Token {
                                tok: Tok::Ident,
                                span: Span::new(3, 4),
                            }],
                        }
                    )],
                }),
                0,
                5,
            ),
            (&Tok::Str("y".to_string()), 6, 9),
            (&Tok::Eof, 9, 9),
        ]
    );

    // Level-1 format closes at `"#`; an extra `#` is a stray root token.
    let src = "f#\"{\"##";
    let (out, diags) = common::lex(src);
    assert_eq!(diags.rows().len(), 1, "{:?}", diags.rows());
    assert_eq!(diags.rows()[0].message, "unexpected character `#`");
    assert_eq!((diags.rows()[0].span.lo, diags.rows()[0].span.hi), (6, 7));
    let Tok::FormattedString(f) = &out.toks[0].tok else {
        panic!("expected format literal: {:?}", out.toks);
    };
    assert_eq!((out.toks[0].span.lo, out.toks[0].span.hi), (0, 6));
    let interp = interp_of(f);
    assert_eq!((interp.span.lo, interp.span.hi), (3, 4));
    assert!(interp.tokens.is_empty());
    assert_eq!(out.toks.last().map(|t| &t.tok), Some(&Tok::Eof));

    // Full-source recovery keeps the following statement intact and the
    // parser reports the one missing-`}` row at `{`.
    for (src, tail) in [
        (
            "let s = f\"{\"; let after=1; }",
            vec![";", "let", "after", "=", "1", ";", "}", ""],
        ),
        (
            "let s = f\"{x\"; let t = \"hi\"; }",
            vec![";", "let", "t", "=", "\"hi\"", ";", "}", ""],
        ),
        (
            "let s = f#\"{x\"#\nlet t = \"hi\"",
            vec!["let", "t", "=", "\"hi\"", ""],
        ),
    ] {
        let (out, diags) = common::lex(src);
        assert!(diags.rows().is_empty(), "{src:?}: {:?}", diags.rows());
        let fs_idx = out
            .toks
            .iter()
            .position(|t| matches!(t.tok, Tok::FormattedString(_)))
            .expect("format token");
        assert_eq!(
            token_texts(src, &out.toks[fs_idx + 1..]),
            tail,
            "{src:?}: {:?}",
            out.toks
        );
    }
    for src in [
        "function f() -> nil { let s = f\"{\"; let after = 1; }",
        "function f() -> nil { let s = f\"{x\"; let t = \"hi\"; }",
    ] {
        let doc = Doc::parse(src.to_string(), &mut Interner::new());
        let errors = doc.ast().errors();
        assert_eq!(errors.len(), 1, "{src:?}: {errors:?}");
        assert_eq!(errors[0].message, "expected '}' to close interpolation");
    }
}

type PlanBCase<'a> = (
    &'a str,
    (u32, u32),
    Vec<&'a str>,
    Vec<(&'a str, u32, u32)>,
    Vec<&'a str>,
);

#[test]
fn nested_literal_inputs_never_tokenize_inside_interpolation() {
    // (source, format span, interp token texts, expected lexer diag
    // (message, lo, hi) list, root token texts after the format token)
    let cases: Vec<PlanBCase> = vec![
        (
            "f\"{\"a\"}\"",
            (0, 4),
            vec![],
            vec![],
            vec!["a", "\"}\"", ""],
        ),
        (
            "f\"{x \"a\"}\"",
            (0, 6),
            vec!["x"],
            vec![],
            vec!["a", "\"}\"", ""],
        ),
        (
            "f\"{x + \"}\"}\"",
            (0, 8),
            vec!["x", "+"],
            vec![],
            vec!["}", "\"}\"", ""],
        ),
        (
            "f\"{\"a\" + r#\"x\"y\"# }\"",
            (0, 4),
            vec![],
            vec![
                ("unexpected character `#`", 16, 17),
                ("unterminated string literal", 19, 20),
            ],
            vec!["a", "\" + r#\"", "x", "\"y\"", "}", "\"", ""],
        ),
        (
            "f\"{\"\"r#\"\"{\"#}\"",
            (0, 4),
            vec![],
            vec![
                ("unexpected character `#`", 11, 12),
                ("unterminated string literal", 13, 14),
            ],
            vec!["\"r#\"", "\"{\"", "}", "\"", ""],
        ),
        (
            "f\"{r\"x\"}\"",
            (0, 5),
            vec!["r"],
            vec![],
            vec!["x", "\"}\"", ""],
        ),
        (
            "f\"{f\"x\"}\"",
            (0, 5),
            vec!["f"],
            vec![],
            vec!["x", "\"}\"", ""],
        ),
        (
            "f\"{r#\"x\"#}\"",
            (0, 6),
            vec!["r"],
            vec![("unexpected character `#`", 4, 5)],
            vec!["x", "\"#}\"", ""],
        ),
        (
            "f\"{f#\"x\"#}\"",
            (0, 6),
            vec!["f"],
            vec![("unexpected character `#`", 4, 5)],
            vec!["x", "\"#}\"", ""],
        ),
        (
            "f\"{r##}\"",
            (0, 8),
            vec!["r"],
            vec![
                ("unexpected character `#`", 4, 5),
                ("unexpected character `#`", 5, 6),
            ],
            vec![""],
        ),
        (
            "f\"{r#abc}\"",
            (0, 10),
            vec!["r", "abc"],
            vec![("unexpected character `#`", 4, 5)],
            vec![""],
        ),
    ];
    for (src, fs_span, interp_tokens, want_diags, tail) in cases {
        let (out, diags) = common::lex(src);
        let got_diags: Vec<(&str, u32, u32)> = diags
            .rows()
            .iter()
            .map(|d| (d.message.as_str(), d.span.lo, d.span.hi))
            .collect();
        assert_eq!(got_diags, want_diags, "{src:?}: {:?}", diags.rows());
        let Tok::FormattedString(f) = &out.toks[0].tok else {
            panic!("{src:?}: expected one format literal, got {:?}", out.toks);
        };
        assert_eq!(
            (out.toks[0].span.lo, out.toks[0].span.hi),
            fs_span,
            "{src:?}: format closes at the first quote inside interpolation"
        );
        let interp = interp_of(f);
        assert_eq!(
            token_texts(src, &interp.tokens),
            interp_tokens,
            "{src:?}: interpolation tokens"
        );
        assert!(
            interp.tokens.iter().all(|t| !matches!(
                t.tok,
                Tok::Str(_) | Tok::RawStr(_) | Tok::FormattedString(_)
            )),
            "{src:?}: no nested literal token: {:?}",
            interp.tokens
        );
        assert_eq!(
            token_texts(src, &out.toks[1..]),
            tail,
            "{src:?}: root tokens after the format"
        );
    }
}

#[test]
fn malformed_nested_prefix_diagnostic_is_gone() {
    for src in ["f\"{r##}\"", "f\"{f## y}\"", "f\"{r#abc}\""] {
        let (_, diags) = common::lex(src);
        assert!(
            diags
                .rows()
                .iter()
                .all(|d| d.message == "unexpected character `#`"),
            "{src:?}: only hash punct rows: {:?}",
            diags.rows()
        );
        assert!(
            !diags
                .rows()
                .iter()
                .any(|d| d.message.contains("expected `\"` after")),
            "{src:?}: no malformed-prefix row: {:?}",
            diags.rows()
        );
    }
    let (_, diags) = common::lex("f\"{r#abc}\"");
    assert_eq!(diags.rows().len(), 1, "{:?}", diags.rows());
    let (_, diags) = common::lex("f\"{r##}\"");
    assert_eq!(diags.rows().len(), 2, "{:?}", diags.rows());
}

#[test]
fn level1_quote_after_interpolation_needs_the_full_hash_run() {
    // The quote after the interpolation is followed by no hash, so it is
    // format content; the later `"#` closes the format.
    let src = "f#\"{x\"y\"#";
    let (out, diags) = common::lex(src);
    assert!(diags.rows().is_empty(), "{:?}", diags.rows());
    let Tok::FormattedString(f) = &out.toks[0].tok else {
        panic!("expected format literal: {:?}", out.toks);
    };
    assert_eq!((out.toks[0].span.lo, out.toks[0].span.hi), (0, 9));
    let interp = interp_of(f);
    assert_eq!((interp.span.lo, interp.span.hi), (3, 5));
    assert!(matches!(
        f.parts.as_slice(),
        [FPart::Interpolation(_), FPart::Lit(s)] if s == "\"y"
    ));

    // Level-2 needs two hashes; `"#` is content, `"##` closes.
    let src = "f##\"{x\"#\"##";
    let (out, diags) = common::lex(src);
    assert!(diags.rows().is_empty(), "{:?}", diags.rows());
    let Tok::FormattedString(f) = &out.toks[0].tok else {
        panic!("expected format literal: {:?}", out.toks);
    };
    assert_eq!((out.toks[0].span.lo, out.toks[0].span.hi), (0, 11));
    assert!(matches!(
        f.parts.as_slice(),
        [FPart::Interpolation(_), FPart::Lit(s)] if s == "\"#"
    ));
}

#[test]
fn multi_level_hashed_eof_closes_interpolation_for_the_parser() {
    let src = "f##\"a {x";
    let (out, diags) = common::lex(src);
    assert_eq!(diags.rows().len(), 1, "{:?}", diags.rows());
    assert_eq!(diags.rows()[0].message, "unterminated format string");
    assert_eq!((diags.rows()[0].span.lo, diags.rows()[0].span.hi), (0, 8));
    let Tok::FormattedString(f) = &out.toks[0].tok else {
        panic!("expected format literal: {:?}", out.toks);
    };
    assert_eq!(f.parts.len(), 2, "{:?}", f.parts);
    assert!(matches!(&f.parts[0], FPart::Lit(s) if s == "a "));
    let FPart::Interpolation(interp) = &f.parts[1] else {
        panic!("expected interpolation: {:?}", f.parts);
    };
    assert_eq!((interp.span.lo, interp.span.hi), (6, 8));
    assert_eq!(interp.tokens.len(), 1);
    assert_eq!(interp.tokens[0].tok, Tok::Ident);
    assert_eq!(
        &src[interp.tokens[0].span.lo as usize..interp.tokens[0].span.hi as usize],
        "x"
    );
}

#[test]
fn large_quote_and_delimiter_patterns_are_bounded() {
    // Thousands of quote open/close recovery shapes complete in one pass.
    let unit = "f\"{\"";
    let src = unit.repeat(4000);
    let (out, diags) = common::lex(&src);
    assert!(diags.rows().is_empty(), "{:?}", diags.rows().first());
    assert_eq!(
        out.toks
            .iter()
            .filter(|t| matches!(t.tok, Tok::FormattedString(_)))
            .count(),
        4000
    );
    assert!(out
        .toks
        .iter()
        .all(|t| t.tok != Tok::Eof || t.span.lo as usize == src.len()));
    assert_eq!(out.toks.last().map(|t| &t.tok), Some(&Tok::Eof));

    // Level 0 delimiter closure never scans a long `#` run past the quote.
    let src = format!("f\"{{\"{}", "#".repeat(100_000));
    let (out, diags) = common::lex(&src);
    let Tok::FormattedString(f) = &out.toks[0].tok else {
        panic!(
            "expected format literal: {:?}",
            &out.toks[..2.min(out.toks.len())]
        );
    };
    assert_eq!((out.toks[0].span.lo, out.toks[0].span.hi), (0, 4));
    assert!(matches!(
        f.parts.as_slice(),
        [FPart::Interpolation(it)]
            if (it.span.lo, it.span.hi) == (2, 3) && it.tokens.is_empty()
    ));
    assert_eq!(diags.rows().len(), DIAG_MAX, "hash rows stop at the budget");
    assert!(
        diags
            .rows()
            .iter()
            .all(|d| d.message == "unexpected character `#`"),
        "{:?}",
        diags.rows().first()
    );

    // Level >= 1 checks exactly the delimiter's hash count (bounded) and
    // leaves every surplus `#` to root lexing.
    let src = format!("f#\"{{\"{}", "#".repeat(100_000));
    let (out, diags) = common::lex(&src);
    assert_eq!((out.toks[0].span.lo, out.toks[0].span.hi), (0, 6));
    assert_eq!(diags.rows().len(), DIAG_MAX);
    assert!(diags
        .rows()
        .iter()
        .all(|d| d.message == "unexpected character `#`"));
}

#[test]
fn level0_newline_in_interpolation_discards_pending_window() {
    // The level-0 newline unwinds the format literal with its one
    // unterminated row; the pending interpolation window and its tokens
    // are discarded (no `FPart::Interpolation` is emitted), so there is
    // no parser row for the dead window.
    let src = "f\"a {x\n";
    let (out, diags) = common::lex(src);
    assert_eq!(diags.rows().len(), 1, "{:?}", diags.rows());
    assert_eq!(diags.rows()[0].message, "unterminated format string");
    assert_eq!((diags.rows()[0].span.lo, diags.rows()[0].span.hi), (0, 6));
    assert_eq!(out.toks.len(), 2, "{:?}", out.toks);
    let Tok::FormattedString(f) = &out.toks[0].tok else {
        panic!("expected format literal: {:?}", out.toks);
    };
    assert_eq!((out.toks[0].span.lo, out.toks[0].span.hi), (0, 6));
    assert_eq!(f.parts, vec![FPart::Lit("a ".to_string())]);
    assert_eq!(out.toks[1].tok, Tok::Eof);

    // A partial block-comment row is emitted before the format row and
    // the pending window is still discarded.
    let src = "f\"a {x /* c\n";
    let (out, diags) = common::lex(src);
    assert_eq!(diags.rows().len(), 2, "{:?}", diags.rows());
    assert_eq!(diags.rows()[0].message, "unterminated block comment");
    assert_eq!((diags.rows()[0].span.lo, diags.rows()[0].span.hi), (7, 11));
    assert_eq!(diags.rows()[1].message, "unterminated format string");
    assert_eq!((diags.rows()[1].span.lo, diags.rows()[1].span.hi), (0, 11));
    let Tok::FormattedString(f) = &out.toks[0].tok else {
        panic!("expected format literal: {:?}", out.toks);
    };
    assert_eq!(f.parts, vec![FPart::Lit("a ".to_string())]);
    assert_eq!(out.comments.len(), 1);
    assert_eq!((out.comments[0].span.lo, out.comments[0].span.hi), (7, 11));
}
