//! The printer — the AST reprint (`pretty(ast)`).
//!
//! Structure is source-order (the parser is monotone, so a
//! clean traversal walks nodes in the order they were written); layout
//! is canonical house style, colored by the `[style]` knobs.
//!
//! **Comment drains are positional.** Runs (the gap scan's product, in
//! source byte order) drain with a `passed` cursor at guarded points:
//! a TRAILING run (scan-classified — it starts on the same source line
//! its preceding token ends) attaches right after the element it
//! trails, on that output line; an OWN-LINE run drains just before the
//! element it precedes, at the enclosing indent. Blank lines derive
//! from source-line arithmetic (≥ 2 source lines between the consumed
//! cursor and the incoming content = one blank), so runs of blanks
//! collapse and re-formatting is idempotent.
//!
//! **Break points are two-mode**: try flat (one line); if the produced
//! line would exceed `max_width` — or a comment flush inside the flat
//! attempt emitted a newline — roll back to the mark and print one
//! element per line with trailing commas. Marks snapshot (output
//! length, comment cursor, passed cursor), so rollbacks also
//! un-consume comments; nested break points compose.
//!
//! **Parens**: the AST has no paren nodes; the printer keeps a child's
//! group exactly where the child's bare spelling would not re-parse to
//! the same node in the role it sits in (law 1 — the role table in
//! `Role`). The matrix gate (`tests/paren_matrix.rs`) referees the
//! table cell by cell; the VM-verified suite
//! (`tests/semantic_equiv.rs`) referees the programs.
//!
//! **Literals print verbatim**: every `LitNode` carries its exact
//! token span, so atoms slice their spelling out of the normalized
//! source (`P::src_slice`) — radix, underscores, exponent shapes,
//! escape spellings, and raw-string hash levels survive byte-exact
//! (the LSP verbatim law's fmt twin). The f-string composite slices
//! its delimiters and chunk text and reprints only the hole
//! expressions (live subtrees — fmt's whole job); the walk is driven
//! by the hole expr spans, never by brace counting. Nothing is
//! re-derived: the `Lit` value payloads stay in the AST for the
//! compiler and fmt simply stops reading them.
//!
//! **Flat mode** (`in_flat`): when-arm INLINE bodies print
//! their statements without newline hooks — drains are suppressed (the
//! enclosing arm's end drain catches the runs; the block's own lines
//! flush the comments the scanner places on the arm's line; the comment
//! positions were trailing by scan).
//!
//! **The hole zone** (`hole_depth`): an f-string hole is a SINGLE-LINE
//! ZONE — the language's own law (`lex_hole` errors on a newline in a
//! hole at every hash level). The zone is hard: no layout newline may
//! fire inside (`nl`/`nl_band`/`blank` assert it), no try-flat site
//! can flip to broken while it is up (`over_on_flat`), and the
//! block-carrying atoms print the source's own flat spellings
//! (`{ p -> b, p -> b }`, `async { .. }`). A hole wider than the line
//! stays on one line; the enclosing statement breaks instead.
//!
//! **Spans (v2)**: node spans are EXACT — a node ends at its own last
//! token (`prev_end`), no next-token tail — so `span.hi` IS the
//! element's content end (`content_end`).

use rut_ast::lexer::diag::Diag;
use rut_ast::lexer::token::Token;
use rut_ast::lexer::MAX_DEPTH;
use rut_ast::*;

use crate::comments::CommentRun;
use crate::style::Style;

// operator levels — the parser's reduce levels, mined from
// rut-ast/src/parser/expr.rs:290-352 (the fmt survey §2 table)
const L_OR: u8 = 3;
const L_AND: u8 = 4;
const L_EQ: u8 = 5;
const L_CMP: u8 = 6; // the relational comparisons (non-associative)
const L_BOR: u8 = 7;
const L_BAND: u8 = 8;
const L_SHIFT: u8 = 9;
const L_ADD: u8 = 10;
const L_MUL: u8 = 11;
const L_CAST: u8 = 12;
const L_UNARY: u8 = 13;
const L_POSTFIX: u8 = 14; // call/index/field — children never anchor

/// the side of a binary operator a child sits on
#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Lhs,
    Rhs,
}

/// the role a child expression sits in — the position decides whether
/// its bare spelling would re-parse to the same node
#[derive(Clone, Copy)]
enum Role {
    /// the callee of a call — an operand of the postfix loop
    Callee,
    /// the receiver of a `.field` / `[index]` / `.method()` postfix —
    /// a chain re-associates left, so a chain receiver drops its group
    Receiver,
    /// the target of an assignment — the parser takes whatever operand
    /// stood left of `=`, so the group never carries meaning
    AssignTarget,
    /// an operand of a binary operator
    Bin { op: BinOp, side: Side },
    /// the operand of a prefix `-` / `!`
    Unary,
    /// the operand of `as`
    CastOperand,
    /// the operand of `await`
    AwaitOperand,
    /// the operand of the postfix assert `e!`
    AssertOperand,
    /// the value of an assignment
    AssignValue,
}

fn binop_str(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Mod => "%",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::Lt => "<",
        BinOp::Gt => ">",
        BinOp::Le => "<=",
        BinOp::Ge => ">=",
        BinOp::And => "&&",
        BinOp::Or => "||",
        BinOp::BitAnd => "&",
        BinOp::BitOr => "|",
        BinOp::BitXor => "^",
        BinOp::Shl => "<<",
        BinOp::Shr => ">>",
    }
}

fn binop_level(op: BinOp) -> u8 {
    match op {
        BinOp::Or => L_OR,
        BinOp::And => L_AND,
        BinOp::Eq | BinOp::Ne => L_EQ,
        BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge => L_CMP,
        BinOp::BitOr | BinOp::BitXor => L_BOR,
        BinOp::BitAnd => L_BAND,
        BinOp::Shl | BinOp::Shr => L_SHIFT,
        BinOp::Add | BinOp::Sub => L_ADD,
        BinOp::Mul | BinOp::Div | BinOp::Mod => L_MUL,
    }
}

fn unop_str(op: UnOp) -> &'static str {
    match op {
        UnOp::Neg => "-",
        UnOp::Not => "!",
    }
}

fn assign_str(op: Option<BinOp>) -> &'static str {
    let Some(o) = op else { return "=" };
    match o {
        BinOp::Add => "+=",
        BinOp::Sub => "-=",
        BinOp::Mul => "*=",
        BinOp::Div => "/=",
        BinOp::Mod => "%=",
        BinOp::BitAnd => "&=",
        BinOp::BitOr => "|=",
        BinOp::BitXor => "^=",
        BinOp::Shl => "<<=",
        BinOp::Shr => ">>=",
        // unreachable family: Eq/Ne/Lt/Gt/Le/Ge/And/Or never compound
        // — shift_assign only arms the arithmetic + bitwise table
        // (rut-ast/src/parser/expr.rs:364-376)
        _ => "=",
    }
}

/// an ITEM's visibility, spelled — `export` / `export(pkg)`
fn vis_str(v: Vis) -> &'static str {
    match v {
        Vis::Pub => "export",
        Vis::Pkg => "export(pkg)",
        Vis::Self_ => "",
    }
}

fn vis_opt(v: Vis) -> Option<&'static str> {
    match v {
        Vis::Self_ => None,
        other => Some(vis_str(other)),
    }
}

/// a MEMBER's visibility dial, spelled — `public` / `public(pkg)`
fn member_vis_str(v: Vis) -> &'static str {
    match v {
        Vis::Pub => "public",
        Vis::Pkg => "public(pkg)",
        Vis::Self_ => "",
    }
}

fn member_vis_opt(v: Vis) -> Option<&'static str> {
    match v {
        Vis::Self_ => None,
        other => Some(member_vis_str(other)),
    }
}

#[derive(Clone, Copy)]
struct Mark {
    len: usize,
    ri: usize,
    passed: u32,
    /// the literal-newline counter at stamp time — `over_on_flat`
    /// discounts newlines that came from multi-line literal content
    lit_nl: usize,
}

/// the begin-hook's drain mode:
/// - `Stmt` — statement/item separators: the full law (blank rules,
///   trailing runs wait for the element's own end drain);
/// - `List` — element lists: comments drain own-line, never blanks;
/// - `Expr` — expression children: mid-expression trailing comments
///   attach own-line here (no later drain can match their line).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Begin {
    Stmt,
    List,
    Expr,
}

pub(super) struct P<'a> {
    a: &'a Ast,
    style: &'a Style,
    /// the NORMALIZED source — comment text slices out of it verbatim
    src: &'a str,
    /// the pipeline owner — `line_of` reads its own line geometry
    /// (the lex rode the same byte scan; no second table here)
    doc: &'a rut_ast::Doc,
    /// the normalized token stream — comment gaps and operator token
    /// positions are read off it, never re-lexed
    toks: &'a [Token],
    runs: Vec<CommentRun>,
    /// index of the next unconsumed run
    ri: usize,
    /// the source byte the last consumed content ended at — the
    /// comment/blank arithmetic's cursor
    passed: u32,
    /// trailing-drain ceiling for the current body: a comment run
    /// at/after this byte belongs to the enclosing element, not the
    /// last member (the one-line `struct A { x: i32; } // note` case)
    drain_hi: u32,
    out: String,
    /// current indent level (times `indent_width` spaces on fresh lines)
    level: usize,
    /// pending indent for the next `text()` on a fresh line
    pending: Option<usize>,
    /// the inline-flat depth (arm bodies): drains suppress, breaks skip
    in_flat: usize,
    /// the hard-flat depth (an f-string hole): a hole is a SINGLE-LINE
    /// ZONE — no layout newline may fire inside (`nl`/`nl_band`/
    /// `blank` assert it), no try-flat site can flip to broken while
    /// it is up (`over_on_flat`), and the break machinery honors it
    /// through [`P::flat`]
    hole_depth: usize,
    /// newlines emitted INSIDE multi-line literal content (`r#"..."#`,
    /// `f#"..."#`) — the flat-attempt probe discounts them: a multi-line
    /// literal is an atom that fits, not a child break
    lit_nl: usize,
    /// the printer's own recursive depth (defense-in-depth: the parse
    /// gate already refuses trees deeper than `MAX_DEPTH`)
    depth: u32,
    /// the first span that tripped the depth guard
    too_deep: Option<Span>,
}

