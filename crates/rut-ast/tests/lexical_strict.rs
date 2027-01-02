//! The strict-lexeme law: raw source spans, Unicode XID identifiers,
//! ASCII whitespace only, and only the documented string escapes.

mod common;

use rut_ast::lexer::is_ident;
use rut_ast::lexer::token::{FloatSuffix, IntSuffix, Tok};
use rut_ast::Doc;
use rut_ast::Interner;

fn assert_parses_clean(src: &str) {
    let doc = Doc::parse(src.to_string(), &mut Interner::new());
    let errors = doc.ast().errors();
    assert!(errors.is_empty(), "{src:?}: {errors:?}");
}

fn assert_unexpected_at(src: &str, needle: &str, expected_span: (u32, u32)) {
    let (_, budget) = common::lex(src);
    let diags = budget.rows();
    let text = src;
    let d = diags
        .iter()
        .find(|d| {
            d.message.contains("unexpected character")
                && d.span.lo == expected_span.0
                && d.span.hi == expected_span.1
        })
        .unwrap_or_else(|| {
            panic!("{src:?} {needle:?}: no unexpected-character diag at expected span: {diags:?}")
        });
    let shown = if needle == "\u{feff}" {
        "\\u{feff}"
    } else {
        needle
    };
    assert!(
        d.message.contains(shown),
        "{src:?}: message {:?} does not name {shown:?}",
        d.message
    );
    assert_eq!(
        &text[d.span.lo as usize..d.span.hi as usize],
        needle,
        "the diag span covers the offending character's raw bytes"
    );
    assert!(
        d.message.chars().all(|c| !c.is_control()),
        "diagnostic message must be single-line and control-free: {:?}",
        d.message
    );
}

#[test]
fn unicode_xid_identifiers_parse_clean() {
    let src = concat!(
        "function main() -> nil {\n",
        "    let café = 1;\n",
        "    let 变量 = 2;\n",
        "    let λ = 3;\n",
        "    let $ = 4;\n",
        "    let on_click$ = 5;\n",
        "}\n",
    );
    assert_parses_clean(src);
    let (out, budget) = common::lex(src);
    let diags = budget.rows();
    let toks = out.toks;
    assert!(diags.is_empty(), "{diags:?}");
    let idents: Vec<&str> = toks
        .iter()
        .filter(|t| t.tok == Tok::Ident)
        .map(|t| &src[t.span.lo as usize..t.span.hi as usize])
        .collect();
    for name in ["café", "变量", "λ", "$", "on_click$"] {
        assert!(idents.contains(&name), "{name}: {idents:?}");
    }
    for name in ["café", "变量", "λ", "$", "on_click$"] {
        assert!(is_ident(name), "{name} is an identifier");
    }
    for not in ["", "1abc", "a b", "😀", "café\u{a0}"] {
        assert!(!is_ident(not), "{not:?} is not an identifier");
    }
}

#[test]
fn non_ident_non_ascii_symbols_are_unexpected_characters_at_their_span() {
    let prefix = "let x = 1;\n";
    let p = prefix.len() as u32;
    for (ch, bytes) in [
        ("😀", "😀".len() as u32),
        ("©", "©".len() as u32),
        ("±", "±".len() as u32),
        ("\u{a0}", "\u{a0}".len() as u32),
        ("\u{201c}", "\u{201c}".len() as u32),
        ("\u{201d}", "\u{201d}".len() as u32),
        ("\u{3000}", "\u{3000}".len() as u32),
    ] {
        let src = format!("{prefix}{ch}\n");
        assert_unexpected_at(&src, ch, (p, p + bytes));
    }
}

#[test]
fn a_mid_file_bom_is_content_and_double_bom_leaves_the_second_unexpected() {
    // one leading BOM is skipped as trivia at scan start
    let (_, budget) = common::lex("\u{feff}let x = 1;\n");
    let diags = budget.rows();
    assert!(diags.is_empty(), "{diags:?}");

    // a mid-file BOM is content, never an identifier
    let src = "let x = 1;\u{feff}let y = 2;\n";
    let p = "let x = 1;".len() as u32;
    assert_unexpected_at(src, "\u{feff}", (p, p + 3));

    // two leading BOMs: the first is skipped as trivia, the second is
    // content and diagnoses at its raw span
    let src = "\u{feff}\u{feff}let x = 1;\n";
    let (out, budget) = common::lex(src);
    let diags = budget.rows();
    let toks = out.toks;
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert!(
        diags[0].message.contains("unexpected character"),
        "{:?}",
        diags[0]
    );
    assert_eq!((diags[0].span.lo, diags[0].span.hi), (3, 6));
    assert!(
        toks.iter().all(|t| !(t.tok == Tok::Ident
            && src[t.span.lo as usize..t.span.hi as usize].contains('\u{feff}'))),
        "BOM is not an identifier: {toks:?}"
    );
}

