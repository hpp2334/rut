//! TreeIndex — the tree's derived geometry: a parent row per node and
//! the cursor breakpoints (the endpoint sweep over every live node's
//! span). Plain data over [`AnyHandle`]s — `Send + Sync` rides `Ast`.
//! A derived pass, not part of the artifact: the consumer that asks
//! builds it once with [`TreeIndex::build`] and stores it in its own
//! record (the LSP's per-file record); the tree itself carries no
//! index. Construction walks every child position from the root —
//! the one enumeration, riding each node's `children` door (the edge
//! law: children declared once, beside the node).

use crate::ast::handle::AnyHandle;
use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::lexer::span::Span;
use crate::Ast;

/// The tree index — the tree's derived geometry, built from the root
/// by [`TreeIndex::build`] and stored by the consumer that asked for
/// it (no cell behind the tree: the artifact holds only the parse's
/// own structure).
pub struct TreeIndex {
    /// the root's own address — the one node `parent` answers `None`
    /// for
    root: AnyHandle,
    /// parents[kind][idx] — the parent's address. The root's row stays
    /// `None`.
    parents: Vec<Vec<Option<AnyHandle>>>,
    /// The cursor query: `(at, winner)` breakpoints in strictly
    /// increasing `at` order. For any `pos`, the last breakpoint with
    /// `at <= pos` is the deepest row whose span contains `pos` over
    /// `[at, next_at)`; before the first breakpoint no span contains
    /// `pos`, and the last breakpoint's winner is `None` (no interval
    /// extends past the final `hi`). Built by one sweep over the
    /// interval endpoints, so the answer costs O(log n) via binary
    /// search, never a full scan.
    stops: Vec<(u32, Option<AnyHandle>)>,
}

/// one active interval in the sweep heap: smallest width wins, then
/// the later row in the stable `(lo, hi)` order (the reference tie
/// rule); `BinaryHeap` is a max-heap, so the comparison is reversed on
/// width and forward on the row index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Active {
    width: u32,
    row: usize,
}

impl Ord for Active {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .width
            .cmp(&self.width)
            .then_with(|| self.row.cmp(&other.row))
    }
}

impl PartialOrd for Active {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl TreeIndex {
    /// the one construction: DFS from the root over every child list.
    /// An explicit worklist (no host recursion — the same contract as
    /// the parser's frame machine).
    pub fn build(ast: &Ast) -> TreeIndex {
        let mut idx = TreeIndex {
            root: ast.root().any(),
            parents: Vec::new(),
            stops: Vec::new(),
        };
        let mut rows: Vec<(Span, AnyHandle)> = Vec::new();
        let mut stack = vec![ast.root().any()];
        while let Some(h) = stack.pop() {
            let span = ast.span_of(h);
            debug_assert!(
                span.lo <= span.hi,
                "TreeIndex row span is inverted: {}..{}",
                span.lo,
                span.hi
            );
            rows.push((span, h));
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
                idx.set_parent(c, h);
                stack.push(c);
            });
        }
        // STABLE: equal-span rows keep the construction walk's order —
        // a parent row precedes its children, and the walk is a pure
        // function of the tree SHAPE.
        rows.sort_by_key(|(s, _)| (s.lo, s.hi));
        debug_assert!(
            rows.windows(2)
                .all(|w| (w[0].0.lo, w[0].0.hi) <= (w[1].0.lo, w[1].0.hi)),
            "row order drifted from (lo, hi)"
        );
        idx.stops = build_stops(&rows);
        idx
    }

    fn set_parent(&mut self, child: AnyHandle, parent: AnyHandle) {
        let k = child.kind as usize;
        if self.parents.len() <= k {
            self.parents.resize(k + 1, Vec::new());
        }
        let row = &mut self.parents[k];
        if row.len() <= child.idx as usize {
            row.resize(child.idx as usize + 1, None);
        }
        row[child.idx as usize] = Some(parent);
    }

    /// the node's parent — `None` only for the root; every other
    /// address the tree minted carries its parent row
    pub fn parent(&self, h: AnyHandle) -> Option<AnyHandle> {
        if h == self.root {
            return None;
        }
        let AnyHandle { kind, idx } = h;
        let rows = &self.parents[kind as usize];
        debug_assert!(
            (idx as usize) < rows.len(),
            "every non-root address has its parent row ({kind:?} #{idx})"
        );
        Some(rows[idx as usize].expect("every non-root node has its parent row"))
    }

    /// the ancestor chain, the node itself first — the generic walk's
    /// spine (`node_at` → `ancestors` → `downcast`)
    pub fn ancestors(&self, h: AnyHandle) -> impl Iterator<Item = AnyHandle> + '_ {
        std::iter::successors(Some(h), |&cur| self.parent(cur))
    }

    /// the deepest node whose span contains `pos` — the smallest span
    /// with `lo <= pos < hi`, ties to the LATER stable row (an item
    /// ending at EOF beats the root module that wraps it). The answer
    /// comes from the prebuilt endpoint sweep: binary search the last
    /// breakpoint at or before `pos`. Total for every `pos: u32`.
    pub fn node_at(&self, pos: u32) -> Option<AnyHandle> {
        let at = self.stops.partition_point(|&(start, _)| start <= pos);
        at.checked_sub(1).and_then(|i| self.stops[i].1)
    }
}