impl<'a> P<'a> {
    pub(super) fn new(
        a: &'a Ast,
        src: &'a str,
        style: &'a Style,
        runs: Vec<CommentRun>,
        doc: &'a rut_ast::Doc,
        toks: &'a [Token],
    ) -> P<'a> {
        P {
            a,
            style,
            src,
            doc,
            toks,
            runs,
            ri: 0,
            passed: 0,
            drain_hi: u32::MAX,
            out: String::new(),
            level: 0,
            pending: Some(0),
            in_flat: 0,
            hole_depth: 0,
            lit_nl: 0,
            depth: 0,
            too_deep: None,
        }
    }

    /// One recursive entry: false once the tree crosses `MAX_DEPTH` —
    /// the caller stops recursing and the guard's first span is reported.
    fn enter(&mut self, span: Span) -> bool {
        if self.depth >= MAX_DEPTH {
            self.too_deep.get_or_insert(span);
            return false;
        }
        self.depth += 1;
        true
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }
}

// ---- the writer ----
//
// The line discipline: a newline is pushed only by `nl`/`nl_band`/
// `blank`/`emit_run`, and the NEXT line's indent materializes lazily
// when the first text of that line writes (`pending`). `open_line()`
// answers whether the just-printed line is still appendable (trailing
// comments ride it).

impl<'a> P<'a> {
    fn line_of(&self, off: u32) -> usize {
        self.doc.line_of(off) as usize
    }

    /// the element's TRUE content end. v2 node spans are EXACT (the
    /// item-span law: a node ends at its OWN last consumed token —
    /// `prev_end`, no next-token tail), so `span.hi` IS the content
    /// end.
    fn content_end(&self, span: Span) -> u32 {
        span.hi
    }

    /// chars on the currently-open line (0 when the line is fresh)
    fn col(&self) -> usize {
        let start = self.out.rfind('\n').map_or(0, |i| i + 1);
        self.out[start.min(self.out.len())..].chars().count()
    }

    fn open_line(&self) -> bool {
        self.pending.is_none() && !self.out.is_empty() && !self.out.ends_with('\n')
    }

    fn text(&mut self, s: &str) {
        if s.is_empty() {
            return; // the pending indent stays pending for the next text
        }
        if let Some(l) = self.pending.take() {
            self.out.push_str(&" ".repeat(l * self.style.indent_width));
        }
        self.out.push_str(s);
    }

    /// emit literal content that may carry REAL newlines (the
    /// hash-leveled multi-line forms); the count rides `lit_nl` so the
    /// flat-attempt probe can discount them
    fn text_lit(&mut self, s: &str) {
        self.lit_nl += s.matches('\n').count();
        self.text(s);
    }

    /// one space on the open line (never at a fresh line — the pending
    /// indent IS the pad there)
    fn sp(&mut self) {
        if self.pending.is_none() && !self.out.is_empty() && !self.out.ends_with(' ') {
            self.out.push(' ');
        }
    }

    fn trim_tail(&mut self) {
        while self.out.ends_with(' ') {
            self.out.pop();
        }
    }

    /// finish the open line; the NEXT line re-indents at `self.level`
    fn nl(&mut self) {
        assert_eq!(
            self.hole_depth, 0,
            "a layout newline inside an f-string hole — a hole is a \
             single-line zone"
        );
        self.trim_tail();
        if !self.out.ends_with('\n') {
            self.out.push('\n');
        }
        self.pending = Some(self.level);
    }

    /// one blank line between the finished content and the coming one
    /// (runs of source blanks collapse to one)
    fn blank(&mut self) {
        assert_eq!(
            self.hole_depth, 0,
            "a layout newline inside an f-string hole — a hole is a \
             single-line zone"
        );
        self.trim_tail();
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
        self.out.push('\n');
        self.pending = Some(self.level);
    }

    // ---- marks (a rollback un-emits comments too) ------------------

    fn stamp(&self) -> Mark {
        Mark {
            len: self.out.len(),
            ri: self.ri,
            passed: self.passed,
            lit_nl: self.lit_nl,
        }
    }

    fn rollback(&mut self, m: Mark) {
        self.out.truncate(m.len);
        self.ri = m.ri;
        self.passed = m.passed;
        self.lit_nl = m.lit_nl;
        self.pending = if self.out.is_empty() || self.out.ends_with('\n') {
            Some(self.level)
        } else {
            None
        };
    }

    /// flat attempt failed: a newline appeared inside it (a comment or
    /// a child break), or the resulting line exceeds the width. Newlines
    /// inside multi-line literal content do NOT count — the literal is
    /// an atom that fits wherever its first line does. Inside a hole
    /// the attempt can never fail: the hard-flat zone has no broken
    /// fallback, so the probe stays false while it is up and the hole
    /// prints on one line however wide it is.
    fn over_on_flat(&self, m: Mark) -> bool {
        if self.hole_depth > 0 {
            return false;
        }
        let nls = self.out[m.len..].matches('\n').count();
        if nls > self.lit_nl - m.lit_nl {
            return true;
        }
        self.col() > self.style.max_width
    }

    /// the flat test: a soft inline-flat context (arm/lambda bodies,
    /// the rhs try-flats) OR the hole's hard-flat zone — the drains
    /// suppress and the two-mode break decisions skip
    fn flat(&self) -> bool {
        self.in_flat > 0 || self.hole_depth > 0
    }
}

// ---- comment machinery + break-list machinery ----

impl<'a> P<'a> {
    // ---- comment helpers ----

    fn run_text(&self, r: &CommentRun) -> String {
        self.src[r.lo as usize..r.hi as usize].to_string()
    }

    /// the pending queue's head lies inside the enclosing node (the
    /// container owns it — a flat attempt must not skip it)
    fn has_pending_before(&self, hi: u32) -> bool {
        self.runs.get(self.ri).is_some_and(|r| r.lo < hi)
    }

    /// the token stream's first token starting at/after `lo` (used for
    /// the operator token between two expression children)
    fn token_between(&self, lo: u32, hi: u32, spelling: &str) -> Option<Span> {
        let start = self.toks.partition_point(|t| t.span.hi <= lo);
        self.toks[start..]
            .iter()
            .take_while(|t| t.span.hi <= hi)
            .find(|t| &self.src[t.span.lo as usize..t.span.hi as usize] == spelling)
            .map(|t| t.span)
    }

    /// next token end after a child/last item (the closer's end)
    fn next_token_hi(&self, after: u32) -> Option<u32> {
        let start = self.toks.partition_point(|t| t.span.hi <= after);
        self.toks.get(start).map(|t| t.span.hi)
    }

    /// the next token spanning `spelling` at/after `after` (a closer)
    fn next_token_matching_hi(&self, after: u32, spelling: &str) -> Option<u32> {
        let start = self.toks.partition_point(|t| t.span.hi <= after);
        self.toks[start..]
            .iter()
            .find(|t| &self.src[t.span.lo as usize..t.span.hi as usize] == spelling)
            .map(|t| t.span.hi)
    }

    /// the closer's end for a parenthesized parameter list
    fn params_close_hi(&self, params: &[ParamRef], after: Option<u32>, fallback: u32) -> u32 {
        if let Some(last) = params.last() {
            if let Some(hi) = self.next_token_hi(last.span(self.a).hi) {
                return hi;
            }
        }
        after
            .and_then(|lo| self.next_token_matching_hi(lo, ")"))
            .unwrap_or(fallback)
    }

    /// drain trailing same-line comments after `content_hi` but before
    /// `bound` — inline on the open line, even inside a flat attempt
    /// (a block comment fits flat; a line comment reports true so the
    /// caller can force a break). Never emits a newline itself.
    fn drain_inline_trailing(&mut self, content_hi: u32, bound: u32) -> bool {
        let end_line = self.line_of(content_hi);
        let bound = bound.min(self.drain_hi);
        let mut line_comment = false;
        while let Some(r) = self.runs.get(self.ri).cloned() {
            if r.lo >= bound || r.lo < content_hi || !r.trailing {
                break;
            }
            if self.line_of(r.lo) != end_line {
                break;
            }
            self.sp();
            let t = self.run_text(&r);
            if t.starts_with("//") {
                line_comment = true;
            }
            self.text(t.trim_start());
            self.ri += 1;
            self.passed = self.passed.max(r.hi);
        }
        line_comment
    }

    /// a trailing comment on the `{` line stays on that token before the
    /// body's newline
    fn drain_open_brace(&mut self, brace_end: u32) {
        if self.flat() {
            return;
        }
        self.drain_trailing_bare(brace_end);
    }

    /// BEGIN: drain own-line comments pending before the element, then
    /// — at statement/item/field/arm separators (`sep`) — the blank
    /// rule (source gap ≥ 2 lines between the cursor and the element =
    /// one blank). Inside expressions, comments carry no blank rules,
    /// and a trailing run attaches as its own line here (there is no
    /// later statement-boundary drain that matches its line).
    fn begin_el(&mut self, span: Span, mode: Begin) {
        while let Some(r) = self.runs.get(self.ri).cloned() {
            if r.lo >= span.lo {
                break;
            }
            if mode == Begin::Stmt && r.trailing {
                break; // the element it trails owns it (its end hook)
            }
            // own-line emission; the blank-before rule rides only the
            // statement separators (lists and expressions never blank)
            if mode == Begin::Stmt && self.line_of(r.lo) >= self.line_of(self.passed) + 2 {
                self.blank();
            }
            if self.open_line() {
                self.nl();
            }
            self.emit_run(&r);
            self.ri += 1;
            self.passed = r.hi;
        }
        // the element's own blank rule: a source gap of >= 2 lines
        // between the cursor and this element = one blank line (runs of
        // source blanks collapse; no comments needed for the law to fire)
        if mode == Begin::Stmt
            && !self.out.is_empty()
            && self.line_of(span.lo) >= self.line_of(self.passed) + 2
        {
            self.blank();
        }
    }

    /// write one comment run: each of its lines at the current indent
    /// (block comments re-indented line by line, blank lines bare)
    fn emit_run(&mut self, r: &CommentRun) {
        let body = self.run_text(r);
        for line in body.lines() {
            if line.trim_start().is_empty() {
                self.text(""); // keeps the blank line a blank line
            } else {
                self.text(line.trim_start());
            }
            self.nl();
        }
    }

    /// END: drain the trailing line comments of THIS element's last
    /// source line onto the just-printed line (one pad, verbatim),
    /// then finish the line.
    fn end_el(&mut self, span: Span) {
        self.drain_trailing_bare(self.content_end(span));
        self.nl();
        self.passed = self.passed.max(self.content_end(span));
    }

