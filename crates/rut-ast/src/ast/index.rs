//! TreeIndex — the tree's derived geometry: a parent row per node and
//! the cursor rows (every live node, sorted by span). Plain data over
//! [`AnyHandle`]s — `Send + Sync` rides `Ast`. Cold parses leave the
//! index LAZY (`Ast`'s `OnceCell`); the edit lane invalidates it and
//! the next read rebuilds — the same deterministic walk, so the index
//! content is ≡ a cold parse's (pinned in `tests/index_laws.rs`). Construction
//! walks every child position from the root — the one enumeration,
//! driven by the slot enums.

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
use crate::lexer::span::Span;
use crate::Ast;

/// The tree index — the tree's derived geometry, built from the root
/// by [`TreeIndex::build`]. Crate-internal: `ast` is sealed and `index`
/// is `pub(crate)`, so no consumer path to this type exists.
pub(crate) struct TreeIndex {
    /// parents[kind][idx] — the parent's address. The root's row stays
    /// `None`, so do dead holes.
    parents: Vec<Vec<Option<AnyHandle>>>,
    /// every live node, sorted by (lo, hi) — the cursor's deepest-match
    /// search scans the `lo <= pos` window. The sort is STABLE, so
    /// equal-span rows keep the construction walk's order: a parent row
    /// always precedes its children, and the walk is a pure function of
    /// the tree SHAPE — never of the arena's slot layout (an edited
    /// tree recycles slots a cold parse doesn't, and a tie keyed on
    /// `idx` would answer differently for identical shapes).
    rows: Vec<(Span, AnyHandle)>,
}

impl TreeIndex {
    /// the one construction: DFS from the root over every child list.
    /// An explicit worklist (no host recursion — the same contract as
    /// the parser's frame machine).
    pub(crate) fn build(ast: &Ast) -> TreeIndex {
        let mut idx = TreeIndex {
            parents: Vec::new(),
            rows: Vec::new(),
        };
        let mut stack = vec![ast.root().any()];
        while let Some(h) = stack.pop() {
            idx.rows.push((ast.span_of(h), h));
            for child in children_of(ast, h) {
                idx.set_parent(child, h);
                stack.push(child);
            }
        }
        idx.rows.sort_by_key(|(s, _)| (s.lo, s.hi));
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

    /// the node's parent — `None` at the root and for stale addresses
    pub(crate) fn parent(&self, h: AnyHandle) -> Option<AnyHandle> {
        *self.parents.get(h.kind as usize)?.get(h.idx as usize)?
    }

    /// the deepest node whose span contains `pos` — the smallest span
    /// with `lo <= pos < hi`. The rows are sorted by `lo`, so the scan
    /// stops at the first row past the window; equal-size spans (an
    /// item ending at EOF ties with the root module) break on the
    /// sorted row order — the LATER row wins, so the item beats the
    /// root that wraps it. Ties keep the construction walk's order
    /// (a pure function of the tree shape), never the arena layout.
    pub(crate) fn node_at(&self, pos: u32) -> Option<AnyHandle> {
        let mut best: Option<(Span, AnyHandle)> = None;
        for &(s, h) in &self.rows {
            if s.lo > pos {
                break;
            }
            if pos < s.hi && best.is_none_or(|(bs, _)| s.hi - s.lo <= bs.hi - bs.lo) {
                best = Some((s, h));
            }
        }
        best.map(|(_, h)| h)
    }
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
