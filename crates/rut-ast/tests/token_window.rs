//! The token-window law: `Doc::tokens_in(span)` returns the tokens
//! intersecting the span; a window reaching the end of the text — and a
//! zero-width window at/after the end, including an empty document —
//! includes the zero-width `[Eof]` terminator.

use rut_ast::lexer::span::Span;
use rut_ast::lexer::token::Tok;
use rut_ast::{Doc, Interner};

fn doc(src: &str) -> Doc {
    Doc::parse(src.to_string(), &mut Interner::new())
}

#[test]
fn empty_document_window_yields_eof() {
    let d = doc("");
    assert!(d.is_empty());
    let eof = d.tokens_in(Span::new(0, 0));
    assert_eq!(eof.len(), 1, "{eof:?}");
    assert_eq!(eof[0].tok, Tok::Eof);
    assert_eq!(eof[0].span, Span::new(0, 0));
    assert_eq!(d.tokens_in(d.span()), eof);
}

#[test]
fn zero_width_window_at_text_end_yields_eof() {
    let d = doc("let a = 1;\n");
    let len = d.len();
    let end = d.tokens_in(Span::new(len, len));
    assert_eq!(end.len(), 1, "{end:?}");
    assert_eq!(end[0].tok, Tok::Eof);
    assert_eq!(end[0].span, Span::new(len, len));
    // the whole-document window still ends with the same Eof
    let whole = d.tokens_in(d.span());
    assert_eq!(
        whole.last().expect("whole window ends in Eof").tok,
        Tok::Eof
    );
    assert_eq!(
        whole.last().expect("whole window ends in Eof").span,
        Span::new(len, len)
    );
}

#[test]
fn windows_reaching_text_end_include_eof_but_interior_gaps_do_not() {
    let d = doc("let a = 1;\nlet b = 22;\n");
    // the final line's window reaches the end and includes Eof
    let last_line = d.tokens_in(Span::new(11, d.len()));
    assert_eq!(last_line.last().expect("last token").tok, Tok::Eof);
    assert_eq!(last_line.iter().filter(|t| t.tok == Tok::Eof).count(), 1);
    // an interior whitespace gap yields no token and no Eof
    assert!(d.tokens_in(Span::new(10, 11)).is_empty());
    // an interior token's own span yields it without Eof
    let b = d.tokens_in(Span::new(15, 16));
    assert_eq!(b.len(), 1);
    assert_eq!(b[0].span, Span::new(15, 16));
    assert!(b.iter().all(|t| t.tok != Tok::Eof));
    // a zero-width window before the end is empty
    assert!(d.tokens_in(Span::new(5, 5)).is_empty());
}

#[test]
fn eof_is_the_only_zero_width_token() {
    let d = doc("const x = 1;");
    let len = d.len();
    let all = d.tokens_in(Span::new(len, len));
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].span, Span::new(len, len));
    assert_eq!(all[0].tok, Tok::Eof);
    let whole = d.tokens_in(d.span());
    for t in &whole[..whole.len() - 1] {
        assert!(
            t.span.lo < t.span.hi,
            "non-EOF token spans bytes: {:?}",
            t.span
        );
    }
}