    /// the trailing-drain without the newline (for broken-list members
    /// whose comma prints first). Returns whether a run was consumed.
    fn drain_trailing_bare(&mut self, content_hi: u32) -> bool {
        if self.flat() {
            // an inline-flat context cannot host a line comment (the
            // comment would swallow the tokens after it) — leave it for
            // the enclosing statement's end drain
            return false;
        }
        let end_line = self.line_of(content_hi);
        let mut consumed = false;
        while let Some(r) = self.runs.get(self.ri).cloned() {
            if r.lo >= self.drain_hi
                || r.lo < content_hi
                || !r.trailing
                || self.line_of(r.lo) != end_line
            {
                break;
            }
            self.sp();
            let t = self.run_text(&r);
            self.text(t.trim_start());
            self.ri += 1;
            self.passed = self.passed.max(r.hi);
            consumed = true;
        }
        consumed
    }

    /// comments pending between the last inner element and a CLOSING
    /// bracket: own-line at the inner level, then the closer sits fresh
    fn drain_close(&mut self, node_hi: u32) {
        while let Some(r) = self.runs.get(self.ri).cloned() {
            if r.lo >= node_hi {
                break;
            }
            if self.open_line() {
                self.nl();
            }
            self.emit_run(&r);
            self.ri += 1;
            self.passed = r.hi;
        }
    }

    /// the file's tail: everything pending (the EOF group), own-line at
    /// level 0; output ends with exactly one newline
    fn drain_tail(&mut self) {
        while self.ri < self.runs.len() {
            let r = self.runs[self.ri].clone();
            if self.open_line() {
                self.sp();
                let t = self.run_text(&r);
                self.text(t.trim_start());
                self.nl();
            } else {
                self.emit_run(&r);
            }
            self.ri += 1;
            self.passed = r.hi;
        }
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.nl();
        }
        while self.out.ends_with("\n\n") {
            self.out.pop();
        }
    }

    // ---- two-mode lists --------------------------------------------

    /// flat/broken element lists: ", " separators flat, or one element
    /// per line at the continuation band with trailing commas. Each
    /// element's own break points re-run fresh in broken mode (the
    /// band's fresh indent gives them room). NOT for when arms —
    /// those are always one-per-line.
    ///
    /// `spans` is the ELEMENT spans parallel to `items` (the drain and
    /// trailing anchors); `close_hi` bounds the closer token's end (the
    /// shared close-drain cursor — comments before `)`/`]` never leak).
    fn break_list<T>(
        &mut self,
        items: &[T],
        spans: &[Span],
        trailing_comma: bool,
        close_hi: u32,
        mut one: impl FnMut(&mut Self, &T),
    ) {
        debug_assert_eq!(items.len(), spans.len());
        if items.is_empty() {
            if self.has_pending_before(close_hi) {
                if self.hole_depth == 0 && self.flat() {
                    self.nl(); // force the enclosing flat attempt to roll back
                } else if self.hole_depth == 0 {
                    self.drain_close(close_hi);
                }
            }
            return;
        }
        let m = self.stamp();
        let mut commented = false;
        for (i, (it, sp)) in items.iter().zip(spans.iter()).enumerate() {
            if i > 0 {
                self.text(", ");
            }
            self.begin_el(*sp, Begin::List);
            one(self, it);
            // the element's trailing comment rides the flat line too —
            // otherwise it leaks to the NEXT element's mid-expression
            // drain and migrates on the re-format. But a LINE comment
            // owns the rest of its line: the list must break so the
            // separators/closers never print after a `//`. The drain's
            // ceiling is the NEXT element's start (the element owns the
            // runs on its own line only — a one-line source makes every
            // token same-line, and an uncapped drain would steal the
            // enclosing decl's trailing comment onto the first member);
            // the last element's ceiling is the closer (a comment after
            // its separator belongs to the list, not the enclosing decl).
            let saved_drain = self.drain_hi;
            self.drain_hi = spans
                .get(i + 1)
                .map_or(close_hi, |next| next.lo.min(close_hi));
            commented |= self.drain_trailing_bare(self.content_end(*sp));
            self.drain_hi = saved_drain;
        }
        let pending_close = self.has_pending_before(close_hi);
        if self.flat() {
            if pending_close && self.hole_depth == 0 {
                self.nl(); // force the enclosing flat attempt to roll back
            }
            return; // inline-flat context: no two-mode decision, no break
        }
        if std::env::var_os("FMT_DEBUG").is_some() {
            eprintln!(
                "[list] commented={} over={} col={} chunk={:?}",
                commented,
                self.over_on_flat(m),
                self.col(),
                self.out[m.len..].chars().take(46).collect::<String>()
            );
        }
        if commented || pending_close || self.over_on_flat(m) {
            self.rollback(m);
            self.nested_break(items, spans, trailing_comma, close_hi, one);
        }
    }

    /// the broken form itself (called after the rollback), one element
    /// per continuation line + trailing commas; leaves the output at a
    /// fresh line whose next content sits at the OUTER level
    fn nested_break<T>(
        &mut self,
        items: &[T],
        spans: &[Span],
        trailing_comma: bool,
        close_hi: u32,
        mut one: impl FnMut(&mut Self, &T),
    ) {
        // `trailing_comma`: calls/arrays/record-literals take one (the
        // parser eats it); TUPLES do not — `(a, b,)` demands an element
        // after every comma (paren_top pushes an Expr frame per comma)
        self.nl_band();
        for (i, (it, sp)) in items.iter().zip(spans.iter()).enumerate() {
            if i > 0 {
                self.nl();
            }
            self.begin_el(*sp, Begin::List);
            one(self, it);
            // the SEPARATOR rides every element but the last; the
            // TRAILING comma re-adds one after the last (calls/arrays/
            // record literals take it — tuples never do)
            let last = i == items.len() - 1;
            if !last || trailing_comma {
                self.text(",");
            }
            // the same ceiling as the flat probe: the element owns only
            // the runs on its own line up to the next element; the last
            // element owns the runs before the closer
            let saved_drain = self.drain_hi;
            self.drain_hi = spans
                .get(i + 1)
                .map_or(close_hi, |next| next.lo.min(close_hi));
            self.drain_trailing_bare(self.content_end(*sp));
            self.drain_hi = saved_drain;
        }
        self.drain_close(close_hi);
        self.level -= 1;
        self.nl();
    }

    /// newline whose next line hangs one level deeper — and whose
    /// SUCCEEDING fresh lines (until the level restores) live at that
    /// deeper band
    fn nl_band(&mut self) {
        assert_eq!(
            self.hole_depth, 0,
            "a layout newline inside an f-string hole — a hole is a \
             single-line zone"
        );
        self.trim_tail();
        self.out.push('\n');
        self.level += 1;
        self.pending = Some(self.level);
    }
}

// ---- the module, items, members ----

impl<'a> P<'a> {
    pub(super) fn print_module(mut self) -> Result<String, Vec<Diag>> {
        let items: Vec<ItemRef> = self.a.root().items(self.a).to_vec();
        for it in items {
            self.item(it);
        }
        self.drain_tail();
        if let Some(span) = self.too_deep {
            Err(vec![Diag::new(span, "nesting too deep")])
        } else {
            Ok(self.out)
        }
    }

    /// one item: BEGIN drain (+ separator blank rules), the tokens, END
    fn item(&mut self, it: ItemRef) {
        let span = it.span(self.a);
        self.begin_el(span, Begin::Stmt);
        match it {
            ItemRef::Module(h) => {
                // reachable only via the root — walk it the same way
                let items: Vec<ItemRef> = h.get(self.a).items.to_vec();
                for it in items {
                    self.item(it);
                }
            }
            ItemRef::Import(h) => {
                let d = h.get(self.a);
                // the keyword IS the visibility: `import` binds, the
                // `export`/`export(pkg)` spellings re-export
                match d.vis() {
                    Vis::Self_ => {
                        self.text("import ");
                    }
                    _ => {
                        if let Some(v) = vis_opt(d.vis()) {
                            self.text(v);
                            self.sp();
                        }
                    }
                }
                match &d.clause {
                    rut_ast::ImportClause::Namespace(n) => {
                        self.text("* as ");
                        self.text(self.doc.text(n.span));
                    }
                    rut_ast::ImportClause::Named(names) => {
                        self.text("{");
                        if names.is_empty() {
                            self.text("}");
                        } else {
                            self.sp();
                            let nm: Vec<String> = names
                                .iter()
                                .map(|n| match &n.alias {
                                    Some(a) => format!(
                                        "{} as {}",
                                        self.doc.text(n.name.span),
                                        self.doc.text(a.span)
                                    ),
                                    None => self.doc.text(n.name.span).to_string(),
                                })
                                .collect();
                            let spans: Vec<Span> = names.iter().map(|n| n.name.span).collect();
                            self.ident_list(&nm, &spans, span);
                            self.sp();
                            self.text("}");
                        }
                    }
                }
                self.text(" from ");
                self.text(self.doc.text(d.spec.span));
                self.text(";");
            }
            ItemRef::Alias(h) => {
                let d = h.get(self.a);
                if let Some(v) = vis_opt(d.vis()) {
                    self.text(v);
                    self.sp();
                }
                self.text("type ");
                self.text(self.doc.text(d.name.span));
                self.text(" = ");
                self.ty(d.target);
                self.text(";");
            }
            ItemRef::ModuleConst(h) => {
                let d = h.get(self.a);
                if let Some(v) = vis_opt(d.vis()) {
                    self.text(v);
                    self.sp();
                }
                self.text("const ");
                self.text(self.doc.text(d.name.span));
                if let Some(t) = d.ty {
                    self.text(": ");
                    self.ty(t);
                }
                self.rhs_eq(d.init);
                self.text(";");
            }
            ItemRef::Enum(h) => {
                let d = h.get(self.a);
                if let Some(v) = vis_opt(d.vis()) {
                    self.text(v);
                    self.sp();
                }
                self.text("enum ");
                self.text(self.doc.text(d.name.span));
                self.text(" {");
                let names: Vec<String> = d
                    .members
                    .iter()
                    .filter_map(|m| m.as_member())
                    .map(|mh| self.doc.text(mh.get(self.a).name.span).to_string())
                    .collect();
                if !names.is_empty() {
                    self.sp();
                    let spans: Vec<Span> = d
                        .members
                        .iter()
                        .filter_map(|m| m.as_member())
                        .map(|mh| mh.get(self.a).name.span)
                        .collect();
                    self.ident_list(&names, &spans, span);
                }
                self.sp();
                self.text("}");
            }
            ItemRef::Struct(h) => {
                let d = h.get(self.a);
                if let Some(v) = vis_opt(d.vis()) {
                    self.text(v);
                    self.sp();
                }
                if let Some(l) = linkage_str(d.linkage()) {
                    self.text(l);
                    self.sp();
                }
                self.text("struct ");
                self.ty_decl(d.name, &d.generics, &d.requires);
                self.impl_clause(&d.impls, d.body_span.lo);
                self.body_of_fields_methods(&d.fields, &d.methods, Some(span), d.body_span.lo);
            }
            ItemRef::Interface(h) => {
                let d = h.get(self.a);
                if let Some(v) = vis_opt(d.vis()) {
                    self.text(v);
                    self.sp();
                }
                self.text("interface ");
                self.text(self.doc.text(d.name.span));
                if !d.generics.is_empty() {
                    self.text("<");
                    let gnames = d
                        .generics
                        .iter()
                        .map(|g| self.doc.text(g.span).to_string())
                        .collect::<Vec<_>>()
                        .join(", ");
                    self.text(&gnames);
                    self.text(">");
                }
                self.iface_body(&d.methods, span, d.body_span.lo);
            }
            ItemRef::Fn(h) => {
                let f = h.get(self.a);
                self.fn_header(f, true);
                match f.body {
                    // the linkage gates the body: a bodiless signature
                    // (a `host fn` row, an intrinsic fn) reprints its `;`
                    None => self.text(";"),
                    Some(b) => {
                        self.sp();
                        self.block(b);
                    }
                }
            }
            ItemRef::Primitive(h) => {
                let d = h.get(self.a);
                self.text("intrinsic primitive ");
                self.text(self.doc.text(d.name.span));
                if !d.generics.is_empty() {
                    self.text("<");
                    for (i, g) in d.generics.iter().enumerate() {
                        if i > 0 {
                            self.text(", ");
                        }
                        self.text(self.doc.text(g.span));
                    }
                    self.text(">");
                }
                self.iface_body(&d.members, span, d.body_span.lo);
            }
            // the refusal gate (`is_clean`) means no Error slot can
            // reach the printer; the arm is the exhaustiveness law
            ItemRef::Error(_) => {}
        }
        self.end_el(span);
    }

