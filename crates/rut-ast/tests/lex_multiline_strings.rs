//! The hash-leveled string literal law — `r#"..."#` and `f#"..."#`.
//!
//! The hash count is the multi-line opt-in AND the quote-embedding
//! level: level 0 (`"..."`, `f"..."`, `r"..."`) keeps the single-line
//! law byte-for-byte (a newline is an "unterminated" diagnostic), level
//! `n >= 1` lets newlines through and closes at the first `"` followed
//! by at least `n` `#`s. Every byte between the delimiters is the value
//! — no escapes (raw), no indentation stripping, no newline magic.

mod common;

use rut_ast::lexer::diag::{render_diags, DIAG_MAX, DIAG_SUMMARY};
use rut_ast::lexer::span::Span;
use rut_ast::lexer::token::{FPart, Tok, Token};

/// The single `RawStr` token of a one-literal source, plus its diags.
fn raw_of(src: &str) -> (String, usize) {
    let (out, budget) = common::lex(src);
    let diags = budget.rows();
    let toks = out.toks;
    let strs: Vec<&String> = toks
        .iter()
        .filter_map(|t| match &t.tok {
            Tok::RawStr(s) => Some(s),
            _ => None,
        })
        .collect();
    assert_eq!(strs.len(), 1, "{src:?}: expected one raw literal");
    (strs[0].clone(), diags.len())
}

/// The single `FormattedString` token of a one-literal source, plus its diags.
fn fstr_of(src: &str) -> (rut_ast::lexer::token::FormattedStringTok, usize) {
    let (out, budget) = common::lex(src);
    let diags = budget.rows();
    let toks = out.toks;
    let fs: Vec<&rut_ast::lexer::token::FormattedStringTok> = toks
        .iter()
        .filter_map(|t| match &t.tok {
            Tok::FormattedString(f) => Some(f),
            _ => None,
        })
        .collect();
    assert_eq!(fs.len(), 1, "{src:?}: expected one format literal");
    (fs[0].clone(), diags.len())
}

