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

use frame::{Done, FenceKind, Frame, Step};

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
/// `toks` and `ast` are borrowed and swapped out for the frame
/// machine's duration, then put back — the fresh nodes land in the
/// caller's store. `lines` is the line-starts table in the coordinates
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
    toks: &mut Vec<Token>,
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
    let window = std::mem::take(toks);
    let store = std::mem::replace(ast, crate::Ast::new());
    // the parser gets a SCRATCH copy of the window: the grammar may
    // rewrite it locally (expect_gt splits a `>>` into two `>`), and
    // the caller's stream must stay the COLD LEX — the splice lane's
    // convergence and the edit lane's mappings both key on it
    let mut p = Parser {
        toks: window.clone(),
        lines,
        pos: 0,
        max_pos: 0,
        diags: Vec::new(),
        diag_recorded,
        diag_overflow,
        diag_overflow_at: None,
        frames: Vec::new(),
        inbox: None,
        depth: 0,
        depth_reported: deep_already,
        last_expr_depth: 0,
        last_block_depth: 0,
        last_ty_depth: 0,
        last_pat_depth: 0,
        fence_kind: FenceKind::Item,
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
    // the PRISTINE window rides back out (the scratch copy — split
    // tokens and all — is the parser's own and dies here)
    *toks = window;
    *ast = p.ast;
    (module.items, diags, overflow_at)
}

/// One enriched comment row — the doc-graft's fuel. [`Parser::doc_above`]
/// must answer "which `//` lines attach above this decl?" WITHOUT a
/// text to slice, so the text-derived verdicts are computed ONCE per
/// parse-lane entry (cold or edit window) into these rows: whether the
/// comment starts its line, where the next code byte sits, and how
/// many newlines the whitespace gap after the comment carries.
pub(crate) struct Graft {
    /// the comment's span, marker included
    span: Span,
    /// the rustc doc convention (`///` `//!` `/**` `/*!`)
    doc: bool,
    /// a `//` line comment — only line comments attach (the
    /// Go-convention rule this graft implements)
    line: bool,
    /// only whitespace precedes the comment on its line
    line_initial: bool,
    /// the first non-whitespace byte at/after the comment's end —
    /// `u32::MAX` when only whitespace follows (the EOF edge)
    next_code: u32,
    /// newlines between the comment's end and `next_code`
    nl_after: u32,
}

/// Enrich the lex lane's comment table against the file's NORMALIZED
/// text — the one place the doc-graft touches text. `src` is ONE file's
/// own text and the comments carry their file-relative spans (as the
/// lexer produced them); every row offset the grammar reads (`span`,
/// `next_code`) is emitted in the file's own coordinates. The EOF
/// sentinel stays `(u32::MAX, 0)`: nothing follows the comment in THIS
/// file. Called at the parse lane's entry (cold: `Doc::parse` /
/// `Doc::parse`; edit: the refreshed window table), so the
/// grammar-side [`Parser::doc_above`] rides pure rows.
pub(crate) fn graft_table(src: &str, comments: Vec<Comment>) -> Vec<Graft> {
    let mut out = Vec::with_capacity(comments.len());
    // the newline frontier — the lowest byte whose '\n' status is not
    // yet recorded (comments arrive in source order, so one forward
    // walk serves every row)
    let mut frontier = 0usize;
    let mut last_nl: Option<usize> = None;
    for c in comments {
        let lo = c.span.lo as usize;
        let hi = c.span.hi as usize;
        while frontier < lo {
            if src.as_bytes()[frontier] == b'\n' {
                last_nl = Some(frontier);
            }
            frontier += 1;
        }
        let line_start = last_nl.map(|i| i + 1).unwrap_or(0);
        let line_initial = src[line_start..lo].trim().is_empty();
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
            line: src[lo..].starts_with("//"),
            line_initial,
            next_code,
            nl_after,
        });
    }
    out
}

/// a name capture — the tree's own [`Name`](crate::Name): the ident's
/// interning id AND its span (the parse verdict hover used to recover
/// by token-walking; v2 records it). One type, no id/span sibling
/// pairs anywhere on the parse lane.
pub(crate) use crate::Name;

