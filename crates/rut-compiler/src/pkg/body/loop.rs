//! Loops and their analysis: `for..of` lowering with its destructure check, and the break-binding scan behind `while`'s fall-through verdict.

use super::slice::{SliceInfo, SliceSource};
use super::*;
use crate::pkg::state::TypeComposing;

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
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
    pub(super) fn while_never_falls_through(&self, cond: ExprRef, body: Handle<BlockNode>) -> bool {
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
    fn binds_break_stmt(&self, s: StmtRef, depth: u32) -> bool {
        match s {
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
                    return true;
                }
                match n.els {
                    Some(ElseBranch::If(ih)) => self.binds_break_stmt(StmtRef::If(ih), depth),
                    Some(ElseBranch::Block(b)) => {
                        self.binds_break_in_expr(ExprRef::Block(b), depth)
                    }
                    None => false,
                }
            }
            StmtRef::When(h) => h
                .get(self.ast())
                .arms
                .iter()
                .any(|a| self.binds_break_in_arm(*a, depth)),
            StmtRef::Let(h) => self.binds_break_in_expr(h.get(self.ast()).init, depth),
            StmtRef::Expr(e) => self.binds_break_in_expr(e, depth),
            _ => false,
        }
    }

    /// The subtree walk over arm bodies and expressions: only
    /// statement-bearing shapes can carry a `break` — block
    /// expressions, `when` arms, and the if ATOM's branch blocks; a
    /// lambda or `async {}` body is its own fn frame and stops the walk.
    /// (v2: the block arms route through the statement walk — a block
    /// IS a statement bearer here, exactly the v1 `Kind` walk's shape.)
    fn binds_break_in_expr(&self, node: ExprRef, depth: u32) -> bool {
        match node {
            ExprRef::Block(bh) => {
                let n = bh.get(self.ast());
                n.stmts.iter().any(|s| self.binds_break_stmt(*s, depth))
                    || n.tail.is_some_and(|t| self.binds_break_in_expr(t, depth))
            }
            ExprRef::WhenExpr(h) => h
                .get(self.ast())
                .arms
                .iter()
                .any(|a| self.binds_break_in_arm(*a, depth)),
            // the if ATOM: the branch blocks are statement bearers (the
            // condition cannot be — expressions carry no `break` outside
            // blocks). `else if` links are if STATEMENTS — the statement
            // walk resumes through them
            ExprRef::If(h) => {
                let n = h.get(self.ast());
                if self.binds_break_in_expr(ExprRef::Block(n.then), depth) {
                    return true;
                }
                match n.els {
                    Some(ElseBranch::If(ih)) => self.binds_break_stmt(StmtRef::If(ih), depth),
                    Some(ElseBranch::Block(b)) => {
                        self.binds_break_in_expr(ExprRef::Block(b), depth)
                    }
                    None => false,
                }
            }
            _ => false,
        }
    }

    fn binds_break_in_arm(&self, arm: Handle<WhenArmNode>, depth: u32) -> bool {
        self.binds_break_in_expr(arm.get(self.ast()).body, depth)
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
        let TyKind::Struct { fields } = self.types.table().kind(elem).clone() else {
            self.build.err(
                sp,
                format!(
                    "for-of destructuring needs a tuple element — got `{}`",
                    self.types.name(elem)
                ),
            );
            return Err(());
        };
        if fields.len() != names.len() {
            self.build.err(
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
        let WhileNode { cond, body, .. } = h.get(self.ast()).clone();
        // Loops keep the conservative rule — the condition can
        // be false on the first test, so the body's returns
        // stay inside it — EXCEPT the `while (true)` scan-loop:
        // with the condition spelled literal `true` and no
        // `break` bound to THIS loop, the body's only exits are
        // `return` and `continue`, so control can never reach
        // the loop's end label (the json reader's shape; the
        // same law rustc applies to `loop {}`). Snapshot in,
        // restore-or-terminate out.
        let saved = self.flow.terminated();
        self.flow.set_terminated(false);
        let l_head = self.new_label();
        let l_body = self.new_label();
        let l_end = self.new_label();
        self.bind(l_head);
        self.emit(Op::LoopHead, sp);
        self.compile_expr(cond, Some(TY_BOOL))?;
        let cond_reg = self.code.last_reg();
        self.br(cond_reg, l_body, l_end);
        self.bind(l_body);
        self.flow.push_loop(l_head, l_end);
        self.compile_block(body)?;
        self.flow.pop_loop();
        self.jmp(l_head);
        self.bind(l_end);
        self.flow
            .set_terminated(saved || self.while_never_falls_through(cond, body));
        Ok(())
    }

    /// The three-clause `for` loop: the loop-owned induction binding, the
    /// continue label, the update.
    pub(crate) fn compile_for_c(
        &mut self,
        h: Handle<ForCNode>,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        let ForCNode {
            var,
            init,
            cond,
            update,
            body,
            ..
        } = h.get(self.ast()).clone();
        let var_sp = var;
        // loops never terminate (see `While`)
        let saved = self.flow.terminated();
        self.flow.set_terminated(false);
        // induction var is loop-owned; bind directly
        // to the initializer's register. The header's
        // `mut` IS the binding's write law: without it, an
        // update/body assignment to the var is an error
        let t = self.compile_expr(init, None)?;
        let reg = self.code.last_reg();
        self.bind_local(self.ir_name(var_sp), reg, t, false, Vec::new(), sp);
        let l_head = self.new_label();
        let l_body = self.new_label();
        let l_end = self.new_label();
        self.bind(l_head);
        self.emit(Op::LoopHead, sp);
        self.compile_expr(cond, Some(TY_BOOL))?;
        let cond_reg = self.code.last_reg();
        self.br(cond_reg, l_body, l_end);
        self.bind(l_body);
        let l_cont = self.new_label();
        self.flow.push_loop(l_cont, l_end);
        self.compile_block(body)?;
        self.flow.pop_loop();
        self.bind(l_cont);
        self.compile_expr(update, None)?;
        self.jmp(l_head);
        self.bind(l_end);
        self.flow.set_terminated(saved);
        Ok(())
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
        let var_sp = var;
        let var = var.ident;
        let mut it = self.compile_expr(iter, None)?;
        let mut iter_reg = self.code.last_reg();
        // the law: the sequence never peels — `for (x of opt)` on a
        // `?[T]` demands the assert (`for (x of opt!)`)
        self.demand_assert(it, sp)?;
        // the quiet-audit law: a poison sequence already diagnosed at
        // its own failure — the sequence verdict on `<err>` stays
        // silent (the loop cannot lower; the loop var poisons for the
        // body, its uses read the failed-let silence)
        if self.types.is_err(it) {
            return Err(());
        }
        // a map sequence yields the entry pair `(K, V)`: ONE
        // `MapEntries` snapshot into a fresh `[(K, V)]` register, then
        // the ordinary array loop below (puts/removes in the body never
        // touch the snapshot; birth order is the table's).
        if let TyKind::Map { key, val } = *self.types.table().kind(it) {
            let elem = TypeComposing::tuple(vec![key, val]).intern(self.types, self.names);
            self.check_for_of_destructure(destructure.as_deref(), elem, sp)?;
            let entries_ty = TypeComposing::array(elem).intern(self.types, self.names);
            let entries = self.new_reg(entries_ty);
            self.emit(
                Op::MapEntries {
                    dst: entries,
                    map: iter_reg,
                    ty: elem,
                },
                sp,
            );
            it = entries_ty;
            iter_reg = entries;
        }
        // the builtin sequences (`[T]`, str, bytes) keep their fused
        // loops — `for..of` takes a sequence and nothing else (v31
        // retired the `[iterable]` designated member: a user type
        // drives its own iteration through ordinary member calls)
        let info = match self.slice_info(it) {
            Some(info) => info,
            None if self.placeholder_head(it) => SliceInfo {
                source: SliceSource::Array,
                elem: it,
            },
            None => {
                self.build.err(
                    sp,
                    format!(
                        "`for (let .. of ..)` needs a sequence — `{}` is not one",
                        self.types.name(it)
                    ),
                );
                return Err(());
            }
        };
        let elem_ty = info.elem;
        // the header's tuple pattern binds the element's fields (the
        // same `let` destructuring shape); a plain binder takes the
        // element itself (for a map, the `(K, V)` pair)
        self.check_for_of_destructure(destructure.as_deref(), elem_ty, sp)?;
        let idx = self.new_reg(TY_I32);
        self.emit(Op::ConstRaw { dst: idx, bits: 0 }, sp);
        // the sugar law: the loop var is ONE variable reassigned per
        // iteration. When a closure site captures it, the binding is
        // cell-backed: the hidden cell mints ONCE here (nil-initial,
        // the per-iteration store precedes any read), every iteration
        // stores into it, reads go through the accessor, and captures
        // pool the cell — the fused form behaves exactly like the
        // desugared one. A DESTRUCTURED header binds fresh names per
        // iteration (the `let` shape), so no shared cell applies.
        let mut var_cell: Option<TypeId> = None;
        let mut cell_reg = NOREG;
        if destructure.is_none() && self.captures.is_captured(var) {
            let cty = self
                .captures
                .mint_cell(self.types, self.ir_name(var_sp), elem_ty);
            let crec = self.new_reg(cty);
            let null = self.new_reg(elem_ty);
            self.emit(Op::ConstRaw { dst: null, bits: 0 }, sp);
            {
                let (argv_off, argc) = self.pool_args(&[null]);
                self.emit(
                    Op::MakeRecord {
                        dst: crec,
                        ty: cty,
                        argv_off,
                        argc,
                    },
                    sp,
                );
            }
            var_cell = Some(cty);
            cell_reg = crec;
        }
        // read a source's length once, before the back-edge — the
        // snapshot-iteration law: a growable `[T]`'s body pushes do not
        // extend the walk (`str`/`bytes` are immutable). An `implement Iter`
        // accessor stays inside the loop
        let hoisted_len = if info.snapshot_len() {
            Some(self.emit_slice_len(iter_reg, &info, sp)?)
        } else {
            None
        };
        let l_head = self.new_label();
        let l_body = self.new_label();
        let l_end = self.new_label();
        let l_cont = self.new_label();
        self.bind(l_head);
        self.emit(Op::LoopHead, sp);
        let len_reg = match hoisted_len {
            Some(r) => r,
            None => self.emit_slice_len(iter_reg, &info, sp)?,
        };
        let cond_reg = self.new_reg(TY_BOOL);
        self.emit(cmpop(CmpOp::Lt, PrimTy::I32, cond_reg, idx, len_reg), sp);
        self.br(cond_reg, l_body, l_end);
        self.bind(l_body);
        // var = iter[idx]; the dst register is the loop variable (one reg
        // reused every iteration, overwritten/released by the element op).
        // The shared element yields as-is: a `?T` element
        // (`[?T]` arrays) binds its handle and
        // every use auto-derefs; scalars copy their slot.
        let var_reg = self.emit_slice_get(iter_reg, idx, &info, sp)?;
        let bound = match destructure.as_deref() {
            Some(names) => {
                if self.placeholder_mentions(elem_ty) {
                    for n in names {
                        let r = self.new_reg(elem_ty);
                        self.bind_local(self.ir_name(*n), r, elem_ty, is_const, Vec::new(), sp);
                        self.env.set_union_sym(n.ident, None);
                    }
                } else {
                    let TyKind::Struct { fields } = self.types.table().kind(elem_ty).clone() else {
                        unreachable!("check_for_of_destructure admitted the tuple")
                    };
                    self.bind_tuple_fields(var_reg, &fields, names, is_const, sp);
                }
                names.len()
            }
            None => {
                match var_cell {
                    Some(cty) => {
                        // the element store: into the shared cell (the
                        // binding's register holds the cell, stable across
                        // iterations). The per-iteration element store is
                        // machinery, never gated by `const`.
                        let repr = self.types.table().repr_of(elem_ty);
                        self.emit(
                            Op::SetF {
                                obj: cell_reg,
                                field: 0,
                                val: var_reg,
                                repr,
                            },
                            sp,
                        );
                        self.fn_scope.bind_cell(
                            self.ir_name(var_sp),
                            cell_reg,
                            elem_ty,
                            is_const,
                            Vec::new(),
                            cty,
                        );
                    }
                    None => {
                        self.fn_scope.bind(
                            self.ir_name(var_sp),
                            var_reg,
                            elem_ty,
                            is_const,
                            Vec::new(),
                        );
                    }
                }
                1
            }
        };
        self.flow.push_loop(l_cont, l_end);
        self.compile_block(body)?;
        self.flow.pop_loop();
        self.fn_scope.unbind(bound);
        self.bind(l_cont);
        let one = self.new_reg(TY_I32);
        self.emit(Op::ConstRaw { dst: one, bits: 1 }, sp);
        let next = self.new_reg(TY_I32);
        self.emit(arith(ArithOp::Add, PrimTy::I32, next, idx, one), sp);
        self.emit(
            Op::Mov {
                dst: idx,
                src: next,
            },
            sp,
        );
        self.jmp(l_head);
        self.bind(l_end);
        Ok(())
    }
}
