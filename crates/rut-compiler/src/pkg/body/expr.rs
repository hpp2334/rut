//! The expression dispatch: `compile_expr` and its inner
//! match — the value-in-`last_reg` convention, the nullable
//! coercion at value positions, and the copy-by-value
//! boundary.

use super::*;
use crate::pkg::state::TypeComposing;
use crate::pkg::state::{numeric_prim, TcResult};
use rut_ir::program::ConstVal;
use rut_ir::sym;

impl<'a, 'b> FnCompiler<'a, 'b> {
    // ---- expressions ----

    /// Compile an expression; the value lands in a fresh register (the
    /// last register). `expected` flows down for bidirectional literal
    /// inference.
    pub(crate) fn compile_expr(
        &mut self,
        node: ExprRef,
        expected: Option<TypeId>,
    ) -> TcResult<TypeId> {
        if !self.descend() {
            self.ascend();
            return Err(());
        }
        let mut r = self.compile_expr_inner(node, expected);
        self.ascend();
        // nullable coercion at value positions — ONE direction only:
        // a `T` where `?T` is expected boxes into a fresh one-slot
        // cell (the old `&v`), TRANSITIVELY for `??T` slots. The
        // mirror arm is GONE — the explicit-deref law flipped: a `?T`
        // where `T` is expected is the demand diagnostic (one site,
        // `demand_assert`), the assert `e!` the one spelling.
        // Arguments, returns, lets, assignments all flow through here.
        // Positions without an expected type (receivers, `==` operands,
        // `let w = p`) keep the nullable: identity, aliasing and the
        // asserted forms are the author's to spell.
        if let Ok(mut t) = r {
            if let Some(e) = expected {
                if e != t {
                    let sp = self.at_any(node.any());
                    while t != e {
                        let step = match (
                            self.types.table().kind(t).clone(),
                            self.types.table().kind(e).clone(),
                        ) {
                            (TyKind::Opt { elem }, _) if elem == e => {
                                // the law: the implicit peel is dead —
                                // the payload the position expects is
                                // the author's assert to spell (`v!`)
                                self.demand_assert(t, sp)?;
                                None
                            }
                            (_, TyKind::Opt { elem }) if elem == t => {
                                let src = self.code.last_reg();
                                let dst = self.new_reg(e);
                                self.emit(Op::MakeOpt { dst, src, ty: e }, sp);
                                Some(e)
                            }
                            _ => None,
                        };
                        match step {
                            Some(nt) => t = nt,
                            None => break,
                        }
                    }
                    r = Ok(t);
                }
            }
        }
        // copy-by-value boundary: every VALUE-typed
        // expression result is a fresh cell the consumer owns — records and
        // arrays deep-copy here, once, at the expression boundary. Receivers
        // and assignment-target chains bypass this wrapper and alias.
        r
    }

