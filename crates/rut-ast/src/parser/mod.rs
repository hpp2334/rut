//! Parser — the explicit-frame machine (contract C2 — no
//! native recursion).
//!
//! One `run` loop drives two mechanisms: a **frame stack** for
//! structure — one frame kind per grammar rule, each holding the children
//! it has collected and the stage it suspended at — and an embedded
//! **Pratt engine** for expressions. A frame that needs a child pushes
//! a frame; a frame that completes pops and hands its result (`Done`)
//! to the parent through the inbox. Host stack usage is constant.
//!
//! v2 laws: construction is ALLOCATE-COMPLETE over the capsule store —
//! every node value is built whole (span + name_span + doc inside) and
//! takes its slot once; recovery FENCES unparseable regions as
//! `ErrorNode`s into the very list they belong to (the recovery
//! ladder); docs graft at allocation — always on, from the enriched
//! `Graft` rows (the grammar never consults comments); node spans end
//! at the item's own terminator (`prev_end` — exact spans), the
//! token-less ones included: a node with no token of its own — a block
//! that never received its `{` — spans nothing. The ONE
//! engine entry is `parse_item_window`: a cold parse is the window
//! covering everything, the `Doc` edit lane rides it with the dirty
//! tail; `parse`/`parse_with_recover` are wrappers over `Doc::parse`.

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

/// The fail-fast entry: `Err` carries the FIRST diag and no tree was
/// built; `Ok` implies a clean tree (`ast.is_clean()`). Takes the
/// source BY VALUE — it moves into the artifact (the [`Doc`](crate::Doc)
/// law: the document owns the normalized text every span indexes) —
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
/// cover everything: a cold parse rides it with the full range, the
/// `Doc` edit lane rides it with the dirty tail (`[dirty item .. EOF]`)
/// into FRESH SLOTS of the live store. One engine, no second parser to
/// drift (law 3).
///
/// `toks` is READ through the immutable slice — the parser never owns,
/// clones, rewrites, or inserts into the token stream (`>>` splitting
/// rides cursor state, not the stream); `ast` is swapped out for the
/// frame machine's duration, then put back — the fresh nodes land in
/// the caller's store. `lines` is the line-starts table in the coordinates
/// `toks` index — the file's own table; the member door's line
/// predicate reads it (the lexer computes it in the same byte scan — no
/// second pass). `grafts` is the enriched comment table the doc chains
/// graft from ([`graft_table`]; the grammar never consults comments,
/// but decl nodes carry their chains — always on).
/// `pre_items` are the lex-tier fences seeded ahead of the window (cold
/// parses only — an edit window's fences live in the `Doc`'s managed
/// prefix). `prev_end` is the window's opening bound — `0` for a cold
/// parse of one file, and the window's first token `lo` for an edit (a
/// degenerate fence must not reach back before the window).
/// `deep_already` presets the once-only nesting flags when the
/// surviving subtrees already carry a "nesting too deep" row — the
/// fresh parse then stays ≡ cold (the flat panel reports the
/// global-first site, which survives the edit).
///
/// Returns the root-level ITEM LIST (the throwaway module frame's
/// payload — its slot is punched back), the window's parse diags, and
/// the span where a fresh budget overflow first triggered (if any).
#[allow(clippy::too_many_arguments)] // the one engine entry — its window and its facts, spelled flat
pub(crate) fn parse_item_window(
    toks: &[Token],
    lines: &[u32],
    ast: &mut crate::Ast,
    names: &mut Interner,
    grafts: Vec<Graft>,
    pre_items: Vec<ItemRef>,
    prev_end: u32,
    deep_already: bool,
    diag_recorded: usize,
    diag_overflow: bool,
) -> (Vec<ItemRef>, Vec<Diag>, Option<u32>) {
    let store = std::mem::replace(ast, crate::Ast::new());
    // the one-pass close-ahead table over this window's token indices
    let close_ahead = close_ahead_table(toks);
    // the parser reads the window through `&[Token]` — the stream is
    // the COLD LEX and stays untouched: a split `>>` lives only in
    // `pending` cursor state
    let mut p = Parser {
        toks,
        close_ahead,
        pending: None,
        lines,
        pos: 0,
        max_pos: 0,
        diags: Vec::new(),
        diag_recorded,
        diag_overflow,
        diag_overflow_at: None,
        frames: Vec::new(),
        depth: 0,
        depth_reported: deep_already,
        child_depth: Depth::ZERO,
        ast: store,
        names,
        comments: grafts,
        prev_end,
    };
    let root = p.run(pre_items);
    let mut diags = p.diags;
    if p.diag_overflow {
        diags.push(Diag::new(Span::new(0, 0), DIAG_SUMMARY));
    }
    let overflow_at = p.diag_overflow_at;
    // the item list is the payload: take the throwaway module node out
    // of its arena (the hole is reused by the next allocation) and
    // hand the items back
    let module = <ModuleNode as crate::NodeStore>::arena_mut(&mut p.ast)
        .remove(root.idx)
        .expect("the module frame always allocates its root");
    *ast = p.ast;
    (module.items, diags, overflow_at)
}

