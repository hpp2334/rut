//! Doc — THE document pipeline: text, tokens, tree, and the ONE
//! mutator. A `Doc` owns a [`Source`] (the normalized text every span
//! indexes + its line geometry), the token stream over it, and the
//! capsule [`Ast`]; every span in the tree indexes `Doc`'s own text,
//! and every text question rides [`Doc::text`] (the span×src join).
//!
//! THE LAWS THIS FILE OWNS:
//! - **one grammar engine** — cold parse and edit reparse both ride
//!   [`parser::parse_item_window`]; the cold parse is just the window
//!   that covers everything. `parse`/`parse_with_recover` are wrappers
//!   over [`Doc::parse`].
//! - **one mutator** — [`Doc::edit`] is the only way a document
//!   changes. Inside: `src.edit` → token splice (`TokenChange`
//!   onward) → the dirty reuse unit (v1 granularity: the root item) →
//!   the window reparse into fresh slots → splice under the surviving
//!   parent → the flat panel rebuilt → the tree index invalidated.
//!   Everything between is private: nothing outside `edit` maintains
//!   anything.
//! - **edit ≡ cold** — after every step, the edited document equals a
//!   cold `Doc::parse` of the same text: tokens, printed tree, spans,
//!   flat errors, the tree index. Property-tested over random edit
//!   sequences on the corpus (`tests/doc_edit_props.rs`).
//! - Every node and every name of a `Doc` is this file's — the
//!   document IS one file, and a package is the compiler's concern.
//!   No span ever lifts: every span indexes `Doc`'s own text.
//!
//! Doors are questions, not storage handouts: `text(span)` joins, the
//! line doors answer line questions, `tokens_in` is the classifier's
//! window, `name_at` the fence residue. No raw
//! `src()`/`toks()`/`line_starts()` — the pipeline's own lanes read the
//! `Source` directly, nothing above this crate touches the storage.

use crate::lexer::diag::{Diag, DIAG_MAX, DIAG_SUMMARY};
use crate::lexer::lexer::{lex_canonical_overflow, lex_normalized_overflow};
use crate::lexer::source::{Edit, Source};
use crate::lexer::span::Span;
use crate::lexer::splice::{splice_tokens, TokenChange};
use crate::lexer::token::{Tok, Token};
use crate::Interner;
use once_cell::sync::OnceCell;

use crate::bindings::{self, Binding};
use crate::parser::{graft_table, parse_item_window};
use crate::{children_of, remove_any, Ast, ErrorNode, ItemRef, ModuleNode};

/// The one depth budget's once-only verdict — lexer and parser emit
/// exactly this message once per file. The cold and edit lanes scan the
/// lex panel and surviving rows with it to keep the flat panel ≡ cold.
const DEEP_MSG: &str = "nesting too deep";

/// Exact-row identity for the panel dedup: `(file, span, message)`.
fn same_diag(a: &Diag, b: &Diag) -> bool {
    a.file == b.file && a.span.lo == b.span.lo && a.span.hi == b.span.hi && a.message == b.message
}

/// The one canonical panel: drop exact duplicate rows, keep the first
/// `nesting too deep` row even past the budget, cap at `DIAG_MAX`, and
/// append exactly one summary row when rows were dropped (or a producer
/// already marked overflow with `DIAG_SUMMARY`). `from_parse` tags each
/// row so the edit lane can split its lex and parse tiers afterwards.
fn canonical_entries(entries: Vec<(bool, Diag)>) -> (Vec<Diag>, usize) {
    let mut dropped = false;
    let mut unique: Vec<(bool, Diag)> = Vec::new();
    for (from_parse, diag) in entries {
        if diag.message == DIAG_SUMMARY {
            dropped = true;
            continue;
        }
        if unique.iter().any(|(_, d)| same_diag(d, &diag)) {
            continue;
        }
        unique.push((from_parse, diag));
    }
    if unique.len() > DIAG_MAX {
        dropped = true;
        match unique.iter().position(|(_, d)| d.message == DEEP_MSG) {
            Some(idx) if idx >= DIAG_MAX => {
                let keeper = unique[idx].clone();
                unique.truncate(DIAG_MAX - 1);
                unique.push(keeper);
            }
            _ => unique.truncate(DIAG_MAX),
        }
    }
    let lex_kept = unique.iter().take_while(|(p, _)| !*p).count();
    let mut out: Vec<Diag> = unique.into_iter().map(|(_, d)| d).collect();
    if dropped {
        out.push(Diag::new(Span::new(0, 0), DIAG_SUMMARY));
    }
    (out, lex_kept)
}

