//! Doc — THE document pipeline: raw text, tokens, tree, cold-only. A
//! `Doc` owns a [`Source`] (the raw text every span indexes + its raw
//! line geometry), the token stream over it, and the capsule [`Ast`];
//! every span in the tree indexes `Doc`'s own text, and every text
//! question rides [`Doc::text`] (the span×src join).
//!
//! THE LAWS THIS FILE OWNS:
//! - **one grammar engine** — the cold parse rides
//!   [`parser::parse_item_window`] as the window that covers everything.
//!   `parse`/`parse_with_recover` are wrappers over [`Doc::parse`].
//! - **cold-only document** — a `Doc` is immutable after `Doc::parse`;
//!   there is no mutation path. Anything that changes text parses the
//!   new text into a fresh `Doc`.
//! - Every node and every name of a `Doc` is this file's — the
//!   document IS one file, and a package is the compiler's concern.
//!   No span ever lifts: every span indexes `Doc`'s own text.
//!
//! Doors are questions, not storage handouts: `text(span)` joins, the
//! line doors answer line questions, `tokens_in` is the classifier's
//! window, `name_at` the fence residue. No raw
//! `src()`/`toks()`/`line_starts()` — the pipeline's own lanes read the
//! `Source` directly, nothing above this crate touches the storage.

use std::collections::HashSet;

use crate::lexer::diag::{Diag, DIAG_MAX, DIAG_SUMMARY};
use crate::lexer::lexer::{LexOutput, Lexer};
use crate::lexer::source::Source;
use crate::lexer::span::Span;
use crate::lexer::token::{Tok, Token};
use crate::Interner;
use once_cell::sync::OnceCell;

use crate::bindings::{self, Binding};
use crate::parser::parse_item_window;
use crate::{Ast, ErrorNode, ItemRef, ModuleNode};

/// The one depth budget's once-only verdict — the parser is its sole
/// source. The panel canonicalization keeps the first such row even
/// when the diag budget drops later entries.
const DEEP_MSG: &str = "nesting too deep";

type PanelKey = (Option<Box<str>>, u32, u32, Box<str>);

/// The one canonical panel: drop exact duplicate rows, keep the first
/// `nesting too deep` row even past the budget, cap at `DIAG_MAX`, and
/// append exactly one summary row when rows were dropped (or a producer
/// already marked overflow with `DIAG_SUMMARY`). Exact-row identity is
/// `(file, span, message)` through one hash set.
fn canonical_entries(entries: Vec<Diag>) -> Vec<Diag> {
    let mut dropped = false;
    let mut seen: HashSet<PanelKey> = HashSet::new();
    let mut unique: Vec<Diag> = Vec::new();
    for diag in entries {
        if diag.message == DIAG_SUMMARY {
            dropped = true;
            continue;
        }
        let key = (
            diag.file.as_deref().map(Box::<str>::from),
            diag.span.lo,
            diag.span.hi,
            Box::<str>::from(diag.message.as_str()),
        );
        if !seen.insert(key) {
            continue;
        }
        unique.push(diag);
    }
    if unique.len() > DIAG_MAX {
        dropped = true;
        match unique.iter().position(|d| d.message == DEEP_MSG) {
            Some(idx) if idx >= DIAG_MAX => {
                let keeper = unique[idx].clone();
                unique.truncate(DIAG_MAX - 1);
                unique.push(keeper);
            }
            _ => unique.truncate(DIAG_MAX),
        }
    }
    let mut out: Vec<Diag> = unique;
    if dropped {
        out.push(Diag::new(Span::new(0, 0), DIAG_SUMMARY));
    }
    out
}

/// The document: the pipeline's owner, constructed by [`Doc::parse`]
/// and immutable afterwards, read through the doors below.
pub struct Doc {
    /// the raw text every span indexes + its line geometry
    src: Source,
    /// the token stream over `src` — the cold lex (`tokens_in` is the
    /// read face)
    toks: Vec<Token>,
    /// the tree (the capsule store — nodes, errors, index)
    ast: Ast,
    /// the locals pass — lazy, computed once over the doc's tree
    bindings: OnceCell<Vec<Binding>>,
}

impl Doc {
    /// Canonicalize a diagnostic panel: exact `(file, span, message)` dedup,
    /// the first `nesting too deep` row retained, cap at `DIAG_MAX`, and
    /// one trailing summary row when rows were dropped.
    pub fn canonical_panel(diags: Vec<Diag>) -> Vec<Diag> {
        canonical_entries(diags)
    }

