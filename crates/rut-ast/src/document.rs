//! Doc — THE document pipeline: raw text, tokens, tree, cold-only. A
//! [`Doc`] owns a [`Source`] (the raw text every span indexes + its raw
//! line geometry), the token stream over it, and the capsule [`Ast`];
//! every span in the tree indexes `Doc`'s own text, and every text
//! question rides [`Doc::text`] (the span×src join).
//!
//! THE LAWS THIS FILE OWNS:
//! - **one grammar engine** — the cold parse rides
//!   `Parser::new(..).parse()` (the constructor and the verb; law 13)
//!   over the window that covers everything, and [`Doc::parse`] is
//!   the one public entry above it. The ONE budget flows
//!   through by ownership: the lex pushes its rows into it, the parser
//!   takes it BY VALUE and seals the panel at the parse boundary.
//! - **cold-only document** — a `Doc` is immutable after `Doc::parse`;
//!   there is no mutation path. Anything that changes text parses the
//!   new text into a fresh `Doc`.
//! - Every node and every name of a `Doc` is this file's — the
//!   document IS one file, and a package is the compiler's concern.
//!   No span ever lifts: every span indexes `Doc`'s own text.
//!
//! Doors are questions, not storage handouts: `text(span)` joins, the
//! line doors answer line questions, `tokens_in` is the classifier's
//! window, `token_at` the residue window. No raw
//! `src()`/`toks()`/`line_starts()` — the pipeline's own lanes read the
//! `Source` directly, nothing above this crate touches the storage.

use crate::lexer::diag::{Diag, DiagBudget};
use crate::lexer::source::{offset_u32, Source};
use crate::lexer::span::Span;
use crate::lexer::token::{Tok, Token};
use crate::lexer::{LexOutput, Lexer};
use crate::Interner;

use crate::parser::Parser;
use crate::Ast;

/// The document: the pipeline's owner, constructed by [`Doc::parse`]
/// and immutable afterwards, read through the doors below.
pub struct Doc {
    /// the raw text every span indexes + its line geometry
    src: Source,
    /// the token stream over `src` — the cold lex (`tokens_in` is the
    /// read face)
    toks: Vec<Token>,
    /// the tree (the capsule store — nodes, errors)
    ast: Ast,
}

impl Doc {
    /// Canonicalize a diagnostic panel: exact `(file, span, message)` dedup,
    /// the first `nesting too deep` row retained, cap at `DIAG_MAX`, and
    /// one trailing summary row when rows were dropped. ONE budget: the
    /// fold pushes every row into a fresh [`DiagBudget`] (a
    /// [`DIAG_SUMMARY`](crate::lexer::diag::DIAG_SUMMARY) row in the
    /// input sets overflow) and finishes it.
    pub fn canonical_panel(diags: Vec<Diag>) -> Vec<Diag> {
        let mut budget = DiagBudget::new();
        for diag in diags {
            budget.push(diag);
        }
        budget.finish()
    }

    /// The cold open: one `Lexer::new(&src).run()` over the raw source
    /// (tokens, comments with attachment metadata, and raw line starts
    /// in one pass; the lex rows land in the document's ONE budget),
    /// then the engine over the full range — `Parser::new(..).parse()`,
    /// the constructor and the verb. Lex rows with no grammar home are
    /// fenced as root-level `ErrorNode`s (the recovery ladder's LEX
    /// tier) inside the verb; docs attach at allocation from the lexer
    /// comment table; the flat panel is `[lex rows…, parse rows…]`,
    /// sealed by `finish` (one summary row when anything was dropped).
    /// Takes the session's name table by `&mut` (the one-way interner
    /// law: the parse interns into the session's table — the store keeps
    /// structure only).
    pub fn parse(src: String, names: &mut Interner) -> Doc {
        let mut diags = DiagBudget::new();
        let LexOutput {
            toks,
            comments,
            line_starts,
        } = Lexer::new(&src).run(&mut diags);
        let source = Source::new(src, line_starts);
        let ast = Parser::new(
            source.text(),
            &toks,
            source.line_starts(),
            &comments,
            names,
            diags,
        )
        .parse();
        Doc {
            src: source,
            toks,
            ast,
        }
    }

    // ---- text — questions, not storage ----