/// The document: the pipeline's owner and the only mutable artifact
/// above the lexer. Constructed by [`Doc::parse`], repaired by
/// [`Doc::edit`], read through the doors below.
pub struct Doc {
    /// the normalized text every span indexes + its line geometry
    src: Source,
    /// the token stream over `src` — the cold lex, maintained by the
    /// splice (the edit lane's storage; `tokens_in` is the read face)
    toks: Vec<Token>,
    /// the tree (the capsule store — nodes, errors, index)
    ast: Ast,
    /// how many of the module's leading items are the lex tier's
    /// pre-seeded fences (the edit lane rebuilds that prefix wholesale)
    n_lex_items: usize,
    /// where the flat error panel's PARSE tier begins (the lex tier is
    /// everything before it — rebuilt wholesale on every edit)
    parse_from: usize,
    /// the parser's own recorded rows (before the panel's combined cap),
    /// so an edit window continues the same producer budget as cold
    parse_raw: Vec<Diag>,
    /// where the parser first crossed its budget (kept across edits)
    parse_overflow_at: Option<u32>,
    /// the locals pass — lazy, per version (dropped by `edit`; the
    /// next read recomputes over the edited tree)
    bindings: OnceCell<Vec<Binding>>,
}

impl Doc {
    /// Canonicalize a diagnostic panel: exact `(file, span, message)` dedup,
    /// the first `nesting too deep` row retained, cap at `DIAG_MAX`, and
    /// one trailing summary row when rows were dropped.
    pub fn canonical_panel(diags: Vec<Diag>) -> Vec<Diag> {
        canonical_entries(diags.into_iter().map(|d| (false, d)).collect()).0
    }

    /// The cold open: one lex (`lex_canonical` — line starts ride the
    /// same byte scan), then the window-reparse engine over the full
    /// range. Lex rows with no grammar home pre-seed as root-level
    /// `ErrorNode`s (the recovery ladder's LEX tier); docs graft at
    /// allocation; the flat panel is `[lex rows…, parse rows…]`. Takes
    /// the session's name table by `&mut` (the one-way interner law:
    /// the parse interns into the session's table — the store keeps
    /// structure only).
    pub fn parse(src: String, names: &mut Interner) -> Doc {
        let (normalized, toks, lex_diags, comments, line_starts, lex_overflow) =
            lex_canonical_overflow(src, true);
        let source = Source::new(normalized, line_starts);
        let mut ast = Ast::new();
        let lex_fences: Vec<&Diag> = lex_diags
            .iter()
            .filter(|d| d.message != DIAG_SUMMARY)
            .collect();
        let n_lex_items = lex_fences.len();
        let mut pre_items = Vec::with_capacity(n_lex_items);
        for d in lex_fences {
            let h = ErrorNode {
                span: d.span,
                diags: vec![d.clone()],
            }
            .alloc_plain(&mut ast);
            pre_items.push(ItemRef::Error(h));
        }
        let grafts = graft_table(source.text(), comments);
        let deep_already = lex_diags.iter().any(|d| d.message == DEEP_MSG);
        let (items, parse_diags, overflow_at) = parse_item_window(
            &toks,
            source.line_starts(),
            &mut ast,
            names,
            grafts,
            pre_items,
            0,
            deep_already,
            0,
            false,
        );
        let parse_raw: Vec<Diag> = parse_diags
            .iter()
            .filter(|d| d.message != DIAG_SUMMARY)
            .cloned()
            .collect();
        let eof_hi = toks.last().map(|t| t.span.hi).unwrap_or(0);
        let root = ModuleNode {
            span: Span::new(0, eof_hi),
            items,
        }
        .alloc_plain(&mut ast);
        ast.set_root(root);
        let mut entries: Vec<(bool, Diag)> =
            Vec::with_capacity(lex_diags.len() + parse_diags.len() + 1);
        entries.extend(lex_diags.into_iter().map(|d| (false, d)));
        if lex_overflow {
            entries.push((false, Diag::new(Span::new(0, 0), DIAG_SUMMARY)));
        }
        entries.extend(parse_diags.into_iter().map(|d| (true, d)));
        let (all, parse_from) = canonical_entries(entries);
        ast.set_errors(all);
        Doc {
            src: source,
            toks,
            ast,
            n_lex_items,
            parse_from,
            parse_raw,
            parse_overflow_at: overflow_at,
            bindings: OnceCell::new(),
        }
    }

