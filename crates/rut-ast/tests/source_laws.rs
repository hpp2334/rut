//! The Source law — the raw line-start door and raw-text contract.

use rut_ast::lexer::source::{raw_line_starts, Source};

/// build a Source the way the lex lane does — raw line table from a
/// cold recount of `\n`, `\r\n`, and lone `\r`
fn src_of(text: &str) -> Source {
    Source::new(text.to_string(), raw_line_starts(text))
}

#[test]
fn line_start_of_finds_the_containing_line() {
    // "ab\ncd\n": the newline byte itself closes its line — line 2
    // starts at 3, the empty last line at 6
    let s = src_of("ab\ncd\n");
    assert_eq!(s.text(), "ab\ncd\n", "the raw text is untouched");
    assert_eq!(s.line_start_of(0), 0);
    assert_eq!(s.line_start_of(2), 0);
    assert_eq!(s.line_start_of(3), 3);
    assert_eq!(s.line_start_of(4), 3);
    assert_eq!(s.line_start_of(5), 3);
    assert_eq!(s.line_start_of(6), 6);
}

#[test]
fn raw_line_starts_handle_crlf_and_lone_cr() {
    // a(0) CR LF -> line 1 at 3; b(3) lone CR -> line 2 at 5; c(5) LF ->
    // line 3 at 7; d(7)
    let s = src_of("a\r\nb\rc\nd");
    assert_eq!(s.text().as_bytes(), b"a\r\nb\rc\nd");
    assert_eq!(s.line_starts(), &[0, 3, 5, 7]);
    assert_eq!(s.line_start_of(0), 0);
    assert_eq!(s.line_start_of(2), 0, "the CR+LF pair ends line 0");
    assert_eq!(s.line_start_of(3), 3);
    assert_eq!(s.line_start_of(4), 3);
    assert_eq!(s.line_start_of(5), 5);
    assert_eq!(s.line_start_of(7), 7);
}
