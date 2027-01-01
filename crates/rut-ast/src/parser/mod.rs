//! Parser — the explicit-frame machine (contract C2 — no
//! native recursion).
//!
//! One `run` loop drives two mechanisms: a **frame stack** for
//! structure — one frame kind per grammar rule, each holding the children
//! it has gathered and the stage it suspended at — and an embedded
//! **Pratt engine** for expressions. A frame that needs a child pushes
//! a frame; a frame that completes pops and hands its result (`Done`)
//! to the parent through the inbox. Host stack usage is constant.
//!
//! v2 laws: construction is ALLOCATE-COMPLETE over the capsule store —
//! every node value is built whole (span + name_span + doc inside) and
//! takes its slot once; recovery FENCES unparseable regions as
//! `ErrorNode`s into the very list they belong to (the recovery
//! ladder); docs attach at allocation — always on, from the lexer's
//! `Comment` table rows (the grammar never consults comments); node spans end
//! at the item's own terminator (`prev_end` — exact spans), the
//! token-less ones included: a node with no token of its own — a block
//! that never received its `{` — spans nothing. The ONE
//! engine entry is `parse_item_window`: a cold parse is the window
//! covering the whole file; `parse`/`parse_with_recover` are wrappers
//! over `Doc::parse`.

use std::collections::HashSet;

use crate::lexer::diag::{Diag, DIAG_MAX, DIAG_SUMMARY};
use crate::lexer::span::{Span, MAX_DEPTH};
use crate::lexer::token::{Comment, Tok, Token};
use crate::Interner;
use crate::{BlockNode, CommentData, DocData, ErrorNode, Handle, ItemRef, ModuleNode};

mod expr;
mod frame;
mod item;
mod stmt;
mod ty;

use frame::{Depth, Done, FenceKind, Frame, FrameEntry, FrameSlot, Step};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct DiagKey {
    file: Option<Box<str>>,
    lo: u32,
    hi: u32,
    message: Box<str>,
}

/// The fail-fast entry: `Err` carries the FIRST diag and no tree was
/// built; `Ok` implies a clean tree (`ast.is_clean()`). Takes the
/// source BY VALUE — it moves into the artifact (the [`Doc`](crate::Doc)
/// law: the document owns the raw text every span indexes) —
/// and the session's name table by `&mut` (the one-way interner law:
/// one session, one table; the parse interns into it, nothing reads a
/// name back out of an id). A wrapper over [`crate::Doc::parse`] kept
/// for the "a diag means stop" callers (its own tests).
pub fn parse(src: String, names: &mut Interner) -> Result<crate::Doc, Diag> {
    let doc = crate::Doc::parse(src, names);
    match doc.ast().errors().first().cloned() {
        Some(first) => Err(first),
        None => Ok(doc),
    }
}

/// The recovering entry: ALWAYS a tree. Unparseable regions are
/// `ErrorNode`s in the lists they belong to; every diag rides
/// `ast.errors()` (the flat view) and the in-stream slots (the
/// positional view). Takes the source BY VALUE — a wrapper over
/// [`crate::Doc::parse`] (the one grammar engine; see there) — and the
/// session's name table by `&mut`.
pub fn parse_with_recover(src: String, names: &mut Interner) -> crate::Doc {
    crate::Doc::parse(src, names)
}

/// THE GRAMMAR ENGINE'S ONE ENTRY — a token WINDOW in, root-level
/// items out. The whole stream is just the window that happens to
/// cover everything: a cold parse rides it with the full range. One
/// engine, no second parser to drift (law 3).
///
/// `toks` is READ through the immutable slice — the parser never owns,
/// clones, rewrites, or inserts into the token stream (`>>` splitting
/// rides cursor state, not the stream); `ast` is swapped out for the
/// frame machine's duration, then put back — the fresh nodes land in
/// the caller's store. `lines` is the line-starts table in the coordinates
/// `toks` index — the file's own table; the member door's line
/// predicate reads it (the lexer computes it in the same byte scan — no
/// second pass). `comments` is the lexer's comment table the chains read
/// attachment metadata from (the grammar never consults comments, but
/// decl nodes carry their chains — always on).
/// `pre_items` are the lex-tier fences seeded ahead of the window.
/// `prev_end` is the window's opening bound — `0` for a cold parse of
/// one file (a degenerate fence must not reach back before the window).
/// The parser's `Depth` is the sole `nesting too deep` authority.
///
/// Returns the root-level ITEM LIST (the throwaway module frame's
/// payload — its slot is taken back out of the append-only arena) and
/// the window's parse diags.
#[allow(clippy::too_many_arguments)] // the one engine entry — its window and its facts, spelled flat
pub(crate) fn parse_item_window(
    src: &str,
    toks: &[Token],
    lines: &[u32],
    ast: &mut crate::Ast,
    names: &mut Interner,
    comments: Vec<Comment>,
    pre_items: Vec<ItemRef>,
    prev_end: u32,
) -> (Vec<ItemRef>, Vec<Diag>) {
    let store = std::mem::replace(ast, crate::Ast::new());
    // the one-pass close-ahead table over this window's token indices
    let close_ahead = close_ahead_table(toks);
    // the parser reads the window through `&[Token]` — the stream is
    // the COLD LEX and stays untouched: a split `>>` lives only in
    // `pending` cursor state
    let mut p = Parser {
        src,
        toks,
        close_ahead,
        pending: None,
        lines,
        pos: 0,
        max_pos: 0,
        diags: Vec::new(),
        seen: HashSet::new(),
        diag_overflow: false,
        frames: Vec::new(),
        depth: 0,
        depth_reported: false,
        child_depth: Depth::ZERO,
        ast: store,
        names,
        comments,
        prev_end,
    };
    let root = p.run(pre_items);
    let mut diags = p.diags;
    if p.diag_overflow {
        diags.push(Diag::new(Span::new(0, 0), DIAG_SUMMARY));
    }
    // the item list is the payload: take the throwaway module node (the
    // last allocation of the parse) back out of its arena and hand the
    // items back
    let module = <ModuleNode as crate::NodeStore>::arena_mut(&mut p.ast).take_last(root.idx);
    *ast = p.ast;
    (module.items, diags)
}