    pub(crate) fn compile_expr_inner(
        &mut self,
        node: ExprRef,
        expected: Option<TypeId>,
    ) -> TcResult<TypeId> {
        let sp = self.at_any(node.any());
        self.flow.set_span(sp);
        match node {
            ExprRef::Lit(lh) => {
                let (ty, reg) = self.load_lit(lh.get(self.ast()).lit.clone(), expected, sp)?;
                let _ = reg;
                Ok(ty)
            }
            ExprRef::Path(ph) => {
                self.compile_path(node, ph.get(self.ast()).segs.clone(), expected, sp)
            }
            ExprRef::Self_(sh) => {
                // the receiver reads through the same single-name lane a
                // `self` path did (the synthesized binding; `Self` in
                // value position keeps its old unknown-name diagnostic)
                let is_ty = sh.get(self.ast()).is_ty;
                let seg = PathSeg {
                    name: rut_ast::Name {
                        ident: if is_ty { sym::SELF_TY } else { sym::SELF },
                        span: sp.span(),
                    },
                    generics: Vec::new(),
                };
                self.compile_path(node, vec![seg], expected, sp)
            }
            ExprRef::Call(ch) => {
                let (callee, args) = {
                    let n = ch.get(self.ast());
                    (n.callee, n.args.clone())
                };
                self.compile_call(node, callee, args, expected, sp)
            }
            ExprRef::Method(mh) => {
                let (recv, name, generics, args) = {
                    let n = mh.get(self.ast());
                    let name = n
                        .member
                        .expect("a broken tree never lowers — is_clean gates first");
                    (n.recv, name, n.generics.clone(), n.args.clone())
                };
                self.compile_method(recv, name.ident, name, generics, args, expected, sp)
            }
            ExprRef::Field(fh) => {
                let (recv, name) = {
                    let n = fh.get(self.ast());
                    (n.recv, n.name)
                };
                self.compile_field(recv, name, sp)
            }
            ExprRef::Tuple(th) => self.compile_tuple(th, expected, sp),
            ExprRef::Index(ih) => self.compile_index(ih, sp),
            ExprRef::Unary(uh) => self.compile_unary(uh, expected, sp),
            ExprRef::Binary(bh) => {
                let (op, lhs, rhs) = {
                    let n = bh.get(self.ast());
                    (n.op, n.lhs, n.rhs)
                };
                self.compile_binary(node, op, lhs, rhs, expected, sp)
            }
            ExprRef::Assign(ah) => {
                let (op, target, value) = {
                    let n = ah.get(self.ast());
                    (n.op, n.target, n.value)
                };
                self.compile_assign(node, op, target, value, sp)?;
                Ok(TY_NIL)
            }
            ExprRef::Lambda(lh) => {
                let (params, ret, body) = {
                    let n = lh.get(self.ast());
                    (n.params.clone(), n.ret, n.body)
                };
                self.compile_lambda(
                    InFile::new(self.module(), lh),
                    params,
                    ret,
                    body,
                    expected,
                    sp,
                )
            }
            ExprRef::Await(ah) => {
                // the landing: the await expansion runs inside
                // an async body — elsewhere it diagnoses
                let expr = ah.get(self.ast()).expr;
                crate::pkg::body::asyncfn::r#await::compile_await(self, expr, sp)
            }
            ExprRef::Assert(nh) => {
                // the explicit-deref law's `e!`: the operand compiles,
                // then ONE `?` layer peels at the `!`'s own site — the
                // ONE GetF this assert emits. A nil operand traps
                // `NilDeref` HERE (GetF-on-nil, the engine's law); a
                // non-Opt operand diagnoses inside `deref_one`; the
                // poison row answers poison, silent
                let expr = nh.get(self.ast()).expr;
                let t = self.compile_expr(expr, None)?;
                let (t, _) = self.deref_one(t, self.code.last_reg(), sp)?;
                Ok(t)
            }
            ExprRef::AsyncBlock(ah) => {
                // the async primitive (v20): mint the frame, answer
                // `Future<T>`. Legal everywhere — minting is pure; only
                // `await` needs an async body.
                crate::pkg::body::asyncfn::block::compile_async_block(
                    self,
                    InFile::new(self.module(), ah),
                    expected,
                    sp,
                )
            }
            ExprRef::FStr(fsh) => {
                self.compile_fstr(fsh.get(self.ast()).parts.clone(), expected, sp)
            }
            ExprRef::Record(sh) => {
                let (ty, fields) = {
                    let n = sh.get(self.ast());
                    (n.ty, n.fields.clone())
                };
                self.compile_record_lit(ty, fields, expected, sp)
            }
            ExprRef::ArrayLit(ah) => {
                let elems = ah.get(self.ast()).elems.clone();
                let arr_ty = self.compile_array_lit(elems, expected, sp)?;
                Ok(arr_ty)
            }
            ExprRef::ArrayRepeat(ah) => {
                let (value, count) = {
                    let n = ah.get(self.ast());
                    (n.value, n.count)
                };
                self.compile_array_repeat(value, count, expected, sp)
            }
            ExprRef::WhenExpr(wh) => {
                let (scrut, arms) = {
                    let n = wh.get(self.ast());
                    (n.scrut, n.arms.clone())
                };
                self.compile_when(scrut, &arms, expected, sp, false)
            }
            ExprRef::If(ih) => {
                // the if ATOM — the expression form; `Ok(None)` (both arms
                // terminated) reads as the nil value here, the funnel's
                // business
                let (cond, then, els) = {
                    let n = ih.get(self.ast());
                    (n.cond, n.then, n.els)
                };
                self.compile_if_expr(cond, then, els, expected, sp)
                    .map(|v| v.unwrap_or(TY_NIL))
            }
            ExprRef::Typeid(th) => {
                // the `__builtin_*` namespace law: the raw type-id word
                // is compiler-internal — only the engine's own tree
                // spells it
                if let Some(msg) = self.pkg_scope.builtin_spelling_err_id(sym::BUILTIN_TYPEOF) {
                    self.build.err(sp, msg);
                    return Err(());
                }
                // the vocabulary law: `__builtin_typeof T` is the
                // type-identity VALUE — one type operand, folded at
                // compile time into one rebasable const-pool entry (link
                // maps the module-local TypeId into the global table).
                // Inside a generic body the fold is per-instantiation
                // (the body compiles per member). The register is marked
                // as the code tail's typeid constant: a `==`/`!=` whose
                // BOTH sides are marked folds to a constant and re-marks
                // the pruning tail (the static type question's dispatch —
                // see compile_binary).
                let t = self.resolve_type_now(th.get(self.ast()).ty);
                let dst = self.new_reg(TY_U32);
                let k = self.konst(ConstVal::TypeId(t));
                self.emit(Op::Const { dst, k: k as u32 }, sp);
                self.code.mark_typeid_tail(dst, t);
                Ok(TY_U32)
            }
            ExprRef::Cast(ch) => self.compile_cast(ch, sp),
            ExprRef::Block(bh) => {
                // the block as a VALUE expression (when arm blocks today;
                // any value-position block): the tail — or the
                // tail-position `if` statement — is the block's value,
                // under the caller's expected hint
                let t = self.compile_block_value(bh, expected)?;
                Ok(t.unwrap_or(TY_NIL))
            }
            ExprRef::Error(_) => {
                // a broken tree never lowers — the compile lanes refuse
                // on !ast.is_clean() first; unreachable in practice
                self.build.err(sp, "malformed expression");
                Err(())
            }
        }
    }