    /// THE mutator. One edit in, a coherent document out — the internal
    /// stages, in order:
    ///
    /// 1. `src.edit` — text + line geometry move together;
    /// 2. the token splice — a windowed relex with resync/convergence;
    ///    the dirty token range (`TokenChange`) reports onward;
    /// 3. the lex tier re-derived over the new text (v1 price: one
    ///    linear scan for the diags + the doc-graft table; the PARSE
    ///    below stays windowed);
    /// 4. the lex-fence prefix rebuilt (the module items' leading
    ///    `ErrorNode`s — yesterday's die, fresh ones pre-seed);
    /// 5. the dirty reuse unit found from `TokenChange` — v1
    ///    granularity: the ROOT ITEM containing the first dirty token;
    ///    everything before it is byte-identical text and survives
    ///    slot-stable, everything from it on is reparsed to EOF;
    /// 6. the window reparse into FRESH SLOTS of the live store — the
    ///    same engine a cold parse rides (above every lex-fence slot:
    ///    the arenas fill holes oldest-first, so the dropped subtrees'
    ///    holes are punched only AFTER the reparse — a parse-tier node
    ///    that ties with a lex fence must sort after it, as a cold
    ///    parse's does);
    /// 7. the dropped subtrees punched into holes (stale handles die
    ///    loudly on read, never read yesterday's nodes);
    /// 8. the splice under the surviving parent (the root module — its
    ///    slot repaired in place, the root handle stable) and the flat
    ///    panel rebuilt `[lex…, surviving parse…, fresh parse…]`;
    /// 9. the tree index invalidated — the next read rebuilds it (the
    ///    same deterministic walk a cold parse runs).
    ///
    /// v1 notes: survivors are CLEAN, CLOSED items — an item still
    /// open at EOF, or holding a parse row the boundary would cut, is
    /// not one, and the window reopens at it (the root-item
    /// granularity makes the span shift a no-op, and a full tree-index
    /// rebuild stands in for a patch — both are the later knobs the
    /// plan defers). Takes the session's name table by `&mut` — an
    /// edit must intern into the SAME table its document was parsed
    /// with (the world's, for an editor session).
    pub fn edit(&mut self, e: Edit, names: &mut Interner) {
        // 1. text + line geometry
        self.src.edit(&e);
        // 2. the token splice — the dirty range's start is the window's
        //    landing index in the spliced stream, always a live token
        //    (the stream never loses its Eof, so `change.start` stays
        //    in bounds even for the whitespace-at-EOF corners, which
        //    ride the append branch below)
        let change = splice_tokens(&mut self.toks, &self.src, &e);
        // 3. the lex tier + the doc-graft table, re-derived
        let (_, lex_diags, comments, _, lex_overflow) =
            lex_normalized_overflow(self.src.text(), true);
        let grafts = graft_table(self.src.text(), comments);
        // 4. the lex-fence prefix: yesterday's fences die, fresh ones
        //    pre-seed in the same order a cold parse seeds them
        let n_old_fences = self.n_lex_items;
        let old_items: Vec<ItemRef> = self.ast.root().items(&self.ast).to_vec();
        for f in &old_items[..n_old_fences] {
            remove_subtree(&mut self.ast, f.any());
        }
        let lex_fences: Vec<&Diag> = lex_diags
            .iter()
            .filter(|d| d.message != DIAG_SUMMARY)
            .collect();
        let mut fences = Vec::with_capacity(lex_fences.len());
        for d in lex_fences {
            let h = ErrorNode {
                span: d.span,
                diags: vec![d.clone()],
            }
            .alloc_plain(&mut self.ast);
            fences.push(ItemRef::Error(h));
        }
        self.n_lex_items = fences.len();
        // 5. the dirty reuse unit
        let (drop_from, window_from, bnd) = self.dirty_unit(&e, change, &old_items, n_old_fences);
        // the survivors' parse rows: everything before the boundary
        // re-rides the surviving subtrees verbatim (byte-identical
        // text ⇒ byte-identical rows); the boundary is the first
        // dropped item's start (a dropped item's rows can start before
        // the first dirty token, never before its own item). The
        // partition's clause and `dirty_unit`'s rows rule settled the
        // boundary BELOW every survivor-held row, so this filter keeps
        // every survivor's rows and drops only the dropped region's
        let survivors: Vec<Diag> = self
            .parse_rows()
            .iter()
            .filter(|d| d.span.lo < bnd)
            .cloned()
            .collect();
        let deep_already = lex_diags.iter().any(|d| d.message == DEEP_MSG)
            || survivors.iter().any(|d| d.message == DEEP_MSG);
        let raw_prefix: Vec<Diag> = self
            .parse_raw
            .iter()
            .filter(|d| d.span.lo < bnd)
            .cloned()
            .collect();
        let prefix_overflow_at = self.parse_overflow_at.filter(|&at| at < bnd);
        let diag_recorded = raw_prefix.len().min(DIAG_MAX);
        // 6. the window reparse into fresh slots — BEFORE the drop, so
        //    every fresh node lands ABOVE the lex-fence prefix (the
        //    arenas fill the oldest hole first; holes punched here
        //    would hand the reparse slots BELOW the fences and flip
        //    the same-span ties a cold parse resolves toward the parse
        //    tier — the index ≡ cold law)
        let prev_end = self.toks.get(window_from).map(|t| t.span.lo).unwrap_or(0);
        let window = &self.toks[window_from..];
        let (fresh, parse_diags, overflow_at) = parse_item_window(
            window,
            self.src.line_starts(),
            &mut self.ast,
            names,
            grafts,
            Vec::new(),
            prev_end,
            deep_already,
            diag_recorded,
            prefix_overflow_at.is_some(),
        );
        let fresh_raw: Vec<Diag> = parse_diags
            .iter()
            .filter(|d| d.message != DIAG_SUMMARY)
            .cloned()
            .collect();
        let mut parse_raw = raw_prefix;
        parse_raw.extend(fresh_raw);
        self.parse_raw = parse_raw;
        self.parse_overflow_at = prefix_overflow_at.or(overflow_at);
        // 7. the dropped subtrees die loudly
        let parsed_old = &old_items[n_old_fences..];
        for it in &parsed_old[drop_from..] {
            remove_subtree(&mut self.ast, it.any());
        }
        // 8. splice under the surviving parent + the flat panel
        let mut items = fences;
        items.extend_from_slice(&parsed_old[..drop_from]);
        items.extend(fresh);
        let eof_hi = self.toks.last().map(|t| t.span.hi).unwrap_or(0);
        self.ast.reseal_root(items, eof_hi);
        let mut entries: Vec<(bool, Diag)> =
            Vec::with_capacity(lex_diags.len() + survivors.len() + parse_diags.len() + 1);
        entries.extend(lex_diags.into_iter().map(|d| (false, d)));
        if lex_overflow {
            entries.push((false, Diag::new(Span::new(0, 0), DIAG_SUMMARY)));
        }
        entries.extend(survivors.into_iter().map(|d| (true, d)));
        entries.extend(parse_diags.into_iter().map(|d| (true, d)));
        let (all, lex_kept) = canonical_entries(entries);
        self.parse_from = lex_kept;
        self.ast.set_errors(all);
        // 9. the tree index — invalidated; the next read rebuilds
        self.ast.index_invalidate();
        // the locals pass is a per-version lazy too
        self.bindings = OnceCell::new();
    }