/// One-pass close-ahead table over a window's token indices: for each
/// index, the nearest `RBrace` at or after it whose prefix brace balance
/// equals the balance before that index (`usize::MAX` when none lies
/// before the first `Eof`). A forward pass records the prefix balance,
/// a backward pass keeps the nearest `RBrace` per balance — O(n) once
/// per parse window, so [`Parser::close_ahead_at`] is O(1).
fn close_ahead_table(toks: &[Token]) -> Vec<usize> {
    let end = toks
        .iter()
        .position(|t| matches!(t.tok, Tok::Eof))
        .unwrap_or(toks.len());
    let mut table = vec![usize::MAX; toks.len()];
    if end == 0 {
        return table;
    }
    let mut prefix = Vec::with_capacity(end + 1);
    let mut balance = 0i32;
    prefix.push(balance);
    for t in &toks[..end] {
        match t.tok {
            Tok::LBrace => balance += 1,
            Tok::RBrace => balance -= 1,
            _ => {}
        }
        prefix.push(balance);
    }
    let min = prefix.iter().copied().min().unwrap_or(0);
    let max = prefix.iter().copied().max().unwrap_or(0);
    let mut nearest = vec![usize::MAX; (max - min + 1) as usize];
    for pos in (0..end).rev() {
        let slot = (prefix[pos] - min) as usize;
        if matches!(toks[pos].tok, Tok::RBrace) {
            nearest[slot] = pos;
        }
        table[pos] = nearest[slot];
    }
    table
}

/// a name capture — the tree's own [`Name`](crate::Name): the ident's
/// interning id AND its span (the parse verdict hover used to recover
/// by token-walking; v2 records it). One type, no id/span sibling
/// pairs anywhere on the parse lane.
pub(crate) use crate::Name;

pub(crate) struct Parser<'a> {
    /// the raw document text every token span indexes — identifier
    /// words and diagnostic `found` text are read from here
    src: &'a str,
    /// the lexer's immutable token window — read through the cursor,
    /// never cloned, rewritten, or inserted into
    pub(crate) toks: &'a [Token],
    /// the window's one-pass close-ahead table (`usize::MAX` = no
    /// same-level `RBrace` ahead), indexed by token slice position
    close_ahead: Vec<usize>,
    /// the virtual-token cursor state: the second `Gt` of a split
    /// `Tok::Shr` consumed by [`Parser::expect_gt`]. `peek(0)`/`tok()`/
    /// `span()`/`bump()` consult this before the slice offset; one
    /// `bump` consumes it and the cursor resumes in the slice
    pending: Option<Token>,
    /// the lexer's line-starts table over the same text `toks`
    /// indexes (absolute offsets — see [`parse_item_window`]); the
    /// member door's line predicate reads it. Non-empty:
    /// the lexer's raw line table seeds `[0]`. Swaps nothing — interpolation
    /// references ride their own scoped token cursor and tokens are
    /// doc-absolute too
    lines: &'a [u32],
    pub(crate) pos: usize,
    /// debug monotone-cursor witness (C4)
    max_pos: usize,
    pub(crate) diags: Vec<Diag>,
    /// exact `(file, lo, hi, message)` keys of the pushed diagnostic rows
    seen: HashSet<DiagKey>,
    /// the per-file budget was hit and further unique rows were suppressed
    diag_overflow: bool,
    frames: Vec<FrameSlot>,
    /// THE one depth budget counter: active structural AST parents.
    pub(crate) depth: u32,
    /// the once-only `nesting too deep` verdict (per file; the parser is
    /// its sole source, so it starts false).
    pub(crate) depth_reported: bool,
    /// THE one structural depth record a completed frame hands its
    /// parent: local AST height and the crossing opener/operator.
    pub(crate) child_depth: Depth,
    // the capsule store — nodes land here, complete, once
    pub(crate) ast: crate::Ast,
    /// the session's name table — the parse interns into it by `&mut`
    /// (the one-way interner law: the store keeps structure only)
    names: &'a mut Interner,
    /// the lexer's comment table — chains read attachment metadata here
    /// at allocation; the grammar itself never consults comments
    pub(crate) comments: Vec<Comment>,
    /// hi of the last consumed token — exact item spans end here
    pub(crate) prev_end: u32,
}