/// Build the cursor breakpoints from the stable `(lo, hi)` row list.
/// Every non-empty interval is inserted at its `lo` and removed at its
/// `hi`; the winner over `[at, next_at)` is the active row with the
/// smallest width (ties to the later row). Zero-width rows contain no
/// position (`lo <= pos < hi` is impossible) and contribute no event.
fn build_stops(rows: &[(Span, AnyHandle)]) -> Vec<(u32, Option<AnyHandle>)> {
    debug_assert!(
        rows.iter().all(|(s, _)| s.lo <= s.hi),
        "intervals are lo <= hi before the sweep"
    );
    let ends = {
        let mut ends: Vec<(u32, usize)> = rows
            .iter()
            .enumerate()
            .filter_map(|(i, (s, _))| (s.lo < s.hi).then_some((s.hi, i)))
            .collect();
        ends.sort_unstable_by_key(|&(hi, _)| hi);
        ends
    };

    let mut active = vec![false; rows.len()];
    let mut heap: BinaryHeap<Active> = BinaryHeap::new();
    let mut stops = Vec::new();
    let mut next_row = 0usize;
    let mut next_end = 0usize;
    loop {
        while next_row < rows.len() && rows[next_row].0.lo == rows[next_row].0.hi {
            next_row += 1;
        }
        let next_start = rows.get(next_row).map(|(s, _)| s.lo);
        let next_hi = ends.get(next_end).map(|&(hi, _)| hi);
        let at = match (next_start, next_hi) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) => a,
            (None, Some(b)) => b,
            (None, None) => break,
        };

        // at `at`: intervals ending at `at` leave (half-open), then
        // intervals starting at `at` join.
        while let Some(&(hi, row)) = ends.get(next_end) {
            if hi != at {
                break;
            }
            debug_assert!(active[row], "ended row {row} was not active");
            active[row] = false;
            next_end += 1;
        }
        while next_row < rows.len() && rows[next_row].0.lo == at {
            let s = rows[next_row].0;
            if s.lo < s.hi {
                debug_assert!(!active[next_row], "row {next_row} inserted twice");
                active[next_row] = true;
                heap.push(Active {
                    width: s.hi - s.lo,
                    row: next_row,
                });
            }
            next_row += 1;
        }
        while heap.peek().is_some_and(|top| !active[top.row]) {
            heap.pop();
        }
        let winner = heap.peek().map(|top| {
            debug_assert!(active[top.row], "heap top must be active");
            rows[top.row].1
        });
        debug_assert!(
            stops.last().is_none_or(|&(prev, _)| prev < at),
            "breakpoint coordinates are strictly increasing"
        );
        stops.push((at, winner));
    }
    debug_assert!(
        stops.windows(2).all(|w| w[0].0 < w[1].0),
        "breakpoints are strictly ordered"
    );
    debug_assert!(
        stops.last().is_none_or(|&(_, winner)| winner.is_none()),
        "the final breakpoint has no active interval"
    );
    stops
}
