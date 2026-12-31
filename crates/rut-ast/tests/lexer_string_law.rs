//! The shared string-literal law: escape diagnostics anchor at the
//! backslash and span the escape; `\u{...}` names its exact failure;
//! level-0 backslash-newline terminates at the literal opener without
//! consuming the newline while level >= 1 keeps it as content; `'x'` is
//! one character-literal hint; and the level-0 newline rule holds across
//! literal text, interpolation, nested strings and comments.

use rut_ast::lexer::lexer::lex;
use rut_ast::lexer::token::{FPart, Tok};

const CHAR_MSG: &str =
    "character literals do not exist — write a double-quoted string \"x\" or string::from_code(n)";

fn lit_chunks(toks: &[rut_ast::lexer::token::Token]) -> Vec<String> {
    let mut out = Vec::new();
    for t in toks {
        if let Tok::FStr(f) = &t.tok {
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
        ("f\"{ \"a\\q\" }\"", "nested string inside interpolation"),
    ] {
        let (_, diags) = lex(src);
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
fn unicode_escape_causes_are_exact_and_backslash_anchored() {
    for (src, cause) in [
        ("\"\\u{}\"", "no hex digits"),
        ("\"\\u{4 1}\"", "not hexadecimal"),
        ("\"\\u{xyz}\"", "not hexadecimal"),
        ("\"\\u{00000041}\"", "more than six hex digits"),
        (
            "\"\\u{D800}\"",
            "surrogate 'D800' is not a Unicode scalar value",
        ),
        ("\"\\u{110000}\"", "out of range"),
    ] {
        let (_, diags) = lex(src);
        let d = diags
            .iter()
            .find(|d| d.message.contains("invalid \\u{...} escape"))
            .unwrap_or_else(|| panic!("{src}: {diags:?}"));
        assert!(
            d.message.contains(cause),
            "{src}: message {:?} names {cause:?}",
            d.message
        );
        let bs = src.find('\\').unwrap() as u32;
        let end = src.find('}').unwrap() as u32 + 1;
        assert_eq!(
            (d.span.lo, d.span.hi),
            (bs, end),
            "{src}: span covers the whole escape"
        );
    }
    // missing `{` and unterminated `{...` keep their own causes
    let (_, diags) = lex("\"\\u41\"");
    let d = diags
        .iter()
        .find(|d| d.message.contains("expected `{` after \\u"))
        .unwrap_or_else(|| panic!("{diags:?}"));
    assert_eq!(d.span.lo, 1);
    let src = "\"\\u{41\"";
    let (_, diags) = lex(src);
    let d = diags
        .iter()
        .find(|d| d.message.contains("unterminated \\u{...} escape"))
        .unwrap_or_else(|| panic!("{diags:?}"));
    assert_eq!(d.span.lo, src.find('\\').unwrap() as u32);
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
        let (toks, diags) = lex(src);
        assert_eq!(diags.len(), 1, "{src:?}: {diags:?}");
        assert_eq!(diags[0].message, msg, "{src:?}");
        assert_eq!(diags[0].span.lo, 0, "anchored at the opener");
        assert!(
            toks.iter()
                .any(|t| matches!(&t.tok, Tok::Ident(s) if s == "let")),
            "the next line lexes normally: {toks:?}"
        );
    }
    // level >= 1: `\` + newline is an unknown escape at the backslash
    // and the newline stays literal content
    let src = "f#\"a\\\nb\"#";
    let (toks, diags) = lex(src);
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
fn single_quoted_character_is_one_hint_everywhere() {
    for src in ["let c = 'x';", "f\"{'x'}\""] {
        let (_, diags) = lex(src);
        let chars: Vec<_> = diags.iter().filter(|d| d.message == CHAR_MSG).collect();
        assert_eq!(chars.len(), 1, "{src:?}: one character hint: {diags:?}");
        let q = src.find('\'').unwrap() as u32;
        assert_eq!(
            (chars[0].span.lo, chars[0].span.hi),
            (q, q + 3),
            "{src:?}: the quoted span"
        );
        assert_eq!(
            diags
                .iter()
                .filter(|d| d.message.contains("unexpected character"))
                .count(),
            0,
            "{src:?}: never a second unexpected-character row: {diags:?}"
        );
    }
    // inside a string literal the quote characters are ordinary content
    let (_, diags) = lex("\"a'x'b\"");
    assert!(diags.is_empty(), "quotes in strings are content: {diags:?}");
}

#[test]
fn level0_newline_rule_holds_across_literal_interpolation_and_comment() {
    // each source ends its line at the fault so the next line is clean
    for src in [
        "f\"a\nlet b = 2;",
        "f\"a {x\nlet b = 2;",
        "f\"a {x /* c\nlet b = 2;",
        "f\"a { \"x\" /* c\ny",
    ] {
        let (_, diags) = lex(src);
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
    // plain literal newline is its own opener message
    let (_, diags) = lex("\"a\nlet b = 2;");
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(diags[0].message, "unterminated string literal");
    // level >= 1 accepts newlines in body, interpolation, nested string
    // and comment alike
    for src in [
        "f#\"a\nb\"#",
        "f#\"a {x\n} b\"#",
        "f#\"a {x /* c\nd */} b\"#",
        "f#\"a { \"x\ny\" } b\"#",
    ] {
        let (_, diags) = lex(src);
        assert!(diags.is_empty(), "{src:?}: {diags:?}");
    }
}

#[test]
fn raw_literal_level_rules_and_escapes() {
    let (_, diags) = lex("r\"a\nb\"");
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("unterminated raw string")),
        "{diags:?}"
    );
    let (_, diags) = lex("r#\"a\nb\"#");
    assert!(diags.is_empty(), "{diags:?}");
    // raw strings never decode escapes
    let (_, diags) = lex("r#\"\\q\"#");
    assert!(diags.is_empty(), "{diags:?}");
}