// ---- span/cursor helpers (C4: cursor only ever moves forward) ----

impl<'a> Parser<'a> {
    pub(crate) fn peek(&self, n: usize) -> &Token {
        if n == 0 {
            if let Some(t) = &self.pending {
                return t;
            }
        }
        let idx = self.pos + n - usize::from(self.pending.is_some());
        self.toks
            .get(idx)
            .unwrap_or_else(|| self.toks.last().unwrap())
    }
    pub(crate) fn tok(&self) -> &Tok {
        &self.peek(0).tok
    }
    pub(crate) fn span(&self) -> Span {
        self.peek(0).span
    }
    /// Advance the cursor and answer the consumed token's span only —
    /// no token payload is cloned to advance. A pending virtual `Gt`
    /// is consumed first, then the slice cursor resumes.
    pub(crate) fn bump(&mut self) -> Span {
        debug_assert!(self.pos >= self.max_pos, "cursor moved backwards (C4)");
        self.max_pos = self.pos;
        let sp = if let Some(t) = self.pending.take() {
            t.span
        } else {
            let sp = self.peek(0).span;
            if self.pos < self.toks.len() - 1 {
                self.pos += 1;
            }
            sp
        };
        self.prev_end = sp.hi;
        sp
    }
    /// Does an `RBrace` close at this cursor's own relative brace level
    /// at or ahead of `pos`? O(1) lookup into the one-pass window table.
    pub(crate) fn close_ahead_at(&self, pos: usize) -> bool {
        self.close_ahead
            .get(pos)
            .is_some_and(|&at| at != usize::MAX)
    }
    /// exact span helper: [lo .. last consumed] (the item-span law,
    /// D6: a node's span ends at its OWN last consumed token)
    pub(crate) fn span_from(&self, lo: u32) -> Span {
        Span::new(lo, self.prev_end.max(lo))
    }

    /// THE MEMBER LAW's line predicate: same line ⟺ the line-start
    /// count at or before `dot_hi` equals the count at or before
    /// `member_lo` (a line start exactly at `member_lo` belongs to the
    /// next line). The lexer's own table (`lines`) is the one fact,
    /// binary-searched; the trailing dot at end-of-line is the editor's
    /// mid-typing shape, never a cross-line member. Non-empty table
    /// (the lexer seeds `[0]`), and both bounds are doc-absolute token
    /// offsets.
    pub(crate) fn member_on_line(&self, dot_hi: u32, member_lo: u32) -> bool {
        debug_assert!(
            !self.lines.is_empty() && self.lines[0] == 0,
            "the line table anchors at 0"
        );
        self.lines.partition_point(|&s| s <= dot_hi)
            == self.lines.partition_point(|&s| s <= member_lo)
    }

    pub(crate) fn at_eof(&self) -> bool {
        matches!(self.tok(), Tok::Eof)
    }

