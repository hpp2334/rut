//! Parser — the explicit-frame machine (contract C2 — no
//! native recursion).
//!
//! One driver loop drives two mechanisms: a **frame stack** for
//! structure — one frame kind per grammar rule (the `frame` subtree,
//! each frame its own file), each holding the children
//! it has gathered and the stage it suspended at — and an embedded
//! **Pratt engine** for expressions. A frame that needs a child pushes
//! a frame; a frame that completes pops and its result is delivered
//! into the parent's inbox, where the parent's next step resumes from
//! it. Host stack usage is constant.
//! This file owns the parser's fields, the cursor doors, the
//! diagnostics and fencing plumbing, the depth account, the one
//! constructor and the one verb (`Parser::new(..).parse()`), the
//! driver loop, the depth refusal and the skim_* skimmers; the
//! production-side doors live beside them (`cursor.rs` the position
//! owner, `head.rs` the item-head
//! table, `generics.rs` the generic list, `recover.rs` the recovery
//! transaction and its skippers, `tables.rs`/`specifier.rs` the
//! grammar's public tables).
//!
//! v2 laws: construction is ALLOCATE-COMPLETE over the capsule store —
//! every node value is built whole (span + name_span + doc inside) and
//! takes its slot once; recovery FENCES unparseable regions as
//! `ErrorNode`s into the very list they belong to (the recovery
//! ladder); docs attach at allocation — always on, from the lexer's
//! `Comment` table rows (the grammar never consults comments); node spans end
//! at the item's own terminator (`prev_end` — exact spans), the
//! token-less ones included: a node with no token of its own — a block
//! that never received its `{` — spans nothing. The ONE engine entry is
//! the constructor and the verb — `Parser::new(..).parse()` (law 13);
//! a cold parse is the window covering the whole file; the one PUBLIC
//! entry is `Doc::parse` (there is no free entry function beside it).

use crate::ast::Allocate;
use crate::lexer::diag::{Diag, DiagBudget, DEEP_MSG};
use crate::lexer::source::offset_u32;
use crate::lexer::span::{Span, MAX_DEPTH};
use crate::lexer::token::{Comment, Tok, Token};
use crate::Interner;
use crate::{
    BlockNode, CommentData, DocData, ErrorNode, ExprRef, Handle, ItemRef, ModuleNode, NodeStore,
    ParamRef, PatRef, StmtRef, TyRef,
};

mod cursor;
mod frame;
mod generics;
mod head;
mod recover;
mod specifier;
mod tables;

pub use specifier::{spec_kind, SpecKind};
pub use tables::{is_primitive_ty, is_reserved_kw, PRIMITIVE_TYS, RESERVED_KW};

use cursor::Cursor;
use frame::{Depth, Done, FenceKind, Fenced, Frame, FrameEntry, FrameSlot, Step};
use recover::RecoverFrame;
use tables::is_name_reserved;

/// The opener-owns-closer law's row: a consumed `{` whose body hit EOF or
/// a module-item head before its own `}`.
pub(crate) const UNCLOSED_BRACE_MSG: &str = "unclosed `{` — expected `}` before end of file";

/// a name capture — the tree's own [`Name`](crate::Name): the ident's
/// interning id AND its span (the parse verdict hover used to recover
/// by token-walking; v2 records it). One type, no id/span sibling
/// pairs anywhere on the parse lane.
pub(crate) use crate::Name;

