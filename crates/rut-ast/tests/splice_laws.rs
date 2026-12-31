//! The token splice's unit pins — window placement, convergence, the
//! re-lex opening laws. Moved verbatim from the in-crate block; every
//! door here is pub (the corpus-scale property ride is
//! `tests/splice_props.rs`).

use rut_ast::lexer::lexer::lex_normalized;
use rut_ast::lexer::source::{Edit, Source};
use rut_ast::lexer::splice::{splice_tokens, TokenChange};
use rut_ast::lexer::token::{FPart, Tok, Token};

/// the lex lane's assembly: text + table + tokens from one scan
fn src_toks(text: &str) -> (Source, Vec<Token>) {
    let (toks, _, _, lines) = lex_normalized(text, false);
    (Source::new(text.to_string(), lines), toks)
}

/// the pipeline order: the edit diffs, the Source is built over the
/// old table and edited, THEN the splice sees it
fn apply_edit(text: &str, new: &str, toks: &mut Vec<Token>) -> TokenChange {
    let e = Edit::between(text, new);
    let (_, _, _, lines) = lex_normalized(text, false);
    let mut src = Source::new(text.to_string(), lines);
    src.edit(&e);
    splice_tokens(toks, &src, &e)
}

#[test]
fn a_small_mid_file_edit_relexes_a_small_window() {
    let text = "let a = 1;\nlet b = 2;\nlet c = 3;\n";
    let (src, mut toks) = src_toks(text);
    let n_before = toks.len();
    let change = apply_edit(text, "let a = 1;\nlet bb = 2;\nlet c = 3;\n", &mut toks);
    let (_, cold) = src_toks("let a = 1;\nlet bb = 2;\nlet c = 3;\n");
    assert_eq!(toks, cold, "spliced ≡ cold");
    // the dirty range is a window, not the whole stream: line 1's
    // tokens stay put, the edit's line and the shifted suffix follow
    assert!(change.start > 0, "the untouched prefix stays put");
    assert!(
        change.end - change.start < n_before,
        "a one-char insert relexes a window, not the file: {change:?}"
    );
    let _ = src;
}

#[test]
fn an_edit_inside_a_literal_reanchors_to_the_literal() {
    let text = "let a = 1;\nlet s = r#\"\nline one\nline two\n\"#;\nlet n = 2;\n";
    let new = "let a = 1;\nlet s = r#\"\nline one\nline TWO\n\"#;\nlet n = 2;\n";
    let (_, mut toks) = src_toks(text);
    let change = apply_edit(text, new, &mut toks);
    let (_, cold) = src_toks(new);
    assert_eq!(toks, cold, "spliced ≡ cold across a multi-line raw string");
    // the line boundary past the edit sits INSIDE the raw string
    // (the window would re-lex literal bytes as code), so the
    // window opened at the literal's own start: line 1's tokens
    // stay, the `let s =` head of the literal's line is dirty
    // with it
    assert_eq!(change.start, 5, "{change:?}");
    let first_dirty = &toks[change.start];
    assert_eq!(&first_dirty.tok, &Tok::Ident("let".into()));
    assert_eq!(first_dirty.span.lo, 11);
}

#[test]
fn an_fstr_suffix_shifts_its_interpolations_with_it() {
    // the edit sits BEFORE the f-string, so the FStr token rides the
    // shifted suffix — its interpolation span and tokens must move with it
    let text = "let n = 2;\nlet s = f\"x{a}y\";\n";
    let new = "let q = 0;\nlet n = 2;\nlet s = f\"x{a}y\";\n";
    let (_, mut toks) = src_toks(text);
    apply_edit(text, new, &mut toks);
    let (_, cold) = src_toks(new);
    assert_eq!(toks, cold, "spliced ≡ cold");
    let (span, interp) = toks
        .iter()
        .find_map(|t: &Token| match &t.tok {
            Tok::FStr(f) => {
                let interp = f.parts.iter().find_map(|p| match p {
                    FPart::Interpolation(interp) => Some((interp.span, interp.tokens.clone())),
                    FPart::Lit(_) => None,
                });
                Some((t.span, interp))
            }
            _ => None,
        })
        .expect("the f-string token survives");
    assert_eq!(span.lo, 30, "the token shifted by the inserted 11 bytes");
    let (ispan, itoks) = interp.expect("the interpolation survives");
    assert_eq!(
        (ispan.lo, ispan.hi),
        (33, 36),
        "brace-inclusive shifted span"
    );
    assert_eq!(itoks.len(), 1, "one ordinary token, no synthetic EOF");
    assert_eq!(itoks[0].span.lo, 34, "the reference token shifted with it");
    assert_eq!(itoks[0].span.hi, 35);
}

#[test]
fn appending_at_eof_converges_through_eof() {
    let text = "let a = 1;\n";
    let new = "let a = 1;\nlet b = 2;\n";
    let (_, mut toks) = src_toks(text);
    apply_edit(text, new, &mut toks);
    let (_, cold) = src_toks(new);
    assert_eq!(toks, cold);
    assert_eq!(toks.last().unwrap().tok, Tok::Eof);
}