    /// The raw source slice under `span` — the one token-text join
    /// (debug-asserted in-bounds and on char boundaries).
    pub(crate) fn text(&self, span: Span) -> &'a str {
        let lo = span.lo as usize;
        let hi = span.hi as usize;
        debug_assert!(
            lo <= hi && hi <= self.src.len(),
            "token span {lo}..{hi} escapes source of {} bytes",
            self.src.len()
        );
        debug_assert!(
            self.src.is_char_boundary(lo) && self.src.is_char_boundary(hi),
            "token span {lo}..{hi} is not on char boundaries"
        );
        &self.src[lo..hi]
    }

    pub(crate) fn tok_text(&self) -> &'a str {
        self.text(self.span())
    }

    /// The text of the `n`-th lookahead token when it is an identifier.
    pub(crate) fn peek_ident(&self, n: usize) -> Option<&'a str> {
        let t = self.peek(n);
        if matches!(t.tok, Tok::Ident) {
            Some(self.text(t.span))
        } else {
            None
        }
    }

    /// Diagnostic description of the current token, reading identifier
    /// text from the source span.
    pub(crate) fn describe_here(&self) -> String {
        self.peek(0).describe(self.src)
    }

    pub(crate) fn at_kw(&self, kw: &str) -> bool {
        self.peek_ident(0) == Some(kw)
    }

    /// The value-position turbofish `::<`: consume `::` then `<` and
    /// answer the `<` token's span. Value paths/methods/record heads
    /// require this marker before their generic arguments; type and
    /// pattern positions take `<` directly through their own frames.
    pub(crate) fn eat_turbofish(&mut self) -> Option<Span> {
        if matches!(self.tok(), Tok::Colon2) && matches!(self.peek(1).tok, Tok::Lt) {
            self.bump(); // ::
            Some(self.bump()) // <
        } else {
            None
        }
    }

    pub(crate) fn err(&mut self, span: Span, msg: impl Into<String>) {
        let message = msg.into();
        let key = DiagKey {
            file: None,
            lo: span.lo,
            hi: span.hi,
            message: Box::<str>::from(message.as_str()),
        };
        if self.seen.contains(&key) {
            return;
        }
        let is_nest = message == "nesting too deep";
        if self.diag_overflow {
            if is_nest && !self.diags.iter().any(|d| d.message == "nesting too deep") {
                self.seen.insert(key);
                self.diags.push(Diag::new(span, message));
            }
            return;
        }
        if self.diags.len() < DIAG_MAX {
            self.seen.insert(key);
            self.diags.push(Diag::new(span, message));
            return;
        }
        self.diag_overflow = true;
        if is_nest && !self.diags.iter().any(|d| d.message == "nesting too deep") {
            self.seen.insert(key);
            self.diags.push(Diag::new(span, message));
        }
    }
    pub(crate) fn err_here(&mut self, msg: impl Into<String>) {
        let s = self.span();
        self.err(s, msg);
    }

    pub(crate) fn expect(&mut self, tok: Tok) -> Option<Span> {
        if *self.tok() == tok {
            Some(self.bump())
        } else {
            let found = self.describe_here();
            let want = tok.describe_expected();
            self.err_here(format!("expected {want}, found {found}"));
            None
        }
    }

    /// The one name gate: consume an identifier token and return its
    /// NAME (id + span). A refused reserved word never names anything —
    /// the gate refuses it at its own token without consuming, so every
    /// naming/reading position shares the one rule (`is_name_reserved`
    /// is the one verdict; the lexer stays identifier-only and only
    /// dedicated keyword heads read their words directly).
    pub(crate) fn expect_ident(&mut self, what: &str) -> Option<Name> {
        if matches!(self.tok(), Tok::Ident) && !is_name_reserved(self.tok_text()) {
            let sp = self.span();
            let name = self.text(sp);
            self.bump();
            return Some(Name {
                ident: self.names.intern(name),
                span: sp,
            });
        }
        let found = self.describe_here();
        self.err_here(format!("expected {what}, found {found}"));
        None
    }

    /// True when the cursor is a word the name gate would refuse. The
    /// member law asks this to keep the reserved refusal ahead of its
    /// own-line rule without duplicating the gate.
    pub(crate) fn at_reserved_kw(&self) -> bool {
        matches!(self.tok(), Tok::Ident) && is_name_reserved(self.tok_text())
    }

    pub(crate) fn eat_punct(&mut self, tok: Tok) -> bool {
        if *self.tok() == tok {
            self.bump();
            true
        } else {
            false
        }
    }

    pub(crate) fn expect_gt(&mut self) -> bool {
        if matches!(self.tok(), Tok::Gt) {
            self.bump();
            return true;
        }
        if matches!(self.tok(), Tok::Shr) {
            // split `>>` in CURSOR state only: consume the first `>` (its
            // span is `lo..lo+1`) and hold the second `Gt` (`lo+1..hi`)
            // as the pending virtual token until the next bump consumes it
            let sp = self.span();
            if self.pos < self.toks.len() - 1 {
                self.pos += 1;
            }
            self.prev_end = sp.lo + 1;
            self.pending = Some(Token {
                tok: Tok::Gt,
                span: Span::new(sp.lo + 1, sp.hi),
            });
            return true;
        }
        let found = self.describe_here();
        self.err_here(format!("expected `>`, found {found}"));
        false
    }

    // ---- diags/fencing (the recovery ladder's plumbing) ----

    /// a diag watermark — `take_since` splits the rows a fenced region
    /// owns (they ride its ErrorNode; the flat lane gets them back at
    /// the parse boundary in order)
    pub(crate) fn mark(&self) -> usize {
        self.diags.len()
    }
    pub(crate) fn diags_since(&self, mark: usize) -> Vec<Diag> {
        if mark < self.diags.len() {
            self.diags[mark..].to_vec()
        } else {
            Vec::new()
        }
    }
    /// FENCE: allocate the ErrorNode covering [tok[start] .. last
    /// consumed], carrying the region's diags. Call AFTER resyncing.
    pub(crate) fn fence(&mut self, start: usize, mark: usize) -> Handle<ErrorNode> {
        let lo = self
            .toks
            .get(start)
            .map(|t| t.span.lo)
            .unwrap_or(self.prev_end);
        let span = Span::new(lo.min(self.prev_end), self.prev_end.max(lo));
        let diags = self.diags_since(mark);
        ErrorNode { span, diags }.alloc_plain(&mut self.ast)
    }

    /// A fence from an explicit span + diag watermark (the Pratt / postfix
    /// budget refusals, whose region is already parsed).
    pub(crate) fn fence_span(&mut self, span: Span, mark: usize) -> Handle<ErrorNode> {
        let diags = self.diags_since(mark);
        ErrorNode { span, diags }.alloc_plain(&mut self.ast)
    }

    /// A shallow closed-false block carrying the fence (the block-shaped
    /// absorption of `Done::Fenced`). A poisoned depth hand-off stays
    /// poisoned: a depth-fenced block (an async/lambda body included)
    /// must never be reset to a shallow depth 1.
    pub(crate) fn shallow_block(&mut self, h: Handle<ErrorNode>) -> Handle<BlockNode> {
        let span = h.get(&self.ast).span;
        if !self.child_depth.is_poisoned() {
            self.child_depth = Depth::new(1, span);
        }
        BlockNode {
            span,
            closed: false,
            stmts: vec![crate::StmtRef::Error(h)],
            tail: None,
        }
        .alloc_plain(&mut self.ast)
    }

    /// THE one `>` budget comparison: every parser depth gate asks this.
    pub(crate) fn over_depth(total: u32) -> bool {
        total > MAX_DEPTH
    }

    /// Is a completed expression of local AST depth `local` past the one
    /// shared budget given the structural parents already active? `cost`
    /// is the current expression frame's own active charge (1, or 0 for
    /// an assignment RHS whose parent expression frame already counts the
    /// assignment node).
    pub(crate) fn expr_depth_over_for(&self, cost: u32, local: u32) -> bool {
        Self::over_depth(self.depth.saturating_sub(cost).saturating_add(local))
    }

    /// Emit the once-only depth verdict at `span`.
    pub(crate) fn report_depth(&mut self, span: Span) {
        if !self.depth_reported {
            self.depth_reported = true;
            self.err(span, "nesting too deep");
        }
    }

    // ---- docs at allocation (D7) ----

    /// the doc chain directly above `lo` — the Go-convention rules,
    /// byte-identical to the hover lane this replaced. Binary searches
    /// the source-ordered comment table for the last row ending at or
    /// before `lo`, skips non-attachable rows, then walks only the
    /// attached chain backwards: the gap to the next row (or the decl)
    /// must be whitespace, and past the first row at most one line break
    /// may separate them.
    pub(crate) fn doc_above(&self, lo: u32) -> DocData {
        let cs = &self.comments;
        let mut out: Vec<CommentData> = Vec::new();
        let mut idx = cs.partition_point(|c| c.span.hi <= lo) as isize - 1;
        let mut bound = lo;
        let mut first = true;
        while idx >= 0 {
            let c = &cs[idx as usize];
            idx -= 1;
            if !c.attachable {
                continue;
            }
            let attaches = c.next_code == bound && (first || c.nl_after <= 1);
            if !attaches {
                break;
            }
            out.push(CommentData { span: c.span });
            bound = c.span.lo;
            first = false;
        }
        out.reverse();
        debug_assert!(
            out.windows(2).all(|w| w[0].span.hi <= w[1].span.lo),
            "doc chain rows stay in source order"
        );
        DocData(out)
    }

    // ---- the driver loop ----

    /// The ONE driver: an explicit frame stack with per-frame
    /// `FrameEntry` records, depth budget, and one recovery
    /// transaction. A `Step::Recover` pushes the driver's
    /// `Frame::Recover(RecoverFrame)` above the requesting frame.
    ///
    /// Progress invariant (loud, immediate): every driver turn must
    /// advance the cursor (`pos`, or the pending `>>` virtual token) or
    /// change the frame stack. A depth refusal is absorbed by the same
    /// frame in the same turn; a second refusal with no cursor progress
    /// is an internal contradiction and panics at once.
    fn run(&mut self, pre_items: Vec<ItemRef>) -> Handle<ModuleNode> {
        let mut inbox: Option<Done> = None;
        let mut root = None;
        self.frames.clear();
        self.frames.push(FrameSlot {
            frame: Frame::Module(frame::ModuleFrame::new(pre_items)),
            entry: FrameEntry::capture(self),
        });
        while let Some(mut slot) = self.frames.pop() {
            let frames_before = self.frames.len() + 1;
            let cursor_before = (self.pos, self.pending.is_some());
            let mut done = inbox.take();
            let mut refused_at: Option<(usize, bool)> = None;
            loop {
                let _ = slot.entry.pos;
                let step = slot.frame.step(self, done.take());
                match step {
                    Step::Push(child) => {
                        let cost = child.depth_cost();
                        if cost > 0 && Self::over_depth(self.depth.saturating_add(cost)) {
                            let kind = child.fence_kind();
                            let span = child.offender_span();
                            let before = self
                                .toks
                                .partition_point(|t| t.span.lo < span.lo)
                                .min(self.pos);
                            let before_pos = self.pos;
                            let mark = self.mark();
                            self.report_depth(span);
                            if child.is_loop_frame() {
                                self.skim_loop_construct();
                            } else {
                                self.skim_construct(kind);
                            }
                            let h = self.fence(before, mark);
                            self.child_depth = Depth::poison(span);
                            let after = (self.pos, self.pending.is_some());
                            debug_assert!(
                                refused_at != Some(after),
                                "parser driver re-refused a depth fence without \
                                 progress at byte {} (frames {})",
                                self.pos,
                                self.frames.len() + 1
                            );
                            refused_at = Some(after);
                            done = Some(Done::Fenced(frame::Fenced {
                                error: h,
                                kind,
                                consumed_boundary: self.pos != before_pos,
                                depth_fenced: true,
                            }));
                            continue;
                        }
                        self.frames.push(slot);
                        self.depth = self.depth.saturating_add(cost);
                        let entry = FrameEntry::capture(self);
                        self.frames.push(FrameSlot {
                            frame: child,
                            entry,
                        });
                        break;
                    }
                    Step::Recover(req) => {
                        let mark = slot.frame.recovery_mark(&slot.entry);
                        let start_pos = self.pos;
                        let entry = FrameEntry {
                            pos: self.pos,
                            diag_len: self.diags.len(),
                            opener: req.offender,
                        };
                        self.frames.push(slot);
                        self.frames.push(FrameSlot {
                            frame: Frame::Recover(frame::RecoverFrame::new(req, mark, start_pos)),
                            entry,
                        });
                        break;
                    }
                    Step::Pop(d) => {
                        self.depth = self.depth.saturating_sub(slot.frame.depth_cost());
                        match d {
                            Done::Root(h) => root = Some(h),
                            d => inbox = Some(d),
                        }
                        break;
                    }
                }
            }
            let cursor_after = (self.pos, self.pending.is_some());
            debug_assert!(
                cursor_after != cursor_before || self.frames.len() != frames_before,
                "parser driver made no progress at byte {} (frames {} -> {})",
                self.pos,
                frames_before,
                self.frames.len()
            );
        }
        root.expect("the module frame must complete the parse")
    }

    /// Skim a skipped `while`/`for` construct: keyword, balanced header
    /// parens and balanced body so the following statement survives.
    fn skim_loop_construct(&mut self) {
        if self.at_kw("while") || self.at_kw("for") {
            self.bump();
            if matches!(self.tok(), Tok::LParen) {
                self.skim_delimited();
            }
            if matches!(self.tok(), Tok::LBrace) {
                self.skim_delimited();
            } else {
                self.skim_expr_rest();
            }
        } else {
            self.skim_expr_rest();
        }
    }

    /// Skim the over-deep construct balanced so one budget hit consumes
    /// its whole remainder and the parent resumes at a clean boundary.
    fn skim_construct(&mut self, kind: FenceKind) {
        match kind {
            FenceKind::FStr => {}
            FenceKind::Block => {
                if matches!(self.tok(), Tok::LBrace) {
                    self.skim_delimited();
                } else if !matches!(self.tok(), Tok::Semi | Tok::RBrace | Tok::Eof) {
                    self.bump();
                }
            }
            FenceKind::Ty => self.skim_type_like(true),
            FenceKind::Pat => self.skim_type_like(false),
            FenceKind::If => self.skim_if_chain(),
            FenceKind::When => {
                if self.at_kw("when") {
                    self.bump();
                    if matches!(self.tok(), Tok::LParen) {
                        self.skim_delimited();
                    }
                    if matches!(self.tok(), Tok::LBrace) {
                        self.skim_delimited();
                    }
                } else {
                    self.skim_expr_rest();
                }
            }
            FenceKind::Expr | FenceKind::Stmt | FenceKind::Item | FenceKind::Interpolation => {
                self.skim_expr_rest()
            }
        }
    }

    /// Consume one balanced delimiter group starting at `(`, `[` or `{`.
    /// The ONE delimiter-aware skipper: a type stack balances
    /// braces/parens/brackets; strings/hash literals/interpolation
    /// tokens are single tokens (no inner `;`/`,` is ever seen).
    pub(crate) fn skim_delimited(&mut self) {
        let mut stack: Vec<Tok> = Vec::new();
        loop {
            let close = stack.last() == Some(self.tok());
            match self.tok() {
                Tok::Eof => return,
                Tok::LParen => {
                    stack.push(Tok::RParen);
                    self.bump();
                }
                Tok::LBracket => {
                    stack.push(Tok::RBracket);
                    self.bump();
                }
                Tok::LBrace => {
                    stack.push(Tok::RBrace);
                    self.bump();
                }
                Tok::RParen | Tok::RBracket | Tok::RBrace => {
                    if stack.is_empty() {
                        return;
                    }
                    if close {
                        stack.pop();
                        self.bump();
                        if stack.is_empty() {
                            return;
                        }
                    } else {
                        // a stray closer inside the group is consumed
                        self.bump();
                    }
                }
                _ => {
                    self.bump();
                }
            }
        }
    }

    fn skim_expr_rest(&mut self) {
        let mut depth = 0i32;
        loop {
            match self.tok() {
                Tok::Eof => return,
                Tok::LParen | Tok::LBracket | Tok::LBrace => {
                    depth += 1;
                    self.bump();
                }
                Tok::RParen | Tok::RBracket | Tok::RBrace => {
                    if depth == 0 {
                        return;
                    }
                    depth -= 1;
                    self.bump();
                }
                Tok::Semi | Tok::Comma if depth == 0 => return,
                _ => {
                    self.bump();
                }
            }
        }
    }

    fn skim_type_like(&mut self, is_type: bool) {
        let mut depth = 0i32;
        let mut angle = 0i32;
        loop {
            match self.tok() {
                Tok::Eof => return,
                Tok::LParen | Tok::LBracket => {
                    depth += 1;
                    self.bump();
                }
                Tok::LBrace => {
                    if depth == 0 && angle == 0 {
                        return;
                    }
                    depth += 1;
                    self.bump();
                }
                Tok::RParen | Tok::RBracket | Tok::RBrace => {
                    if depth == 0 {
                        return;
                    }
                    depth -= 1;
                    self.bump();
                }
                Tok::Lt if depth == 0 => {
                    angle += 1;
                    self.bump();
                }
                Tok::Shl if depth == 0 => {
                    angle += 2;
                    self.bump();
                }
                Tok::Gt if depth == 0 => {
                    if angle == 0 {
                        return;
                    }
                    angle -= 1;
                    self.bump();
                }
                Tok::Shr if depth == 0 => {
                    if angle == 0 {
                        return;
                    }
                    angle = (angle - 2).max(0);
                    self.bump();
                }
                Tok::Semi | Tok::Eq if depth == 0 && angle == 0 => return,
                Tok::Comma if depth == 0 && angle == 0 => return,
                Tok::Arrow if depth == 0 && angle == 0 => {
                    if is_type {
                        self.bump();
                    } else {
                        return;
                    }
                }
                Tok::Colon if depth == 0 && angle == 0 => return,
                _ => {
                    self.bump();
                }
            }
        }
    }

    fn skim_if_chain(&mut self) {
        loop {
            if self.at_kw("if") {
                self.bump();
                if matches!(self.tok(), Tok::LParen) {
                    self.skim_delimited();
                }
                if matches!(self.tok(), Tok::LBrace) {
                    self.skim_delimited();
                } else {
                    self.skim_expr_rest();
                    return;
                }
                if self.at_kw("else") {
                    self.bump();
                    if self.at_kw("if") {
                        continue;
                    }
                    if matches!(self.tok(), Tok::LBrace) {
                        self.skim_delimited();
                    }
                    return;
                }
                return;
            }
            self.skim_expr_rest();
            return;
        }
    }

    /// The postfix chain's over-depth skim: consume the current link token
    /// and every following postfix link (`.member`, turbofish generic args
    /// `::<..>`, call/index argument groups, `!`) so the expression ends
    /// at a clean operator boundary.
    pub(crate) fn skim_postfix_chain(&mut self) {
        loop {
            match self.tok() {
                Tok::Dot => {
                    self.bump();
                    if matches!(self.tok(), Tok::Ident | Tok::Int(_, _)) {
                        self.bump();
                    }
                    if matches!(self.tok(), Tok::Colon2) && matches!(self.peek(1).tok, Tok::Lt) {
                        self.bump(); // ::
                        self.skim_angle_group();
                    }
                }
                Tok::LParen | Tok::LBracket => self.skim_delimited(),
                Tok::Bang => {
                    self.bump();
                }
                _ => return,
            }
        }
    }

    /// Consume one balanced `<...>` generic-argument group starting at
    /// the current `<` (nested `<<`/`>>` tokens included, plus balanced
    /// parenthesised/bracketed type arguments inside).
    fn skim_angle_group(&mut self) {
        let mut angle = 0i32;
        loop {
            match self.tok() {
                Tok::Eof => return,
                Tok::Lt => {
                    angle += 1;
                    self.bump();
                }
                Tok::Shl => {
                    angle += 2;
                    self.bump();
                }
                Tok::Gt => {
                    angle -= 1;
                    self.bump();
                    if angle <= 0 {
                        return;
                    }
                }
                Tok::Shr => {
                    angle -= 2;
                    self.bump();
                    if angle <= 0 {
                        return;
                    }
                }
                Tok::LParen | Tok::LBracket => self.skim_delimited(),
                Tok::Semi | Tok::RBrace if angle <= 0 => return,
                _ => {
                    self.bump();
                }
            }
        }
    }

    /// Is the cursor on the next module item's declaration head? The
    /// ONE item-head table answers; a contextual word without its name
    /// (`implement Foo`, a type name) is not a head.
    pub(crate) fn at_item_start(&self) -> bool {
        match item::item_head(self) {
            item::ItemHead::Declaration { kind, named } => kind.is_block_boundary() && named,
            _ => false,
        }
    }
}