#[test]
fn leading_bom_and_raw_line_breaks_stay_in_raw_spans() {
    let src = "\u{feff}let a = 1;\r\nlet b = 2;\rlet c = 3;\r\n";
    let (out, budget) = common::lex(src);
    let diags = budget.rows();
    assert!(diags.is_empty(), "{:?}", diags);
    assert_eq!(out.toks[0].span.lo, 3, "the BOM is skipped; spans are raw");
    assert_eq!(
        &src[out.toks[0].span.lo as usize..out.toks[0].span.hi as usize],
        "let"
    );
    // raw line starts: BOM 3 + "let a = 1;" 10 + CRLF 2 = 15;
    // "let b = 2;" 10 + lone CR 1 = 26; "let c = 3;" 10 + CRLF 2 = 38
    assert_eq!(out.line_starts, vec![0, 15, 26, 38]);
}

#[test]
fn raw_control_characters_in_code_are_rejected_with_escaped_messages() {
    let (_, budget) = common::lex("let x = 1;\u{7}\n");
    let diags = budget.rows();
    let d = diags
        .iter()
        .find(|d| d.message.contains("unexpected character"))
        .unwrap_or_else(|| panic!("{diags:?}"));
    assert!(
        d.message.contains("\\u{7}"),
        "escaped control: {:?}",
        d.message
    );
    assert!(
        d.message.chars().all(|c| !c.is_control()),
        "single-line message: {:?}",
        d.message
    );

    // raw controls inside literals and comments are content, not lex errors
    let (_, budget) = common::lex("let s = \"a\u{7}b\";\n// comment \u{7}\n");
    let diags = budget.rows();
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn only_documented_escapes_are_accepted() {
    // every escape diagnostic anchors at the backslash and spans the
    // escape itself — never the whole literal opener.
    for (literal, bad) in [("\"\\'\"", "\\'"), ("\"\\0\"", "\\0")] {
        let (_, budget) = common::lex(literal);
        let diags = budget.rows();
        let d = diags
            .iter()
            .find(|d| d.message.contains("unknown escape"))
            .unwrap_or_else(|| panic!("{literal:?}: {diags:?}"));
        assert!(d.message.contains(bad), "{:?} names {bad}", d.message);
        assert!(
            d.message.chars().all(|c| !c.is_control()),
            "single-line message: {:?}",
            d.message
        );
        let bs = literal.find('\\').unwrap() as u32;
        assert_eq!(
            (d.span.lo, d.span.hi),
            (bs, bs + bad.len() as u32),
            "the escape span covers the backslash and escape: {d:?}"
        );
    }

    // documented escapes are accepted
    let (out, budget) = common::lex(r#""\t\n\r\b\f\\\"\u000041""#);
    let diags = budget.rows();
    let toks = out.toks;
    assert!(diags.is_empty(), "{diags:?}");
    let strs: Vec<&str> = toks
        .iter()
        .filter_map(|t| match &t.tok {
            Tok::Str(s) => Some(s.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(strs, vec!["\t\n\r\u{8}\u{c}\\\"A"]);
}

#[test]
fn unicode_escapes_require_six_hex_digits_and_a_scalar() {
    let (out, budget) = common::lex("\"\\u000041\"");
    let diags = budget.rows();
    let toks = out.toks;
    assert!(diags.is_empty(), "{diags:?}");
    assert!(matches!(&toks[0].tok, Tok::Str(s) if s == "A"));
    let (out, budget) = common::lex("\"\\u01F600\"");
    let diags = budget.rows();
    let toks = out.toks;
    assert!(diags.is_empty(), "{diags:?}");
    assert!(matches!(&toks[0].tok, Tok::Str(s) if s == "😀"));

    for (bad, cause, consumed) in [
        ("\\u110000", "out of range", "\\u110000"),
        ("\\u00D800", "Unicode scalar value", "\\u00D800"),
        ("\\u", "expected six hex digits", "\\u"),
        ("\\u41", "expected six hex digits", "\\u41"),
        ("\\u0000g", "expected six hex digits", "\\u0000"),
        ("\\u{41}", "expected six hex digits", "\\u"),
        ("\\u4 1", "expected six hex digits", "\\u4"),
    ] {
        let src = format!("\"{bad}\"");
        let (_, budget) = common::lex(&src);
        let diags = budget.rows();
        let d = diags
            .iter()
            .find(|d| d.message.contains("invalid \\u escape"))
            .unwrap_or_else(|| panic!("{bad}: {diags:?}"));
        assert!(
            d.message.contains(cause),
            "{bad}: message {:?} names the cause {cause:?}",
            d.message
        );
        let bs = src.find('\\').unwrap() as u32;
        assert_eq!(
            (d.span.lo, d.span.hi),
            (bs, bs + consumed.len() as u32),
            "{bad}: span covers only the consumed escape prefix"
        );
    }

    // The old brace spelling is an error; it never parses a unicode escape.
    let (_, budget) = common::lex("\"\\u{41}\"");
    let diags = budget.rows();
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(
        diags[0].message,
        "invalid \\u escape — expected six hex digits"
    );

    // An insufficient \u at EOF emits its escape row and the literal's
    // unterminated row; an insufficient \u before a quote stops there
    // and the quote closes the literal.
    let src = "\"\\u41";
    let (_, budget) = common::lex(src);
    let diags = budget.rows();
    let d = diags
        .iter()
        .find(|d| d.message.contains("invalid \\u escape"))
        .unwrap_or_else(|| panic!("{diags:?}"));
    assert_eq!((d.span.lo, d.span.hi), (1, 5));
    let src = "\"\\u41\"";
    let (out, budget) = common::lex(src);
    let diags = budget.rows();
    let toks = out.toks;
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!((diags[0].span.lo, diags[0].span.hi), (1, 5));
    assert!(matches!(&toks[0].tok, Tok::Str(s) if s.is_empty()));
}

#[test]
fn a_level0_backslash_newline_terminates_the_literal_at_the_opener() {
    // level 0: `\` + newline does not consume the newline — the literal
    // ends with the ordinary unterminated row at its opener, and the
    // next line lexes as ordinary tokens.
    let src = "\"a\\\nlet b = 2;";
    let (out, budget) = common::lex(src);
    let diags = budget.rows();
    let toks = out.toks;
    let d = diags
        .iter()
        .find(|d| d.message.contains("unterminated string literal"))
        .unwrap_or_else(|| panic!("{diags:?}"));
    assert_eq!(d.span.lo, 0, "anchored at the string opener");
    assert!(
        !diags.iter().any(|d| d.message.contains("unknown escape")),
        "the backslash-newline is not an unknown escape at level 0: {diags:?}"
    );
    assert!(
        toks.iter()
            .any(|t| t.tok == Tok::Ident && &src[t.span.lo as usize..t.span.hi as usize] == "let"),
        "the next line lexes normally: {toks:?}"
    );
    assert!(
        diags.len() == 1,
        "one row for the unterminated literal: {diags:?}"
    );
}

#[test]
fn a_single_quote_is_a_generic_unexpected_character() {
    let src = "let c = 'x';";
    let (out, budget) = common::lex(src);
    let diags = budget.rows();
    let toks = out.toks;
    assert_eq!(
        diags.len(),
        2,
        "each bare quote is its own unexpected-character row: {diags:?}"
    );
    let q = src.find('\'').unwrap() as u32;
    for (d, off) in diags.iter().zip([q, q + 2]) {
        assert_eq!(d.message, "unexpected character `'`", "{d:?}");
        assert_eq!((d.span.lo, d.span.hi), (off, off + 1), "{d:?}");
    }
    assert!(
        toks.iter()
            .any(|t| t.tok == Tok::Ident && &src[t.span.lo as usize..t.span.hi as usize] == "x"),
        "the quoted body lexes generically: {toks:?}"
    );
}

#[test]
fn comment_next_code_and_attachability_use_ascii_layout_only() {
    // BOM then ASCII space/tab prefix starts the first line; CRLF and
    // lone CR line breaks keep later comments attachable; trailing
    // ASCII space/tab trims off the span, and the gap to the next code
    // skips only space/tab/raw line breaks while counting breaks.
    let src = "\u{feff} \t// one \t\r\n\t// two\r  // three\nconst x = 1;";
    let (out, budget) = common::lex(src);
    let diags = budget.rows();
    assert!(diags.is_empty(), "{:?}", diags);
    assert_eq!(out.comments.len(), 3, "{:?}", out.comments);
    let one = src.find("// one").unwrap() as u32;
    let two = src.find("// two").unwrap() as u32;
    let three = src.find("// three").unwrap() as u32;
    let code = src.find("const").unwrap() as u32;
    assert_eq!(
        out.comments.iter().map(|c| c.text(src)).collect::<Vec<_>>(),
        vec![" one", " two", " three"]
    );
    assert!(
        out.comments.iter().all(|c| c.attachable),
        "{:?}",
        out.comments
    );
    assert_eq!(out.comments[0].next_code, two);
    assert_eq!(out.comments[0].nl_after, 1, "CRLF counts once");
    assert_eq!(out.comments[1].next_code, three);
    assert_eq!(out.comments[1].nl_after, 1, "lone CR counts once");
    assert_eq!(out.comments[2].next_code, code);
    assert_eq!(out.comments[2].nl_after, 1);
    assert_eq!(out.comments[0].span.lo, one);
    assert_eq!(out.comments[1].span.lo, two);
    assert_eq!(out.comments[2].span.lo, three);

    // NBSP, ideographic space, and a control byte are code bytes, not
    // comment layout: next_code stops at them and a same-line prefix
    // containing one is not attachable.
    for ch in ["\u{a0}", "\u{3000}", "\u{7}"] {
        let after = format!("// a\n{ch}let x = 1;");
        let (out, budget) = common::lex(&after);
        let diags = budget.rows();
        assert_eq!(out.comments.len(), 1, "{ch:?}");
        assert_eq!(out.comments[0].text(&after), " a");
        assert_eq!(out.comments[0].next_code, 5, "{ch:?}: not skipped");
        assert_eq!(out.comments[0].nl_after, 1, "{ch:?}");
        assert!(out.comments[0].attachable);
        assert!(
            diags.iter().any(|d| {
                d.message.contains("unexpected character")
                    && d.span.lo == 5
                    && d.span.hi == 5 + ch.len() as u32
            }),
            "{ch:?}: {:?}",
            diags
        );

        let before = format!("{ch}// a\nlet x = 1;");
        let (out, budget) = common::lex(&before);
        let diags = budget.rows();
        assert_eq!(out.comments.len(), 1, "{ch:?}");
        assert_eq!(out.comments[0].text(&before), " a");
        assert!(
            !out.comments[0].attachable,
            "{ch:?}: prefix is not ASCII space/tab"
        );
        assert_eq!(
            out.comments[0].next_code,
            before.find("let").unwrap() as u32,
            "{ch:?}"
        );
        assert!(
            diags.iter().any(|d| {
                d.message.contains("unexpected character")
                    && d.span.lo == 0
                    && d.span.hi == ch.len() as u32
            }),
            "{ch:?}: {:?}",
            diags
        );
    }
}

#[test]
fn comment_next_code_is_u32_max_at_eof() {
    for src in ["// eof", "  // eof  \t\n", "/* block */"] {
        let (out, _) = common::lex(src);
        assert_eq!(out.comments.len(), 1, "{src:?}");
        let c = &out.comments[0];
        assert_eq!(c.next_code, u32::MAX, "{src:?}");
        assert_eq!(c.nl_after, 0, "{src:?}: no next code after EOF");
        assert_eq!(c.attachable, src.contains("//"), "{src:?}");
        if src.contains("//") {
            assert_eq!(c.text(src), " eof", "{src:?}: trailing trim");
        } else {
            assert_eq!(c.text(src), " block ", "{src:?}");
        }
    }
}

#[test]
fn invalid_radix_digits_stay_one_malformed_radix_literal() {
    for (src, bad, radix, want_sfx, body_len) in [
        ("0b102", "2", 2u32, None, 5u32),
        ("0o89", "8", 8, None, 4),
        ("0b102_1", "2", 2, None, 7),
        ("0b102uint8", "2", 2, Some(IntSuffix::U8), 5),
        ("0o89int32", "8", 8, Some(IntSuffix::I32), 4),
    ] {
        let (out, budget) = common::lex(src);
        let diags = budget.rows();
        let toks = out.toks;
        assert_eq!(diags.len(), 1, "{src:?}: {diags:?}");
        assert_eq!(
            diags[0].message,
            format!("invalid digit `{bad}` for base {radix} literal"),
            "{src:?}"
        );
        assert_eq!(
            (diags[0].span.lo, diags[0].span.hi),
            (0, body_len),
            "{src:?}: the row spans the malformed digit body"
        );
        assert_eq!(toks.len(), 2, "{src:?}: one Int token + EOF: {toks:?}");
        assert!(
            matches!(toks[0].tok, Tok::Int(0, sfx) if sfx == want_sfx),
            "{src:?}: {:?}",
            toks[0]
        );
        assert_eq!(
            (toks[0].span.lo, toks[0].span.hi),
            (0, src.len() as u32),
            "{src:?}: suffix handling stays inside the one literal token"
        );
        assert_eq!(toks[1].tok, Tok::Eof);
    }

    // A base prefix with no digits still goes through the same suffix
    // finish path and stays one token + one row at EOF.
    for src in ["0b", "0o", "0x", "0b_"] {
        let (out, budget) = common::lex(src);
        let diags = budget.rows();
        let toks = out.toks;
        assert_eq!(diags.len(), 1, "{src:?}: {diags:?}");
        assert_eq!(diags[0].message, "missing digits after base prefix");
        assert_eq!((diags[0].span.lo, diags[0].span.hi), (0, src.len() as u32));
        assert_eq!(toks.len(), 2, "{src:?}: {toks:?}");
        assert!(matches!(toks[0].tok, Tok::Int(0, None)), "{src:?}");
        assert_eq!((toks[0].span.lo, toks[0].span.hi), (0, src.len() as u32));
    }
}

#[test]
fn numeric_suffix_boundary_is_ascii_only() {
    // A non-ASCII word scalar after a valid suffix is a separate
    // identifier; the suffix stays attached.
    let src = "10uint8é";
    let (out, budget) = common::lex(src);
    let diags = budget.rows();
    let toks = out.toks;
    assert!(diags.is_empty(), "{diags:?}");
    assert!(matches!(toks[0].tok, Tok::Int(10, Some(IntSuffix::U8))));
    assert_eq!((toks[0].span.lo, toks[0].span.hi), (0, 7));
    assert_eq!(toks[1].tok, Tok::Ident);
    assert_eq!(
        &src[toks[1].span.lo as usize..toks[1].span.hi as usize],
        "é"
    );
    assert_eq!((toks[1].span.lo, toks[1].span.hi), (7, 9));

    let src = "1.0float32λ";
    let (out, budget) = common::lex(src);
    let diags = budget.rows();
    let toks = out.toks;
    assert!(diags.is_empty(), "{diags:?}");
    assert!(matches!(
        toks[0].tok,
        Tok::Float(bits, Some(FloatSuffix::F32)) if f64::from_bits(bits) == 1.0
    ));
    assert_eq!((toks[0].span.lo, toks[0].span.hi), (0, 10));
    assert_eq!(toks[1].tok, Tok::Ident);
    assert_eq!(
        &src[toks[1].span.lo as usize..toks[1].span.hi as usize],
        "λ"
    );
    assert_eq!((toks[1].span.lo, toks[1].span.hi), (10, 12));

    let src = "0xFF_uint32é";
    let (out, budget) = common::lex(src);
    let diags = budget.rows();
    let toks = out.toks;
    assert!(diags.is_empty(), "{diags:?}");
    assert!(matches!(toks[0].tok, Tok::Int(255, Some(IntSuffix::U32))));
    assert_eq!((toks[0].span.lo, toks[0].span.hi), (0, 11));
    assert_eq!(toks[1].tok, Tok::Ident);
    assert_eq!(
        &src[toks[1].span.lo as usize..toks[1].span.hi as usize],
        "é"
    );
    assert_eq!((toks[1].span.lo, toks[1].span.hi), (11, 13));

    // ASCII alphanumeric, `_`, and `$` still refuse the suffix and
    // leave the trailing word to identifier lexing.
    for (src, head, rest) in [
        ("10uint8x", "10", "uint8x"),
        ("10uint8_", "10", "uint8_"),
        ("10uint8$", "10", "uint8$"),
        ("10uint82", "10", "uint82"),
        ("1.0float32x", "1.0", "float32x"),
    ] {
        let (out, budget) = common::lex(src);
        let diags = budget.rows();
        let toks = out.toks;
        assert_eq!(diags.len(), 1, "{src:?}: {diags:?}");
        assert_eq!(diags[0].message, "invalid numeric suffix", "{src:?}");
        assert_eq!(
            (diags[0].span.lo, diags[0].span.hi),
            (0, head.len() as u32),
            "{src:?}"
        );
        assert_eq!(toks.len(), 3, "{src:?}: {toks:?}");
        assert!(
            matches!(toks[0].tok, Tok::Int(10, None) | Tok::Float(_, None)),
            "{src:?}: {:?}",
            toks[0]
        );
        assert_eq!((toks[0].span.lo, toks[0].span.hi), (0, head.len() as u32));
        assert_eq!(toks[1].tok, Tok::Ident, "{src:?}");
        assert_eq!(
            &src[toks[1].span.lo as usize..toks[1].span.hi as usize],
            rest,
            "{src:?}"
        );
        assert_eq!(
            (toks[1].span.lo, toks[1].span.hi),
            (head.len() as u32, src.len() as u32)
        );
    }
}

#[test]
fn numeric_describe_uses_the_source_span_spelling() {
    for (src, want) in [
        ("255uint32", "integer literal `255uint32`"),
        ("0xFF_uint32", "integer literal `0xFF_uint32`"),
        ("1_000", "integer literal `1_000`"),
        ("0b1010", "integer literal `0b1010`"),
        ("10", "integer literal `10`"),
        ("1.0float64", "float literal `1.0float64`"),
        ("3.14float32", "float literal `3.14float32`"),
        ("1_0.5_0", "float literal `1_0.5_0`"),
        ("2.50", "float literal `2.50`"),
    ] {
        let (out, budget) = common::lex(src);
        let diags = budget.rows();
        let toks = out.toks;
        assert!(diags.is_empty(), "{src:?}: {diags:?}");
        assert_eq!(toks[0].describe(src), want, "{src:?}");
    }
}

#[test]
fn expected_token_descriptions_need_no_source_span() {
    for (tok, want) in [
        (Tok::Semi, "`;`"),
        (Tok::Eq, "`=`"),
        (Tok::LBrace, "`{`"),
        (Tok::RParen, "`)`"),
        (Tok::Ident, "identifier"),
        (Tok::Int(1, None), "integer literal"),
        (Tok::Str("x".into()), "string literal"),
        (Tok::Eof, "end of file"),
    ] {
        assert_eq!(tok.describe_expected(), want, "{tok:?}");
    }
    let doc = Doc::parse(
        "function f() { let x = 1 }".to_string(),
        &mut Interner::new(),
    );
    let errors = doc.ast().errors();
    assert!(
        errors
            .iter()
            .any(|d| d.message == "expected `;`, found `}`"),
        "{errors:?}"
    );
}

#[test]
fn malformed_radix_literals_draw_one_primary_row() {
    for (src, msg, want_sfx, diag_hi, token_end) in [
        (
            "0b102a",
            "invalid digit `2` for base 2 literal",
            None,
            5u32,
            5u32,
        ),
        ("0xG", "missing digits after base prefix", None, 2, 2),
        (
            "0x_uint8",
            "missing digits after base prefix",
            Some(IntSuffix::U8),
            3,
            8,
        ),
        (
            "0b102uint8",
            "invalid digit `2` for base 2 literal",
            Some(IntSuffix::U8),
            5,
            10,
        ),
    ] {
        let (out, budget) = common::lex(src);
        let diags = budget.rows();
        let toks = out.toks;
        assert_eq!(diags.len(), 1, "{src:?}: {diags:?}");
        assert_eq!(diags[0].message, msg, "{src:?}");
        assert_eq!(
            (diags[0].span.lo, diags[0].span.hi),
            (0, diag_hi),
            "{src:?}"
        );
        assert_eq!(toks[0].tok, Tok::Int(0, want_sfx), "{src:?}");
        assert_eq!(
            (toks[0].span.lo, toks[0].span.hi),
            (0, token_end),
            "{src:?}: malformed literal token span"
        );
        if src == "0b102a" || src == "0xG" {
            assert_eq!(
                toks.len(),
                3,
                "{src:?}: trailing word lexes as its own token: {toks:?}"
            );
            assert_eq!(toks[1].tok, Tok::Ident, "{src:?}");
        } else {
            assert_eq!(toks.len(), 2, "{src:?}: {toks:?}");
        }
        assert_eq!(toks.last().map(|t| &t.tok), Some(&Tok::Eof), "{src:?}");
    }
    // A malformed radix body that also overflows still draws one row.
    let (_, budget) = common::lex("0x10000000000000000g");
    let diags = budget.rows();
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].message, "integer literal out of range");
    // A decimal overflow followed by a boundary word also draws one row.
    let (_, budget) = common::lex("18446744073709551616x");
    let diags = budget.rows();
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].message, "integer literal out of range");
}
