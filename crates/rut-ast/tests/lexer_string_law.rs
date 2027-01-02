//! The shared string-literal law: escape diagnostics anchor at the
//! backslash and span the escape; `\uXXXXXX` requires exactly six hex
//! digits naming a Unicode scalar; level-0 backslash-newline terminates at
//! the literal opener without consuming the newline while level >= 1 keeps
//! it as content; a bare single quote is a generic unexpected-character
//! row; and the level-0 newline rule holds across literal text,
//! interpolation and comments.

mod common;

use rut_ast::lexer::token::{FPart, Tok};

fn lit_chunks(toks: &[rut_ast::lexer::token::Token]) -> Vec<String> {
    let mut out = Vec::new();
    for t in toks {
        if let Tok::FormattedString(f) = &t.tok {
            for p in &f.parts {
                if let FPart::Lit(s) = p {
                    out.push(s.clone());
                }
            }
        }
        if let Tok::Str(s) = &t.tok {
            out.push(s.clone());
        }
    }
    out
}

#[test]
fn escape_diagnostics_anchor_at_the_backslash_in_every_context() {
    for (src, what) in [
        ("\"a\\q\"", "plain literal"),
        ("f\"a\\q\"", "format literal"),
        ("f#\"\\q\"#", "level-1 format literal"),
    ] {
        let (_, budget) = common::lex(src);
        let diags = budget.rows();
        let d = diags
            .iter()
            .find(|d| d.message.contains("unknown escape"))
            .unwrap_or_else(|| panic!("{what}: {diags:?}"));
        let bs = src.find("\\q").expect("the escape is in the source") as u32;
        assert_eq!(
            (d.span.lo, d.span.hi),
            (bs, bs + 2),
            "{what}: the span is the backslash and escape only: {d:?}"
        );
        assert!(
            d.message.chars().all(|c| !c.is_control()),
            "{what}: single-line message: {:?}",
            d.message
        );
    }
}

#[test]
fn unicode_escape_requires_six_hex_digits_and_a_scalar() {
    for (src, want) in [
        ("\"\\u000041\"", "A"),
        ("\"\\u000061\"", "a"),
        ("\"\\u01F600\"", "😀"),
        ("\"\\u10FFFF\"", "\u{10FFFF}"),
    ] {
        let (out, budget) = common::lex(src);
        let toks = out.toks;
        let diags = budget.rows();
        assert!(diags.is_empty(), "{src:?}: {diags:?}");
        assert!(matches!(&toks[0].tok, Tok::Str(s) if s == want), "{src:?}");
    }
    // exactly six digits are consumed; a seventh hex digit is content
    let (out, budget) = common::lex("\"\\u0000417\"");
    let toks = out.toks;
    let diags = budget.rows();
    assert!(diags.is_empty(), "{diags:?}");
    assert!(matches!(&toks[0].tok, Tok::Str(s) if s == "A7"));

    // a valid six-digit escape that names no scalar keeps its scalar row
    for (src, cause) in [
        (
            "\"\\u00D800\"",
            "surrogate '00D800' is not a Unicode scalar value",
        ),
        (
            "\"\\u00DFFF\"",
            "surrogate '00DFFF' is not a Unicode scalar value",
        ),
        ("\"\\u110000\"", "out of range"),
        ("\"\\uFFFFFF\"", "out of range"),
    ] {
        let (_, budget) = common::lex(src);
        let diags = budget.rows();
        let d = diags
            .iter()
            .find(|d| d.message.contains("invalid \\u escape"))
            .unwrap_or_else(|| panic!("{src}: {diags:?}"));
        assert!(
            d.message.contains(cause),
            "{src}: message {:?} names {cause:?}",
            d.message
        );
        let bs = src.find('\\').unwrap() as u32;
        assert_eq!(
            (d.span.lo, d.span.hi),
            (bs, bs + 8),
            "{src}: the span covers the whole six-digit escape"
        );
    }

    // insufficient or non-hex digits: one row anchored at `\u`, spanning
    // `\u` plus the valid hex prefix only; quote/newline/source stay live
    for (src, consumed) in [
        ("\"\\u\"", "\\u"),
        ("\"\\u4\"", "\\u4"),
        ("\"\\u41\"", "\\u41"),
        ("\"\\u41x\"", "\\u41"),
        ("\"\\u4 1\"", "\\u4"),
        ("\"\\u{41}\"", "\\u"),
        ("\"\\u0000g\"", "\\u0000"),
    ] {
        let (_, budget) = common::lex(src);
        let diags = budget.rows();
        assert_eq!(diags.len(), 1, "{src}: {diags:?}");
        assert_eq!(
            diags[0].message, "invalid \\u escape — expected six hex digits",
            "{src}"
        );
        let bs = src.find('\\').unwrap() as u32;
        assert_eq!(
            (diags[0].span.lo, diags[0].span.hi),
            (bs, bs + consumed.len() as u32),
            "{src}: span covers consumed \\u + valid prefix only"
        );
    }
}