pub(crate) struct Parser<'a> {
    pub(crate) toks: Vec<Token>,
    /// the lexer's line-starts table over the same text `toks`
    /// indexes (absolute offsets — see [`parse_item_window`]); the
    /// member door's line predicate reads it. Non-empty:
    /// `lex_normalized` seeds `[0]`. Swaps nothing — the f-string
    /// hole sub-parse changes `toks` only, and hole tokens are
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
    frames: Vec<Frame>,
    inbox: Option<Done>,
    /// THE one depth budget counter: active structural AST parents.
    pub(crate) depth: u32,
    /// the once-only `nesting too deep` verdict (per file; `deep_already`
    /// presets it for edit ≡ cold).
    pub(crate) depth_reported: bool,
    /// side-channel depth of the last completed expression (the ONE
    /// AST-depth value carried through every expression frame).
    pub(crate) last_expr_depth: u32,
    /// side-channel depth of the last completed block (its deepest
    /// statement expression's local depth, block node included).
    pub(crate) last_block_depth: u32,
    /// side-channel depth of the last completed type (TypeFrame AST
    /// nesting), combined at expression/statement wraps.
    pub(crate) last_ty_depth: u32,
    /// side-channel depth of the last completed pattern (its generic
    /// type arms included)
    pub(crate) last_pat_depth: u32,
    /// the refused child's result kind, for `Fenced` absorption and the
    /// item-frame conversion.
    fence_kind: FenceKind,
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