    /// The tuple literal: the field-by-field hints, one record mint.
    fn compile_tuple(
        &mut self,
        th: Handle<TupleNode>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let elems = th.get(self.ast()).elems.clone();
        // `(a, b, ..)`: a record with numeric fields.
        // `()` no longer reaches here — the parser rejects it and
        // points at `nil` (v1.2).
        //
        // The expected type flows in FIELD-BY-FIELD (err-channel
        // phase 3): a tuple literal in a typed position (`return
        // (nil, "")` under `-> (?T, str)`) hints each element with
        // its field's type, so the per-element coercion funnel
        // boxes `T → ?T` and types `nil` AS the nullable (the
        // null slot) — the same field-by-field shape the crossing
        // rule already speaks.
        let hints: Option<Vec<TypeId>> =
            expected.and_then(|e| match self.types.table().kind(e).clone() {
                TyKind::Struct { fields } if fields.len() == elems.len() => {
                    Some(fields.iter().map(|f| f.ty).collect())
                }
                _ => None,
            });
        let mut etys = Vec::new();
        let mut vals = Vec::new();
        for (i, e) in elems.iter().enumerate() {
            let t = self.compile_expr(*e, hints.as_ref().map(|h| h[i]))?;
            etys.push(t);
            vals.push(self.code.last_reg());
        }
        let ty = TypeComposing::tuple(etys).intern(self.types, self.names);
        let dst = self.new_reg(ty);
        {
            let (argv_off, argc) = self.pool_args(&(vals));
            self.emit(
                Op::MakeRecord {
                    dst,
                    ty,
                    argv_off,
                    argc,
                },
                sp,
            );
        }
        Ok(ty)
    }