    /// the head's `impl` clause: ` impl A, B` — between the generic
    /// head and the body/terminator. A clause is a
    /// naming position: its types never wrap, so the list is joined flat
    /// and only comments can put it on more than one line.
    fn impl_clause(&mut self, impls: &[TyRef], head_end: u32) {
        if impls.is_empty() {
            return;
        }
        self.sp();
        self.text("implement ");
        let saved_drain = self.drain_hi;
        let mut line_commented = false;
        for (i, &t) in impls.iter().enumerate() {
            if i > 0 {
                if line_commented {
                    self.nl();
                } else {
                    self.text(" ");
                }
            }
            let span = t.span(self.a);
            self.begin_el(span, Begin::List);
            self.ty(t);
            // the separator prints BEFORE this entry's trailing comment:
            // a `//` run owns the rest of its line, so a comma emitted
            // afterwards would be commented out
            if i + 1 < impls.len() {
                self.text(",");
            }
            // a trailing run belongs to this entry only until the next
            // entry (or the head's end) — never steal a comment that
            // sits after a later token
            let bound = impls
                .get(i + 1)
                .map_or(head_end, |&next| next.span(self.a).lo);
            self.drain_hi = bound.min(head_end);
            line_commented = self.drain_trailing_line(self.content_end(span));
        }
        self.drain_hi = saved_drain;
        // a line comment on the last entry closes the head — the body's
        // `{` must start on the fresh line
        if line_commented {
            self.nl();
        }
    }

    /// Drain the trailing runs after `content_hi`; true when a `//` run
    /// closed the line (the next token must start on a fresh line).
    fn drain_trailing_line(&mut self, content_hi: u32) -> bool {
        let before = self.ri;
        if !self.drain_trailing_bare(content_hi) {
            return false;
        }
        self.runs[before..self.ri]
            .iter()
            .any(|r| self.src[r.lo as usize..r.hi as usize].starts_with("//"))
    }

    fn ty_decl(&mut self, name: Name, gens: &[Name], requires: &[(Name, TyRef)]) {
        self.text(self.doc.text(name.span));
        if gens.is_empty() {
            return;
        }
        self.text("<");
        for (i, g) in gens.iter().enumerate() {
            if i > 0 {
                self.text(", ");
            }
            self.text(self.doc.text(g.span));
            if let Some((_, t)) = requires.iter().find(|(b, _)| b.ident == g.ident) {
                self.sp();
                self.text("requires");
                self.sp();
                self.ty(*t);
            }
        }
        self.text(">");
    }

    fn body_of_fields_methods(
        &mut self,
        fields: &[FieldRef],
        methods: &[MethodRef],
        enclosing: Option<Span>,
        body_lo: u32,
    ) {
        self.sp();
        self.text("{");
        // the first member's blank rule measures from the body's own `{`,
        // never the item start — a multi-line head (a comment in the impl
        // clause) must not inject a blank after the brace on the second pass
        self.passed = self.passed.max(body_lo);
        let saved_drain = self.drain_hi;
        if let Some(e) = enclosing {
            // a trailing comment after the body's `}` belongs to the
            // enclosing item, not to the last field/method
            self.drain_hi = e.hi;
        }
        self.drain_open_brace(body_lo + 1);
        self.level += 1;
        self.nl();
        for f in fields {
            self.member_field(*f);
        }
        for m in methods {
            self.member_method(*m);
        }
        if let Some(e) = enclosing {
            self.drain_close(self.content_end(e));
        }
        self.drain_hi = saved_drain;
        self.level -= 1;
        self.nl();
        self.text("}");
    }

    fn iface_body(&mut self, methods: &[MethodRef], enclosing: Span, body_lo: u32) {
        self.sp();
        self.text("{");
        self.passed = self.passed.max(enclosing.lo);
        let saved_drain = self.drain_hi;
        self.drain_hi = enclosing.hi;
        self.drain_open_brace(body_lo + 1);
        self.level += 1;
        self.nl();
        for m in methods {
            self.member_method(*m);
        }
        self.drain_close(self.content_end(enclosing));
        self.drain_hi = saved_drain;
        self.level -= 1;
        self.nl();
        self.text("}");
    }

    fn member_field(&mut self, m: FieldRef) {
        let span = m.span(self.a);
        self.begin_el(span, Begin::Stmt);
        if let FieldRef::Field(h) = m {
            let d = h.get(self.a);
            if let Some(v) = d.vis().and_then(member_vis_opt) {
                self.text(v);
                self.sp();
            }
            if d.is_static() {
                self.text("static ");
            }
            if d.is_const() {
                self.text("const ");
            }
            self.text(self.doc.text(d.name.span));
            self.text(": ");
            self.ty(d.ty);
            if let Some(i) = d.init {
                self.text(" = ");
                self.expr(i);
            }
            self.text(";");
        }
        self.end_el(span);
    }

    fn member_method(&mut self, m: MethodRef) {
        let span = m.span(self.a);
        self.begin_el(span, Begin::Stmt);
        if let MethodRef::Method(h) = m {
            self.method_decl(h);
        }
        self.end_el(span);
    }
}

fn linkage_str(l: Linkage) -> Option<&'static str> {
    match l {
        Linkage::Plain => None,
        Linkage::Host => Some("host"),
        Linkage::Intrinsic => Some("intrinsic"),
    }
}

// ---- types, params, fn/method headers ----

impl<'a> P<'a> {
    /// one type, flat (types never wrap — a type spelling is a naming
    /// position, never a value flow)
    fn ty(&mut self, t: TyRef) {
        if !self.enter(t.span(self.a)) {
            return;
        }
        match t {
            TyRef::Path(h) => {
                let d = h.get(self.a);
                for (i, seg) in d.segs.iter().enumerate() {
                    if i > 0 {
                        self.text("::");
                    }
                    self.text(self.doc.text(seg.name.span));
                    if !seg.generics.is_empty() {
                        self.text("<");
                        for (j, g) in seg.generics.iter().enumerate() {
                            if j > 0 {
                                self.text(", ");
                            }
                            self.ty(*g);
                        }
                        self.text(">");
                    }
                }
            }
            TyRef::Self_(_) => {
                self.text("Self");
            }
            TyRef::Fn(h) => {
                let d = h.get(self.a);
                self.text("function(");
                for (i, p) in d.params.iter().enumerate() {
                    if i > 0 {
                        self.text(", ");
                    }
                    self.ty(*p);
                }
                self.text(") -> ");
                match d.ret {
                    Some(r) => self.ty(r),
                    // the omitted return is STRUCTURE (`None`); the bytes
                    // are the synthesized nil path's spelling
                    None => self.text("nil"),
                }
            }
            TyRef::Opt(h) => {
                self.text("?");
                self.ty(h.get(self.a).inner);
            }
            TyRef::Array(h) => {
                self.text("[");
                self.ty(h.get(self.a).elem);
                self.text("]");
            }
            TyRef::Tuple(h) => {
                let d = h.get(self.a);
                // >= 2 always — the one-element form is a grouping and
                // never becomes a TyTuple node (the parser unfolds it)
                self.text("(");
                for (i, e) in d.elems.iter().enumerate() {
                    if i > 0 {
                        self.text(", ");
                    }
                    self.ty(*e);
                }
                self.text(")");
            }
            TyRef::Union(h) => {
                let d = h.get(self.a);
                for (i, e) in d.elems.iter().enumerate() {
                    if i > 0 {
                        self.text(" | ");
                    }
                    self.ty(*e);
                }
            }
            TyRef::Error(_) => {}
        }
        self.leave();
    }

    /// one parameter: `self` / `x: T` / `x` — params are mutable by
    /// default (no mutability spell exists on a param)
    fn param(&mut self, pr: ParamRef) {
        match pr {
            ParamRef::SelfParam(_) => {
                self.text("self");
            }
            ParamRef::Param(h) => {
                let d = h.get(self.a);
                self.text(self.doc.text(d.name.span));
                if let Some(t) = d.ty {
                    self.text(": ");
                    self.ty(t);
                }
            }
            ParamRef::Error(_) => {}
        }
    }

    /// the generic list with per-name bounds: `<K requires H, V>`
    fn gen_bounds(&mut self, gens: &[Name], bounds: &[(Name, TyRef)]) {
        if gens.is_empty() {
            return;
        }
        self.text("<");
        for (i, g) in gens.iter().enumerate() {
            if i > 0 {
                self.text(", ");
            }
            self.text(self.doc.text(g.span));
            if let Some((_, t)) = bounds.iter().find(|(b, _)| b.ident == g.ident) {
                self.sp();
                self.text("requires");
                self.sp();
                self.ty(*t);
            }
        }
        self.text(">");
    }

