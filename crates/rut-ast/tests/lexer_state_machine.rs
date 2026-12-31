//! The explicit lexer state machine — deeply nested invalid input is
//! bounded without recursive helpers or host stack growth, interpolation
//! context lexes ordinary tokens, level-0/level-1 newline/comment
//! transitions loop cleanly, and an error inside a nested plain string
//! or interpolation unwinds the frames back to `Normal`.

use rut_ast::lexer::lexer::lex;
use rut_ast::lexer::token::{FPart, Tok};
use rut_ast::parser::parse_with_recover;
use rut_ast::Interner;

fn on_small_stack<F: FnOnce() + Send + 'static>(f: F) {
    let child = std::thread::Builder::new()
        .stack_size(96 * 1024)
        .spawn(f)
        .expect("spawn");
    child
        .join()
        .expect("the state machine must not overflow the host stack");
}

fn one_fstr(
    src: &str,
) -> (
    rut_ast::lexer::token::FStrTok,
    Vec<rut_ast::lexer::diag::Diag>,
) {
    let (toks, diags) = lex(src);
    let mut fs: Vec<rut_ast::lexer::token::FStrTok> = toks
        .iter()
        .filter_map(|t| match &t.tok {
            Tok::FStr(f) => Some(f.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        fs.len(),
        1,
        "{src:?}: expected one format literal: {toks:?}"
    );
    (fs.remove(0), diags)
}

#[test]
fn deep_invalid_openers_are_bounded_on_a_small_stack() {
    on_small_stack(|| {
        let src = "f\"{".repeat(5000);
        let (_, diags) = lex(&src);
        assert_eq!(
            diags
                .iter()
                .filter(|d| d.message == "nesting too deep")
                .count(),
            1,
            "one root-cause row: {diags:?}"
        );
        assert!(
            diags.iter().all(|d| !d.message.contains("unterminated")),
            "one depth row suppresses per-literal unterminated rows: {diags:?}"
        );
        assert!(diags.len() <= 2, "bounded rows: {diags:?}");

        // the parser consumes the same token stream boundedly and does
        // not cascade
        let doc = parse_with_recover(src.clone(), &mut Interner::new());
        assert!(!doc.ast().errors().is_empty());
        assert!(
            doc.ast().errors().len() <= 4,
            "bounded parser panel: {:?}",
            doc.ast().errors()
        );
    });
}

#[test]
fn deep_nested_strings_inside_interpolation_stay_ordinary_tokens() {
    on_small_stack(|| {
        let inner = "f\"x\" r\"x\" \"x\" ".repeat(1000);
        let src = format!("f\"{{{inner}}}\"");
        let (f, diags) = one_fstr(&src);
        assert!(
            diags.is_empty(),
            "ordinary tokens, no lexer rows: {diags:?}"
        );
        let interp = f
            .parts
            .iter()
            .find_map(|p| match p {
                FPart::Interpolation(it) => Some(it),
                FPart::Lit(_) => None,
            })
            .expect("one interpolation");
        assert_eq!(interp.tokens.len(), 5000, "1000 * (f, str, r, str, str)");
        assert!(
            interp.tokens.iter().all(|t| !matches!(t.tok, Tok::FStr(_))),
            "no nested FStr token inside the interpolation"
        );
        assert!(matches!(&interp.tokens[0].tok, Tok::Ident(s) if s == "f"));
        assert!(matches!(&interp.tokens[1].tok, Tok::Str(s) if s == "x"));
        assert!(matches!(&interp.tokens[2].tok, Tok::Ident(s) if s == "r"));
        assert!(matches!(&interp.tokens[3].tok, Tok::Str(s) if s == "x"));
        assert!(matches!(&interp.tokens[4].tok, Tok::Str(s) if s == "x"));

        // the parser refuses the first non-reference once and keeps the
        // following statement clean
        let wrapped = format!("function f() -> nil {{\n    let s = {src};\n    let after = 1;\n}}");
        let doc = parse_with_recover(wrapped, &mut Interner::new());
        assert!(
            doc.ast().errors().len() == 1,
            "one parser row: {:?}",
            doc.ast().errors()
        );
        assert_eq!(
            doc.ast().errors()[0].message,
            "an interpolation holds one reference — write {name}"
        );
    });
}

#[test]
fn level_transitions_loop_bounded() {
    // 2000 valid level >= 1 format literals with multiline comments in
    // their interpolations
    let mut src = String::from("function f() -> nil {\n");
    for i in 0..2000 {
        src.push_str(&format!("    let s{i} = f#\"a {{x /* c\ni */}} b\"#;\n"));
    }
    src.push_str("}\n");
    let (_, diags) = lex(&src);
    assert!(diags.is_empty(), "level-1 transitions clean: {diags:?}");

    // 1000 level-0 literals each crossing a newline inside an
    // interpolation: each unwinds to Normal and the next line starts
    // a fresh format literal
    let mut bad = String::new();
    for _ in 0..1000 {
        bad.push_str("f\"a {x\n");
    }
    let (_, diags) = lex(&bad);
    assert!(!diags.is_empty());
    assert!(
        diags
            .iter()
            .all(|d| d.message == "unterminated format string"),
        "every row is the owning literal's unterminated row: {diags:?}"
    );
    assert!(
        diags.len() < 64,
        "the diagnostic panel is bounded: {}",
        diags.len()
    );
}

#[test]
fn nested_frames_unwind_to_normal_after_a_level0_newline() {
    // a comment inside a level-0 interpolation crosses a newline: one
    // unterminated format-string row at the outer opener, and the next
    // line lexes in Normal (`y` then `}`)
    let src = "f\"a {x /* c\ny}";
    let (toks, diags) = lex(src);
    assert_eq!(diags.len(), 1, "one row: {diags:?}");
    assert_eq!(diags[0].message, "unterminated format string");
    assert_eq!(diags[0].span.lo, 0);
    let after: Vec<_> = toks
        .iter()
        .filter(|t| t.span.lo >= 11)
        .map(|t| t.tok.clone())
        .collect();
    assert!(
        after.iter().any(|t| matches!(t, Tok::Ident(s) if s == "y")),
        "the next line lexes normally: {toks:?}"
    );
    assert!(
        after.iter().any(|t| matches!(t, Tok::RBrace)),
        "the closing brace lexes in Normal: {toks:?}"
    );
}

#[test]
fn unterminated_interpolation_at_eof_closes_for_the_parser() {
    // a missing `}` at EOF closes the interpolation token window without
    // a lexer row; the parser owns the `expected '}'` row
    let (f, diags) = one_fstr("f#\"a {x /* c\nd */");
    assert_eq!(diags.len(), 1, "one unterminated literal row: {diags:?}");
    assert_eq!(diags[0].message, "unterminated format string");
    assert_eq!(diags[0].span.lo, 0);
    let interp = f
        .parts
        .iter()
        .find_map(|p| match p {
            FPart::Interpolation(it) => Some(it),
            FPart::Lit(_) => None,
        })
        .expect("an interpolation token window");
    assert!(
        interp
            .tokens
            .iter()
            .any(|t| matches!(&t.tok, Tok::Ident(s) if s == "x")),
        "{:?}",
        interp.tokens
    );
    assert!(
        interp.tokens.iter().all(|t| t.tok != Tok::Eof),
        "no synthetic EOF"
    );
}