/// fill a decl node's doc at allocation — `with_doc!(p, FnNode { .. })`
macro_rules! with_doc {
    ($p:expr, $node:expr) => {{
        let mut n = $node;
        n.doc = $p.doc_above(n.span.lo);
        n
    }};
}
pub(crate) use with_doc;

/// Reserved words of the grammar — keywords are `Ident`s matched by
/// TOKEN text (the lexer hands the spelling; the interner never
/// answers a keyword question). Public: the LSP classifier
/// and any tooling that needs the keyword set share this one table.
pub const RESERVED_KW: &[&str] = &[
    "let",
    "const",
    "if",
    "else",
    "while",
    "for",
    "of",
    "return",
    "when",
    "enum",
    "struct",
    "interface",
    "requires",
    "import",
    "export",
    "function",
    "public",
    "static",
    "async",
    "await",
    "__builtin_typeof",
    "host",
    "true",
    "false",
    "nil",
];

pub fn is_reserved_kw(s: &str) -> bool {
    RESERVED_KW.contains(&s)
}

/// The name gate's verdict. Every `RESERVED_KW` word is refused as a
/// name except the for-of header's contextual `of` — the loop grammar
/// matches `of` by text after the binding, while the surface names
/// constructors `of` (`Value::of`, `Rect::of`) and the standard
/// packages/tests already carry it as an ordinary method/path name.
/// `Self` is also a non-name outside its type/record-head positions: it
/// stays out of `RESERVED_KW` (the LSP token legend classifies it as a
/// type) but the one name gate refuses it with the ordinary
/// `expected <what>, found \`Self\`` diagnostic.
fn is_name_reserved(s: &str) -> bool {
    s == "Self" || (is_reserved_kw(s) && s != "of")
}