/// The receiving boundary's own stream audit: before the constructor
/// builds its tables it states what every read of the stream relies on
/// — the stream non-empty, each token's span inside the source on char
/// boundaries, the tokens ordered and non-overlapping, the stream
/// ending in `Eof` at `[len, len]`. The lexer's own audit states the
/// same facts at the producing boundary (the lexer's `audit_tokens`);
/// this is the same wording at the consuming boundary.
fn audit_tokens(src: &str, toks: &[Token]) {
    let len = src.len();
    debug_assert!(
        !toks.is_empty(),
        "the stream ends in Eof — it is never empty"
    );
    for t in toks {
        let (lo, hi) = (t.span.lo as usize, t.span.hi as usize);
        debug_assert!(
            lo <= hi && hi <= len,
            "token span {lo}..{hi} escapes source of {len} bytes"
        );
        debug_assert!(
            src.is_char_boundary(lo) && src.is_char_boundary(hi),
            "token span {lo}..{hi} is not on char boundaries"
        );
    }
    for pair in toks.windows(2) {
        debug_assert!(
            pair[0].span.hi <= pair[1].span.lo,
            "tokens are ordered and non-overlapping: {}..{}",
            pair[0].span.hi,
            pair[1].span.lo
        );
    }
    debug_assert!(
        matches!(
            toks.last(),
            Some(Token {
                tok: Tok::Eof,
                span
            }) if (span.lo as usize, span.hi as usize) == (len, len)
        ),
        "the stream ends in Eof at [{len}, {len}]"
    );
}

/// The whole-tree audit — the parse's own closing statement of the
/// five facts every read of the tree relies on (the stream's audit is
/// [`Parser::new`]'s): the module root covers the whole source; every
/// reachable node's span sits inside the source; it sits on char
/// boundaries; every child sits inside its parent (THE ENVELOPE LAW —
/// a node's span is the envelope of its own tokens and its slots, so
/// a child never escapes it); and every `ErrorNode` carries at least
/// one diagnostic row (THE FAULT-ROW LAW — a fence is a row carrier;
/// only an overflowed panel may land one without, the budget having
/// refused its fault's row). The walk is an explicit worklist over the
/// public `children` doors — no host recursion (the
/// `TreeIndex::build` contract). A firing assert is a found bug:
/// report it with its input.
fn audit_tree(ast: &crate::Ast, root: Handle<ModuleNode>, src: &str, overflowed: bool) {
    let len = src.len();
    debug_assert_eq!(
        root.get(ast).span,
        Span::new(0, offset_u32(len)),
        "the module root covers the whole source"
    );
    let mut stack = vec![root.any()];
    while let Some(h) = stack.pop() {
        let span = h.span(ast);
        let (lo, hi) = (span.lo as usize, span.hi as usize);
        debug_assert!(
            lo <= hi && hi <= len,
            "node {kind:?} span {lo}..{hi} escapes source of {len} bytes",
            kind = h.kind
        );
        debug_assert!(
            src.is_char_boundary(lo) && src.is_char_boundary(hi),
            "node {kind:?} span {lo}..{hi} is not on char boundaries",
            kind = h.kind
        );
        if let Some(e) = h.downcast::<ErrorNode>() {
            debug_assert!(
                !e.get(ast).diags.is_empty() || overflowed,
                "an Error node carries at least one diagnostic row — only an overflowed panel may land one without ({lo}..{hi})"
            );
        }
        h.children(ast, &mut |c| {
            let cs = ast.span_of(c);
            debug_assert!(
                span.lo <= cs.lo && cs.hi <= span.hi,
                "child {:?} {}..{} escapes its parent {:?} {}..{}",
                c.kind,
                cs.lo,
                cs.hi,
                h.kind,
                span.lo,
                span.hi
            );
            stack.push(c);
        });
    }
}