#[test]
fn backslash_newline_terminates_level0_and_is_content_at_level1() {
    // plain and format level-0 literals stop at the newline — one
    // unterminated row at the opener, the newline NOT consumed, and the
    // next line lexes as ordinary code.
    for (src, msg) in [
        ("\"a\\\nlet b = 2;", "unterminated string literal"),
        ("f\"a\\\nlet b = 2;", "unterminated format string"),
    ] {
        let (out, budget) = common::lex(src);
        let toks = out.toks;
        let diags = budget.rows();
        assert_eq!(diags.len(), 1, "{src:?}: {diags:?}");
        assert_eq!(diags[0].message, msg, "{src:?}");
        assert_eq!(diags[0].span.lo, 0, "anchored at the opener");
        assert!(
            toks.iter()
                .any(|t| t.tok == Tok::Ident
                    && &src[t.span.lo as usize..t.span.hi as usize] == "let"),
            "the next line lexes normally: {toks:?}"
        );
    }
    // level >= 1: `\` + newline is an unknown escape at the backslash
    // and the newline stays literal content
    let src = "f#\"a\\\nb\"#";
    let (out, budget) = common::lex(src);
    let toks = out.toks;
    let diags = budget.rows();
    let d = diags
        .iter()
        .find(|d| d.message.contains("unknown escape"))
        .unwrap_or_else(|| panic!("{diags:?}"));
    let bs = src.find('\\').unwrap() as u32;
    assert_eq!(
        (d.span.lo, d.span.hi),
        (bs, bs + 2),
        "the escape spans the backslash and the newline"
    );
    assert!(d.message.contains("\\n"), "{:?}", d.message);
    assert!(
        d.message.chars().all(|c| !c.is_control()),
        "single-line message: {:?}",
        d.message
    );
    assert!(
        lit_chunks(&toks).iter().any(|s| s.contains("a\nb")),
        "the newline stays content: {:?}",
        lit_chunks(&toks)
    );
}