    /// the text `span` indexes — the verbatim join (the ONE text door;
    /// every span in the tree indexes this document's own text)
    pub fn text(&self, span: Span) -> &str {
        let text = self.src.text();
        debug_assert!(
            span.lo <= span.hi && span.hi as usize <= text.len(),
            "span {}..{} escapes document of {} bytes",
            span.lo,
            span.hi,
            text.len()
        );
        debug_assert!(
            text.is_char_boundary(span.lo as usize) && text.is_char_boundary(span.hi as usize),
            "span {}..{} is not on char boundaries",
            span.lo,
            span.hi
        );
        &text[span.lo as usize..span.hi as usize]
    }

    /// the whole-document span — `[0, len)`, the range every full-text
    /// view joins over (a formatter's comment scan, a shell's views)
    pub fn span(&self) -> Span {
        Span::new(0, self.len())
    }

    /// the text's byte length
    pub fn len(&self) -> u32 {
        offset_u32(self.src.text().len())
    }

    /// an empty document?
    pub fn is_empty(&self) -> bool {
        self.src.text().is_empty()
    }

    /// the line `byte` sits on — 0-based, the newline closing a line
    /// counts as its own end (the `Source` table's convention)
    pub fn line_of(&self, byte: u32) -> u32 {
        let starts = self.src.line_starts();
        debug_assert!(
            byte <= self.len(),
            "a position never passes the text's end ({byte}, {} bytes)",
            self.len()
        );
        debug_assert!(
            !starts.is_empty() && starts[0] == 0,
            "the line table anchors at 0 so every byte has a line"
        );
        offset_u32(starts.partition_point(|&p| p <= byte) - 1)
    }

    /// the span of line `line` — from its first byte to the next
    /// line's first byte (the trailing newline included); the last
    /// line ends at the text's length
    pub fn line_span(&self, line: u32) -> Span {
        let starts = self.src.line_starts();
        debug_assert!(
            (line as usize) < starts.len(),
            "line {line} is one of the table's {} lines",
            starts.len()
        );
        let lo = starts[line as usize];
        let hi = starts.get(line as usize + 1).copied().unwrap_or(self.len());
        Span::new(lo, hi)
    }

    // ---- tokens ----

    /// the tokens intersecting `span` — the classifier's window and
    /// the one public token face (the top-level stream; an f-string's
    /// interpolation tokens ride its `FormattedString` token). The `Eof`
    /// is the stream's `[len, len]` terminator: it rides any window that
    /// reaches the text's end.
    pub fn tokens_in(&self, span: Span) -> &[Token] {
        let len = self.len();
        debug_assert!(
            span.lo <= span.hi && span.hi <= len,
            "token window {}..{} escapes document of {} bytes",
            span.lo,
            span.hi,
            len
        );
        let eof_idx = self.toks.len() - 1;
        debug_assert_eq!(self.toks[eof_idx].tok, Tok::Eof, "the stream ends in Eof");
        debug_assert_eq!(
            self.toks[eof_idx].span,
            Span::new(len, len),
            "Eof spans the end of the document"
        );
        let first = if span.lo == len {
            eof_idx
        } else {
            self.toks[..eof_idx].partition_point(|t| t.span.hi <= span.lo)
        };
        let last = if span.hi == len {
            self.toks.len()
        } else {
            self.toks[..eof_idx].partition_point(|t| t.span.lo < span.hi)
        };
        debug_assert!(first <= last, "token window bounds invert: {first}..{last}");
        &self.toks[first..last]
    }

    /// the token containing `pos` — the fence-residue read: when the
    /// tree has a real node at `pos` the tree owns the answer
    /// (consumers walk it), and when the consumer's index landed on an
    /// `ErrorNode` the token under the cursor is the residue. The LSP
    /// composes it with its own [`TreeIndex`](crate::TreeIndex)
    /// (`index.node_at` → `ErrorNode?` → `token_at`).
    pub fn token_at(&self, pos: u32) -> Option<(Span, &str)> {
        let t = self
            .toks
            .partition_point(|t| t.span.lo <= pos)
            .checked_sub(1)
            .and_then(|i| self.toks.get(i))?;
        (t.span.lo <= pos && pos < t.span.hi).then(|| (t.span, self.text(t.span)))
    }

    // ---- the structural read ----

    /// the tree — the capsule store (structure, errors)
    pub fn ast(&self) -> &Ast {
        &self.ast
    }
}