#[test]
fn deleting_everything_leaves_the_eof_token() {
    let text = "let a = 1;\nlet b = 2;\n";
    let (_, mut toks) = src_toks(text);
    let e = Edit::between(text, "");
    let (_, _, _, lines) = lex_normalized(text, false);
    let mut src = Source::new(text.to_string(), lines);
    src.edit(&e);
    splice_tokens(&mut toks, &src, &e);
    assert_eq!(src.text(), "");
    assert_eq!(toks.len(), 1);
    assert_eq!(toks[0].tok, Tok::Eof);
    assert_eq!(toks[0].span.lo, 0);
    assert_eq!(toks[0].span.hi, 0);
}

#[test]
fn deleting_the_tail_keeps_the_window_open() {
    // old_end sits past the new text's length here — the sanity
    // check must not misread that as an impossible edit
    let text = "let a = 1;\nlet b = 2;\nlet c = 3;\n";
    let new = "let a = 1;\nlet b = 2;\nlet c";
    let (_, mut toks) = src_toks(text);
    let change = apply_edit(text, new, &mut toks);
    let (_, cold) = src_toks(new);
    assert_eq!(toks, cold);
    assert!(
        change.end < toks.len(),
        "the shifted Eof suffix survived: {change:?}"
    );
}

#[test]
fn an_unterminated_literal_after_the_edit_stays_cold_equal() {
    // the relexed window produces a diagnostic (dropped — the Doc
    // pipeline re-derives diagnostics); the TOKEN stream must still
    // equal the cold lex
    let text = "let a = \"ok\";\nlet b = 2;\n";
    let new = "let a = \"ok\nlet b = 2;\n";
    let (_, mut toks) = src_toks(text);
    apply_edit(text, new, &mut toks);
    let (_, cold) = src_toks(new);
    assert_eq!(toks, cold);
}

// ── law 3's pins: the re-lex window opens where a cold lex opens ──

#[test]
fn a_window_never_opens_inside_a_block_comment() {
    // ground truth 11, both literals. (1) an append at EOF after
    // an unterminated block comment: the old line start at the edit
    // sits INSIDE the comment — the window must pull back to the
    // comment's opener, or the `}` lexes as code
    let text = "let a = 1;\n/* never closed\n";
    let new = "let a = 1;\n/* never closed\n}\n";
    let (_, mut toks) = src_toks(text);
    let change = apply_edit(text, new, &mut toks);
    let (_, cold) = src_toks(new);
    assert_eq!(toks, cold, "spliced ≡ cold across the open comment");
    assert!(
        change.window_lo <= 11,
        "the window opened inside the comment: {change:?}"
    );
    // (2) a rename whose line start sits inside a CLOSED multi-line
    // comment — same law, the comment's bytes are no code
    let text = "let a = 1;\n/* multi\n   line */ fn foo() {}\nlet x = 1;\n";
    let new = "let a = 1;\n/* multi\n   line */ fn foobar() {}\nlet x = 1;\n";
    let (_, mut toks) = src_toks(text);
    let change = apply_edit(text, new, &mut toks);
    let (_, cold) = src_toks(new);
    assert_eq!(toks, cold, "spliced ≡ cold across the closed comment");
    assert!(
        change.window_lo <= 11,
        "the window opened inside the comment: {change:?}"
    );
}

#[test]
fn an_edit_at_eof_relexes_an_open_construct() {
    // ground truth 11: an edit at/after the last token's end is an
    // edit INSIDE the construct when the construct is still open —
    // the unterminated comment and each literal opener relex from
    // their own start
    let cases = [
        ("let a = 1;\n/* never closed\n", 11u32),
        ("let a = 1;\nr#\"unterminated\n", 11),
        ("let a = 1;\nr##\"unterminated\n", 11),
        ("let a = 1;\nf#\"unterminated\n", 11),
    ];
    for (text, open_lo) in cases {
        let mut new = text.to_string();
        new.push_str("}\n");
        let (_, mut toks) = src_toks(text);
        let change = apply_edit(text, &new, &mut toks);
        let (_, cold) = src_toks(&new);
        assert_eq!(toks, cold, "spliced ≡ cold over {text:?}");
        assert!(
            change.window_lo <= open_lo,
            "the window opened inside the open construct: {change:?} over {text:?}"
        );
    }
}

#[test]
fn a_line_comments_text_is_not_a_block_comment_opener() {
    // the one-home pin: a `/*` inside a `//` line comment is line
    // comment TEXT for the lexer, not a block comment opener — the
    // window must not pull back into the line comment's bytes
    // (bytes 11..27 hold `// /* stray open`)
    let text = "let a = 1;\n// /* stray open\nlet b = 2;\n";
    let new = "let a = 1;\n// /* stray open\nlet bb = 2;\n";
    let (_, mut toks) = src_toks(text);
    let change = apply_edit(text, new, &mut toks);
    let (_, cold) = src_toks(new);
    assert_eq!(toks, cold, "spliced ≡ cold past the line comment");
    assert!(
        change.window_lo <= 11 || change.window_lo >= 28,
        "the window opened inside the line comment's text: {change:?}"
    );
}