    // ---- text — questions, not storage ----

    /// the text `span` indexes — the verbatim join (the ONE text door;
    /// every span in the tree indexes this document's own text)
    pub fn text(&self, span: Span) -> &str {
        &self.src.text()[span.lo as usize..span.hi as usize]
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
    /// interpolation tokens ride their `FStr`). The `Eof` is the stream's
    /// `[len, len]` terminator: it rides any window that reaches the
    /// text's end.
    pub fn tokens_in(&self, span: Span) -> &[Token] {
        let first = self.toks.partition_point(|t| t.span.hi <= span.lo);
        let mut last = self.toks.partition_point(|t| t.span.lo < span.hi);
        if span.hi >= self.len() && self.toks.get(last).is_some_and(|t| t.tok == Tok::Eof) {
            last += 1;
        }
        &self.toks[first..last.max(first)]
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

    /// the locals pass — every fn-local binding, lazy per version (the
    /// first read computes; `edit` drops it). Pure tree+text facts: the
    /// rows carry the WRITTEN annotations — inference for the
    /// un-annotated bindings consults the resolver (see
    /// [`Binding::init`]), never this pass.
    pub fn bindings(&self) -> &[Binding] {
        self.bindings.get_or_init(|| bindings::compute(self))
    }

    // ---- the edit lane's privates ----

    /// The surviving PARSE-tier rows of the canonical panel (the managed
    /// lex prefix precedes them; a trailing summary row is not a row of
    /// the parse tier).
    fn parse_rows(&self) -> &[Diag] {
        let tail = &self.ast.errors()[self.parse_from..];
        match tail.last() {
            Some(d) if d.message == DIAG_SUMMARY => &tail[..tail.len() - 1],
            _ => tail,
        }
    }

    /// The dirty reuse unit from `TokenChange` — v1 granularity: the
    /// ROOT ITEM. Returns `(drop_from, window_from, bnd)`:
    ///
    /// - `drop_from` — the first parsed item to drop, in the module's
    ///   PARSED region (the lex-fence prefix excluded): the first item
    ///   that is NOT a survivor. A survivor is a clean, closed item:
    ///   it ends below the splice's window start (tokens before the
    ///   window are byte-identical text, so an item built purely from
    ///   them survives slot-stable), `Ast::is_incomplete` says no (a
    ///   construct still open at EOF is re-derived whole), and it
    ///   holds no parse row at or after the splice's window (one that
    ///   does pulls the boundary back to the earliest such holder, so
    ///   the survivors' row filter keeps all their rows and drops
    ///   none).
    ///   Every non-survivor is reparsed (to EOF — item boundaries are
    ///   not trusted past damage). The window start sits at/before the
    ///   edit's start, so old-text item spans compare against it
    ///   directly.
    /// - `window_from` — the spliced stream's index the reparse window
    ///   starts at: the dropped item's OWN first token (the first dirty
    ///   token can sit mid-item — the window must open at the item
    ///   boundary, or the fresh item would start mid-shape).
    /// - `bnd` — the old-coordinate boundary the survivors' parse rows
    ///   must precede (the dropped item's start; `u32::MAX` when the
    ///   fresh items append past the last item).
    ///
    /// The token→old-coordinate map: positions before the edit are
    /// identical in old and new text; positions at/after map back by
    /// the length delta, clamped to the edit's start (a token inside
    /// the inserted region occupies the replaced range). The map is
    /// monotone along the stream, so the partition point is exact.
    fn dirty_unit(
        &self,
        e: &Edit,
        change: TokenChange,
        items: &[ItemRef],
        n_old_fences: usize,
    ) -> (usize, usize, u32) {
        let parsed = &items[n_old_fences..];
        let delta = e.text.len() as i64 - (e.old_end - e.start) as i64;
        let old_of = |lo: u32| -> u32 {
            if lo <= e.start {
                lo
            } else {
                (lo as i64 - delta).max(e.start as i64) as u32
            }
        };
        // law 2: an item is a survivor only if it is a CLEAN, CLOSED
        // item — closed: `Ast::is_incomplete` says no (a construct
        // still open at EOF is re-derived whole); clean: it holds no
        // parse row at or after the splice's window (a row the
        // boundary would cut is never re-derived once the boundary
        // passes it — the item holding one is reparsed instead, the
        // rows rule below settling the boundary between the remaining
        // survivors the same way). A row attributes to the LAST item
        // starting at or before it; rows before the first item hold to
        // no item.
        let rows = self.parse_rows();
        let window = change.window_lo;
        let holds_cut_row = |items: &[ItemRef], i: usize| -> bool {
            let lo = items[i].span(&self.ast).lo;
            let next = items
                .get(i + 1)
                .map_or(u32::MAX, |it| it.span(&self.ast).lo);
            let from = rows.partition_point(|d| d.span.lo < window);
            rows[from..]
                .iter()
                .take_while(|d| d.span.lo < next)
                .any(|d| d.span.lo >= lo)
        };
        let survivor_flags: Vec<bool> = parsed
            .iter()
            .enumerate()
            .map(|(i, it)| {
                it.span(&self.ast).hi <= window
                    && !self.ast.is_incomplete(it.any())
                    && !holds_cut_row(parsed, i)
            })
            .collect();
        let mut drop_from = survivor_flags.partition_point(|survives| *survives);
        // The boundary must settle between two CLEAN items — recovery is
        // NOT item-local: a failed frame's sync skim and its expects read
        // tokens past the item's own span, and a clean item's recovery
        // rows land just past it (at the following fence's start). So:
        //
        // (pair) a dropped side opening with a fence backtracks one item
        // — the clean item before it peeked there, and only a window
        // opening at THAT item re-derives its rows;
        //
        // (tail) a survivor tail ending with a fence backtracks one item
        // — the fence's extent keys on the token its sync stopped at,
        // and past the boundary that token changed;
        //
        // (rows) a survivor holding a parse row at or after the
        // boundary backtracks to the earliest such holder — a row the
        // boundary passes is dropped by the survivors' filter and never
        // re-derived (the window opens past the item that produced it).
        // The partition's clause settles rows at/after the WINDOW; this
        // rule catches the ones at/after the BOUNDARY, whose producer
        // is a survivor the global attribution misses (a recovery skim
        // lands past its item, on the next item's first token).
        //
        // Backtracking is always sound: an earlier window only re-derives
        // more, and the parse state at a clean item boundary of the
        // survivor prefix is exactly cold's.
        loop {
            // (pair) the dropped side opens with a fence, or (tail) the
            // survivor tail ends with one — either way one item of
            // backtrack re-derives the recovery with the new context
            let pair = drop_from > 0
                && drop_from < parsed.len()
                && matches!(parsed[drop_from], ItemRef::Error(_));
            let tail = drop_from > 0 && matches!(parsed[drop_from - 1], ItemRef::Error(_));
            if pair || tail {
                drop_from -= 1;
                continue;
            }
            // (rows) the earliest surviving item holding a parse row at
            // or after the boundary — a row attributes to the last
            // survivor starting at or before it; rows before the first
            // survivor hold to no survivor
            if drop_from == 0 || drop_from >= parsed.len() {
                break;
            }
            let bnd = parsed[drop_from].span(&self.ast).lo;
            let holder = self
                .parse_rows()
                .iter()
                .filter(|d| d.span.lo >= bnd)
                .filter_map(|d| {
                    parsed[..drop_from]
                        .partition_point(|it| it.span(&self.ast).lo <= d.span.lo)
                        .checked_sub(1)
                })
                .min();
            match holder {
                Some(i) => drop_from = i,
                None => break,
            }
        }
        if drop_from == parsed.len() {
            // past the last item: the fresh items append; every parse
            // row survives — and every survivor answered closed AND
            // holds no row at or after the window (the partition's
            // clause), so nothing stale rides along
            return (drop_from, change.start, u32::MAX);
        }
        let d_lo = parsed[drop_from].span(&self.ast).lo;
        let window_from = self
            .toks
            .partition_point(|t| old_of(t.span.lo) < d_lo)
            // the window can never start PAST the first dirty token: a
            // token the relex created (a word born from an edit) maps
            // back to a meaningless old position, but every dirty token
            // is the reparse's input — skipping one would parse a shape
            // the cold lex never sees
            .min(change.start);
        (drop_from, window_from, d_lo)
    }
}

/// Punch every node of a subtree into holes — the dropped region's
/// loud death. An explicit worklist (no host recursion — the same
/// contract as the parser's frame machine); children are collected
/// while the parent slot is still live.
fn remove_subtree(ast: &mut Ast, root: crate::AnyHandle) {
    let mut stack = vec![root];
    while let Some(h) = stack.pop() {
        // children first onto the worklist (they read the live slots),
        // then this slot's hole
        let kids = children_of(ast, h);
        stack.extend(kids);
        remove_any(ast, h);
    }
}