    fn fn_header(&mut self, f: &FnNode, with_vis: bool) {
        // the spelled head, in source order: `pub host async fn` /
        // `offer fn`.
        if with_vis {
            if let Some(v) = vis_opt(f.vis()) {
                self.text(v);
                self.sp();
            }
        }
        if let Some(l) = linkage_str(f.linkage()) {
            self.text(l);
            self.sp();
        }
        if f.is_async() {
            self.text("async ");
        }
        if f.is_offer() {
            self.text("offer ");
        }
        self.text("function ");
        self.text(self.doc.text(f.name.span));
        self.gen_bounds(&f.generics, &f.bounds);
        self.text("(");
        let spans: Vec<Span> = f.params.iter().map(|&p| p.span(self.a)).collect();
        let close = self.params_close_hi(&f.params, Some(f.name.span.hi), f.span.hi);
        self.break_list(&f.params, &spans, true, close, |p, it| p.param(*it));
        self.text(")");
        if let Some(r) = f.ret {
            self.text(" -> ");
            self.ty(r);
        }
    }

    fn method_decl(&mut self, h: Handle<MethodDeclNode>) {
        let d = h.get(self.a);
        // the bracket marker comes FIRST (marker-before-visibility)
        if let Some(mk) = d.marker() {
            self.text("[");
            self.text(self.doc.text(mk.span));
            self.text("]");
            self.sp();
        }
        if let Some(v) = d.vis().and_then(member_vis_opt) {
            self.text(v);
            self.sp();
        }
        if d.is_async() {
            self.text("async ");
        }
        self.text("function ");
        self.text(self.doc.text(d.name.span));
        self.gen_bounds(&d.generics, &d.bounds);
        self.text("(");
        let spans: Vec<Span> = d.params.iter().map(|&p| p.span(self.a)).collect();
        let close = self.params_close_hi(&d.params, Some(d.name.span.hi), d.span.hi);
        self.break_list(&d.params, &spans, true, close, |p, it| p.param(*it));
        self.text(")");
        if let Some(r) = d.ret {
            self.text(" -> ");
            self.ty(r);
        }
        match d.body {
            Some(b) => {
                self.sp();
                self.block(b);
            }
            None => {
                self.text(";");
            }
        }
    }

    /// a bare rhs (return's) — the two-mode law without the `=`
    fn rhs_value(&mut self, value: ExprRef) {
        let m = self.stamp();
        self.in_flat += 1;
        self.sp();
        self.expr(value);
        self.in_flat -= 1;
        if self.over_on_flat(m) {
            self.rollback(m);
            self.nl_band();
            self.expr(value);
            self.level -= 1;
        }
    }

    /// `= <expr>` with the two-mode law: flat try (inner breaks
    /// suppressed), rollback to `=` then the value on a continuation
    /// line whose break points are armed
    fn rhs_eq(&mut self, value: ExprRef) {
        let m = self.stamp();
        self.in_flat += 1;
        self.sp();
        self.text("=");
        self.sp();
        self.expr(value);
        self.in_flat -= 1;
        if self.over_on_flat(m) {
            self.rollback(m);
            self.sp(); // pad off `>` — a flush `>` + `=` re-lexes as `>=`
            self.text("=");
            self.nl_band();
            self.expr(value);
            self.level -= 1;
        }
    }
}

impl<'a> P<'a> {
    /// `a, b` / broken one-per-line — the use/enum/ident list (no
    /// comment drains: those lists carry no anchors; the enclosing
    /// item's end drain owns any stray run)
    fn ident_list(&mut self, names: &[String], _spans: &[Span], _at: Span) {
        let m = self.stamp();
        for (i, n) in names.iter().enumerate() {
            if i > 0 {
                self.text(", ");
            }
            self.text(n);
        }
        if self.flat() {
            return;
        }
        if self.over_on_flat(m) {
            self.rollback(m);
            self.nl_band();
            for (i, n) in names.iter().enumerate() {
                if i > 0 {
                    self.nl();
                }
                self.text(n);
                self.text(",");
            }
            self.level -= 1;
            self.nl();
        }
    }
}

// ---- statements + blocks + arms ----

impl<'a> P<'a> {
    /// one statement: BEGIN drain (+ separator blank law), the tokens,
    /// END (trailing comments ride the statement's line, then newline).
    /// In inline-flat contexts (arm/lambda bodies) the drains and the
    /// end hooks are suppressed — the enclosing arm/lambda's own end
    /// drain owns the comment queue there.
    fn stmt(&mut self, s: StmtRef) {
        let span = s.span(self.a);
        if self.flat() {
            self.stmt_tokens(s);
            return;
        }
        self.begin_el(span, Begin::Stmt);
        self.stmt_tokens(s);
        self.end_el(span);
    }

    fn stmt_tokens(&mut self, s: StmtRef) {
        match s {
            StmtRef::Let(h) => {
                let d = h.get(self.a);
                if d.is_const {
                    self.text("const");
                } else {
                    self.text("let");
                }
                match &d.destructure {
                    Some(names) => {
                        self.sp();
                        self.text("(");
                        for (i, n) in names.iter().enumerate() {
                            if i > 0 {
                                self.text(", ");
                            }
                            self.text(self.doc.text(n.span));
                        }
                        self.text(")");
                    }
                    None => {
                        self.sp();
                        self.text(self.doc.text(d.name.span));
                    }
                }
                if let Some(t) = d.ty {
                    self.text(": ");
                    self.ty(t);
                }
                self.rhs_eq(d.init);
                self.text(";");
            }
            StmtRef::If(h) => {
                let d = h.get(self.a);
                self.if_stmt(d.cond, d.then, d.els);
            }
            StmtRef::While(h) => {
                let d = h.get(self.a);
                self.text("while (");
                self.expr(d.cond);
                self.text(")");
                self.sp();
                self.block(d.body);
            }
            StmtRef::ForOf(h) => {
                let d = h.get(self.a);
                if d.is_const {
                    self.text("for (const ");
                } else {
                    self.text("for (let ");
                }
                match &d.destructure {
                    Some(names) => {
                        self.text("(");
                        for (i, n) in names.iter().enumerate() {
                            if i > 0 {
                                self.text(", ");
                            }
                            self.text(self.doc.text(n.span));
                        }
                        self.text(")");
                    }
                    None => self.text(self.doc.text(d.var.span)),
                }
                self.text(" of ");
                self.expr(d.iter);
                self.text(")");
                self.sp();
                self.block(d.body);
            }
            StmtRef::ForC(h) => {
                let d = h.get(self.a);
                self.text("for (let ");
                self.text(self.doc.text(d.var.span));
                self.text(" = ");
                self.expr(d.init);
                self.text("; ");
                self.expr(d.cond);
                self.text("; ");
                self.expr(d.update);
                self.text(")");
                self.sp();
                self.block(d.body);
            }
            StmtRef::Return(h) => {
                let d = h.get(self.a);
                self.text("return");
                if let Some(v) = d.value {
                    self.rhs_value(v);
                }
                self.text(";");
            }
            StmtRef::Break(_) => {
                self.text("break;");
            }
            StmtRef::Continue(_) => {
                self.text("continue;");
            }
            StmtRef::When(h) => {
                let d = h.get(self.a);
                self.text("when (");
                self.expr(d.scrut);
                self.text(")");
                self.sp();
                self.arms(&d.arms, d.span);
            }
            StmtRef::Expr(e) => {
                self.expr_tokens(e);
                self.text(";");
            }
            StmtRef::Error(_) => {}
        }
    }

    fn if_stmt(&mut self, cond: ExprRef, then: Handle<BlockNode>, els: Option<ElseBranch>) {
        self.text("if (");
        self.expr(cond);
        self.text(")");
        self.sp();
        self.block(then);
        if let Some(e) = els {
            self.sp();
            self.text("else ");
            match e {
                ElseBranch::If(h2) => {
                    let d = h2.get(self.a);
                    self.if_stmt(d.cond, d.then, d.els);
                }
                ElseBranch::Block(b) => {
                    self.block(b);
                }
            }
        }
    }

    /// the multiline block: ` {` statements [` ` tail] ` }` — the
    /// drains ride the per-statement begin/end hooks (the tail gets the
    /// same element hooks, minus the `;`); the close drains the runs
    /// pending between the last element and the bracket.
    fn block(&mut self, h: Handle<BlockNode>) {
        let b = h.get(self.a);
        let span = h.span(self.a);
        if !self.enter(span) {
            return;
        }
        let stmts: Vec<StmtRef> = b.stmts.to_vec();
        let tail = b.tail;
        if self.flat() {
            // the inline-flat shape (arm/lambda bodies inside flat
            // contexts); a comment inside the block forces the enclosing
            // flat attempt to roll back (a hole is single-line by law)
            if self.hole_depth == 0 && self.has_pending_before(span.hi) {
                self.nl();
            }
            self.text("{");
            for s in &stmts {
                self.sp();
                self.stmt_tokens(*s);
            }
            if let Some(t) = tail {
                self.sp();
                self.expr_tokens(t);
            }
            self.text(" }");
            self.leave();
            return;
        }
        self.text("{");
        self.passed = self.passed.max(span.lo);
        let saved_drain = self.drain_hi;
        self.drain_hi = span.hi;
        self.drain_open_brace(span.lo + 1);
        self.level += 1;
        self.nl();
        for s in &stmts {
            self.stmt(*s);
        }
        if let Some(t) = tail {
            // the block's value: printed like a statement (the comment
            // drains ride it) but without the `;`
            let tspan = t.span(self.a);
            self.begin_el(tspan, Begin::Stmt);
            self.expr_tokens(t);
            self.end_el(tspan);
        }
        self.drain_close(span.hi);
        self.drain_hi = saved_drain;
        self.level -= 1;
        self.nl();
        self.text("}");
        self.leave();
    }

    /// the arm list — ALWAYS one per line (the shape): pattern
    /// alternatives, `->`, the body (flat attempt with rollback to a
    /// broken block), trailing comma, then the line's own comments.
    /// Inside a hole the shape is the source's own flat spelling
    /// `{ p -> b, p -> b }` — the arm list's newlines would tear the
    /// hole (law 2).
    fn arms(&mut self, arms: &[Handle<WhenArmNode>], node: Span) {
        if self.hole_depth > 0 {
            self.text("{");
            self.sp();
            for (i, a) in arms.iter().enumerate() {
                if i > 0 {
                    self.text(", ");
                }
                let arm = a.get(self.a);
                for (j, p) in arm.pats.iter().enumerate() {
                    if j > 0 {
                        self.text(", ");
                    }
                    self.pat(*p);
                }
                self.sp();
                self.text("->");
                self.sp();
                self.arm_body(arm.body);
            }
            self.text(" }");
            return;
        }
        self.text("{");
        let saved_drain = self.drain_hi;
        self.drain_hi = self.content_end(node);
        self.level += 1;
        self.nl();
        for a in arms {
            let span = a.span(self.a);
            self.begin_el(span, Begin::Stmt);
            let arm = a.get(self.a);
            for (i, p) in arm.pats.iter().enumerate() {
                if i > 0 {
                    self.text(", ");
                }
                self.pat(*p);
            }
            self.sp();
            self.text("->");
            self.sp();
            self.arm_body(arm.body);
            self.text(",");
            // the drain anchors on the cursor — the body's expr() just
            // boosted `passed` to the body's last token
            self.drain_trailing_bare(self.passed);
            self.nl();
        }
        self.drain_close(self.content_end(node));
        self.drain_hi = saved_drain;
        self.level -= 1;
        self.nl();
        self.text("}");
    }

