//! The pair artifact's LEAF LAYER — the fail-fast/recover/artifact laws
//! themselves are pinned by `entry_pair.rs`. The lexer's production
//! output over the doc's raw text is one deterministic call away
//! (`Lexer::new(text).run()`) and never consults the tree.

use rut_ast::lexer::lexer::Lexer;
use rut_ast::lexer::token::{Comment, Tok};
use rut_ast::parser::parse_with_recover;
use rut_ast::Interner;

#[test]
fn the_leaf_layer_is_one_call_away_and_deterministic() {
    let src = "function main() -> nil {\n    let x = 1;\n}\n";
    let doc = parse_with_recover(src.to_string(), &mut Interner::new());
    let text = doc.text(doc.span());
    let out_a = Lexer::new(text).run();
    let out_b = Lexer::new(text).run();
    assert!(out_a.diags.is_empty());
    assert!(out_a.comments.is_empty(), "no comments in the fixture");
    assert_eq!(
        out_a.toks.iter().map(|t| t.span).collect::<Vec<_>>(),
        out_b.toks.iter().map(|t| t.span).collect::<Vec<_>>(),
        "the leaf layer is deterministic"
    );
    // the tokens slice the artifact's text — ident spellings round-trip
    let ident_spans: Vec<&str> = out_a
        .toks
        .iter()
        .filter(|t| t.tok == Tok::Ident)
        .map(|t| &text[t.span.lo as usize..t.span.hi as usize])
        .collect();
    for want in ["function", "main", "nil", "let", "x"] {
        assert!(ident_spans.contains(&want), "{want}: {ident_spans:?}");
    }
}

#[test]
fn comments_are_ordinary_without_a_doc_convention() {
    let src = concat!(
        "/// line slash\n",
        "//! line bang\n",
        "// plain\n",
        "//// four slashes\n",
        "/** block star */\n",
        "/**/                        // plain empty + trailing\n",
        "/*! block bang */\n",
        "/* plain block */\n",
        "function main() -> nil {\n}\n",
    );
    let doc = parse_with_recover(src.to_string(), &mut Interner::new());
    let text = doc.text(doc.span());
    let out = Lexer::new(text).run();
    assert!(out.diags.is_empty(), "{:?}", out.diags);
    assert_eq!(out.comments.len(), 9, "{:#?}", out.comments);
    // the marker is stripped once, with no doc-marking special case and
    // no leading trim
    let got: Vec<&str> = out.comments.iter().map(|c| c.text(text)).collect();
    assert_eq!(
        got,
        vec![
            "/ line slash",
            "! line bang",
            " plain",
            "// four slashes",
            "* block star ",
            "",
            " plain empty + trailing",
            "! block bang ",
            " plain block ",
        ],
        "{:#?}",
        out.comments
    );
    // spans are in byte order and slice to the marker
    assert!(out
        .comments
        .windows(2)
        .all(|w| w[0].span.hi <= w[1].span.lo));
    assert_eq!(
        &text[out.comments[0].span.lo as usize..out.comments[0].span.hi as usize],
        "/// line slash"
    );
}

#[test]
fn trailing_spaces_and_tabs_trim_off_line_comment_spans_only() {
    let doc = parse_with_recover(
        "// trailing spaces   \n// trailing tabs\t \t\nfunction main() -> nil {\n}\n/* keep  */\n"
            .to_string(),
        &mut Interner::new(),
    );
    let text = doc.text(doc.span());
    let out = Lexer::new(text).run();
    assert_eq!(out.comments.len(), 3);
    assert_eq!(
        &text[out.comments[0].span.lo as usize..out.comments[0].span.hi as usize],
        "// trailing spaces"
    );
    assert_eq!(
        &text[out.comments[1].span.lo as usize..out.comments[1].span.hi as usize],
        "// trailing tabs"
    );
    assert_eq!(
        &text[out.comments[2].span.lo as usize..out.comments[2].span.hi as usize],
        "/* keep  */"
    );
    assert_eq!(out.comments[0].text(text), " trailing spaces");
    assert_eq!(out.comments[1].text(text), " trailing tabs");
    assert_eq!(out.comments[2].text(text), " keep  ");
}

#[test]
fn interpolation_comments_are_document_trivia() {
    let src = "function main() -> nil {\n    let s = f\"{ x /* inside */ }\";\n}\n";
    let doc = parse_with_recover(src.to_string(), &mut Interner::new());
    let text = doc.text(doc.span());
    let out = Lexer::new(text).run();
    assert_eq!(out.comments.len(), 1, "{:?}", out.comments);
    assert_eq!(
        &text[out.comments[0].span.lo as usize..out.comments[0].span.hi as usize],
        "/* inside */"
    );
    assert!(out.comments[0].text(text).contains("inside"));
}

#[test]
fn an_unterminated_block_comment_is_recorded_and_diagnosed() {
    let src = "function main() -> nil {\n}\n/* never closed";
    let doc = parse_with_recover(src.to_string(), &mut Interner::new());
    let text = doc.text(doc.span());
    let out = Lexer::new(text).run();
    assert!(
        out.diags
            .iter()
            .any(|d| d.message.contains("unterminated block comment")),
        "{:?}",
        out.diags
    );
    assert_eq!(out.comments.len(), 1, "{:?}", out.comments);
    assert_eq!(out.comments[0].span.hi as usize, text.len());
    assert_eq!(out.comments[0].text(text), " never closed");
}

#[test]
fn comment_text_is_a_source_view_over_every_shape() {
    let src = concat!(
        "/// doc line\n",
        "//! inner doc\n",
        "// plain\n",
        "//// four\n",
        "/** doc block */\n",
        "/**/\n",
        "/*! inner block */\n",
        "/* plain block */\n",
        "// trailing spaces   \n",
        "function main() -> nil {\n}\n",
        "/* never closed",
    );
    let doc = parse_with_recover(src.to_string(), &mut Interner::new());
    let text = doc.text(doc.span());
    let out = Lexer::new(text).run();
    let got: Vec<&str> = out.comments.iter().map(|c| c.text(text)).collect();
    assert_eq!(
        got,
        vec![
            "/ doc line",
            "! inner doc",
            " plain",
            "// four",
            "* doc block ",
            "",
            "! inner block ",
            " plain block ",
            " trailing spaces",
            " never closed",
        ],
        "{:#?}",
        out.comments
    );
    // the table row itself is the text-view source
    let row: &Comment = &out.comments[0];
    assert_eq!(row.text(text), "/ doc line");
}
