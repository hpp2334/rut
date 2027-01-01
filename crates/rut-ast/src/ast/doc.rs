//! Trivia verdicts — comment chains on the tree.
//!
//! `CommentData` is ONE comment's span (marker INCLUDED, trailing ASCII
//! space/tab trimmed off line comments — the printable-span law). Every
//! comment is ordinary: there is no doc-comment flag and no special
//! marker spelling. `DocData` is the attached chain, a field on every
//! decl-shaped node, populated at ALLOCATION time from the lexer's
//! `Comment` table — the grammar never consults comments; tree shape
//! never depends on them.
//!
//! SPANS, never text: the interior is a pure function of (span, src),
//! sliced on demand through the one shared `comment_interior` rule.

use crate::lexer::span::Span;
use crate::lexer::token::comment_interior;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommentData {
    /// the comment's full span — marker included; line comments trim
    /// trailing ASCII space/tab off `hi`; unterminated blocks end at EOF
    pub span: Span,
}

impl CommentData {
    /// the comment's interior — marker stripped, a VIEW into src
    pub fn text<'a>(&self, src: &'a str) -> &'a str {
        comment_interior(self.span, src)
    }
}

/// the comment chain attached to a decl — spans only, in source order.
/// Empty ⇒ no comments. Populated by the parse lane at allocation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocData(pub Vec<CommentData>);

impl DocData {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// the rendered comment lines — borrowed views into src, zero copies
    pub fn lines<'a>(&'a self, src: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.0.iter().map(move |c| c.text(src))
    }
}