    /// the arm body: a Block tries inline-flat (`{ x(); }`, the corpus's
    /// short-arm shape) and falls back to the multiline block; anything
    /// else prints as an expression. A tail rides the flat attempt (no
    /// `;`) — a block-holding tail forces the broken shape.
    fn arm_body(&mut self, body: ExprRef) {
        let ExprRef::Block(b) = body else {
            self.expr(body);
            return;
        };
        let blk = b.get(self.a);
        let stmts: Vec<StmtRef> = blk.stmts.to_vec();
        let tail = blk.tail;
        let b_span = b.span(self.a);
        let flat_ok = self.flat_safe(&stmts)
            && tail.is_none_or(|t| self.expr_flat(t))
            && !self.has_pending_before(b_span.hi);
        if flat_ok {
            let m = self.stamp();
            self.in_flat += 1;
            self.text("{");
            for s in &stmts {
                self.sp();
                self.stmt_tokens(*s);
            }
            if let Some(t) = tail {
                self.sp();
                self.expr_tokens(t);
            }
            self.text(" }");
            self.in_flat -= 1;
            if !self.over_on_flat(m) {
                self.passed = self.passed.max(b_span.hi);
                return;
            }
            self.rollback(m);
        }
        self.block(b);
        self.passed = self.passed.max(b_span.hi);
    }

    /// inline-flat eligibility: only terminal statements whose
    /// expressions contain no block-holding constructs (when
    /// trees, nested blocks, block-bodied lambdas)
    fn flat_safe(&self, stmts: &[StmtRef]) -> bool {
        stmts.iter().all(|s| match *s {
            StmtRef::Return(h) => h.get(self.a).value.is_none_or(|v| self.expr_flat(v)),
            StmtRef::Expr(e) => self.expr_flat(e),
            StmtRef::Break(_) | StmtRef::Continue(_) => true,
            StmtRef::Let(h) => self.expr_flat(h.get(self.a).init),
            _ => false,
        })
    }

    fn expr_flat(&self, h: ExprRef) -> bool {
        !matches!(
            h,
            ExprRef::Block(_) | ExprRef::WhenExpr(_) | ExprRef::If(_) | ExprRef::Lambda(_)
        )
    }

    // ---- patterns ----

    fn pat(&mut self, p: PatRef) {
        if !self.enter(p.span(self.a)) {
            return;
        }
        match p {
            PatRef::Lit(h) => {
                self.expr(h.get(self.a).expr);
            }
            PatRef::Path(h) => {
                self.pat_path(&h.get(self.a).segs);
            }
            PatRef::Wild(_) => {
                self.text("_");
            }
            PatRef::Else(_) => {
                self.text("else");
            }
            PatRef::Error(_) => {}
        }
        self.leave();
    }

    /// a pattern path — pattern generic arguments spell `<...>`
    fn pat_path(&mut self, segs: &[PathSeg]) {
        for (i, seg) in segs.iter().enumerate() {
            if i > 0 {
                self.text("::");
            }
            self.text(self.doc.text(seg.name.span));
            if !seg.generics.is_empty() {
                self.text("<");
                for (j, g) in seg.generics.iter().enumerate() {
                    if j > 0 {
                        self.text(", ");
                    }
                    self.ty(*g);
                }
                self.text(">");
            }
        }
    }

    /// an expression/value path — value generic arguments spell turbofish
    /// `::<...>` before each segment's generics
    fn expr_path(&mut self, segs: &[PathSeg]) {
        for (i, seg) in segs.iter().enumerate() {
            if i > 0 {
                self.text("::");
            }
            self.text(self.doc.text(seg.name.span));
            if !seg.generics.is_empty() {
                self.text("::<");
                for (j, g) in seg.generics.iter().enumerate() {
                    if j > 0 {
                        self.text(", ");
                    }
                    self.ty(*g);
                }
                self.text(">");
            }
        }
    }
}

// ---- expressions ----

impl<'a> P<'a> {
    fn expr(&mut self, h: ExprRef) {
        let span = h.span(self.a);
        if !self.enter(span) {
            return;
        }
        self.begin_el(span, Begin::Expr);
        self.expr_tokens(h);
        self.passed = self.passed.max(self.content_end(span));
        self.leave();
    }

    /// one record-literal entry: `key: value`, or the written key alone
    /// when the entry spells no colon (the data shorthand `x`, and any
    /// other colon-less key — the parser records `value = key` there, so
    /// printing a `:` would invent an entry)
    fn record_entry(&mut self, fi: &FieldInit) {
        self.expr(fi.key);
        if fi.colon {
            self.text(": ");
            self.expr(fi.value);
        }
    }

    /// the child-paren law: a paren is kept IFF the child's bare
    /// spelling would not re-parse to the same node in this role. One
    /// exhaustive match, role by role, no wildcard arm — a new
    /// `ExprRef` variant fails to compile here and joins the matrix
    /// gate (`tests/paren_matrix.rs`), the lane's referee.
    fn needs_parens(&self, h: ExprRef, role: Role) -> bool {
        // a lambda's body is a full expression and an assignment takes
        // whatever operand stood left of `=` — either bare spelling
        // re-nests the node in every role BUT the statement's value
        // position, where the statement already prints it bare (the
        // `let`'s own shape): there the group drops
        if matches!(h, ExprRef::Lambda(_) | ExprRef::Assign(_))
            && !matches!(role, Role::AssignValue)
        {
            return true;
        }
        match role {
            Role::Callee => match h {
                // a call's callee is an operand: a chain names its
                // value through the postfix loop (`(self.drive)(emit)`,
                // `(xs[i])(a)`), a composite literal leaves the atom
                // frame (`(P { a: 1 })(a)`), and a prefixed, awaited or
                // operator expression re-binds (`(-a)(1)`,
                // `(b as u64)(x)`)
                ExprRef::Field(_)
                | ExprRef::Index(_)
                | ExprRef::Record(_)
                | ExprRef::Tuple(_)
                | ExprRef::ArrayLit(_)
                | ExprRef::ArrayRepeat(_)
                | ExprRef::Unary(_)
                | ExprRef::Await(_)
                | ExprRef::Binary(_)
                | ExprRef::Cast(_) => true,
                // a call or method chain, an assert (the postfix
                // family), a literal, a path, `self`, an f-string, a
                // `when`/`if`/`async` atom — the bare spelling
                // re-parses to the same call
                ExprRef::Call(_)
                | ExprRef::Method(_)
                | ExprRef::Assert(_)
                | ExprRef::Lit(_)
                | ExprRef::Path(_)
                | ExprRef::Self_(_)
                | ExprRef::FStr(_)
                | ExprRef::WhenExpr(_)
                | ExprRef::If(_)
                | ExprRef::AsyncBlock(_) => false,
                // `__builtin_typeof T` rides its atom's postfix loop
                // like the family above (`(__builtin_typeof T)(x)`
                // prints bare)
                ExprRef::Typeid(_) => false,
                // unreachable (the early return above), spelled so the
                // match stays exhaustive with no wildcard arm
                ExprRef::Lambda(_) | ExprRef::Assign(_) => true,
                ExprRef::Block(_) | ExprRef::Error(_) => false,
            },
            Role::Receiver | Role::AssignTarget => match h {
                // a composite literal leaves the atom frame
                // (`(P { a: 1 }).a = b;`), a prefixed or awaited
                // expression re-nests (`(-a).x`, `(await f()).x`), and
                // an operator expression re-nests
                // (`(h ^ b as u32).wrapping_mul(..)`)
                ExprRef::Record(_)
                | ExprRef::Tuple(_)
                | ExprRef::ArrayLit(_)
                | ExprRef::ArrayRepeat(_)
                | ExprRef::Unary(_)
                | ExprRef::Await(_)
                | ExprRef::Binary(_)
                | ExprRef::Cast(_) => true,
                // a chain re-associates left: `q.b.c` and `(q.b).c` are
                // the same tree, and so are `k[i].m()` and
                // `(k[i]).m()` — the group drops; so does a literal, a
                // path, a call, an assert (the postfix family), an
                // f-string, a `when`/`if`/`async` atom
                ExprRef::Field(_)
                | ExprRef::Index(_)
                | ExprRef::Call(_)
                | ExprRef::Method(_)
                | ExprRef::Assert(_)
                | ExprRef::Lit(_)
                | ExprRef::Path(_)
                | ExprRef::Self_(_)
                | ExprRef::FStr(_)
                | ExprRef::WhenExpr(_)
                | ExprRef::If(_)
                | ExprRef::AsyncBlock(_) => false,
                // `__builtin_typeof T` rides its atom's postfix loop
                ExprRef::Typeid(_) => false,
                // unreachable (the early return above), spelled so the
                // match stays exhaustive with no wildcard arm
                ExprRef::Lambda(_) | ExprRef::Assign(_) => true,
                ExprRef::Block(_) | ExprRef::Error(_) => false,
            },
            Role::Bin { op, side } => {
                let parent = binop_level(op);
                let child = self.reduce_level(h);
                child < parent
                    || (child == parent && side == Side::Rhs)
                    // level 6 is not associative: a level-6 left operand
                    // keeps its group (`(a < b) < c`)
                    || (child == L_CMP && parent == L_CMP)
                    // in type position `<` opens generic arguments, so a
                    // cast's bare spelling on the left of `<` feeds the
                    // type parse (`(a as i64) < b`)
                    || (child == L_CAST && side == Side::Lhs && op == BinOp::Lt)
                    // the same type-grammar rule for `__builtin_typeof`:
                    // its TYPE operand would eat `< 1` as generic
                    // arguments (`(__builtin_typeof i64) < b`)
                    || (side == Side::Lhs
                        && op == BinOp::Lt
                        && matches!(h, ExprRef::Typeid(_)))
            }
            Role::Unary | Role::AwaitOperand => self.reduce_level(h) < L_UNARY,
            // the assert's operand: an operator child re-nests the `!`
            // INSIDE itself (`a + b!`, `-a!`, `await f()!`) — the group
            // stays; a postfix-family child or an atom absorbs the `!`
            // into its own postfix loop (`f!`, `t.x!`, `xs[i]!`,
            // `f"{a}"!`) and composites that leave the atom frame
            // (record/tuple/array literals) keep theirs
            Role::AssertOperand => match h {
                ExprRef::Call(_)
                | ExprRef::Method(_)
                | ExprRef::Field(_)
                | ExprRef::Index(_)
                | ExprRef::Assert(_)
                | ExprRef::Lit(_)
                | ExprRef::Path(_)
                | ExprRef::Self_(_)
                | ExprRef::FStr(_) => false,
                ExprRef::Unary(_)
                | ExprRef::Binary(_)
                | ExprRef::Cast(_)
                | ExprRef::Await(_)
                | ExprRef::Record(_)
                | ExprRef::Tuple(_)
                | ExprRef::ArrayLit(_)
                | ExprRef::ArrayRepeat(_)
                | ExprRef::WhenExpr(_)
                | ExprRef::If(_)
                | ExprRef::AsyncBlock(_)
                // unreachable (the early return above), spelled so the
                // match stays exhaustive with no wildcard arm
                | ExprRef::Lambda(_)
                | ExprRef::Assign(_) => true,
                // `__builtin_typeof T!` — the assert rides the word's
                // own postfix loop, the bare spelling re-parses
                ExprRef::Typeid(_) => false,
                ExprRef::Block(_) | ExprRef::Error(_) => false,
            },
            Role::CastOperand => self.reduce_level(h) < L_CAST,
            // the value side takes the whole expression: no reduce
            // level anchors through it, so the bare spelling re-parses
            // whole — the statement's value position prints a lambda or
            // assignment bare (the `let`'s own shape)
            Role::AssignValue => false,
        }
    }