pub(crate) struct Parser<'a> {
    /// the raw document text every token span indexes — identifier
    /// words and diagnostic `found` text are read from here
    src: &'a str,
    /// the lexer's immutable token window — read only by this file's
    /// gates behind an asserted position read, never cloned, rewritten,
    /// or inserted into
    toks: &'a [Token],
    /// THE position — the one owner (`cursor.rs`); written only by
    /// `bump` and `split_shr`
    cursor: Cursor,
    /// the lexer's line-starts table over the same text `toks`
    /// indexes (absolute offsets — the file's own table); the
    /// member door's line predicate reads it. Non-empty:
    /// the lexer's raw line table seeds `[0]`. Swaps nothing — interpolation
    /// references ride their own scoped token cursor and tokens are
    /// doc-absolute too
    lines: &'a [u32],
    /// THE ONE BUDGET — the document's panel in progress, held BY
    /// VALUE: the lex rows already ride it (the lex tier fenced them at
    /// [`Parser::parse`]'s start), the parse rows join them, and
    /// `finish` seals the panel at the parse boundary. A suppressed row
    /// allocates nothing (`err_with`'s `make` never runs past the cap).
    diags: DiagBudget,
    frames: Vec<FrameSlot>,
    /// THE one depth budget counter: active structural AST parents.
    depth: u32,
    /// THE ONE-VERDICT RULE: the `nesting too deep` verdict's mark —
    /// the exempt row's panel index, `None` until the first crossing
    /// (the parser is its sole source). Every fence of the verdict is
    /// built at this mark, so each surviving fence carries the row.
    depth_verdict: Option<usize>,
    // the capsule store — reached ONLY through `alloc`/`get`/`expr_span`
    // below; nodes land here, complete, once
    ast: crate::Ast,
    /// the session's name table — the parse interns into it by `&mut`
    /// (the one-way interner law: the store keeps structure only)
    names: &'a mut Interner,
    /// the lexer's comment table — chains read attachment metadata here
    /// at allocation; the grammar itself never consults comments
    comments: &'a [Comment],
    /// hi of the last consumed token — exact item spans end here
    prev_end: u32,
}

impl<'a> Parser<'a> {
    /// THE ONE CONSTRUCTOR — the entry and the verb are `new` and
    /// [`Parser::parse`] (law 13): several inputs are a struct's fields,
    /// never an entry function's positional list, and the 12-field
    /// literal lives here and nowhere else. The parser reads the window
    /// through `&[Token]` — the stream is the COLD LEX and stays
    /// untouched (a split `>>` lives only in `pending` cursor state).
    /// `lines` is the line-starts table in the coordinates `toks`
    /// index; `comments` is the lexer's comment table the chains read
    /// attachment metadata from; `diags` is the document's budget BY
    /// VALUE — its rows are the lex tier's at this moment.
    pub(crate) fn new(
        src: &'a str,
        toks: &'a [Token],
        lines: &'a [u32],
        comments: &'a [Comment],
        names: &'a mut Interner,
        diags: DiagBudget,
    ) -> Parser<'a> {
        audit_tokens(src, toks);
        Parser {
            src,
            toks,
            cursor: Cursor::new(toks.len()),
            lines,
            diags,
            frames: Vec::new(),
            depth: 0,
            depth_verdict: None,
            ast: crate::Ast::new(),
            names,
            comments,
            prev_end: 0,
        }
    }
}

// ---- span/cursor helpers (C4: cursor only ever moves forward) ----

impl<'a> Parser<'a> {
    pub(crate) fn peek(&self, n: usize) -> &Token {
        if n == 0 {
            if let Some(t) = &self.cursor.pending {
                return t;
            }
        }
        let pos = self.cursor.pos();
        let idx = pos + n - usize::from(self.cursor.pending.is_some());
        self.toks
            .get(idx)
            .unwrap_or_else(|| self.toks.last().expect("the stream ends in Eof"))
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
        debug_assert!(
            !self.toks.is_empty(),
            "the stream ends in Eof — it is never empty"
        );
        debug_assert!(
            self.cursor.pos >= self.cursor.max_pos,
            "the cursor only moves forward: pos {} is never below max_pos {}",
            self.cursor.pos,
            self.cursor.max_pos
        );
        self.cursor.max_pos = self.cursor.pos;
        let sp = if let Some(t) = self.cursor.pending.take() {
            t.span
        } else {
            let sp = self.peek(0).span;
            if self.cursor.pos < self.cursor.len() - 1 {
                self.cursor.pos += 1;
            }
            sp
        };
        debug_assert!(
            sp.lo >= self.prev_end,
            "tokens are ordered: {lo} starts at or after the previous token's end {prev_end}",
            lo = sp.lo,
            prev_end = self.prev_end
        );
        self.prev_end = sp.hi;
        sp
    }