fn lit_chunks(f: &rut_ast::lexer::token::FormattedStringTok) -> Vec<&str> {
    f.parts
        .iter()
        .filter_map(|p| match p {
            rut_ast::lexer::token::FPart::Lit(s) => Some(s.as_str()),
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------- level 0
// frozen: every pre-hash-form behavior is asserted here so a future
// edit cannot silently relax the single-line law.

#[test]
fn level0_laws_are_unchanged() {
    // plain / raw / format still close at the first `"`
    assert_eq!(raw_of(r#"r"a"b""#).0, "a");
    // ... still diagnose a newline inside the body (sources end at the
    // newline so the case yields exactly the one diagnostic)
    assert_eq!(raw_of("r\"a\nb").1, 1);
    assert_eq!(fstr_of("f\"a{x}b\n").1, 1);
    // ... and the plain string still terminates on its own line
    let (out, budget) = common::lex("\"a\nb");
    let diags = budget.rows();
    let toks = out.toks;
    assert_eq!(diags.len(), 1, "plain multi-line body must diagnose");
    assert!(matches!(toks[0].tok, Tok::Str(ref s) if s == "a"));
}

#[test]
fn level0_raw_embeds_nothing() {
    // a `"` at level 0 always closes — value can never contain one
    assert_eq!(raw_of(r#"r"x""#).0, "x");
    assert_eq!(raw_of(r#"r"""#).0, "");
}

// ---------------------------------------------------------------- raw n=1

#[test]
fn raw1_spans_lines_verbatim() {
    let (v, d) = raw_of("r#\"a\nb\"#");
    assert_eq!(d, 0);
    assert_eq!(v, "a\nb");
    // the leading newline after the opener is part of the value
    let (v, d) = raw_of("r#\"\n  select id\n  from users\n\"#");
    assert_eq!(d, 0);
    assert_eq!(v, "\n  select id\n  from users\n");
}

#[test]
fn raw1_embeds_quotes() {
    let (v, d) = raw_of(r##"r#"she said "never""#"##);
    assert_eq!(d, 0);
    assert_eq!(v, "she said \"never\"");
    // a `"` with a SHORT `#` run is content, run included
    let (v, d) = raw_of(r###"r##"flag = "# done"##"###);
    assert_eq!(d, 0);
    assert_eq!(v, "flag = \"# done");
}

#[test]
fn raw1_embeds_backslash_and_quotes_together() {
    // raw: `\` is an ordinary byte at every level
    let (v, d) = raw_of(r##"r#"C:\temp\"x""#"##);
    assert_eq!(d, 0);
    assert_eq!(v, "C:\\temp\\\"x\"");
}

#[test]
fn raw_levels_embed_hash_runs() {
    // level 2 embeds `"#`; level 3 embeds `"##`
    let (v, _) = raw_of(r###"r##"a"#b"##"###);
    assert_eq!(v, "a\"#b");
    let (v, _) = raw_of(r####"r###"a"##b"###"####);
    assert_eq!(v, "a\"##b");
}

#[test]
fn raw_multiline_one_liner() {
    // hashes without newlines are legal too — embedding is their other
    // job. `r#""#` is the EMPTY string at level 1; one content `"` needs
    // one more
    let (v, d) = raw_of(r##"r#""#"##);
    assert_eq!(d, 0);
    assert_eq!(v, "");
    let (v, d) = raw_of("r#\"\"\"#");
    assert_eq!(d, 0);
    assert_eq!(v, "\"");
}

#[test]
fn raw_multiline_utf8_across_lines() {
    let (v, d) = raw_of("r#\"héllo\nwörld\"#");
    assert_eq!(d, 0);
    assert_eq!(v, "h\u{e9}llo\nw\u{f6}rld");
}

#[test]
fn raw_multiline_crlf_normalizes_to_lf() {
    // the raw-source line-break rule reaches inside the literal:
    // multi-line raw values are LF-only by construction
    let (v, d) = raw_of("r#\"a\r\nb\"#");
    assert_eq!(d, 0);
    assert_eq!(v, "a\nb");
}

#[test]
fn raw_multiline_eof_diagnoses_at_opener() {
    let src = "let x = r#\"abc\ndef";
    let (out, budget) = common::lex(src);
    let diags = budget.rows();
    let toks = out.toks;
    assert_eq!(diags.len(), 1);
    assert!(diags[0].message.contains("unterminated raw string"));
    // the partial literal still tokens (same law as level 0), its span
    // — and the diag's — anchored at the OPENING quote even though the
    // body swallowed the rest of the file
    assert_eq!(toks.len(), 5); // let x = <raw> Eof
    assert!(matches!(&toks[3].tok, Tok::RawStr(s) if s == "abc\ndef"));
    assert_eq!(toks[3].span.lo as usize, 8);
    assert_eq!(diags[0].span.lo, toks[3].span.lo);
}

// ------------------------------------------------------------- malformed

#[test]
fn hashes_without_quote_diagnose() {
    let (_, budget) = common::lex("let x = r#abc");
    let diags = budget.rows();
    assert_eq!(diags.len(), 1);
    assert!(diags[0].message.contains("expected `\"` after `r#`"));
    let (_, budget) = common::lex("let x = f## y");
    let diags = budget.rows();
    assert_eq!(diags.len(), 1);
    assert!(diags[0].message.contains("expected `\"` after `f##`"));
}

#[test]
fn surplus_hashes_after_close_are_stray() {
    // close consumes exactly n of the run — the surplus `#` lexes alone
    let (_, budget) = common::lex(r###"r#"x"##"###);
    let diags = budget.rows();
    assert!(
        diags
            .iter()
            .any(|d| d.message.contains("unexpected character `#`")),
        "surplus `#` after the close must be a stray-character diag"
    );
}

// -------------------------------------------------------------- f-string

#[test]
fn fstr1_spans_lines_and_keeps_interpolations() {
    let src = "f#\"a\n{x}\nb\"#";
    let (f, d) = fstr_of(src);
    assert_eq!(d, 0);
    assert_eq!(lit_chunks(&f), vec!["a\n", "\nb"]);
    let FPart::Interpolation(interp) = &f.parts[1] else {
        panic!("expected one interpolation, got {:?}", f.parts[1]);
    };
    let open = src.find("{x}").unwrap() as u32;
    assert_eq!(interp.span.lo, open, "brace-inclusive interpolation span");
    assert_eq!(interp.span.hi, open + 3);
    assert_eq!(interp.tokens.len(), 1, "ordinary tokens, no synthetic EOF");
    assert_eq!(interp.tokens[0].tok, Tok::Ident);
    assert_eq!(
        &src[interp.tokens[0].span.lo as usize..interp.tokens[0].span.hi as usize],
        "x"
    );
    assert_eq!(interp.tokens[0].span.lo, open + 1);
}

#[test]
fn fstr1_embeds_quotes_and_braces() {
    // `"` not followed by n `#`s is a chunk byte; {{ }} stay literal
    let (f, d) = fstr_of(r##"f#"say "hi" {{x}} {y}"#"##);
    assert_eq!(d, 0);
    assert_eq!(lit_chunks(&f), vec!["say \"hi\" {x} "]);
}

#[test]
fn fstr1_escapes_still_work() {
    let (f, d) = fstr_of("f#\"a\\tb\\nc {n}\"#");
    assert_eq!(d, 0);
    assert_eq!(lit_chunks(&f), vec!["a\tb\nc "]);
}

#[test]
fn fstr_level0_newline_in_interpolation_unterminates() {
    // level 0 owns the line break of its whole source extent: a raw
    // newline inside an interpolation is the ordinary unterminated
    // format string at the opener, never a per-interpolation diagnostic.
    let (_, budget) = common::lex("f\"a {\nx}");
    let diags = budget.rows();
    assert_eq!(diags.len(), 1, "one row: {diags:?}");
    assert_eq!(diags[0].message, "unterminated format string");
    assert_eq!(diags[0].span.lo, 0, "anchored at the opener");

    // a block comment interrupted by the newline also owns its partial
    // unterminated row (emitted before the outer literal winds down)
    let (_, budget) = common::lex("f\"a {x /* c\nd */}");
    let diags = budget.rows();
    assert_eq!(diags.len(), 2, "two rows: {diags:?}");
    assert_eq!(diags[0].message, "unterminated block comment");
    assert_eq!(
        (diags[0].span.lo, diags[0].span.hi),
        (7, 11),
        "the partial comment row stops before the newline"
    );
    assert_eq!(diags[1].message, "unterminated format string");
    assert_eq!(diags[1].span.lo, 0, "anchored at the opener");
}

#[test]
fn fstr_level1_newlines_and_comments_are_valid_trivia() {
    // a level >= 1 literal allows newlines inside its body, its
    // interpolation, and comments there — comments are ordinary trivia.
    let src = "f#\"a {\nx\n} b\"#";
    let (f, d) = fstr_of(src);
    assert_eq!(d, 0);
    assert_eq!(lit_chunks(&f), vec!["a ", " b"]);
    let FPart::Interpolation(interp) = &f.parts[1] else {
        panic!("expected one interpolation, got {:?}", f.parts[1]);
    };
    assert!(
        interp.tokens.iter().any(|t| {
            t.tok == Tok::Ident && &src[t.span.lo as usize..t.span.hi as usize] == "x"
        }),
        "the reference token survives: {:?}",
        interp.tokens
    );
    let (_, budget) = common::lex("f#\"a {x /* c\nd */} b\"#");
    let diags = budget.rows();
    assert!(diags.is_empty(), "comment newlines are trivia: {diags:?}");
}

#[test]
fn fstr_lone_brace_is_refused_but_doubled_is_literal() {
    let (_, budget) = common::lex("f\"a}b\"");
    let diags = budget.rows();
    assert_eq!(diags.len(), 1, "{diags:?}");
    assert_eq!(
        diags[0].message,
        "unmatched `}` in format string — write `}}` for a literal brace"
    );
    assert_eq!(diags[0].span.lo, 3);
    let (f, d) = fstr_of("f\"a}}b\"");
    assert_eq!(d, 0);
    assert_eq!(lit_chunks(&f), vec!["a}b"]);
}

#[test]
fn fstr_nested_quotes_close_interpolation_and_lex_at_root() {
    // Plan B: a quote inside an interpolation closes the interpolation
    // window and the level-0 format closes at that same quote; the rest
    // lexes at root (no nested Str token is created in the interpolation).
    let src = r#"f"a={"x\"}y"}b""#;
    let (out, budget) = common::lex(src);
    let diags = budget.rows();
    let toks = out.toks;
    let Tok::FormattedString(f) = &toks[0].tok else {
        panic!("expected one format literal, got {toks:?}");
    };
    assert_eq!((toks[0].span.lo, toks[0].span.hi), (0, 6));
    assert_eq!(lit_chunks(f), vec!["a="]);
    let FPart::Interpolation(interp) = &f.parts[1] else {
        panic!("expected one interpolation, got {:?}", f.parts[1]);
    };
    assert_eq!((interp.span.lo, interp.span.hi), (4, 5));
    assert!(interp.tokens.is_empty());
    assert!(
        interp
            .tokens
            .iter()
            .all(|t| !matches!(t.tok, Tok::Str(_) | Tok::FormattedString(_))),
        "no nested literal token in the interpolation"
    );
    assert_eq!(diags.len(), 2, "{diags:?}");
    assert_eq!(diags[0].message, "unexpected character `\\\\`");
    assert_eq!((diags[0].span.lo, diags[0].span.hi), (7, 8));
    assert_eq!(diags[1].message, "unterminated string literal");
    assert_eq!((diags[1].span.lo, diags[1].span.hi), (14, 15));
    let tail: Vec<&str> = toks[1..]
        .iter()
        .map(|t| &src[t.span.lo as usize..t.span.hi as usize])
        .collect();
    assert_eq!(tail, vec!["x", "\"}y\"", "}", "b", "\"", ""]);

    // `r` stays an ordinary identifier and the quote closes the format;
    // the following root string is an ordinary `Str`.
    let src = r#"f"a={r"x"}b""#;
    let (out, budget) = common::lex(src);
    let diags = budget.rows();
    let toks = out.toks;
    assert!(diags.is_empty(), "{diags:?}");
    let Tok::FormattedString(f) = &toks[0].tok else {
        panic!("expected one format literal, got {toks:?}");
    };
    assert_eq!((toks[0].span.lo, toks[0].span.hi), (0, 7));
    let FPart::Interpolation(interp) = &f.parts[1] else {
        panic!("expected one interpolation, got {:?}", f.parts[1]);
    };
    assert_eq!(
        interp.tokens[0].tok,
        Tok::Ident,
        "`r` is an ordinary identifier: {:?}",
        interp.tokens
    );
    assert_eq!(
        &src[interp.tokens[0].span.lo as usize..interp.tokens[0].span.hi as usize],
        "r"
    );
    assert!(
        interp
            .tokens
            .iter()
            .all(|t| !matches!(t.tok, Tok::Str(_) | Tok::FormattedString(_))),
        "no nested literal token in the interpolation: {:?}",
        interp.tokens
    );
    let tail: Vec<&str> = toks[1..]
        .iter()
        .map(|t| &src[t.span.lo as usize..t.span.hi as usize])
        .collect();
    assert_eq!(tail, vec!["x", "\"}b\"", ""]);
}

#[test]
fn malformed_deep_fstrings_are_bounded() {
    // Depth is the parser's one authority: the lexer stays iterative and
    // emits no `nesting too deep` row. Under plan B the repeated opener
    // run alternates a closed format token (its interpolation ends at the
    // next quote) and a root `{`, bounded in a single pass.
    let src = "f\"{".repeat(1000);
    let (out, budget) = common::lex(&src);
    let diags = budget.rows();
    let toks = out.toks;
    assert!(diags.is_empty(), "exact lexer panel: {diags:?}");
    assert_eq!(toks.len(), 1001, "500 format+brace pairs + EOF");
    assert_eq!(toks[0].span, Span::new(0, 5));
    assert!(matches!(
        &toks[0].tok,
        Tok::FormattedString(f)
            if matches!(
                f.parts.as_slice(),
                [FPart::Interpolation(it)]
                    if (it.span.lo, it.span.hi) == (2, 4)
                        && matches!(
                            it.tokens.as_slice(),
                            [Token { tok: Tok::Ident, span }]
                                if &src[span.lo as usize..span.hi as usize] == "f"
                        )
            )
    ));
    assert_eq!(toks[1].tok, Tok::LBrace);
    assert_eq!(toks[1].span, Span::new(5, 6));
    assert_eq!(toks.last().map(|t| t.span), Some(Span::new(3000, 3000)));
    assert!(
        !diags.iter().any(|d| d.message == "nesting too deep"),
        "the lexer emits no depth row: {diags:?}"
    );

    // The lexer's own per-file budget keeps the first DIAG_MAX rows and
    // drops the rest — no root-cause override, no unbounded output.
    let noisy = format!("{}const x = {};", "@".repeat(50), "f\"{".repeat(1000));
    let (_, budget) = common::lex(&noisy);
    let diags = budget.rows();
    assert_eq!(
        diags.len(),
        DIAG_MAX,
        "raw lex rows stop at the budget: {diags:?}"
    );
    for (i, d) in diags.iter().enumerate() {
        assert_eq!(d.message, "unexpected character `@`");
        assert_eq!(d.span, Span::new(i as u32, i as u32 + 1));
    }
    let rendered = render_diags(&noisy, diags);
    assert!(
        !rendered.contains("nesting too deep"),
        "no lexer depth text: {rendered}"
    );
    assert_eq!(
        rendered.matches("error: unexpected character `@`").count(),
        DIAG_MAX,
        "bounded rendered rows: {rendered}"
    );
    assert!(
        !rendered.contains(DIAG_SUMMARY),
        "the raw lex door returns exactly the capped rows; the canonical \
         Doc panel owns the overflow summary: {rendered}"
    );
}

#[test]
fn fstr1_eof_diagnoses() {
    let (_, budget) = common::lex("f#\"abc\ndef");
    let diags = budget.rows();
    assert_eq!(diags.len(), 1);
    assert!(diags[0].message.contains("unterminated format string"));
}

#[test]
fn raw_and_format_still_do_not_combine() {
    // `rf#..."#` is the word `rf`, two stray `#`s, and a plain string —
    // never a special token
    let src = "rf#\"x\"#";
    let (out, budget) = common::lex(src);
    let diags = budget.rows();
    let toks = out.toks;
    assert_eq!(toks[0].tok, Tok::Ident);
    assert_eq!(
        &src[toks[0].span.lo as usize..toks[0].span.hi as usize],
        "rf"
    );
    assert!(matches!(&toks[1].tok, Tok::Str(s) if s == "x"));
    assert_eq!(
        diags
            .iter()
            .filter(|d| d.message.contains("unexpected character `#`"))
            .count(),
        2
    );
}

// ------------------------------------------------------------- patterns

#[test]
fn hash_levels_do_not_leak_into_words() {
    // `r` and `f` stay ordinary identifiers when not glued to a literal
    let src = "let r = 1; let f = 2;";
    let (out, budget) = common::lex(src);
    let diags = budget.rows();
    let toks = out.toks;
    assert_eq!(diags.len(), 0);
    assert!(toks
        .iter()
        .any(|t| t.tok == Tok::Ident && &src[t.span.lo as usize..t.span.hi as usize] == "r"));
    assert!(toks
        .iter()
        .any(|t| t.tok == Tok::Ident && &src[t.span.lo as usize..t.span.hi as usize] == "f"));
}

#[test]
fn multi_level_hashed_literals_at_eof_report_at_their_opener() {
    for (src, want_msg) in [
        ("r##\"a", "unterminated raw string literal"),
        ("f##\"a", "unterminated format string"),
    ] {
        let (out, budget) = common::lex(src);
        let diags = budget.rows();
        let toks = out.toks;
        assert_eq!(diags.len(), 1, "{src:?}: {diags:?}");
        assert_eq!(diags[0].message, want_msg, "{src:?}");
        assert_eq!(
            (diags[0].span.lo, diags[0].span.hi),
            (0, src.len() as u32),
            "{src:?}: anchored at the opener through EOF"
        );
        assert_eq!(toks.len(), 2, "{src:?}: {toks:?}");
        assert_eq!((toks[0].span.lo, toks[0].span.hi), (0, src.len() as u32));
        assert_eq!(toks[1].tok, Tok::Eof);
    }
    assert!(matches!(
        &common::lex("r##\"a").0.toks[0].tok,
        Tok::RawStr(s) if s == "a"
    ));
    assert!(matches!(
        &common::lex("f##\"a").0.toks[0].tok,
        Tok::FormattedString(f)
            if matches!(f.parts.as_slice(), [FPart::Lit(s)] if s == "a")
    ));
}

#[test]
fn malformed_prefix_long_hash_run_message_is_bounded() {
    let src = format!("r{}abc", "#".repeat(500));
    let (_, budget) = common::lex(&src);
    let diags = budget.rows();
    assert_eq!(diags.len(), 1, "{:?}", diags);
    let message = &diags[0].message;
    assert!(
        message.len() <= 200,
        "producer message stays bounded: {} bytes: {message:?}",
        message.len()
    );
    assert!(
        message.contains("500") && message.contains("`#` hashes"),
        "count form names the run size: {message:?}"
    );
    assert!(
        !message.contains(&"#".repeat(9)),
        "no long hash run is materialized in the message: {message:?}"
    );
    // Small runs keep the exact spelling.
    for (src, want) in [
        (
            "r#abc",
            "expected `\"` after `r#` to open the string literal",
        ),
        (
            "f## y",
            "expected `\"` after `f##` to open the string literal",
        ),
    ] {
        let (_, budget) = common::lex(src);
        let diags = budget.rows();
        assert_eq!(diags.len(), 1, "{src:?}: {:?}", diags);
        assert_eq!(diags[0].message, want, "{src:?}");
    }
}