#[test]
fn single_quotes_are_generic_unexpected_characters() {
    for src in ["let c = 'x';", "f\"{'x'}\""] {
        let (out, budget) = common::lex(src);
        let toks = out.toks;
        let diags = budget.rows();
        let quotes: Vec<_> = diags
            .iter()
            .filter(|d| d.message == "unexpected character `'`")
            .collect();
        assert_eq!(quotes.len(), 2, "{src:?}: both quotes: {diags:?}");
        let q = src.find('\'').unwrap() as u32;
        assert_eq!(
            (quotes[0].span.lo, quotes[0].span.hi),
            (q, q + 1),
            "{src:?}: the first quote"
        );
        assert_eq!(
            (quotes[1].span.lo, quotes[1].span.hi),
            (q + 2, q + 3),
            "{src:?}: the second quote"
        );
        assert!(
            !diags
                .iter()
                .any(|d| d.message.contains("character literals do not exist")),
            "{src:?}: no retired character-literal hint: {diags:?}"
        );
        assert!(
            toks.iter()
                .any(|t| t.tok == Tok::Ident && &src[t.span.lo as usize..t.span.hi as usize] == "x")
                || matches!(&toks[0].tok, Tok::FormattedString(f) if f.parts.iter().any(|p| match p {
                    FPart::Interpolation(it) => it.tokens.iter().any(|t| t.tok == Tok::Ident
                        && &src[t.span.lo as usize..t.span.hi as usize] == "x"),
                    FPart::Lit(_) => false,
                })),
            "{src:?}: the quoted body lexes generically: {toks:?}"
        );
    }
    // inside a string literal the quote characters are ordinary content
    let (_, budget) = common::lex("\"a'x'b\"");
    let diags = budget.rows();
    assert!(diags.is_empty(), "quotes in strings are content: {diags:?}");
}

#[test]
fn level0_newline_rule_holds_across_literal_interpolation_and_comment() {
    // each source ends its line at the fault so the next line is clean
    for src in ["f\"a\nlet b = 2;", "f\"a {x\nlet b = 2;"] {
        let (_, budget) = common::lex(src);
        let diags = budget.rows();
        assert_eq!(diags.len(), 1, "{src:?}: one row: {diags:?}");
        assert_eq!(
            diags[0].message, "unterminated format string",
            "{src:?}: the owning literal's row: {diags:?}"
        );
        assert_eq!(
            diags[0].span.lo, 0,
            "{src:?}: anchored at the outer format literal opener"
        );
    }
    // an unterminated block comment cut by the newline emits its own
    // partial-comment row before the outer literal's row
    let src = "f\"a {x /* c\nlet b = 2;";
    let (_, budget) = common::lex(src);
    let diags = budget.rows();
    assert_eq!(diags.len(), 2, "{src:?}: two rows: {diags:?}");
    assert_eq!(
        diags[0].message, "unterminated block comment",
        "{src:?}: comment row first: {diags:?}"
    );
    assert_eq!(
        (diags[0].span.lo, diags[0].span.hi),
        (7, 11),
        "{src:?}: partial comment span stops before the newline"
    );
    assert_eq!(
        diags[1].message, "unterminated format string",
        "{src:?}: the owning literal's row: {diags:?}"
    );
    assert_eq!(
        diags[1].span.lo, 0,
        "{src:?}: anchored at the outer format literal opener"
    );
    // plain literal newline is its own opener message
    let (_, budget) = common::lex("\"a\nlet b = 2;");
    let diags = budget.rows();
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].message, "unterminated string literal");
    // level >= 1 accepts newlines in body, interpolation and comment
    for src in [
        "f#\"a\nb\"#",
        "f#\"a {x\n} b\"#",
        "f#\"a {x /* c\nd */} b\"#",
    ] {
        let (_, budget) = common::lex(src);
        let diags = budget.rows();
        assert!(diags.is_empty(), "{src:?}: {diags:?}");
    }
}