    /// The cold open: one `Lexer::new(&src).run()` over the raw source
    /// (tokens, comments with attachment metadata, and raw line starts
    /// in one pass), then the window-reparse engine over the full range.
    /// Lex rows with no grammar home pre-seed as root-level
    /// `ErrorNode`s (the recovery ladder's LEX tier); docs attach at
    /// allocation from the lexer comment table; the flat panel is
    /// `[lex rows…, parse rows…]`. Takes
    /// the session's name table by `&mut` (the one-way interner law:
    /// the parse interns into the session's table — the store keeps
    /// structure only).
    pub fn parse(src: String, names: &mut Interner) -> Doc {
        let LexOutput {
            toks,
            diags: mut lex_diags,
            comments,
            line_starts,
            overflow: lex_overflow,
        } = Lexer::new(&src).run();
        let source = Source::new(src, line_starts);
        let mut ast = Ast::new();
        let mut pre_items = Vec::new();
        for d in lex_diags.iter().filter(|d| d.message != DIAG_SUMMARY) {
            let h = ErrorNode {
                span: d.span,
                diags: vec![d.clone()],
            }
            .alloc_plain(&mut ast);
            pre_items.push(ItemRef::Error(h));
        }
        let (items, parse_diags) = parse_item_window(
            source.text(),
            &toks,
            source.line_starts(),
            &mut ast,
            names,
            comments,
            pre_items,
            0,
        );
        let eof = toks.last().expect("the lexer emits an Eof token");
        debug_assert_eq!(eof.tok, Tok::Eof, "the lexer terminates with Eof");
        debug_assert_eq!(
            eof.span,
            Span::new(source.text().len() as u32, source.text().len() as u32),
            "Eof spans the end of the raw text"
        );
        let root = ModuleNode {
            span: Span::new(0, eof.span.hi),
            items,
        }
        .alloc_plain(&mut ast);
        ast.set_root(root);
        let mut entries: Vec<Diag> = Vec::with_capacity(lex_diags.len() + parse_diags.len() + 1);
        entries.append(&mut lex_diags);
        if lex_overflow {
            entries.push(Diag::new(Span::new(0, 0), DIAG_SUMMARY));
        }
        entries.extend(parse_diags);
        let all = canonical_entries(entries);
        ast.set_errors(all);
        Doc {
            src: source,
            toks,
            ast,
            bindings: OnceCell::new(),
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
        self.src.text().len() as u32
    }

    /// an empty document?
    pub fn is_empty(&self) -> bool {
        self.src.text().is_empty()
    }

    /// the line `byte` sits on — 0-based, the newline closing a line
    /// counts as its own end (the `Source` table's convention)
    pub fn line_of(&self, byte: u32) -> u32 {
        let starts = self.src.line_starts();
        (starts.partition_point(|&p| p <= byte) - 1) as u32
    }

    /// the span of line `line` — from its first byte to the next
    /// line's first byte (the trailing newline included); the last
    /// line ends at the text's length
    pub fn line_span(&self, line: u32) -> Span {
        let starts = self.src.line_starts();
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

    /// the lexeme under the cursor — THE FENCE RESIDUE: when the tree
    /// has a real node at `pos` the tree owns the answer (consumers
    /// walk it; `None` here), and when `node_at` landed on an
    /// `ErrorNode` the token under the cursor is the residue.
    pub fn name_at(&self, pos: u32) -> Option<(Span, &str)> {
        let h = self.ast.node_at(pos)?;
        if !h.is::<ErrorNode>() {
            return None;
        }
        let t = self.tok_at(pos)?;
        Some((t.span, self.text(t.span)))
    }

    /// the token containing `pos` (the residue's private helper)
    fn tok_at(&self, pos: u32) -> Option<&Token> {
        let i = self
            .toks
            .partition_point(|t| t.span.lo <= pos)
            .checked_sub(1)?;
        let t = self.toks.get(i)?;
        (t.span.lo <= pos && pos < t.span.hi).then_some(t)
    }

    // ---- the structural read ----

    /// the tree — the capsule store (structure, errors, the
    /// derived tree index)
    pub fn ast(&self) -> &Ast {
        &self.ast
    }

    /// the locals pass — every fn-local binding, computed lazily on the
    /// first read over the immutable tree. Pure tree+text facts: the
    /// rows carry the WRITTEN annotations — inference for the
    /// un-annotated bindings consults the resolver (see
    /// [`Binding::init`]), never this pass.
    pub fn bindings(&self) -> &[Binding] {
        self.bindings.get_or_init(|| bindings::compute(self))
    }
}