    /// the reduce level an operator child anchors — a non-operator
    /// child never anchors a reduce, so its bare spelling re-parses
    /// whole under every reduce-level operator
    fn reduce_level(&self, h: ExprRef) -> u8 {
        match h {
            ExprRef::Binary(bh) => binop_level(bh.get(self.a).op),
            ExprRef::Cast(_) => L_CAST,
            ExprRef::Typeid(_) => L_POSTFIX,
            ExprRef::Block(_)
            | ExprRef::Lit(_)
            | ExprRef::Path(_)
            | ExprRef::Self_(_)
            | ExprRef::Call(_)
            | ExprRef::Method(_)
            | ExprRef::Field(_)
            | ExprRef::Index(_)
            | ExprRef::Unary(_)
            | ExprRef::Lambda(_)
            | ExprRef::Assign(_)
            | ExprRef::FStr(_)
            | ExprRef::Record(_)
            | ExprRef::Tuple(_)
            | ExprRef::ArrayLit(_)
            | ExprRef::ArrayRepeat(_)
            | ExprRef::WhenExpr(_)
            | ExprRef::If(_)
            | ExprRef::Await(_)
            | ExprRef::Assert(_)
            | ExprRef::AsyncBlock(_)
            | ExprRef::Error(_) => L_POSTFIX,
        }
    }

    /// a child in a constrained position (operand, callee, receiver,
    /// index): parens where the law asks
    fn operand(&mut self, h: ExprRef, role: Role) {
        let needs = self.needs_parens(h, role);
        if needs {
            self.text("(");
        }
        self.expr(h);
        if needs {
            self.text(")");
        }
    }

    fn expr_tokens(&mut self, h: ExprRef) {
        match h {
            ExprRef::Block(b) => {
                // expression-position block — a lambda/anon body or a
                // grouped block; multiline always at statement level.
                // The tail prints without the `;` (the block's value).
                let blk = b.get(self.a);
                let b_span = b.span(self.a);
                let stmts: Vec<StmtRef> = blk.stmts.to_vec();
                let tail = blk.tail;
                if self.flat() {
                    if self.hole_depth == 0 && self.has_pending_before(b_span.hi) {
                        self.nl();
                    }
                    self.text("{");
                    for s in &stmts {
                        self.sp();
                        self.stmt_tokens(*s);
                    }
                    if let Some(t) = tail {
                        self.sp();
                        self.expr_tokens(t);
                    }
                    self.text(" }");
                    return;
                }
                self.sp();
                self.text("{");
                self.passed = self.passed.max(b_span.lo);
                let saved_drain = self.drain_hi;
                self.drain_hi = b_span.hi;
                self.drain_open_brace(b_span.lo + 1);
                self.level += 1;
                self.nl();
                for s in &stmts {
                    self.stmt(*s);
                }
                if let Some(t) = tail {
                    let span = t.span(self.a);
                    self.begin_el(span, Begin::Stmt);
                    self.expr_tokens(t);
                    self.end_el(span);
                }
                self.drain_close(b_span.hi);
                self.drain_hi = saved_drain;
                self.level -= 1;
                self.nl();
                self.text("}");
            }
            ExprRef::Lit(h) => {
                self.lit(h.get(self.a));
            }
            ExprRef::AsyncBlock(h) => {
                let d = h.get(self.a);
                // `async { .. }` — the async primitive. Inside a hole
                // the mint prints the source's own flat spelling (a
                // hole is a single-line zone); outside one the block
                // always breaks (a mint is a statement-sized thing).
                // The tail prints like a statement (the comment drains
                // ride it), minus the `;` — the whole mint prints,
                // every time.
                let blk = d.body.get(self.a);
                let stmts: Vec<StmtRef> = blk.stmts.to_vec();
                let tail = blk.tail;
                if self.hole_depth > 0 {
                    self.text("async ");
                    self.text("{");
                    for s in &stmts {
                        self.sp();
                        self.stmt_tokens(*s);
                    }
                    if let Some(t) = tail {
                        self.sp();
                        self.expr_tokens(t);
                    }
                    self.text(" }");
                    return;
                }
                let body_span = d.body.span(self.a);
                self.text("async ");
                self.text("{");
                self.passed = self.passed.max(body_span.lo);
                let saved_drain = self.drain_hi;
                self.drain_hi = body_span.hi;
                self.drain_open_brace(body_span.lo + 1);
                self.level += 1;
                self.nl();
                for s in stmts {
                    self.stmt(s);
                }
                if let Some(t) = tail {
                    let span = t.span(self.a);
                    self.begin_el(span, Begin::Stmt);
                    self.expr_tokens(t);
                    self.end_el(span);
                }
                self.drain_close(body_span.hi);
                self.drain_hi = saved_drain;
                self.level -= 1;
                self.nl();
                self.text("}");
            }
            ExprRef::Path(h) => {
                self.expr_path(&h.get(self.a).segs);
            }
            ExprRef::Self_(h) => {
                let d = h.get(self.a);
                self.text(if d.is_ty { "Self" } else { "self" });
            }
            ExprRef::Call(h) => {
                let d = h.get(self.a);
                self.operand(d.callee, Role::Callee);
                self.text("(");
                let spans: Vec<Span> = d.args.iter().map(|&e| e.span(self.a)).collect();
                let close = d.rparen.map_or(h.span(self.a).hi, |s| s.hi);
                self.break_list(&d.args, &spans, true, close, |p, e| p.expr(*e));
                self.drain_close(h.span(self.a).hi);
                self.text(")");
            }
            ExprRef::Method(h) => {
                let d = h.get(self.a);
                self.operand(d.recv, Role::Receiver);
                self.text(".");
                if let Some(m) = d.member {
                    self.text(self.doc.text(m.span));
                }
                if !d.generics.is_empty() {
                    self.text("::<");
                    for (i, g) in d.generics.iter().enumerate() {
                        if i > 0 {
                            self.text(", ");
                        }
                        self.ty(*g);
                    }
                    self.text(">");
                }
                self.text("(");
                let spans: Vec<Span> = d.args.iter().map(|&e| e.span(self.a)).collect();
                let close = d.rparen.map_or(h.span(self.a).hi, |s| s.hi);
                self.break_list(&d.args, &spans, true, close, |p, e| p.expr(*e));
                self.drain_close(h.span(self.a).hi);
                self.text(")");
            }
            ExprRef::Field(h) => {
                let d = h.get(self.a);
                self.operand(d.recv, Role::Receiver);
                self.text(".");
                self.text(self.doc.text(d.name.span));
            }
            ExprRef::Index(h) => {
                let d = h.get(self.a);
                self.operand(d.recv, Role::Receiver);
                self.text("[");
                self.expr(d.idx);
                self.drain_close(h.span(self.a).hi);
                self.text("]");
            }
            ExprRef::Unary(h) => {
                let d = h.get(self.a);
                self.text(unop_str(d.op));
                self.operand(d.expr, Role::Unary);
            }
            ExprRef::Binary(h) => {
                let d = h.get(self.a);
                let op = d.op;
                let op_text = binop_str(op);
                let lhs_span = d.lhs.span(self.a);
                let rhs_span = d.rhs.span(self.a);
                let op_span = self.token_between(lhs_span.hi, rhs_span.lo, op_text);
                // flat try with the children's own breaks suppressed
                let m = self.stamp();
                self.in_flat += 1;
                self.operand(
                    d.lhs,
                    Role::Bin {
                        op,
                        side: Side::Lhs,
                    },
                );
                if let Some(osp) = op_span {
                    let line = self.drain_inline_trailing(lhs_span.hi, osp.lo);
                    if line && self.hole_depth == 0 {
                        self.nl();
                    }
                }
                self.sp();
                self.text(op_text);
                if let Some(osp) = op_span {
                    let line = self.drain_inline_trailing(osp.hi, rhs_span.lo);
                    if line && self.hole_depth == 0 {
                        self.nl();
                    }
                }
                self.sp();
                self.operand(
                    d.rhs,
                    Role::Bin {
                        op,
                        side: Side::Rhs,
                    },
                );
                self.in_flat -= 1;
                if self.over_on_flat(m) {
                    self.rollback(m);
                    self.operand(
                        d.lhs,
                        Role::Bin {
                            op,
                            side: Side::Lhs,
                        },
                    );
                    if let Some(osp) = op_span {
                        let line = self.drain_inline_trailing(lhs_span.hi, osp.lo);
                        if line && self.hole_depth == 0 {
                            self.nl();
                        }
                    }
                    self.sp();
                    self.text(op_text);
                    if let Some(osp) = op_span {
                        self.drain_inline_trailing(osp.hi, rhs_span.lo);
                    }
                    self.nl_band();
                    self.operand(
                        d.rhs,
                        Role::Bin {
                            op,
                            side: Side::Rhs,
                        },
                    );
                    self.level -= 1;
                }
            }
            ExprRef::Assign(h) => {
                let d = h.get(self.a);
                let op_text = assign_str(d.op);
                let target_span = d.target.span(self.a);
                let value_span = d.value.span(self.a);
                let op_span = self.token_between(target_span.hi, value_span.lo, op_text);
                self.operand(d.target, Role::AssignTarget);
                let m = self.stamp();
                self.in_flat += 1;
                if let Some(osp) = op_span {
                    let line = self.drain_inline_trailing(target_span.hi, osp.lo);
                    if line && self.hole_depth == 0 {
                        self.nl();
                    }
                }
                self.sp();
                self.text(op_text);
                if let Some(osp) = op_span {
                    let line = self.drain_inline_trailing(osp.hi, value_span.lo);
                    if line && self.hole_depth == 0 {
                        self.nl();
                    }
                }
                self.sp();
                self.operand(d.value, Role::AssignValue);
                self.in_flat -= 1;
                if self.over_on_flat(m) {
                    self.rollback(m);
                    if let Some(osp) = op_span {
                        let line = self.drain_inline_trailing(target_span.hi, osp.lo);
                        if line && self.hole_depth == 0 {
                            self.nl();
                        }
                    }
                    self.sp();
                    self.text(op_text);
                    if let Some(osp) = op_span {
                        self.drain_inline_trailing(osp.hi, value_span.lo);
                    }
                    self.nl_band();
                    self.operand(d.value, Role::AssignValue);
                    self.level -= 1;
                }
            }
            ExprRef::Lambda(h) => {
                let d = h.get(self.a);
                self.lambda(&d.params, d.ret, d.body, d.span);
            }
            ExprRef::FStr(h) => {
                let d = h.get(self.a);
                // The composite prints VERBATIM: delimiters and chunk
                // text slice out of the source (hash levels, escape
                // spellings, the `{{`/`}}` doublings survive byte-exact
                // — no multiline promotion); only the hole expressions
                // reprint (live subtrees — fmt's whole job). The walk
                // is driven by the hole EXPR spans, never by brace
                // counting: a chunk's braces exist only as `{{`/`}}`
                // pairs, so the nearest `{` behind a hole expr is its
                // opener and the first `}` at/after its end is its
                // closer. `FPartAst::Lit` payloads are IGNORED here
                // (the compiler keeps the decoded chunks); `f""` has an
                // EMPTY parts vec — the delimiter slicing must not
                // depend on parts.
                let sp = d.span;
                let b = self.src.as_bytes();
                // open delimiter: `f` + n `#`s + `"` (lex_str_prefix's
                // shape)
                let mut i = sp.lo as usize;
                assert!(b[i] == b'f', "f-string span must open at its `f` prefix");
                i += 1;
                while b.get(i) == Some(&b'#') {
                    i += 1;
                }
                assert!(
                    b.get(i) == Some(&b'"'),
                    "f-string open delimiter must end at `\"` on a clean parse"
                );
                let open_end = i + 1;
                // close delimiter: scan back from span.hi over the
                // `#`s, land on the `"`
                let mut j = sp.hi as usize;
                while j > open_end && b[j - 1] == b'#' {
                    j -= 1;
                }
                j -= 1;
                assert!(
                    b[j] == b'"',
                    "f-string close delimiter must start at `\"` on a clean parse"
                );
                let close_start = j;
                self.text_lit(&self.src[sp.lo as usize..open_end]);
                let mut cursor = open_end;
                for part in &d.parts {
                    if let FPartAst::Hole(e) = part {
                        let he = e.span(self.a);
                        // the chunk gap before the hole: scan back
                        // from the expr to the hole's `{`
                        let mut k = he.lo as usize;
                        while k > cursor && b[k - 1] != b'{' {
                            k -= 1;
                        }
                        assert!(
                            k > cursor && b[k - 1] == b'{',
                            "f-string hole opener `{{` not found behind its expression"
                        );
                        self.text_lit(&self.src[cursor..k - 1]);
                        self.text("{");
                        self.hole_depth += 1;
                        self.expr(*e);
                        self.hole_depth -= 1;
                        // the hole's `}`: the first one at/after the
                        // expr's end
                        let mut m = he.hi as usize;
                        while m < close_start && b[m] != b'}' {
                            m += 1;
                        }
                        assert!(
                            b.get(m) == Some(&b'}'),
                            "f-string hole closer `}}` not found after its expression"
                        );
                        self.text("}");
                        cursor = m + 1;
                    }
                }
                // the tail chunk between the last hole (or the open
                // delimiter) and the close delimiter
                self.text_lit(&self.src[cursor..close_start]);
                self.text_lit(&self.src[close_start..sp.hi as usize]);
            }
            ExprRef::Record(h) => {
                let d = h.get(self.a);
                self.record_head(d.ty);
                self.sp();
                self.text("{");
                let m = self.stamp();
                self.in_flat += 1;
                self.sp();
                for (i, fi) in d.fields.iter().enumerate() {
                    if i > 0 {
                        self.text(", ");
                    }
                    self.record_entry(fi);
                }
                self.in_flat -= 1;
                if self.over_on_flat(m) {
                    self.rollback(m);
                    self.nl_band();
                    for fi in d.fields.iter() {
                        self.record_entry(fi);
                        self.text(",");
                        self.nl();
                    }
                    self.level -= 1;
                    self.nl();
                }
                self.sp();
                self.text("}");
            }
            ExprRef::Tuple(h) => {
                let d = h.get(self.a);
                self.text("(");
                let spans: Vec<Span> = d.elems.iter().map(|&e| e.span(self.a)).collect();
                self.break_list(&d.elems, &spans, false, h.span(self.a).hi, |p, e| {
                    p.expr(*e)
                });
                self.drain_close(h.span(self.a).hi);
                self.text(")");
            }
            ExprRef::ArrayLit(h) => {
                let d = h.get(self.a);
                self.text("[");
                let spans: Vec<Span> = d.elems.iter().map(|&e| e.span(self.a)).collect();
                self.break_list(&d.elems, &spans, true, h.span(self.a).hi, |p, e| p.expr(*e));
                self.drain_close(h.span(self.a).hi);
                self.text("]");
            }
            ExprRef::ArrayRepeat(h) => {
                let d = h.get(self.a);
                self.text("[");
                self.expr(d.value);
                self.text("; ");
                self.expr(d.count);
                self.text("]");
            }
            ExprRef::WhenExpr(h) => {
                let d = h.get(self.a);
                self.text("when (");
                self.expr(d.scrut);
                self.text(")");
                self.sp();
                self.arms(&d.arms, d.span);
            }
            ExprRef::If(h) => {
                let d = h.get(self.a);
                // the expression form prints like the statement form (one
                // spelling); `else if` links hold if STATEMENTS — the
                // same recursion if_stmt already speaks
                self.if_stmt(d.cond, d.then, d.els);
            }
            ExprRef::Await(h) => {
                let d = h.get(self.a);
                self.text("await ");
                self.operand(d.expr, Role::AwaitOperand);
            }
            ExprRef::Assert(h) => {
                let d = h.get(self.a);
                self.operand(d.expr, Role::AssertOperand);
                self.text("!");
            }
            ExprRef::Typeid(h) => {
                let d = h.get(self.a);
                self.text("__builtin_typeof");
                self.sp();
                self.ty(d.ty);
            }
            ExprRef::Cast(h) => {
                let d = h.get(self.a);
                self.operand(d.expr, Role::CastOperand);
                self.sp();
                self.text("as");
                self.sp();
                self.ty(d.ty);
            }
            ExprRef::Error(_) => {}
        }
    }

