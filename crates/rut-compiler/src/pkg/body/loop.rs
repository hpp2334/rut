//! Loops and their analysis: `for..of` lowering with its destructure check, and the break-binding scan behind `while`'s fall-through verdict.

use super::*;
use crate::pkg::state::TypeComposing;

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// `while (true)` with no `break` bound to THIS loop never falls
    /// through: every exit from the body region is a `return` (leaves
    /// the function) or a `continue` (re-enters the head), so the loop's end
    /// label is unreachable — the scan-loop shape the json reader and
    /// much of the corpus is written in. Any other loop keeps the
    /// conservative verdict: a spelled condition can be false on the
    /// first test, a bound `break` can jump past the end. Lambda and
    /// `async {}` bodies are their own fn frames — nothing inside binds
    /// to this loop (their `break`s diagnose there, their `return`s
    /// answer their own fn) — so the walk stops at their edges.
    pub(super) fn while_never_falls_through(
        &mut self,
        cond: ExprRef,
        body: Handle<BlockNode>,
    ) -> bool {
        let cond_is_true = match cond {
            ExprRef::Lit(lh) => matches!(lh.get(self.ast()).lit, Lit::Bool(true)),
            _ => false,
        };
        if !cond_is_true {
            return false;
        }
        !self.binds_break_in_expr(ExprRef::Block(body), 0)
    }

    /// Does any `break` at relative loop `depth` appear under this
    /// statement subtree? A nested loop deepens the count — a `break`
    /// one level down belongs to the nested loop, never to the loop
    /// being asked about.
    fn binds_break_stmt(&mut self, s: StmtRef, depth: u32) -> bool {
        if matches!(s, StmtRef::Expr(_)) {
            if let StmtRef::Expr(e) = s {
                return self.binds_break_in_expr(e, depth);
            }
        }
        if !self.descend() {
            self.ascend();
            return false;
        }
        let out = match s {
            StmtRef::Break(_) => depth == 0,
            // loops deepen: their breaks bind to them
            StmtRef::While(h) => {
                self.binds_break_in_expr(ExprRef::Block(h.get(self.ast()).body), depth + 1)
            }
            StmtRef::ForOf(h) => {
                self.binds_break_in_expr(ExprRef::Block(h.get(self.ast()).body), depth + 1)
            }
            StmtRef::ForC(h) => {
                self.binds_break_in_expr(ExprRef::Block(h.get(self.ast()).body), depth + 1)
            }
            StmtRef::If(h) => {
                let n = h.get(self.ast());
                if self.binds_break_in_expr(ExprRef::Block(n.then), depth) {
                    true
                } else {
                    match n.els {
                        Some(ElseBranch::If(ih)) => self.binds_break_stmt(StmtRef::If(ih), depth),
                        Some(ElseBranch::Block(b)) => {
                            self.binds_break_in_expr(ExprRef::Block(b), depth)
                        }
                        None => false,
                    }
                }
            }
            StmtRef::When(h) => {
                let arms = h.get(self.ast()).arms.clone();
                arms.iter().any(|a| self.binds_break_in_arm(*a, depth))
            }
            StmtRef::Let(h) => self.binds_break_in_expr(h.get(self.ast()).init, depth),
            StmtRef::Expr(e) => self.binds_break_in_expr(e, depth),
            _ => false,
        };
        self.ascend();
        out
    }

    /// The subtree walk over arm bodies and expressions: only
    /// statement-bearing shapes can carry a `break` — block
    /// expressions, `when` arms, and the if ATOM's branch blocks; a
    /// lambda or `async {}` body is its own fn frame and stops the walk.
    /// (v2: the block arms route through the statement walk — a block
    /// IS a statement bearer here, exactly the v1 `Kind` walk's shape.)
    fn binds_break_in_expr(&mut self, node: ExprRef, depth: u32) -> bool {
        // Only the statement-bearing expression shapes recurse and
        // count an AST parent; every other expression is a leaf for
        // this scan.
        if !matches!(
            node,
            ExprRef::Block(_) | ExprRef::WhenExpr(_) | ExprRef::If(_)
        ) {
            return false;
        }
        if !self.descend() {
            self.ascend();
            return false;
        }
        let out = match node {
            ExprRef::Block(bh) => {
                let (stmts, tail) = {
                    let n = bh.get(self.ast());
                    (n.stmts.clone(), n.tail)
                };
                stmts.iter().any(|s| self.binds_break_stmt(*s, depth))
                    || tail.is_some_and(|t| self.binds_break_in_expr(t, depth))
            }
            ExprRef::WhenExpr(h) => {
                let arms = h.get(self.ast()).arms.clone();
                arms.iter().any(|a| self.binds_break_in_arm(*a, depth))
            }
            // the if ATOM: the branch blocks are statement bearers (the
            // condition cannot be — expressions carry no `break` outside
            // blocks). `else if` links are if STATEMENTS — the statement
            // walk resumes through them
            ExprRef::If(h) => {
                let n = h.get(self.ast());
                if self.binds_break_in_expr(ExprRef::Block(n.then), depth) {
                    true
                } else {
                    match n.els {
                        Some(ElseBranch::If(ih)) => self.binds_break_stmt(StmtRef::If(ih), depth),
                        Some(ElseBranch::Block(b)) => {
                            self.binds_break_in_expr(ExprRef::Block(b), depth)
                        }
                        None => false,
                    }
                }
            }
            _ => false,
        };
        self.ascend();
        out
    }

    fn binds_break_in_arm(&mut self, arm: Handle<WhenArmNode>, depth: u32) -> bool {
        if !self.descend() {
            self.ascend();
            return false;
        }
        let out = self.binds_break_in_expr(arm.get(self.ast()).body, depth);
        self.ascend();
        out
    }

    /// The for-of header's destructure pattern: the element must be a
    /// record (tuple) and the name count must match its fields. The
    /// binding itself is [`FnCompiler::bind_tuple_fields`], shared with
    /// the `let` destructure lane.
    fn check_for_of_destructure(
        &mut self,
        destructure: Option<&[rut_ast::Name]>,
        elem: TypeId,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        let Some(names) = destructure else {
            return Ok(());
        };
        // the check's placeholder world: destructuring a `#<param>`
        // element defers to the instantiating compile
        if self.placeholder_mentions(elem) {
            return Ok(());
        }
        let TyKind::Struct { fields } = self.compile.types.table().kind(elem).clone() else {
            self.compile.build.err(
                sp,
                format!(
                    "for-of destructuring needs a tuple element — got `{}`",
                    self.ty_name(elem)
                ),
            );
            return Err(());
        };
        if fields.len() != names.len() {
            self.compile.build.err(
                sp,
                format!(
                    "the pattern binds {} names but the element tuple has {} fields",
                    names.len(),
                    fields.len()
                ),
            );
            return Err(());
        }
        Ok(())
    }

    /// The `while` loop: the head test, the body block, the scan-loop fall-through law.
    pub(crate) fn compile_while(
        &mut self,
        h: Handle<WhileNode>,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        if !self.descend() {
            self.ascend();
            return Err(());
        }
        let r = (|| -> TcResult<()> {
            let m = self.recorder.mark();
            let (cond_ast, body_ast) = {
                let n = h.get(self.ast());
                (n.cond, n.body)
            };
            let never_falls = self.while_never_falls_through(cond_ast, body_ast);
            if let Err(e) = self.with_scope(|this| this.compile_while_inner(h, sp)) {
                self.recorder.abort(m);
                return Err(e);
            }
            let ch = self.recorder.peek_children(m);
            let kind = crate::typed::Kind::While {
                cond: ch[0],
                body: ch[1],
                never_falls,
            };
            let key = self.compile.types.key_of(TY_NIL);
            self.recorder.node(kind, key, m, sp);
            Ok(())
        })();
        self.ascend();
        r
    }

    fn compile_while_inner(&mut self, h: Handle<WhileNode>, _sp: ModuleFileSpan) -> TcResult<()> {
        let WhileNode { cond, body, .. } = h.get(self.ast()).clone();
        let saved = self.recorder.terminated();
        self.recorder.set_terminated(false);
        let cond_sp = self.at_any(cond.any());
        self.compile_condition(cond, cond_sp)?;
        self.recorder.push_loop();
        let body_res = self.compile_block(body);
        self.recorder.pop_loop();
        body_res?;
        let never_falls = self.while_never_falls_through(cond, body);
        self.recorder.set_terminated(saved || never_falls);
        Ok(())
    }

    /// The three-clause `for` loop: the loop-owned induction binding, the
    /// continue scope, the update.
    pub(crate) fn compile_for_c(
        &mut self,
        h: Handle<ForCNode>,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        let m = self.recorder.mark();
        let binding = match self.with_scope(|this| this.compile_for_c_inner(h, sp)) {
            Ok(b) => b,
            Err(e) => {
                self.recorder.abort(m);
                return Err(e);
            }
        };
        let ch = self.recorder.peek_children(m);
        let kind = crate::typed::Kind::ForC {
            init: ch[0],
            cond: ch[1],
            update: ch[3],
            body: ch[2],
            binding,
        };
        let key = self.compile.types.key_of(TY_NIL);
        self.recorder.node(kind, key, m, sp);
        Ok(())
    }

    fn compile_for_c_inner(
        &mut self,
        h: Handle<ForCNode>,
        sp: ModuleFileSpan,
    ) -> TcResult<(crate::keyed::BindingId, crate::keyed::TypeKey)> {
        let ForCNode {
            var,
            init,
            cond,
            update,
            body,
            ..
        } = h.get(self.ast()).clone();
        let saved = self.recorder.terminated();
        self.recorder.set_terminated(false);
        let t = self.compile_expr(init, None)?;
        let binding = self.bind_local(self.ir_name(var), t, false, Vec::new());
        let binding = (binding, self.compile.types.key_of(t));
        let cond_sp = self.at_any(cond.any());
        self.compile_condition(cond, cond_sp)?;
        self.recorder.push_loop();
        let body_res = self.compile_block(body);
        self.recorder.pop_loop();
        body_res?;
        self.compile_expr(update, None)?;
        let _ = sp;
        self.recorder.set_terminated(saved);
        Ok(binding)
    }

    pub(crate) fn compile_for_of(
        &mut self,
        var: rut_ast::Name,
        is_const: bool,
        destructure: Option<Vec<rut_ast::Name>>,
        iter: ExprRef,
        body: Handle<BlockNode>,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        let m = self.recorder.mark();
        if let Err(e) = self.with_scope(|this| {
            this.compile_for_of_inner(var, is_const, destructure, iter, body, sp)
        }) {
            self.recorder.abort(m);
            return Err(e);
        }
        let ch = self.recorder.peek_children(m);
        let (loop_bindings, destructure, map) =
            self.recorder
                .take_for_bindings()
                .unwrap_or((Vec::new(), false, false));
        let kind = crate::typed::Kind::ForOf {
            iter: ch[0],
            body: ch[1],
            loop_bindings,
            destructure,
            map,
        };
        let key = self.compile.types.key_of(TY_NIL);
        self.recorder.node(kind, key, m, sp);
        Ok(())
    }

    fn compile_for_of_inner(
        &mut self,
        var: rut_ast::Name,
        is_const: bool,
        destructure: Option<Vec<rut_ast::Name>>,
        iter: ExprRef,
        body: Handle<BlockNode>,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        let var_sp = var;
        let _var = var.ident;
        let mut it = self.compile_expr(iter, None)?;
        let map_entry = matches!(self.compile.types.table().kind(it), TyKind::Map { .. });
        self.demand_assert(it, sp)?;
        if self.compile.types.is_err(it) {
            return Err(());
        }
        if let TyKind::Map { key, val } = *self.compile.types.table().kind(it) {
            let elem = TypeComposing::tuple(vec![key, val])
                .intern(&mut self.compile.types, &mut self.compile.names);
            self.check_for_of_destructure(destructure.as_deref(), elem, sp)?;
            let entries_ty =
                TypeComposing::array(elem).intern(&mut self.compile.types, &mut self.compile.names);
            it = entries_ty;
        }
        if self.placeholder_head(it) {
            self.compile.build.err(
                sp,
                format!(
                    "`{}` has a bare type parameter for its element type — a template cannot index or iterate it",
                    self.ty_name(it)
                ),
            );
            return Err(());
        }
        let info = match self.slice_info(it) {
            Some(info) => info,
            None => {
                self.compile.build.err(
                    sp,
                    format!(
                        "`for (let .. of ..)` needs a sequence — `{}` is not one",
                        self.ty_name(it)
                    ),
                );
                return Err(());
            }
        };
        let elem_ty = info.elem;
        self.check_for_of_destructure(destructure.as_deref(), elem_ty, sp)?;
        let elem_key = self.compile.types.key_of(elem_ty);
        let loop_bindings: Vec<(crate::keyed::BindingId, crate::keyed::TypeKey)> = match destructure
            .as_deref()
        {
            Some(names) => {
                if self.placeholder_mentions(elem_ty) {
                    let mut rows = Vec::with_capacity(names.len());
                    for n in names {
                        let b = self.bind_local(self.ir_name(*n), elem_ty, is_const, Vec::new());
                        self.env.set_union_sym(n.ident, None);
                        rows.push((b, elem_key.clone()));
                    }
                    rows
                } else {
                    let TyKind::Struct { fields } =
                        self.compile.types.table().kind(elem_ty).clone()
                    else {
                        unreachable!("check_for_of_destructure admitted the tuple")
                    };
                    self.bind_tuple_fields(&fields, names, is_const)
                        .into_iter()
                        .map(|(b, t)| (b, self.compile.types.key_of(t)))
                        .collect()
                }
            }
            None => {
                let b = self.bind_local(self.ir_name(var_sp), elem_ty, is_const, Vec::new());
                vec![(b, elem_key)]
            }
        };
        self.recorder
            .note_for_bindings(loop_bindings, destructure.is_some(), map_entry);
        self.recorder.push_loop();
        let body_res = self.compile_block(body);
        self.recorder.pop_loop();
        body_res?;
        Ok(())
    }
}