#[test]
fn raw_literal_level_rules_and_escapes() {
    let (_, budget) = common::lex("r\"a\nb\"");
    let diags = budget.rows();
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("unterminated raw string")),
        "{diags:?}"
    );
    let (_, budget) = common::lex("r#\"a\nb\"#");
    let diags = budget.rows();
    assert!(diags.is_empty(), "{diags:?}");
    // raw strings never decode escapes
    let (_, budget) = common::lex("r#\"\\q\"#");
    let diags = budget.rows();
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn unicode_escape_never_crosses_quote_newline_or_eof() {
    // Closing quote: the escape row stops at `\u41`; the quote closes
    // the string and following source lexes normally.
    let src = "\"a\\u41\" x";
    let (out, budget) = common::lex(src);
    let toks = out.toks;
    let diags = budget.rows();
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(
        diags[0].message,
        "invalid \\u escape — expected six hex digits"
    );
    assert_eq!((diags[0].span.lo, diags[0].span.hi), (2, 6));
    assert_eq!(&src[2..6], "\\u41");
    assert_eq!(
        toks.iter()
            .map(|t| (&t.tok, t.span.lo, t.span.hi))
            .collect::<Vec<_>>(),
        vec![
            (&Tok::Str("a".to_string()), 0, 7),
            (&Tok::Ident, 8, 9),
            (&Tok::Eof, 9, 9),
        ]
    );

    // Level-0 newline (LF, CRLF, lone CR): the escape row is emitted
    // before the literal's unterminated row; the newline is unconsumed
    // and the next line lexes normally.
    for (src, let_at) in [
        ("\"a\\u41\nlet b = 2;", 7),
        ("\"a\\u41\r\nlet b = 2;", 8),
        ("\"a\\u41\rlet b = 2;", 7),
    ] {
        let (out, budget) = common::lex(src);
        let toks = out.toks;
        let diags = budget.rows();
        assert_eq!(diags.len(), 2, "{src:?}: {diags:?}");
        assert_eq!(
            diags[0].message, "invalid \\u escape — expected six hex digits",
            "{src:?}"
        );
        assert_eq!((diags[0].span.lo, diags[0].span.hi), (2, 6), "{src:?}");
        assert_eq!(diags[1].message, "unterminated string literal", "{src:?}");
        assert_eq!((diags[1].span.lo, diags[1].span.hi), (0, 6), "{src:?}");
        assert!(matches!(&toks[0].tok, Tok::Str(s) if s == "a"), "{src:?}");
        assert_eq!((toks[0].span.lo, toks[0].span.hi), (0, 6), "{src:?}");
        assert_eq!(
            toks[1].tok,
            Tok::Ident,
            "{src:?}: next line lexes: {toks:?}"
        );
        assert_eq!(
            &src[toks[1].span.lo as usize..toks[1].span.hi as usize],
            "let"
        );
        assert_eq!((toks[1].span.lo, toks[1].span.hi), (let_at, let_at + 3));
    }

    // Level >= 1 newline (LF, CRLF, lone CR): one escape row, the raw
    // line break stays for normal literal processing and normalizes to
    // `\n` content; the literal closes cleanly.
    for (src, len) in [
        ("f#\"a\\u41\nb\"#", 12),
        ("f#\"a\\u41\r\nb\"#", 13),
        ("f#\"a\\u41\rb\"#", 12),
    ] {
        let (out, diags) = common::lex(src);
        assert_eq!(diags.rows().len(), 1, "{src:?}: {:?}", diags.rows());
        assert_eq!(
            diags.rows()[0].message,
            "invalid \\u escape — expected six hex digits"
        );
        assert_eq!((diags.rows()[0].span.lo, diags.rows()[0].span.hi), (4, 8));
        assert_eq!(out.toks.len(), 2, "{src:?}: {:?}", out.toks);
        assert!(
            matches!(
                &out.toks[0].tok,
                Tok::FormattedString(f)
                    if matches!(f.parts.as_slice(), [FPart::Lit(s)] if s == "a\nb")
            ),
            "{src:?}: {:?}",
            out.toks[0]
        );
        assert_eq!((out.toks[0].span.lo, out.toks[0].span.hi), (0, len));
    }

    // EOF: escape row first, literal unterminated row second.
    let (out, budget) = common::lex("\"a\\u41");
    let toks = out.toks;
    let diags = budget.rows();
    assert_eq!(diags.len(), 2, "{diags:?}");
    assert_eq!(
        diags[0].message,
        "invalid \\u escape — expected six hex digits"
    );
    assert_eq!((diags[0].span.lo, diags[0].span.hi), (2, 6));
    assert_eq!(diags[1].message, "unterminated string literal");
    assert_eq!((diags[1].span.lo, diags[1].span.hi), (0, 6));
    assert!(matches!(&toks[0].tok, Tok::Str(s) if s == "a"));
    assert_eq!(toks[0].span.lo, 0);
    assert_eq!(toks[1].tok, Tok::Eof);

    let (out, budget) = common::lex("f#\"a\\u41");
    let toks = out.toks;
    let diags = budget.rows();
    assert_eq!(diags.len(), 2, "{diags:?}");
    assert_eq!(
        diags[0].message,
        "invalid \\u escape — expected six hex digits"
    );
    assert_eq!((diags[0].span.lo, diags[0].span.hi), (4, 8));
    assert_eq!(diags[1].message, "unterminated format string");
    assert_eq!((diags[1].span.lo, diags[1].span.hi), (0, 8));
    assert!(matches!(
        &toks[0].tok,
        Tok::FormattedString(f)
            if matches!(f.parts.as_slice(), [FPart::Lit(s)] if s == "a")
    ));
    assert_eq!(toks[1].tok, Tok::Eof);

    // Valid fixed escapes stay unchanged.
    let (out, budget) = common::lex("\"\\u000041\"");
    let toks = out.toks;
    let diags = budget.rows();
    assert!(diags.is_empty(), "{diags:?}");
    assert!(matches!(&toks[0].tok, Tok::Str(s) if s == "A"));
}