/// The four shapes an import specifier may spell (the specifier law).
/// `Root`/`FromRoot` are the package's own `src/` (`@`, `@/a/b`),
/// `Relative` runs from the IMPORTING FILE's directory (`./a`,
/// `../a/c`), `Bare` names a dependency's barrel (`ink`, `builtin`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecKind {
    /// `@` — the package root's barrel (`src/index.rut`)
    Root,
    /// `@/a/b/c` — a path under the package's `src/`
    FromRoot,
    /// `./a`, `../a/c`, `./`, `../` — from the importing file's
    /// directory
    Relative,
    /// `ink`, `builtin` — a dependency's barrel (its `src/index.rut`)
    Bare,
}

const SPEC_HELP: &str =
    "an import specifier is `@/a/b`, `./a/b`, `../a/b` or a dependency's name (`ink`, `builtin`)";

/// Validate an import specifier's DECODED text — the one spelling
/// check, asked by the grammar (at the literal, P8) and by any tool
/// that offers or resolves one. Segments are `[A-Za-z0-9_]+` (`..`
/// only inside the `.` family — the `@` family cannot climb).
pub fn spec_kind(text: &str) -> Result<SpecKind, &'static str> {
    if let Some(rest) = text.strip_prefix('@') {
        // the package's own `src/`: `@` (or `@/`) names the root
        // barrel, `@/a/b` descends; `..` belongs to the `.` family
        // only — a `@`-family `..` is a specifier-format error
        check_spec_segs(rest, false)?;
        return Ok(if rest.is_empty() {
            SpecKind::Root
        } else {
            SpecKind::FromRoot
        });
    }
    if text == "./" || text == "../" {
        return Ok(SpecKind::Relative);
    }
    if let Some(rest) = text.strip_prefix("./") {
        check_spec_segs(rest, true)?;
        return Ok(SpecKind::Relative);
    }
    if let Some(rest) = text.strip_prefix("../") {
        check_spec_segs(rest, true)?;
        return Ok(SpecKind::Relative);
    }
    // a bare name — a dependency's barrel
    if is_dep_name(text) {
        return Ok(SpecKind::Bare);
    }
    Err(SPEC_HELP)
}

/// the segment run after a `@`/`./`/`../` prefix — empty segments
/// (`@/`, a trailing `/`) are the directory's own barrel; `..` climbs
/// in the `.` family only (`allow_dotdot`) — a `@`-family `..` is
/// refused as a specifier-format error
fn check_spec_segs(rest: &str, allow_dotdot: bool) -> Result<(), &'static str> {
    for seg in rest.split('/') {
        if seg.is_empty() {
            continue;
        }
        if seg == ".." {
            if allow_dotdot {
                continue;
            }
            return Err(SPEC_HELP);
        }
        if !seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err(SPEC_HELP);
        }
    }
    Ok(())
}

/// a dependency's name — the identifier shape (`ink`, `builtin`)
fn is_dep_name(s: &str) -> bool {
    let mut ch = s.chars();
    match ch.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The primitive type names, in canonical order — the ONE table.
pub const PRIMITIVE_TYS: &[&str] = &[
    "boolean", "string", "bytes", "nil", "float32", "float64", "int8", "int16", "int32", "int64",
    "uint8", "uint16", "uint32", "uint64", "map",
];

pub fn is_primitive_ty(s: &str) -> bool {
    PRIMITIVE_TYS.contains(&s)
}
