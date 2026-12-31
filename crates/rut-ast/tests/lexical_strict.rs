//! The strict-lexeme law: canonical source text, Unicode XID identifiers,
//! ASCII whitespace only, and only the documented string escapes.

use rut_ast::lexer::lexer::{canonical, is_ident, lex};
use rut_ast::lexer::token::Tok;
use rut_ast::parser::parse_with_recover;
use rut_ast::Interner;

fn assert_parses_clean(src: &str) {
    let doc = parse_with_recover(src.to_string(), &mut Interner::new());
    let errors = doc.ast().errors();
    assert!(errors.is_empty(), "{src:?}: {errors:?}");
}

fn assert_unexpected_at(src: &str, needle: &str, expected_span: (u32, u32)) {
    let text = canonical(src).into_owned();
    let (_, diags) = lex(src);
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
        "the diag span covers the offending character's canonical bytes"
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
    let (toks, diags) = lex(src);
    assert!(diags.is_empty(), "{diags:?}");
    let idents: Vec<String> = toks
        .iter()
        .filter_map(|t| match &t.tok {
            Tok::Ident(name) => Some(name.clone()),
            _ => None,
        })
        .collect();
    for name in ["café", "变量", "λ", "$", "on_click$"] {
        assert!(idents.iter().any(|n| n == name), "{name}: {idents:?}");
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
    // one leading BOM is stripped by canonicalization
    let (_, diags) = lex("\u{feff}let x = 1;\n");
    assert!(diags.is_empty(), "{diags:?}");

    // a mid-file BOM is content, never an identifier
    let src = "let x = 1;\u{feff}let y = 2;\n";
    let p = "let x = 1;".len() as u32;
    assert_unexpected_at(src, "\u{feff}", (p, p + 3));

    // two leading BOMs: the first is stripped, the second is unexpected
    let src = "\u{feff}\u{feff}let x = 1;\n";
    let (toks, diags) = lex(src);
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert!(
        diags[0].message.contains("unexpected character"),
        "{:?}",
        diags[0]
    );
    assert_eq!((diags[0].span.lo, diags[0].span.hi), (0, 3));
    assert!(
        toks.iter()
            .all(|t| !matches!(&t.tok, Tok::Ident(s) if s.contains('\u{feff}'))),
        "BOM is not an identifier: {toks:?}"
    );
}

#[test]
fn leading_bom_and_crlf_normalize_before_lexing() {
    let (toks, diags) = lex("\u{feff}let a = 1;\r\nlet b = 2;\rlet c = 3;\r\n");
    assert!(diags.is_empty(), "{diags:?}");
    assert_eq!(toks[0].span.lo, 0, "spans start at canonical byte 0");
    let text = canonical("\u{feff}let a = 1;\r\nlet b = 2;\rlet c = 3;\r\n").into_owned();
    assert_eq!(text, "let a = 1;\nlet b = 2;\nlet c = 3;\n");
}

#[test]
fn raw_control_characters_in_code_are_rejected_with_escaped_messages() {
    let (_, diags) = lex("let x = 1;\u{7}\n");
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
    let (_, diags) = lex("let s = \"a\u{7}b\";\n// comment \u{7}\n");
    assert!(diags.is_empty(), "{diags:?}");
}

#[test]
fn only_documented_escapes_are_accepted() {
    // every escape diagnostic anchors at the backslash and spans the
    // escape itself — never the whole literal opener.
    for (literal, bad) in [("\"\\'\"", "\\'"), ("\"\\0\"", "\\0")] {
        let (_, diags) = lex(literal);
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
    let (toks, diags) = lex(r#""\t\n\r\b\f\\\"\u{41}""#);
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
fn unicode_escapes_require_one_to_six_hex_digits_and_a_scalar() {
    let (toks, diags) = lex("\"\\u{41}\"");
    assert!(diags.is_empty(), "{diags:?}");
    assert!(matches!(&toks[0].tok, Tok::Str(s) if s == "A"));

    for (bad, cause) in [
        ("\\u{00000041}", "more than six hex digits"),
        ("\\u{110000}", "out of range"),
        ("\\u{D800}", "Unicode scalar value"),
        ("\\u{}", "no hex digits"),
        ("\\u{4 1}", "not hexadecimal"),
        ("\\u{xyz}", "not hexadecimal"),
    ] {
        let src = format!("\"{bad}\"");
        let (_, diags) = lex(&src);
        let d = diags
            .iter()
            .find(|d| d.message.contains("invalid \\u{...} escape"))
            .unwrap_or_else(|| panic!("{bad}: {diags:?}"));
        assert!(
            d.message.contains(cause),
            "{bad}: message {:?} names the cause {cause:?}",
            d.message
        );
        let bs = src.find('\\').unwrap() as u32;
        let end = src.find('}').unwrap() as u32 + 1;
        assert_eq!(
            (d.span.lo, d.span.hi),
            (bs, end),
            "{bad}: the span covers the escape from the backslash"
        );
    }

    // an unterminated \u{...} runs from the backslash to the literal end
    let src = "\"\\u{41\"";
    let (_, diags) = lex(src);
    let d = diags
        .iter()
        .find(|d| d.message.contains("unterminated \\u{...} escape"))
        .unwrap_or_else(|| panic!("{diags:?}"));
    assert_eq!(d.span.lo, src.find('\\').unwrap() as u32);
}

#[test]
fn a_level0_backslash_newline_terminates_the_literal_at_the_opener() {
    // level 0: `\` + newline does not consume the newline — the literal
    // ends with the ordinary unterminated row at its opener, and the
    // next line lexes as ordinary tokens.
    let src = "\"a\\\nlet b = 2;";
    let (toks, diags) = lex(src);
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
            .any(|t| matches!(&t.tok, Tok::Ident(s) if s == "let")),
        "the next line lexes normally: {toks:?}"
    );
    assert!(
        diags.len() == 1,
        "one row for the unterminated literal: {diags:?}"
    );
}

#[test]
fn a_single_quoted_character_is_one_hint_diagnostic() {
    let src = "let c = 'x';";
    let (toks, diags) = lex(src);
    assert_eq!(
        diags.len(),
        1,
        "one row, never two bare quote rows: {diags:?}"
    );
    assert_eq!(
        diags[0].message,
        "character literals do not exist — write a double-quoted string \"x\" or string::from_code(n)"
    );
    let q = src.find('\'').unwrap() as u32;
    assert_eq!((diags[0].span.lo, diags[0].span.hi), (q, q + 3));
    assert!(
        !toks
            .iter()
            .any(|t| matches!(&t.tok, Tok::Ident(s) if s == "x")),
        "the quoted span is consumed as one diagnostic: {toks:?}"
    );
}