#[test]
fn unknown_escape_display_has_a_single_backslash() {
    for (src, want) in [
        ("\"\\\t\"", "unknown escape `\\t`"),
        ("\"\\\x07\"", "unknown escape `\\u{7}`"),
        ("\"\\\x7f\"", "unknown escape `\\u{7f}`"),
        ("\"\\q\"", "unknown escape `\\q`"),
        ("\"\\é\"", "unknown escape `\\é`"),
    ] {
        let (_, budget) = common::lex(src);
        let diags = budget.rows();
        assert_eq!(diags.len(), 1, "{src:?}: {diags:?}");
        assert_eq!(diags[0].message, want, "{src:?}: {diags:?}");
        assert!(
            !diags[0].message.contains("\\\\"),
            "{src:?}: no doubled backslash: {:?}",
            diags[0].message
        );
    }
    // backslash + newline at level >= 1: single-backslash `\n` display
    let src = "f#\"a\\\nb\"#";
    let (_, budget) = common::lex(src);
    let diags = budget.rows();
    let d = diags
        .iter()
        .find(|d| d.message.starts_with("unknown escape"))
        .unwrap_or_else(|| panic!("{diags:?}"));
    assert_eq!(d.message, "unknown escape `\\n`", "{:?}", d.message);
    assert!(!d.message.contains("\\\\"), "{:?}", d.message);
    assert_eq!((d.span.lo, d.span.hi), (4, 6));
}

#[test]
fn backslash_at_eof_emits_escape_then_literal_unterminated_rows() {
    for (src, esc_span, lit_msg) in [
        ("\"a\\", (2, 3), "unterminated string literal"),
        ("f#\"a\\", (4, 5), "unterminated format string"),
    ] {
        let (out, budget) = common::lex(src);
        let toks = out.toks;
        let diags = budget.rows();
        assert_eq!(diags.len(), 2, "{src:?}: {diags:?}");
        assert_eq!(diags[0].message, "unterminated escape", "{src:?}");
        assert_eq!((diags[0].span.lo, diags[0].span.hi), esc_span, "{src:?}");
        assert_eq!(diags[1].message, lit_msg, "{src:?}");
        assert_eq!(
            (diags[1].span.lo, diags[1].span.hi),
            (0, src.len() as u32),
            "{src:?}"
        );
        assert_eq!(toks.len(), 2, "{src:?}: {toks:?}");
        assert_eq!(toks[1].tok, Tok::Eof);
    }
}
