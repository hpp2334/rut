//! TreeIndex — the tree's derived geometry: a parent row per node and
//! the cursor breakpoints (the endpoint sweep over every live node's
//! span). Plain data over [`AnyHandle`]s — `Send + Sync` rides `Ast`.
//! The index is LAZY (`Ast`'s `OnceCell`): built on first read over
//! the immutable tree. Construction walks every child position from
//! the root — the one enumeration, driven by the slot enums.

use crate::ast::expr::{
    ArrayLitNode, ArrayRepeatNode, AssertNode, AssignNode, AsyncBlockNode, AwaitNode, BinaryNode,
    BlockNode, CallNode, CastNode, ExprRef, FPartAst, FStrNode, FieldNode, IfExprNode, IndexNode,
    InterpolationExpr, LambdaNode, MethodNode, PathNode, RecordLitNode, TupleNode, TypeidNode,
    UnaryNode, WhenArmNode, WhenExprNode,
};
use crate::ast::handle::AnyHandle;
use crate::ast::item::{
    AliasNode, EnumNode, FieldDeclNode, FnNode, InterfaceNode, MethodDeclNode, ModuleConstNode,
    ModuleNode, ParamNode, PrimitiveNode, StructNode,
};
use crate::ast::pat::{PatLitNode, PatPathNode};
use crate::ast::stmt::{
    ForCNode, ForOfNode, IfNode, LetStmtNode, ReturnNode, WhenStmtNode, WhileNode,
};
use crate::ast::ty::{TyArrayNode, TyFnNode, TyOptNode, TyPathNode, TyTupleNode, TyUnionNode};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::lexer::span::Span;
use crate::Ast;