    /// The index read: the map's keyed-table get, or the sequence element.
    fn compile_index(&mut self, ih: Handle<IndexNode>, sp: ModuleFileSpan) -> TcResult<TypeId> {
        let (recv, idx) = {
            let n = ih.get(self.ast());
            (n.recv, n.idx)
        };
        let rt = self.compile_expr(recv, None)?;
        let rreg = self.code.last_reg();
        // `p[i]` never peels — the law: the indexee's assert
        // is the author's to spell (`p![i]`). The quiet-audit
        // law: a poison indexee already diagnosed at its own
        // failure — the sequence/index verdicts stay silent
        self.demand_assert(rt, sp)?;
        if self.types.is_err(rt) {
            return Err(());
        }
        // the check's placeholder world: indexing a `#<param>` value is
        // deferred to the instantiating compile — compile the index and
        // answer the placeholder type (unknown until instantiation)
        if self.placeholder_head(rt) {
            let _ = self.compile_expr(idx, Some(TY_I32))?;
            let dst = self.new_reg(rt);
            self.emit(Op::ConstRaw { dst, bits: 0 }, sp);
            return Ok(rt);
        }
        // a map receiver is the keyed table: the index is `K`
        // and the read answers the stored `?V` box (nil =
        // absent). The sequence/i32 lanes never answer for a map.
        if let TyKind::Map { key, val } = *self.types.table().kind(rt) {
            let it = self.compile_expr(idx, Some(key))?;
            if it != key
                && !self.types.is_err(it)
                && !self.types.is_err(key)
                && !self.placeholder_mentions(it)
                && !self.placeholder_mentions(key)
            {
                self.build.err(
                    sp,
                    format!(
                        "map key is `{}`, found `{}`",
                        self.types.name(key),
                        self.types.name(it)
                    ),
                );
            }
            let kreg = self.code.last_reg();
            let answer = TypeComposing::opt(val).intern(self.types, self.names);
            let dst = self.new_reg(answer);
            {
                let (argv_off, argc) = self.pool_args(&[kreg]);
                self.emit(
                    Op::CallNat {
                        nat: Nat::TableGet,
                        recv: rreg,
                        argv_off,
                        argc,
                        dst,
                    },
                    sp,
                );
            }
            return Ok(answer);
        }
        let it = self.compile_expr(idx, Some(TY_I32))?;
        if it != TY_I32 && !self.types.is_err(it) && !self.placeholder_mentions(it) {
            self.build.err(
                sp,
                format!("index must be `i32`, found `{}`", self.types.name(it)),
            );
        }
        let ireg = self.code.last_reg();
        if let Some(info) = self.slice_info(rt) {
            self.emit_slice_get(rreg, ireg, &info, sp)?;
            return Ok(info.elem);
        }
        self.build.err(
            sp,
            format!(
                "indexing needs a sequence ([T], str, or bytes) — found `{}`",
                self.types.name(rt)
            ),
        );
        Err(())
    }