    /// the closure's one spelling: `function (params) (-> ret)? { .. }`
    fn lambda(
        &mut self,
        params: &[ParamRef],
        ret: Option<TyRef>,
        body: ExprRef,
        lambda_span: Span,
    ) {
        self.text("function ");
        self.text("(");
        let spans: Vec<Span> = params.iter().map(|&p| p.span(self.a)).collect();
        let close = self.params_close_hi(params, Some(lambda_span.lo), lambda_span.hi);
        self.break_list(params, &spans, true, close, |p, it| p.param(*it));
        self.text(")");
        if let Some(r) = ret {
            self.text(" -> ");
            self.ty(r);
        }
        self.sp();
        self.lambda_block(body);
    }

    /// a record literal's head: value generic arguments spell turbofish
    /// `::<...>` (unlike the type-position `ty` printer's `<...>`)
    fn record_head(&mut self, t: TyRef) {
        match t {
            TyRef::Path(h) => self.expr_path(&h.get(self.a).segs),
            TyRef::Self_(_) => self.text("Self"),
            other => self.ty(other),
        }
    }

    /// the closure's block body: inline-flat attempt (the corpus's
    /// `function (x: i32) -> i32 { return x + 1; }` shape), broken
    /// fallback. The tail rides the flat attempt without the `;`.
    fn lambda_block(&mut self, body: ExprRef) {
        let ExprRef::Block(b) = body else {
            self.expr(body);
            return;
        };
        let blk = b.get(self.a);
        let stmts: Vec<StmtRef> = blk.stmts.to_vec();
        let tail = blk.tail;
        let b_span = b.span(self.a);
        let flat_ok = self.flat_safe(&stmts)
            && tail.is_none_or(|t| self.expr_flat(t))
            && !self.has_pending_before(b_span.hi);
        if flat_ok {
            let m = self.stamp();
            self.in_flat += 1;
            self.text("{");
            for s in &stmts {
                self.sp();
                self.stmt_tokens(*s);
            }
            if let Some(t) = tail {
                self.sp();
                self.expr_tokens(t);
            }
            self.text(" }");
            self.in_flat -= 1;
            if !self.over_on_flat(m) {
                return;
            }
            self.rollback(m);
        }
        self.block(b);
    }

    /// a literal's source slice — the span×src join. The AST stores
    /// literal VALUES (semantics — the compiler consumes the decoded
    /// strings, the u64 values, the f64 bits), but every `LitNode`
    /// carries its exact token span, so fmt reprints the SPELLING from
    /// the source: radix, underscores, exponent shapes, escape
    /// spellings, and raw-string hash levels survive byte-exact.
    /// `true`/`false`/`nil` are words — the slice IS the word. A clean
    /// parse token-backs every literal, so an empty slice is a broken
    /// invariant and fails LOUDLY (release `text("")` would silently
    /// DROP the literal — `text` no-ops on empty).
    fn src_slice(src: &str, sp: Span) -> &str {
        let s = &src[sp.lo as usize..sp.hi as usize];
        assert!(
            !s.is_empty(),
            "literal span must be token-backed on a clean parse"
        );
        s
    }

    fn lit(&mut self, node: &LitNode) {
        let s = Self::src_slice(self.src, node.span);
        // text_lit: raw strings carry REAL newlines — the count rides
        // `lit_nl` for the flat-attempt probe
        self.text_lit(s);
    }
}