/// The tree index — the tree's derived geometry, built from the root
/// by [`TreeIndex::build`]. Crate-internal: `ast` is sealed and `index`
/// is `pub(crate)`, so no consumer path to this type exists.
pub(crate) struct TreeIndex {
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
    pub(crate) fn build(ast: &Ast) -> TreeIndex {
        let mut idx = TreeIndex {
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
            for child in children_of(ast, h) {
                idx.set_parent(child, h);
                stack.push(child);
            }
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

    /// the node's parent — `None` at the root and for out-of-range
    /// addresses
    pub(crate) fn parent(&self, h: AnyHandle) -> Option<AnyHandle> {
        *self.parents.get(h.kind as usize)?.get(h.idx as usize)?
    }

    /// the deepest node whose span contains `pos` — the smallest span
    /// with `lo <= pos < hi`, ties to the LATER stable row (an item
    /// ending at EOF beats the root module that wraps it). The answer
    /// comes from the prebuilt endpoint sweep: binary search the last
    /// breakpoint at or before `pos`. Total for every `pos: u32`.
    pub(crate) fn node_at(&self, pos: u32) -> Option<AnyHandle> {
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
    let mut ends: Vec<(u32, usize)> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, (s, _))| (s.lo < s.hi).then_some((s.hi, i)))
        .collect();
    ends.sort_unstable_by_key(|&(hi, _)| hi);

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

/// push the expression children of `e` through the one child-walk door.
fn push_expr_children(ast: &Ast, out: &mut Vec<AnyHandle>, e: ExprRef) {
    crate::bindings::expr_children(ast, e, &mut |c| out.push(c.any()));
}

/// every child address of the node at `h` — the one enumeration of the
/// tree's edges, slot enums and closed positions alike.
pub(crate) fn children_of(ast: &Ast, h: AnyHandle) -> Vec<AnyHandle> {
    let mut out = Vec::new();
    // items
    if let Some(n) = h.downcast::<ModuleNode>() {
        out.extend(n.get(ast).items.iter().map(|&i| i.any()));
    } else if let Some(n) = h.downcast::<AliasNode>() {
        out.push(n.get(ast).target.any());
    } else if let Some(n) = h.downcast::<ModuleConstNode>() {
        let d = n.get(ast);
        if let Some(t) = d.ty {
            out.push(t.any());
        }
        out.push(d.init.any());
    } else if let Some(n) = h.downcast::<EnumNode>() {
        out.extend(n.get(ast).members.iter().map(|m| m.any()));
    } else if let Some(n) = h.downcast::<StructNode>() {
        let d = n.get(ast);
        out.extend(d.requires.iter().map(|&(_, t)| t.any()));
        out.extend(d.impls.iter().map(|t| t.any()));
        out.extend(d.fields.iter().map(|f| f.any()));
        out.extend(d.methods.iter().map(|m| m.any()));
    } else if let Some(n) = h.downcast::<InterfaceNode>() {
        out.extend(n.get(ast).methods.iter().map(|m| m.any()));
    } else if let Some(n) = h.downcast::<FnNode>() {
        let d = n.get(ast);
        out.extend(d.bounds.iter().map(|&(_, t)| t.any()));
        out.extend(d.params.iter().map(|p| p.any()));
        if let Some(r) = d.ret {
            out.push(r.any());
        }
        if let Some(b) = d.body {
            out.push(b.any());
        }
    } else if let Some(n) = h.downcast::<PrimitiveNode>() {
        out.extend(n.get(ast).members.iter().map(|m| m.any()));
    }
    // members
    else if let Some(n) = h.downcast::<FieldDeclNode>() {
        let d = n.get(ast);
        out.push(d.ty.any());
        if let Some(i) = d.init {
            out.push(i.any());
        }
    } else if let Some(n) = h.downcast::<MethodDeclNode>() {
        let d = n.get(ast);
        out.extend(d.bounds.iter().map(|&(_, t)| t.any()));
        out.extend(d.params.iter().map(|p| p.any()));
        if let Some(r) = d.ret {
            out.push(r.any());
        }
        if let Some(b) = d.body {
            out.push(b.any());
        }
    } else if let Some(n) = h.downcast::<ParamNode>() {
        if let Some(t) = n.get(ast).ty {
            out.push(t.any());
        }
    }
    // statements
    else if let Some(n) = h.downcast::<LetStmtNode>() {
        let d = n.get(ast);
        if let Some(t) = d.ty {
            out.push(t.any());
        }
        out.push(d.init.any());
    } else if let Some(n) = h.downcast::<IfNode>() {
        let d = n.get(ast);
        out.push(d.cond.any());
        out.push(d.then.any());
        if let Some(e) = d.els {
            out.push(e.any());
        }
    } else if let Some(n) = h.downcast::<WhileNode>() {
        let d = n.get(ast);
        out.push(d.cond.any());
        out.push(d.body.any());
    } else if let Some(n) = h.downcast::<ForOfNode>() {
        let d = n.get(ast);
        out.push(d.iter.any());
        out.push(d.body.any());
    } else if let Some(n) = h.downcast::<ForCNode>() {
        let d = n.get(ast);
        out.push(d.init.any());
        out.push(d.cond.any());
        out.push(d.update.any());
        out.push(d.body.any());
    } else if let Some(n) = h.downcast::<ReturnNode>() {
        if let Some(v) = n.get(ast).value {
            out.push(v.any());
        }
    } else if let Some(n) = h.downcast::<WhenStmtNode>() {
        let d = n.get(ast);
        out.push(d.scrut.any());
        out.extend(d.arms.iter().map(|&a| a.any()));
    }
    // expressions — the expression child edges come from the one
    // `expr_children` enumeration; nodes with a structural wrapper
    // (`FStr` interpolations, `WhenExpr` arms, `IfExpr` else-statement
    // links) keep that wrapper plus its expression children
    else if let Some(n) = h.downcast::<BlockNode>() {
        out.extend(n.get(ast).stmts.iter().map(|s| s.any()));
        push_expr_children(ast, &mut out, ExprRef::Block(n));
    } else if let Some(n) = h.downcast::<PathNode>() {
        out.extend(
            n.get(ast)
                .segs
                .iter()
                .flat_map(|s| s.generics.iter().copied())
                .map(|t| t.any()),
        );
    } else if let Some(n) = h.downcast::<FStrNode>() {
        out.extend(n.get(ast).parts.iter().filter_map(|p| match p {
            FPartAst::Lit(_) => None,
            FPartAst::Interpolation(interp) => Some(interp.any()),
        }));
    } else if let Some(n) = h.downcast::<InterpolationExpr>() {
        out.push(n.get(ast).target.any());
    } else if let Some(n) = h.downcast::<CallNode>() {
        push_expr_children(ast, &mut out, ExprRef::Call(n));
    } else if let Some(n) = h.downcast::<MethodNode>() {
        push_expr_children(ast, &mut out, ExprRef::Method(n));
        out.extend(n.get(ast).generics.iter().map(|t| t.any()));
    } else if let Some(n) = h.downcast::<FieldNode>() {
        push_expr_children(ast, &mut out, ExprRef::Field(n));
    } else if let Some(n) = h.downcast::<IndexNode>() {
        push_expr_children(ast, &mut out, ExprRef::Index(n));
    } else if let Some(n) = h.downcast::<UnaryNode>() {
        push_expr_children(ast, &mut out, ExprRef::Unary(n));
    } else if let Some(n) = h.downcast::<BinaryNode>() {
        push_expr_children(ast, &mut out, ExprRef::Binary(n));
    } else if let Some(n) = h.downcast::<AssignNode>() {
        push_expr_children(ast, &mut out, ExprRef::Assign(n));
    } else if let Some(n) = h.downcast::<LambdaNode>() {
        let d = n.get(ast);
        out.extend(d.params.iter().map(|p| p.any()));
        if let Some(r) = d.ret {
            out.push(r.any());
        }
        push_expr_children(ast, &mut out, ExprRef::Lambda(n));
    } else if let Some(n) = h.downcast::<RecordLitNode>() {
        // the head type then every entry through the one child walk:
        // an explicit key expression is a real child before its value
        out.push(n.get(ast).ty.any());
        push_expr_children(ast, &mut out, ExprRef::Record(n));
    } else if let Some(n) = h.downcast::<TupleNode>() {
        push_expr_children(ast, &mut out, ExprRef::Tuple(n));
    } else if let Some(n) = h.downcast::<ArrayLitNode>() {
        push_expr_children(ast, &mut out, ExprRef::ArrayLit(n));
    } else if let Some(n) = h.downcast::<ArrayRepeatNode>() {
        push_expr_children(ast, &mut out, ExprRef::ArrayRepeat(n));
    } else if let Some(n) = h.downcast::<WhenExprNode>() {
        let d = n.get(ast);
        out.push(d.scrut.any());
        out.extend(d.arms.iter().map(|&a| a.any()));
    } else if let Some(n) = h.downcast::<IfExprNode>() {
        let d = n.get(ast);
        out.push(d.cond.any());
        out.push(d.then.any());
        if let Some(e) = d.els {
            out.push(e.any());
        }
    } else if let Some(n) = h.downcast::<AwaitNode>() {
        push_expr_children(ast, &mut out, ExprRef::Await(n));
    } else if let Some(n) = h.downcast::<AssertNode>() {
        push_expr_children(ast, &mut out, ExprRef::Assert(n));
    } else if let Some(n) = h.downcast::<AsyncBlockNode>() {
        push_expr_children(ast, &mut out, ExprRef::AsyncBlock(n));
    } else if let Some(n) = h.downcast::<TypeidNode>() {
        out.push(n.get(ast).ty.any());
    } else if let Some(n) = h.downcast::<CastNode>() {
        out.push(n.get(ast).ty.any());
        push_expr_children(ast, &mut out, ExprRef::Cast(n));
    }
    // types
    else if let Some(n) = h.downcast::<TyPathNode>() {
        out.extend(
            n.get(ast)
                .segs
                .iter()
                .flat_map(|s| s.generics.iter().copied())
                .map(|t| t.any()),
        );
    } else if let Some(n) = h.downcast::<TyFnNode>() {
        let d = n.get(ast);
        out.extend(d.params.iter().map(|t| t.any()));
        if let Some(r) = d.ret {
            out.push(r.any());
        }
    } else if let Some(n) = h.downcast::<TyOptNode>() {
        out.push(n.get(ast).inner.any());
    } else if let Some(n) = h.downcast::<TyArrayNode>() {
        out.push(n.get(ast).elem.any());
    } else if let Some(n) = h.downcast::<TyTupleNode>() {
        out.extend(n.get(ast).elems.iter().map(|t| t.any()));
    } else if let Some(n) = h.downcast::<TyUnionNode>() {
        out.extend(n.get(ast).elems.iter().map(|t| t.any()));
    }
    // patterns
    else if let Some(n) = h.downcast::<PatLitNode>() {
        out.push(n.get(ast).expr.any());
    } else if let Some(n) = h.downcast::<PatPathNode>() {
        out.extend(
            n.get(ast)
                .segs
                .iter()
                .flat_map(|s| s.generics.iter().copied())
                .map(|t| t.any()),
        );
    }
    // arms + recovery (WhenArmNode: pats, body — ErrorNode: none)
    else if let Some(n) = h.downcast::<WhenArmNode>() {
        let d = n.get(ast);
        out.extend(d.pats.iter().map(|p| p.any()));
        out.push(d.body.any());
    }
    out
}