    /// The unary operators: `!` and negation, over a numeric-hinted operand.
    fn compile_unary(
        &mut self,
        uh: Handle<UnaryNode>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let (op, expr) = {
            let n = uh.get(self.ast());
            (n.op, n.expr)
        };
        use rut_ast::UnOp::*;
        let t = match op {
            // `*p`/`&v` are gone — the parser diagnoses
            // them; the coercions they performed are implicit at
            // value positions (the compile_expr wrapper: `?T → T`
            // reads the payload, `T → ?T` boxes).
            Not => self.compile_expr(expr, Some(TY_BOOL))?,
            // `-lit` in a typed position still adapts the literal
            // (`-2.0` passed to an `f64` param), so forward
            // `expected` — but see through one nullable layer
            //: negation computes at the payload type,
            // the funnel re-boxes the result
            _ => self.compile_expr(expr, self.numeric_hint(expected))?,
        };
        // the check's placeholder world: an operator on a `#<param>`
        // value defers its kind verdict to the instantiating compile
        // (every concrete instantiation re-checks it)
        if self.placeholder_head(t) {
            let out = match op {
                Neg => t,
                Not => TY_BOOL,
            };
            let dst = self.new_reg(out);
            self.emit(Op::ConstRaw { dst, bits: 0 }, sp);
            return Ok(out);
        }
        // capture the operand's register BEFORE new_reg — it
        // overwrites last_reg with the destination
        let src = self.code.last_reg();
        let dst = self.new_reg(t);
        // the quiet-audit law: a poison operand already
        // diagnosed at its own failure — the prim/bool verdicts
        // stay silent (the op still lowers; the poison is inert)
        let poison = self.types.is_err(t);
        match op {
            Neg => {
                let prim = if let TyKind::Prim(p) = self.types.table().kind(t) {
                    Some(*p)
                } else {
                    None
                };
                let Some(prim) = prim else {
                    if !poison {
                        self.build.err(sp, "negation needs a number");
                        return Err(());
                    }
                    return Ok(t);
                };
                self.emit(negop(prim, dst, src), sp);
            }
            Not => {
                if t != TY_BOOL && !poison {
                    self.build.err(sp, "`!` needs a bool");
                }
                self.emit(Op::Not { dst, a: src }, sp);
            }
        }
        Ok(t)
    }

    /// The numeric `as` cast: one `Op::Conv` between primitives.
    fn compile_cast(&mut self, ch: Handle<CastNode>, sp: ModuleFileSpan) -> TcResult<TypeId> {
        let (expr, ty) = {
            let n = ch.get(self.ast());
            (n.expr, n.ty)
        };
        // `expr as T`: the numeric cast — truncating,
        // C/Rust semantics, one `Op::Conv`. The RHS is a naming
        // position restricted to the numeric primitives.
        let from = self.compile_expr(expr, None)?;
        // the law: the cast operand never peels — `m as i64`
        // on `m: ?i32` demands the assert (`m! as i64`)
        self.demand_assert(from, sp)?;
        let src = self.code.last_reg();
        let want = self.resolve_type_now(ty);
        // the quiet-audit law: a poison cast side already
        // diagnosed at its own failure — the numeric-prim
        // verdicts against `<err>` stay silent (the cast cannot
        // lower)
        if self.types.is_err(want) || self.types.is_err(from) {
            return Err(());
        }
        // the generic-body check's placeholder world: a cast whose
        // operand or target is a `#<param>` placeholder row is
        // deferred to the instantiating compile, where the concrete
        // type decides the conversion
        if self.placeholder_head(from) || self.placeholder_head(want) {
            let dst = self.new_reg(want);
            self.emit(Op::ConstRaw { dst, bits: 0 }, sp);
            return Ok(want);
        }
        let Some(to) = (if let TyKind::Prim(p) = self.types.table().kind(want) {
            numeric_prim(*p).then_some(*p)
        } else {
            None
        }) else {
            self.build.err(
                sp,
                format!(
                    "`as` converts between numeric primitives — `{}` is not one",
                    self.types.name(want)
                ),
            );
            return Err(());
        };
        let TyKind::Prim(from_prim) = self.types.table().kind(from).clone() else {
            self.build.err(
                sp,
                format!(
                    "`as` converts between numeric primitives — found `{}`",
                    self.types.name(from)
                ),
            );
            return Err(());
        };
        let dst = self.new_reg(want);
        self.emit(
            Op::Conv {
                dst,
                src,
                from: from_prim,
                to,
            },
            sp,
        );
        Ok(want)
    }
}
