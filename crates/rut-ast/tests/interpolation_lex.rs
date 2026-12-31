//! The interpolation token shape — `FPart::Interpolation(InterpolationTok
//! { span, tokens })`: a brace-inclusive span, ordinary tokens with no
//! synthetic `EOF`, comments/newlines/nested strings as ordinary trivia
//! or tokens (never interpolation grammar diagnostics), and shift_token
//! (driven through a splice) moving the interpolation span and tokens
//! with the suffix.

use rut_ast::lexer::lexer::{lex, lex_normalized};
use rut_ast::lexer::source::{Edit, Source};
use rut_ast::lexer::splice::splice_tokens;
use rut_ast::lexer::token::{FPart, FStrTok, Tok, Token};

fn fstr_of(src: &str) -> (FStrTok, usize) {
    let (toks, diags) = lex(src);
    let fs: Vec<&FStrTok> = toks
        .iter()
        .filter_map(|t| match &t.tok {
            Tok::FStr(f) => Some(f),
            _ => None,
        })
        .collect();
    assert_eq!(fs.len(), 1, "{src:?}: expected one format literal");
    (fs[0].clone(), diags.len())
}

fn interp_of(f: &FStrTok) -> &rut_ast::lexer::token::InterpolationTok {
    f.parts
        .iter()
        .find_map(|p| match p {
            FPart::Interpolation(it) => Some(it),
            FPart::Lit(_) => None,
        })
        .expect("one interpolation")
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
    assert!(matches!(&tok.tok, Tok::Ident(s) if s == "a"), "{:?}", tok);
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
        assert!(matches!(&interp.tokens[0].tok, Tok::Ident(s) if s == "x" || s == "a"));
    }
}

#[test]
fn nested_strings_are_ordinary_tokens_never_nested_fstr() {
    // plain nested string -> one Str token
    let src = "f\"{\"x\"}\"";
    let (f, d) = fstr_of(src);
    assert_eq!(d, 0, "no interpolation lexer diagnostics");
    let interp = interp_of(&f);
    assert_eq!(interp.tokens.len(), 1, "{:?}", interp.tokens);
    assert!(matches!(&interp.tokens[0].tok, Tok::Str(s) if s == "x"));

    // r-prefixed string: `r` stays an Ident, the string is ordinary Str
    let src = "f\"{r\"x\"}\"";
    let (f, d) = fstr_of(src);
    assert_eq!(d, 0, "{:?}", d);
    let interp = interp_of(&f);
    assert_eq!(interp.tokens.len(), 2, "{:?}", interp.tokens);
    assert!(matches!(&interp.tokens[0].tok, Tok::Ident(s) if s == "r"));
    assert!(matches!(&interp.tokens[1].tok, Tok::Str(s) if s == "x"));

    // f-prefixed string: `f` stays an Ident, never a nested FStr
    let src = "f\"{f\"x\"}\"";
    let (f, d) = fstr_of(src);
    assert_eq!(d, 0, "{:?}", d);
    let interp = interp_of(&f);
    assert_eq!(interp.tokens.len(), 2, "{:?}", interp.tokens);
    assert!(matches!(&interp.tokens[0].tok, Tok::Ident(s) if s == "f"));
    assert!(matches!(&interp.tokens[1].tok, Tok::Str(s) if s == "x"));
    assert!(
        interp.tokens.iter().all(|t| !matches!(t.tok, Tok::FStr(_))),
        "never a nested FStr token"
    );
}

#[test]
fn splice_shifts_the_interpolation_span_and_tokens() {
    let text = "let n = 2;\nlet s = f\"x{a}y\";\n";
    let new = "let q = 0;\nlet n = 2;\nlet s = f\"x{a}y\";\n";
    let (mut toks, _, _, lines) = lex_normalized(text, false);
    let e = Edit::between(text, new);
    let mut src = Source::new(text.to_string(), lines);
    src.edit(&e);
    splice_tokens(&mut toks, &src, &e);
    let (cold, _, _, _) = lex_normalized(new, false);
    assert_eq!(toks, cold, "spliced ≡ cold");

    let fstr = toks
        .iter()
        .find_map(|t: &Token| match &t.tok {
            Tok::FStr(f) => Some(f),
            _ => None,
        })
        .expect("the f-string token survives");
    let interp = interp_of(fstr);
    // original brace at 22, shifted by the inserted 11 bytes
    assert_eq!((interp.span.lo, interp.span.hi), (33, 36));
    assert_eq!(interp.tokens.len(), 1);
    assert_eq!(
        (interp.tokens[0].span.lo, interp.tokens[0].span.hi),
        (34, 35)
    );
}