impl Parser<'_> {
    pub(crate) fn peek(&self, n: usize) -> &Token {
        self.toks
            .get(self.pos + n)
            .unwrap_or_else(|| self.toks.last().unwrap())
    }
    pub(crate) fn tok(&self) -> &Tok {
        &self.peek(0).tok
    }
    pub(crate) fn span(&self) -> Span {
        self.peek(0).span
    }
    pub(crate) fn bump(&mut self) -> Token {
        debug_assert!(self.pos >= self.max_pos, "cursor moved backwards (C4)");
        self.max_pos = self.pos;
        let t = self.peek(0).clone();
        self.prev_end = t.span.hi;
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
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

    pub(crate) fn switch_to_hole(&mut self, toks: Vec<Token>) -> (Vec<Token>, usize) {
        let old_toks = std::mem::replace(&mut self.toks, toks);
        let old_pos = std::mem::replace(&mut self.pos, 0);
        self.max_pos = 0;
        (old_toks, old_pos)
    }

    pub(crate) fn restore_from_hole(&mut self, toks: Vec<Token>, pos: usize) {
        self.toks = toks;
        self.pos = pos;
        self.max_pos = pos;
    }

    pub(crate) fn at_eof(&self) -> bool {
        matches!(self.tok(), Tok::Eof)
    }

    pub(crate) fn at_kw(&self, kw: &str) -> bool {
        matches!(self.tok(), Tok::Ident(s) if s == kw)
    }
    pub(crate) fn at_kw2(&self, kw: &str) -> bool {
        matches!(&self.peek(1).tok, Tok::Ident(s) if s.as_str() == kw)
    }

    /// The value-position turbofish `::<`: consume `::` then `<` and
    /// answer the `<` token's span. Value paths/methods/record heads
    /// require this marker before their generic arguments; type and
    /// pattern positions take `<` directly through their own frames.
    pub(crate) fn eat_turbofish(&mut self) -> Option<Span> {
        if matches!(self.tok(), Tok::Colon2) && matches!(self.peek(1).tok, Tok::Lt) {
            self.bump(); // ::
            Some(self.bump().span) // <
        } else {
            None
        }
    }

    pub(crate) fn err(&mut self, span: Span, msg: impl Into<String>) {
        let diag = Diag::new(span, msg);
        if self.diags.iter().any(|d| d == &diag) {
            return;
        }
        let is_nest = diag.msg == "nesting too deep";
        if self.diag_overflow {
            if is_nest && !self.diags.iter().any(|d| d.msg == "nesting too deep") {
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
        if is_nest && !self.diags.iter().any(|d| d.msg == "nesting too deep") {
            self.diags.push(diag);
        }
    }
    pub(crate) fn err_here(&mut self, msg: impl Into<String>) {
        let s = self.span();
        self.err(s, msg);
    }

    pub(crate) fn expect(&mut self, tok: Tok) -> Option<Span> {
        if *self.tok() == tok {
            Some(self.bump().span)
        } else {
            let found = self.peek(0).describe();
            let want = Token {
                tok: tok.clone(),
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
        if let Tok::Ident(name) = self.tok().clone() {
            if !is_name_reserved(&name) {
                let sp = self.bump().span;
                return Some(Name {
                    ident: self.names.intern(&name),
                    span: sp,
                });
            }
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
        match self.tok().clone() {
            Tok::Gt => {
                self.bump();
                true
            }
            Tok::Shr => {
                let sp = self.peek(0).span;
                self.toks[self.pos] = Token {
                    tok: Tok::Gt,
                    span: Span::new(sp.lo, sp.lo + 1),
                };
                self.toks.insert(
                    self.pos + 1,
                    Token {
                        tok: Tok::Gt,
                        span: Span::new(sp.lo + 1, sp.hi),
                    },
                );
                self.bump();
                true
            }
            _ => {
                let found = self.peek(0).describe();
                self.err_here(format!("expected `>`, found {found}"));
                false
            }
        }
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
        self.last_block_depth = 1;
        BlockNode {
            span,
            closed: false,
            stmts: vec![crate::StmtRef::Error(h)],
            tail: None,
        }
        .alloc_plain(&mut self.ast)
    }

    /// Is a completed expression of local AST depth `local` past the one
    /// shared budget given the structural parents already active?
    pub(crate) fn expr_depth_over(&self, local: u32) -> bool {
        // `depth` includes the current expression frame (the expression
        // root); local depth counts the AST parents under that root.
        self.depth.saturating_sub(1).saturating_add(local) > MAX_DEPTH
    }

    /// The poison depth for a fenced (already over-budget) expression:
    /// every further wrap refuses at once instead of rebuilding depth.
    pub(crate) fn fenced_expr_depth(&self) -> u32 {
        MAX_DEPTH
    }

    pub(crate) fn fence_kind(&self) -> FenceKind {
        self.fence_kind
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
    /// byte-identical to the hover lane this replaced. Walks the
    /// ENRICHED rows backwards from `lo`: only `//` line comments that
    /// start their line attach, the gap to the next row (or the decl)
    /// must be whitespace, and past the first row at most one blank
    /// line may separate them.
    pub(crate) fn doc_above(&self, lo: u32) -> DocData {
        let cs = &self.comments;
        let mut out: Vec<CommentData> = Vec::new();
        let mut bound = lo;
        let mut first = true;
        while let Some(c) = cs
            .iter()
            .rev()
            .find(|c| c.span.hi <= bound && c.line && c.line_initial)
        {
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
        }
        out.reverse();
        DocData(out)
    }

    // ---- the driver loop ----

    fn run(&mut self, pre_items: Vec<ItemRef>) -> Handle<ModuleNode> {
        self.frames
            .push(Frame::Module(frame::ModuleFrame::new(pre_items)));
        let mut root = None;
        while let Some(mut frame) = self.frames.pop() {
            let done = self.inbox.take();
            let step = frame.step(self, done);
            match step {
                Step::Push(child) => {
                    self.frames.push(frame);
                    self.push_child(child);
                }
                Step::Pop(d) => {
                    if frame.counts_depth() {
                        self.depth = self.depth.saturating_sub(1);
                    }
                    match d {
                        Done::Root(h) => root = Some(h),
                        d => self.inbox = Some(d),
                    }
                }
            }
        }
        root.expect("the module frame must complete the parse")
    }

    fn push_child(&mut self, child: Frame) {
        if child.counts_depth() && self.depth >= MAX_DEPTH {
            let kind = child.fence_kind();
            let span = child.offender_span(self);
            let before = self
                .toks
                .partition_point(|t| t.span.lo < span.lo)
                .min(self.pos);
            let mark = self.mark();
            self.fence_kind = kind;
            match kind {
                FenceKind::Ty => self.last_ty_depth = self.fenced_expr_depth(),
                FenceKind::Expr | FenceKind::If | FenceKind::When | FenceKind::FStr => {
                    self.last_expr_depth = self.fenced_expr_depth();
                }
                FenceKind::Pat => self.last_pat_depth = self.fenced_expr_depth(),
                _ => {}
            }
            self.report_depth(span);
            self.skim_construct(kind);
            let h = self.fence(before, mark);
            self.inbox = Some(Done::Fenced(h));
            return;
        }
        if child.counts_depth() {
            self.depth += 1;
        }
        self.frames.push(child);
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
            FenceKind::Expr | FenceKind::Stmt | FenceKind::Item => self.skim_expr_rest(),
        }
    }

    /// Consume one balanced delimiter group starting at `(`, `[` or `{`.
    pub(crate) fn skim_delimited(&mut self) {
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
                    if depth == 0 {
                        return;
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

    /// A word that can begin a module item — the item-level resync's
    /// boundary. Contextual words (`async`/`offer`) are included: at
    /// module scope a stop before them is still progress.
    fn item_start_word(w: &str) -> bool {
        matches!(
            w,
            "import"
                | "export"
                | "public"
                | "type"
                | "const"
                | "enum"
                | "struct"
                | "interface"
                | "primitive"
                | "intrinsic"
                | "function"
                | "offer"
                | "host"
                | "async"
        )
    }

    /// Is the cursor on a word that can begin the next module item? A
    /// declaration head needs a name after it (`struct D`,
    /// `function f`, …), so a contextual word used as a TYPE name
    /// (`implement Foo { .. }`) is not mistaken for the next item.
    /// `export` is always a boundary: it is not a plausible interface
    /// name and its scope may be parenthesized (`import` and
    /// `public` are reserved — every occurrence of either is one).
    pub(crate) fn at_item_start(&self) -> bool {
        let Tok::Ident(w) = self.tok() else {
            return false;
        };
        if w.as_str() == "export" || w.as_str() == "import" || w.as_str() == "public" {
            return true;
        }
        Self::item_start_word(w) && matches!(&self.peek(1).tok, Tok::Ident(_))
    }

    pub(crate) fn sync_stmt(&mut self) {
        let mut brace = 0i32;
        loop {
            match self.tok() {
                Tok::Eof => return,
                Tok::Semi => {
                    self.bump();
                    return;
                }
                Tok::LBrace => {
                    brace += 1;
                    self.bump();
                }
                Tok::RBrace => {
                    if brace <= 0 {
                        return; // let the enclosing frame see it
                    }
                    brace -= 1;
                    self.bump();
                    if brace == 0 {
                        return;
                    }
                }
                _ => {
                    self.bump();
                }
            }
        }
    }

    /// The ITEM-level resync. A bare `;` search can run through a
    /// body when an item omits its terminator, so the walk also
    /// returns at the close of one balanced `{..}` run and before a
    /// token that can start the next declaration — but the first `;`
    /// stops at any brace depth (the recovery ladder's pinned shape:
    /// a damaged body's `}` strands for its own fence).
    pub(crate) fn sync_item(&mut self) {
        let mut brace = 0i32;
        loop {
            match self.tok().clone() {
                Tok::Eof => return,
                Tok::Semi => {
                    self.bump();
                    return;
                }
                Tok::LBrace => {
                    brace += 1;
                    self.bump();
                }
                Tok::RBrace => {
                    if brace == 0 {
                        return; // let the enclosing frame see it
                    }
                    brace -= 1;
                    self.bump();
                    if brace == 0 {
                        return;
                    }
                }
                Tok::Ident(w) if brace == 0 && Self::item_start_word(&w) => return,
                _ => {
                    self.bump();
                }
            }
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
    "bool", "str", "bytes", "nil", "f32", "f64", "i8", "i16", "i32", "i64", "u8", "u16", "u32",
    "u64", "map",
];

pub fn is_primitive_ty(s: &str) -> bool {
    PRIMITIVE_TYS.contains(&s)
}