    /// THE second motion verb: split a `>>` in CURSOR state only — consume
    /// its first `>` (span `lo..lo+1`) and hold the second `Gt`
    /// (`lo+1..hi`) as the pending virtual token until the next `bump`
    /// consumes it; the stream is never rewritten. The forward-only witness
    /// is `bump`'s: the next `bump` sees the advanced `pos`.
    pub(crate) fn split_shr(&mut self) -> Span {
        let sp = self.span();
        debug_assert!(
            matches!(self.tok(), Tok::Shr) && sp.hi == sp.lo + 2,
            "a split takes the two-byte `>>` (got {:?} over {}..{})",
            self.tok(),
            sp.lo,
            sp.hi
        );
        self.cursor.pos += 1; // a `Shr` is never the Eof: the slice resumes behind it
        self.prev_end = sp.lo + 1;
        self.cursor.pending = Some(Token {
            tok: Tok::Gt,
            span: Span::new(sp.lo + 1, sp.hi),
        });
        Span::new(sp.lo, sp.lo + 1)
    }

    /// The cursor's slice index — a bookmark a frame compares or hands back
    /// to `fence`. A position is the cursor's answered door, never a field.
    pub(crate) fn pos(&self) -> usize {
        self.cursor.pos()
    }

    /// a node with no token of its own spans nothing: the zero-width span at
    /// the consumed end
    pub(crate) fn empty_span(&self) -> Span {
        Span::new(self.prev_end, self.prev_end)
    }

    /// Does a `}` at the cursor's own brace level still lie ahead — the
    /// module-item recovery guard's question (`BlockFrame::next_stmt`: a
    /// balanced body keeps an illegal declaration in the statement frame's
    /// refusal lane, an unclosed one hands it back to the module frame).
    /// Best-effort recovery pays its own way: ONE forward scan from the
    /// cursor over the window, stopping at the first same-level `}` or the
    /// `Eof` — O(distance), spent only when a declaration head stands
    /// inside a body, never on a well-formed parse.
    pub(crate) fn closes_at_own_level_ahead(&self) -> bool {
        let pos = self.cursor.pos();
        debug_assert!(
            self.cursor.pending.is_none(),
            "the scan starts at the cursor: no virtual token stands ahead of the slice (pos {pos})"
        );
        let mut depth = 0i32;
        for t in &self.toks[pos..] {
            match t.tok {
                Tok::LBrace => depth += 1,
                Tok::RBrace => {
                    if depth == 0 {
                        return true;
                    }
                    depth -= 1;
                }
                Tok::Eof => return false,
                _ => {}
            }
        }
        false
    }

    /// land a complete node in the store — THE allocation door every
    /// frame asks (`p.alloc(node)`); the span-is-ordered sentence lives
    /// in `Ast::alloc`, nowhere else
    pub(crate) fn alloc<N: Allocate>(&mut self, node: N) -> N::Out {
        node.allocate_into(&mut self.ast)
    }

    /// the typed read of a handle in the store — total (handles are
    /// minted by the tree)
    pub(crate) fn get<T: NodeStore>(&self, h: Handle<T>) -> &T {
        h.get(&self.ast)
    }

    /// the span of an expression slot a child frame handed back
    pub(crate) fn expr_span(&self, e: ExprRef) -> Span {
        e.span(&self.ast)
    }

    /// the span of a statement slot a child frame handed back
    pub(crate) fn stmt_span(&self, s: StmtRef) -> Span {
        s.span(&self.ast)
    }