/// One enriched comment row — the doc-graft's fuel. [`Parser::doc_above`]
/// must answer "which `//` lines attach above this decl?" WITHOUT a
/// text to slice, so the text-derived verdicts are computed ONCE per
/// parse-lane entry (cold or edit window) into these rows: where the
/// next code byte sits, and how many newlines the whitespace gap after
/// the comment carries. Only attachable `//` comments that start their
/// line enter the table (L3); rows stay in source order.
pub(crate) struct Graft {
    /// the comment's span, marker included
    span: Span,
    /// the rustc doc convention (`///` `//!` `/**` `/*!`)
    doc: bool,
    /// the first non-whitespace byte at/after the comment's end —
    /// `u32::MAX` when only whitespace follows (the EOF edge)
    next_code: u32,
    /// newlines between the comment's end and `next_code`
    nl_after: u32,
}

/// Enrich the lex lane's comment table against the file's NORMALIZED
/// text — the one place the doc-graft touches text. `src` is ONE file's
/// own text and the comments carry their file-relative spans (as the
/// lexer produced them); only `//` line comments that start their line
/// are emitted, in source order, with non-overlapping spans. Every row
/// offset the grammar reads (`span`, `next_code`) is in the file's own
/// coordinates; the EOF sentinel stays `(u32::MAX, 0)`: nothing follows
/// the comment in THIS file. Called at the parse lane's entry (cold:
/// `Doc::parse`; edit: the refreshed window table), so the grammar-side
/// [`Parser::doc_above`] rides pure, pre-filtered rows.
pub(crate) fn graft_table(src: &str, comments: Vec<Comment>) -> Vec<Graft> {
    let mut out = Vec::with_capacity(comments.len());
    // the newline frontier — the lowest byte whose '\n' status is not
    // yet recorded (comments arrive in source order, so one forward
    // walk serves every row)
    let mut frontier = 0usize;
    let mut last_nl: Option<usize> = None;
    let mut prev_hi = 0usize;
    for c in comments {
        let lo = c.span.lo as usize;
        let hi = c.span.hi as usize;
        debug_assert!(
            lo >= prev_hi,
            "comments arrive in source order with non-overlapping spans"
        );
        prev_hi = hi;
        while frontier < lo {
            if src.as_bytes()[frontier] == b'\n' {
                last_nl = Some(frontier);
            }
            frontier += 1;
        }
        let line_start = last_nl.map(|i| i + 1).unwrap_or(0);
        let line_initial = src[line_start..lo].trim().is_empty();
        let line = src[lo..].starts_with("//");
        if !(line && line_initial) {
            continue;
        }
        // the EOF sentinel stays the sentinel: nothing follows the
        // comment in THIS file, whatever the next file holds
        let (next_code, nl_after) =
            match src[hi..].char_indices().find(|(_, ch)| !ch.is_whitespace()) {
                Some((i, _)) => {
                    let at = hi + i;
                    let nls = src[hi..at].matches('\n').count() as u32;
                    (at as u32, nls)
                }
                None => (u32::MAX, 0),
            };
        out.push(Graft {
            span: c.span,
            doc: c.doc,
            next_code,
            nl_after,
        });
    }
    debug_assert!(
        out.windows(2).all(|w| w[0].span.hi <= w[1].span.lo),
        "filtered graft rows stay in source order"
    );
    out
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
    /// `lex_normalized` seeds `[0]`. Swaps nothing — interpolation
    /// references ride their own scoped token cursor and tokens are
    /// doc-absolute too
    lines: &'a [u32],
    pub(crate) pos: usize,
    /// debug monotone-cursor witness (C4)
    max_pos: usize,
    pub(crate) diags: Vec<Diag>,
    /// unique rows already recorded before this parse window (edit lane)
    diag_recorded: usize,
    /// the per-file budget was hit and further unique rows were suppressed
    diag_overflow: bool,
    /// where a fresh overflow event first triggered in this window
    diag_overflow_at: Option<u32>,
    frames: Vec<FrameSlot>,
    /// THE one depth budget counter: active structural AST parents.
    pub(crate) depth: u32,
    /// the once-only `nesting too deep` verdict (per file; `deep_already`
    /// presets it for edit ≡ cold).
    pub(crate) depth_reported: bool,
    /// THE one structural depth record a completed frame hands its
    /// parent: local AST height and the crossing opener/operator.
    pub(crate) child_depth: Depth,
    // the capsule store — nodes land here, complete, once
    pub(crate) ast: crate::Ast,
    /// the session's name table — the parse interns into it by `&mut`
    /// (the one-way interner law: the store keeps structure only)
    names: &'a mut Interner,
    /// the enriched comment table ([`graft_table`]) — docs graft from
    /// these rows at allocation; the grammar itself never consults
    /// them (D7)
    pub(crate) comments: Vec<Graft>,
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

    /// THE MEMBER LAW's line predicate: same line ⟺ no line start in
    /// `[dot_hi, member_lo)` — the lexer's own table (`lines`) is the
    /// one fact, binary-searched; the trailing dot at end-of-line is
    /// the editor's mid-typing shape, never a cross-line member.
    /// Non-empty table (`lex_normalized` seeds `[0]`), and both bounds
    /// are doc-absolute token offsets.
    pub(crate) fn member_on_line(&self, dot_hi: u32, member_lo: u32) -> bool {
        self.lines.partition_point(|&s| s < member_lo)
            == self.lines.partition_point(|&s| s < dot_hi)
    }

    pub(crate) fn at_eof(&self) -> bool {
        matches!(self.tok(), Tok::Eof)
    }

    pub(crate) fn at_kw(&self, kw: &str) -> bool {
        matches!(self.tok(), Tok::Ident(s) if s == kw)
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
        let diag = Diag::new(span, msg);
        if self.diags.iter().any(|d| d == &diag) {
            return;
        }
        let is_nest = diag.message == "nesting too deep";
        if self.diag_overflow {
            if is_nest && !self.diags.iter().any(|d| d.message == "nesting too deep") {
                self.diags.push(diag);
            }
            return;
        }
        if self.diag_recorded + self.diags.len() < DIAG_MAX {
            self.diags.push(diag);
            return;
        }
        self.diag_overflow = true;
        self.diag_overflow_at = Some(span.lo);
        if is_nest && !self.diags.iter().any(|d| d.message == "nesting too deep") {
            self.diags.push(diag);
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
            let found = self.peek(0).describe();
            let want = Token {
                tok,
                span: Span::new(0, 0),
            }
            .describe();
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
        if matches!(self.tok(), Tok::Ident(name) if !is_name_reserved(name)) {
            // the one owned capture: the accepted ident's spelling, cloned
            // once for interning (reserved words are refused without one)
            let name = match self.tok() {
                Tok::Ident(name) => name.clone(),
                _ => unreachable!("checked as an accepted ident above"),
            };
            let sp = self.bump();
            return Some(Name {
                ident: self.names.intern(&name),
                span: sp,
            });
        }
        let found = self.peek(0).describe();
        self.err_here(format!("expected {what}, found {found}"));
        None
    }

    /// True when the cursor is a word the name gate would refuse. The
    /// member law asks this to keep the reserved refusal ahead of its
    /// own-line rule without duplicating the gate.
    pub(crate) fn at_reserved_kw(&self) -> bool {
        matches!(self.tok(), Tok::Ident(s) if is_name_reserved(s))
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
        let found = self.peek(0).describe();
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
    /// absorption of `Done::Fenced`).
    pub(crate) fn shallow_block(&mut self, h: Handle<ErrorNode>) -> Handle<BlockNode> {
        let span = h.get(&self.ast).span;
        self.child_depth = Depth::new(1, span);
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
    /// the pre-filtered, source-ordered rows for the last row ending at
    /// or before `lo`, then walks only the attached chain backwards:
    /// the gap to the next row (or the decl) must be whitespace, and
    /// past the first row at most one newline may separate them.
    pub(crate) fn doc_above(&self, lo: u32) -> DocData {
        let cs = &self.comments;
        let mut out: Vec<CommentData> = Vec::new();
        let mut idx = cs.partition_point(|c| c.span.hi <= lo) as isize - 1;
        let mut bound = lo;
        let mut first = true;
        while idx >= 0 {
            let c = &cs[idx as usize];
            let attaches = c.next_code == bound && (first || c.nl_after <= 1);
            if !attaches {
                break;
            }
            out.push(CommentData {
                span: c.span,
                doc: c.doc,
            });
            bound = c.span.lo;
            first = false;
            idx -= 1;
        }
        out.reverse();
        DocData(out)
    }

    // ---- the driver loop ----

    /// The ONE driver: an explicit frame stack with per-frame
    /// `FrameEntry` records, depth budget, and one recovery
    /// transaction. A `Step::Recover` pushes the driver's
    /// `Frame::Recover(RecoverFrame)` above the requesting frame.
    fn run(&mut self, pre_items: Vec<ItemRef>) -> Handle<ModuleNode> {
        let mut inbox: Option<Done> = None;
        let mut root = None;
        self.frames.clear();
        self.frames.push(FrameSlot {
            frame: Frame::Module(frame::ModuleFrame::new(pre_items)),
            entry: FrameEntry::capture(self),
        });
        while let Some(mut slot) = self.frames.pop() {
            let _ = slot.entry.pos;
            let done = inbox.take();
            let step = slot.frame.step(self, done);
            match step {
                Step::Push(child) => {
                    self.frames.push(slot);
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
                        inbox = Some(Done::Fenced(frame::Fenced {
                            error: h,
                            kind,
                            consumed_boundary: self.pos != before_pos,
                        }));
                        continue;
                    }
                    self.depth = self.depth.saturating_add(cost);
                    let entry = FrameEntry::capture(self);
                    self.frames.push(FrameSlot {
                        frame: child,
                        entry,
                    });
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
                }
                Step::Pop(d) => {
                    self.depth = self.depth.saturating_sub(slot.frame.depth_cost());
                    match d {
                        Done::Root(h) => root = Some(h),
                        d => inbox = Some(d),
                    }
                }
            }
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
                    if matches!(self.tok(), Tok::Ident(_) | Tok::Int(_, _)) {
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
fn is_name_reserved(s: &str) -> bool {
    is_reserved_kw(s) && s != "of"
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