    /// the span of a pattern slot a child frame handed back
    pub(crate) fn pat_span(&self, pat: PatRef) -> Span {
        pat.span(&self.ast)
    }

    /// the span of a type slot a child frame handed back
    pub(crate) fn ty_span(&self, ty: TyRef) -> Span {
        ty.span(&self.ast)
    }

    /// exact span helper: [lo .. last consumed] (the item-span law,
    /// D6: a node's span ends at its OWN last consumed token)
    pub(crate) fn span_from(&self, lo: u32) -> Span {
        debug_assert!(
            lo <= self.prev_end || lo == self.span().lo,
            "a span starts at a token the cursor consumed past or still stands on \
             (lo {lo}, prev_end {prev_end}, cursor {cur})",
            prev_end = self.prev_end,
            cur = self.span().lo
        );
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

    /// a static-message row (`push_static`): exact dedup, the one budget
    /// cap — a suppressed row allocates nothing.
    pub(crate) fn err(&mut self, span: Span, msg: &'static str) {
        self.diags.push_static(span, msg);
    }
    pub(crate) fn err_here(&mut self, msg: &'static str) {
        let s = self.span();
        self.err(s, msg);
    }

    /// a lazy formatted row (`push_with`): the message is built only
    /// while the budget may still retain it — the closure reads the
    /// parser (the `found` description), so a suppressed row allocates
    /// nothing.
    pub(crate) fn err_with(&mut self, span: Span, make: impl FnOnce(&Parser) -> String) {
        if !self.diags.open() {
            return;
        }
        let message = make(self);
        self.diags.push_with(span, || message);
    }

    pub(crate) fn expect(&mut self, tok: Tok) -> Option<Span> {
        if *self.tok() == tok {
            Some(self.bump())
        } else {
            let s = self.span();
            self.err_with(s, |p| {
                format!(
                    "expected {}, found {}",
                    tok.describe_expected(),
                    p.describe_here()
                )
            });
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
        let s = self.span();
        self.err_with(s, |p| {
            format!("expected {what}, found {}", p.describe_here())
        });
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
            // split `>>` in CURSOR state only — the pending virtual `Gt`
            // rides `split_shr`
            self.split_shr();
            return true;
        }
        let s = self.span();
        self.err_with(s, |p| format!("expected `>`, found {}", p.describe_here()));
        false
    }

    // ---- diags/fencing (the recovery ladder's plumbing) ----

    /// a diag watermark — `diags_since` splits the rows a fenced region
    /// owns (they ride its ErrorNode; the flat lane gets them back at
    /// the parse boundary in order)
    pub(crate) fn mark(&self) -> usize {
        self.diags.rows().len()
    }
    pub(crate) fn diags_since(&self, mark: usize) -> Vec<Diag> {
        let rows = self.diags.rows();
        debug_assert!(
            mark <= rows.len(),
            "a mark is an index into the panel in progress (mark {mark}, rows {})",
            rows.len()
        );
        rows[mark..].to_vec()
    }
    /// THE ONE FENCE BUILD DOOR — every `ErrorNode` value is built here
    /// (`fence`, `fence_span`, `lex_fences`; the recovery transaction).
    /// It reads the parser's own budget (the row case is the budget's
    /// overflow state). THE ENVELOPE LAW, stated where it can break: a
    /// fence's span is ordered — it is the envelope of the region's own
    /// tokens, so it never runs backwards. THE FAULT-ROW LAW, both
    /// cases: while the panel is open a fence is a row carrier — it
    /// always carries its fault's row(s); once the panel has overflowed
    /// the budget refuses rows, a fence may carry none, and the fence
    /// bound decides whether it lands.
    pub(crate) fn fence_value(&self, span: Span, rows: Vec<Diag>) -> ErrorNode {
        debug_assert!(
            span.lo <= span.hi,
            "a fence span is ordered ({lo}..{hi})",
            lo = span.lo,
            hi = span.hi
        );
        debug_assert!(
            !rows.is_empty() || self.diags.overflow(),
            "a fence carries its fault's row — only an overflowed panel may refuse it ({lo}..{hi})",
            lo = span.lo,
            hi = span.hi
        );
        ErrorNode { span, diags: rows }
    }
    /// FENCE: the ErrorNode VALUE for a failed region, both envelope
    /// cases stated (THE ENVELOPE LAW: a node's span is the envelope
    /// of its own tokens and its slots). `start < self.pos` — the
    /// region was consumed: the fence covers
    /// `[tok[start].lo .. prev_end]`. `start == pos` — the frame's
    /// child never began: see the empty case below. The frame that
    /// keeps it lands it through `p.alloc`. Call AFTER resyncing.
    pub(crate) fn fence(&mut self, start: usize, mark: usize) -> ErrorNode {
        let pos = self.cursor.pos();
        debug_assert!(start <= pos, "a fence starts at or behind the cursor");
        let diags = self.diags_since(mark);
        if start < pos {
            let lo = self.toks[start].span.lo;
            debug_assert!(
                lo <= self.prev_end,
                "a consumed region's first token starts at or before the cursor's \
                 last consumed end (lo {lo}, prev_end {prev_end})",
                prev_end = self.prev_end
            );
            self.fence_value(Span::new(lo, self.prev_end), diags)
        } else {
            // the region was never reached: the slot is empty —
            // zero-width at the cursor
            self.fence_value(Span::new(self.prev_end, self.prev_end), diags)
        }
    }

    /// A fence VALUE from an explicit span + diag watermark (the Pratt /
    /// postfix budget refusals, whose region is already parsed). The
    /// frame that keeps it lands it through `p.alloc`.
    pub(crate) fn fence_span(&mut self, span: Span, mark: usize) -> ErrorNode {
        let diags = self.diags_since(mark);
        self.fence_value(span, diags)
    }

    /// THE FENCE BOUND: after the budget overflowed, a list whose last
    /// slot is already an Error keeps that one and drops the fence in
    /// hand.
    pub(crate) fn fence_dropped(&self, last_is_error: bool) -> bool {
        self.diags.overflow() && last_is_error
    }

    /// A shallow closed-false block carrying the fence (the block-shaped
    /// absorption of `Done::Fenced`). The hand-off Depth is `Depth::new(1,
    /// span)` unless `inherited` is poisoned — a depth-fenced block (an
    /// async/lambda body included) stays poisoned and is never reset to a
    /// shallow depth 1. No parser field is read or written: the block's
    /// Depth travels with the `Done` it rides.
    pub(crate) fn shallow_block(
        &mut self,
        h: Handle<ErrorNode>,
        inherited: Depth,
    ) -> (Handle<BlockNode>, Depth) {
        let span = h.get(&self.ast).span;
        let depth = if inherited.is_poisoned() {
            inherited
        } else {
            Depth::new(1, span)
        };
        let b = self.alloc(BlockNode {
            span,
            closed: false,
            stmts: vec![crate::StmtRef::Error(h)],
            tail: None,
        });
        (b, depth)
    }

    /// THE one depth comparison: the active structural parents, minus this
    /// frame's own charge (it is on the stack), plus the local height.
    pub(crate) fn depth_total(&self, cost: u32, local: u32) -> u32 {
        debug_assert!(
            self.depth >= cost,
            "the asking frame's charge is on the account"
        );
        self.depth - cost + local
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
        Self::over_depth(self.depth_total(cost, local))
    }

    /// THE ONE-VERDICT DOOR: the depth verdict is one row at one mark —
    /// emitted once per parse (the exempt row) and answered by its panel
    /// index; every fence of the verdict is built at that mark, so the
    /// surviving ErrorNode carries the row.
    pub(crate) fn report_depth(&mut self, span: Span) -> usize {
        let mark = match self.depth_verdict {
            Some(mark) => mark,
            None => {
                let mark = self.diags.push_exempt(span, DEEP_MSG);
                self.depth_verdict = Some(mark);
                mark
            }
        };
        debug_assert_eq!(
            self.diags.rows()[mark].message,
            DEEP_MSG,
            "the depth verdict's mark names its row"
        );
        mark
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
        let cs = self.comments;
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

    // ---- the entry verb: fences, driver, root, panel ----

    /// THE ONE VERB (the cold parse's whole story, owned here): the
    /// lex-tier fences first — every row the budget holds is a LEX row
    /// at this moment, one root-level `ErrorNode` each (the managed
    /// prefix, the recovery ladder's LEX tier) — then the driver loop,
    /// the module frame's EOF allocation as THE root, the whole-tree
    /// audit, and the panel sealed into the store (`finish` appends
    /// the one summary row when anything was dropped).
    pub(crate) fn parse(mut self) -> crate::Ast {
        let pre_items = self.lex_fences();
        let root = self.drive(pre_items);
        debug_assert_eq!(
            self.depth, 0,
            "the depth account closes with the module frame"
        );
        debug_assert!(self.frames.is_empty(), "the module frame is the last pop");
        let src = self.src;
        let overflowed = self.diags.overflow();
        let mut ast = self.ast;
        ast.set_root(root);
        ast.set_errors(self.diags.finish());
        audit_tree(&ast, root, src, overflowed);
        ast
    }

    /// The lex tier's fences: every diag row the budget already holds is
    /// a LEX row at this moment — one root-level `ErrorNode` per row,
    /// seeded ahead of the window (the pass that lived in `Doc::parse`).
    fn lex_fences(&mut self) -> Vec<ItemRef> {
        let rows = self.diags.rows().to_vec();
        let mut pre_items = Vec::new();
        for d in rows {
            let h = self.alloc(self.fence_value(d.span, vec![d]));
            pre_items.push(ItemRef::Error(h));
        }
        pre_items
    }

    /// The ONE driver: an explicit frame stack with per-frame
    /// `FrameEntry` records, depth budget, and one recovery
    /// transaction. A `Step::Recover` pushes the driver's
    /// `Frame::Recover(RecoverFrame)` above the requesting frame.
    ///
    /// Progress invariant (loud, immediate): every driver turn must
    /// advance the cursor (`pos`, or the pending `>>` virtual token) or
    /// change the frame stack. A depth refusal is delivered to the same
    /// frame in the same turn; a second refusal with no cursor progress
    /// is an internal contradiction and panics at once.
    fn drive(&mut self, pre_items: Vec<ItemRef>) -> Handle<ModuleNode> {
        let mut root = None;
        self.frames = vec![FrameSlot {
            frame: Frame::Module(frame::ModuleFrame::new(pre_items)),
            entry: FrameEntry::capture(self),
        }];
        while let Some(mut slot) = self.frames.pop() {
            let frames_before = self.frames.len() + 1;
            let cursor_before = (self.cursor.pos, self.cursor.pending.is_some());
            let mut refused_at: Option<(usize, bool)> = None;
            loop {
                let step = slot.frame.step(self);
                match step {
                    Step::Push(child) => {
                        let cost = child.depth_cost();
                        if cost > 0 && Self::over_depth(self.depth + cost) {
                            let (fenced, cursor) = self.refuse_depth(&child);
                            debug_assert!(
                                refused_at != Some(cursor),
                                "parser driver re-refused a depth fence without \
                                 progress at byte {} (frames {})",
                                self.cursor.pos,
                                self.frames.len() + 1
                            );
                            refused_at = Some(cursor);
                            slot.frame.deliver(Done::Fenced(fenced));
                            continue;
                        }
                        self.frames.push(slot);
                        self.depth += cost;
                        debug_assert!(
                            self.depth <= MAX_DEPTH,
                            "the account never exceeds the budget after a push ({})",
                            self.depth
                        );
                        let entry = FrameEntry::capture(self);
                        self.frames.push(FrameSlot {
                            frame: child,
                            entry,
                        });
                        break;
                    }
                    Step::Recover(req) => {
                        let mark = slot.frame.recovery_mark(&slot.entry);
                        let start_pos = self.cursor.pos;
                        let entry = FrameEntry {
                            diag_len: self.diags.rows().len(),
                            opener: req.offender,
                        };
                        self.frames.push(slot);
                        self.frames.push(FrameSlot {
                            frame: Frame::Recover(RecoverFrame::new(req, mark, start_pos)),
                            entry,
                        });
                        break;
                    }
                    Step::Pop(d) => {
                        let cost = slot.frame.depth_cost();
                        debug_assert!(
                            self.depth >= cost,
                            "a popped frame's charge is on the account"
                        );
                        self.depth -= cost;
                        match d {
                            Done::Root(h) => root = Some(h),
                            d => self
                                .frames
                                .last_mut()
                                .expect("a popped frame has its parent below it")
                                .frame
                                .deliver(d),
                        }
                        break;
                    }
                }
            }
            let cursor_after = (self.cursor.pos, self.cursor.pending.is_some());
            debug_assert!(
                cursor_after != cursor_before || self.frames.len() != frames_before,
                "parser driver made no progress at byte {} (frames {} -> {})",
                self.cursor.pos,
                frames_before,
                self.frames.len()
            );
        }
        root.expect("the module frame must complete the parse")
    }

    /// The depth refusal: the once-only verdict at the child's opener,
    /// the balanced skim of the over-deep construct, the shallow fence,
    /// and the poisoned hand-off Depth — answering the fence and the
    /// cursor it stopped at (the driver's no-progress witness). Writes
    /// no parser field: the poison rides the `Fenced`.
    fn refuse_depth(&mut self, child: &Frame) -> (Fenced, (usize, bool)) {
        let kind = child.fence_kind();
        let span = child.offender_span();
        let before = self
            .toks
            .partition_point(|t| t.span.lo < span.lo)
            .min(self.cursor.pos);
        let mark = self.report_depth(span);
        if child.is_loop_frame() {
            self.skim_loop_construct();
        } else {
            self.skim_construct(kind);
        }
        let error = self.fence(before, mark);
        let depth = Depth::poison(span);
        let cursor = (self.cursor.pos, self.cursor.pending.is_some());
        let fenced = Fenced { error, kind, depth };
        debug_assert!(
            fenced.depth.is_poisoned(),
            "a refusal hands off a poisoned depth"
        );
        (fenced, cursor)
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
            FenceKind::Expr | FenceKind::Stmt | FenceKind::Item | FenceKind::Member => {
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
}

impl Parser<'_> {
    /// The item frames' one fence conversion — the typed shallow slot the
    /// fenced child would have filled. THE one landing for the item
    /// frames: the fence value lands here, once, and every slot it
    /// answers carries the handle. Called by the resuming item frame:
    /// `p.item_fenced(f)`.
    pub(crate) fn item_fenced(&mut self, f: Fenced) -> Done {
        let d = f.depth;
        let h = self.alloc(f.error);
        match f.kind {
            FenceKind::Ty => Done::Ty(TyRef::Error(h), d),
            FenceKind::Pat => Done::Pat(PatRef::Error(h), d),
            FenceKind::Block => {
                let (b, d) = self.shallow_block(h, d);
                Done::Block(b, d)
            }
            FenceKind::Stmt => Done::Stmt(StmtRef::Error(h), d),
            FenceKind::Item => Done::Item(ItemRef::Error(h), d),
            FenceKind::Member => Done::Members(vec![ParamRef::Error(h)], d),
            FenceKind::Expr | FenceKind::If | FenceKind::When | FenceKind::FStr => {
                Done::Expr(ExprRef::Error(h), d)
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
