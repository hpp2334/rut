//! The expression dispatch: `compile_expr` and its inner match —
//! typed-IR nodes, the nullable coercion at value positions, and the
//! copy-by-value boundary.

use super::*;
use crate::pkg::state::TypeComposing;
use crate::pkg::state::{numeric_prim, TcResult};
use rut_ast::sym;

impl<'a, 'b> FnCompiler<'a, 'b> {
    // ---- expressions ----

    /// Typecheck an expression, recording its typed-IR node and
    /// answering its type. `expected` flows down for bidirectional
    /// literal inference.
    pub(crate) fn compile_expr(
        &mut self,
        node: ExprRef,
        expected: Option<TypeId>,
    ) -> TcResult<TypeId> {
        // A block, when and if expression node is counted by its own
        // dispatch (block value, `compile_when_inner`, `compile_if_expr`),
        // and an atom leaf adds no AST nesting level — so one structural
        // AST parent counts exactly once.
        let counted = !matches!(
            node,
            ExprRef::Block(_)
                | ExprRef::WhenExpr(_)
                | ExprRef::If(_)
                | ExprRef::Lit(_)
                | ExprRef::Path(_)
                | ExprRef::Self_(_)
        );
        if counted && !self.descend() {
            self.ascend();
            return Err(());
        }
        let node_start = self.recorder.nodes_len();
        let expected_key = expected.map(|e| self.compile.types.key_of(e));
        let mut r = self.compile_expr_inner(node, expected);
        if counted {
            self.ascend();
        }
        self.recorder.set_expected(node_start, expected_key);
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
                            self.compile.types.table().kind(t).clone(),
                            self.compile.types.table().kind(e).clone(),
                        ) {
                            (TyKind::Opt { elem }, _) if elem == e => {
                                // the law: the implicit peel is dead —
                                // the payload the position expects is
                                // the author's assert to spell (`v!`)
                                self.demand_assert(t, sp)?;
                                None
                            }
                            (_, TyKind::Opt { elem }) if elem == t => Some(e),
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

    /// The one exact-bool condition door: every `if`, `while`, and C-style
    /// `for` condition flows through here. The condition must be the exact
    /// type `bool`; poison (`types.is_err`) and generic placeholder rows
    /// defer silently, and any other concrete type is one spanned diagnostic.
    pub(crate) fn compile_condition(
        &mut self,
        cond: ExprRef,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let t = self.compile_expr(cond, Some(TY_BOOL))?;
        if t == TY_BOOL {
            return Ok(t);
        }
        if self.compile.types.is_err(t) || self.placeholder_head(t) || self.placeholder_mentions(t)
        {
            return Ok(t);
        }
        self.compile.build.err(
            sp,
            format!(
                "condition must be `bool` — found `{}`; there is no truthiness coercion",
                self.ty_name(t)
            ),
        );
        Err(())
    }

    pub(crate) fn compile_expr_inner(
        &mut self,
        node: ExprRef,
        expected: Option<TypeId>,
    ) -> TcResult<TypeId> {
        let sp = self.at_any(node.any());
        self.flow.set_span(sp);
        match node {
            ExprRef::Lit(lh) => self.compile_lit_expr(lh.get(self.ast()).lit.clone(), expected, sp),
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
                let ir_name = self.ir_name(name);
                self.compile_method(recv, ir_name, name, generics, args, expected, sp)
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
                let expr = nh.get(self.ast()).expr;
                self.compile_assert_expr(expr, sp)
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
            ExprRef::Typeid(th) => self.compile_typeid_expr(th, sp),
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
                let m = self.recorder.mark();
                let key = self.compile.types.key_of(TY_ERR);
                self.recorder
                    .node(crate::typed::Kind::ErrorExpr, key, m, sp);
                self.compile.build.err(sp, "malformed expression");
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
        let m = self.recorder.mark();
        let ty = match self.compile_tuple_inner(th, expected, sp) {
            Ok(t) => t,
            Err(e) => {
                self.recorder.abort(m);
                return Err(e);
            }
        };
        let ch = self.recorder.peek_children(m);
        let kind = crate::typed::Kind::Tuple { elems: ch };
        self.recorder
            .node(kind, self.compile.types.key_of(ty), m, sp);
        Ok(ty)
    }

    fn compile_tuple_inner(
        &mut self,
        th: Handle<TupleNode>,
        expected: Option<TypeId>,
        _sp: ModuleFileSpan,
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
            expected.and_then(|e| match self.compile.types.table().kind(e).clone() {
                TyKind::Struct { fields } if fields.len() == elems.len() => {
                    Some(fields.iter().map(|f| f.ty).collect())
                }
                _ => None,
            });
        let mut etys = Vec::new();
        for (i, e) in elems.iter().enumerate() {
            let t = self.compile_expr(*e, hints.as_ref().map(|h| h[i]))?;
            etys.push(t);
        }
        let ty =
            TypeComposing::tuple(etys).intern(&mut self.compile.types, &mut self.compile.names);
        Ok(ty)
    }

    /// The index read: the map's keyed-table get, or the sequence element.
    fn compile_index(&mut self, ih: Handle<IndexNode>, sp: ModuleFileSpan) -> TcResult<TypeId> {
        let m = self.recorder.mark();
        let ty = match self.compile_index_inner(ih, sp) {
            Ok(t) => t,
            Err(e) => {
                self.recorder.abort(m);
                return Err(e);
            }
        };
        let ch = self.recorder.peek_children(m);
        let recv = ch[0];
        let idx = ch.get(1).copied().unwrap_or(ch[0]);
        let recv_key = self.recorder.node_ty(recv);
        let recv_ty = self.compile.types.lookup_key(&recv_key).unwrap_or(TY_ERR);
        let (map, slice, elem) = match self.compile.types.table().kind(recv_ty).clone() {
            TyKind::Map { key: _, val } => (true, None, val),
            TyKind::Array { elem } => (false, Some(crate::typed::SliceKindIr::Array), elem),
            TyKind::Str => (false, Some(crate::typed::SliceKindIr::Str), TY_STR),
            TyKind::Bytes => (false, Some(crate::typed::SliceKindIr::Bytes), TY_U8),
            _ => (false, None, TY_NIL),
        };
        let kind = crate::typed::Kind::Index {
            recv,
            idx,
            recv_ty: recv_key,
            map,
            slice,
            elem: self.compile.types.key_of(elem),
        };
        self.recorder
            .node(kind, self.compile.types.key_of(ty), m, sp);
        Ok(ty)
    }

    fn compile_index_inner(
        &mut self,
        ih: Handle<IndexNode>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let (recv, idx) = {
            let n = ih.get(self.ast());
            (n.recv, n.idx)
        };
        let rt = self.compile_expr(recv, None)?;
        // `p[i]` never peels — the law: the indexee's assert
        // is the author's to spell (`p![i]`). The quiet-audit
        // law: a poison indexee already diagnosed at its own
        // failure — the sequence/index verdicts stay silent
        self.demand_assert(rt, sp)?;
        if self.compile.types.is_err(rt) {
            return Err(());
        }
        // the check's placeholder world: indexing a `#<param>` value is
        // deferred to the instantiating compile — compile the index and
        // answer the placeholder type (unknown until instantiation)
        if self.placeholder_head(rt) {
            let _ = self.compile_expr(idx, Some(TY_I32))?;
            self.compile.build.err(
                sp,
                format!(
                    "`{}` has a bare type parameter for its element type — a template cannot index or iterate it",
                    self.ty_name(rt)
                ),
            );
            return Err(());
        }
        // a map receiver is the keyed table: the index is `K`
        // and the read answers the stored `?V` box (nil =
        // absent). The sequence/i32 lanes never answer for a map.
        if let TyKind::Map { key, val } = *self.compile.types.table().kind(rt) {
            let it = self.compile_expr(idx, Some(key))?;
            if it != key
                && !self.compile.types.is_err(it)
                && !self.compile.types.is_err(key)
                && !self.placeholder_mentions(it)
                && !self.placeholder_mentions(key)
            {
                self.compile.build.err(
                    sp,
                    format!(
                        "map key is `{}`, found `{}`",
                        self.ty_name(key),
                        self.ty_name(it)
                    ),
                );
            }
            let answer =
                TypeComposing::opt(val).intern(&mut self.compile.types, &mut self.compile.names);
            return Ok(answer);
        }
        let it = self.compile_expr(idx, Some(TY_I32))?;
        if it != TY_I32 && !self.compile.types.is_err(it) && !self.placeholder_mentions(it) {
            self.compile.build.err(
                sp,
                format!("index must be `i32`, found `{}`", self.ty_name(it)),
            );
        }
        if let Some(info) = self.slice_info(rt) {
            return Ok(info.elem);
        }
        self.compile.build.err(
            sp,
            format!(
                "indexing needs a sequence ([T], str, or bytes) — found `{}`",
                self.ty_name(rt)
            ),
        );
        Err(())
    }

    fn compile_assert_expr(
        &mut self,
        expr: crate::pkg::body::ExprRef,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let m = self.recorder.mark();
        let r = (|| -> TcResult<TypeId> {
            let t = self.compile_expr(expr, None)?;
            let t = self.deref_ty(t, sp)?;
            Ok(t)
        })();
        let ty = match r {
            Ok(t) => t,
            Err(e) => {
                self.recorder.abort(m);
                return Err(e);
            }
        };
        let ch = self.recorder.peek_children(m);
        let kind = crate::typed::Kind::Assert {
            operand: ch[0],
            inner_ty: self.compile.types.key_of(ty),
        };
        self.recorder
            .node(kind, self.compile.types.key_of(ty), m, sp);
        Ok(ty)
    }

    fn compile_typeid_expr(
        &mut self,
        th: Handle<TypeidNode>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let m = self.recorder.mark();
        if let Some(msg) = self
            .compile
            .scope
            .builtin_spelling_err_id(sym::BUILTIN_TYPEOF)
        {
            self.compile.build.err(sp, msg);
            self.recorder.abort(m);
            return Err(());
        }
        let t = self.resolve_type_now(th.get(self.ast()).ty);
        let kind = crate::typed::Kind::Typeid {
            ty: self.compile.types.key_of(t),
        };
        self.recorder
            .node(kind, self.compile.types.key_of(TY_U32), m, sp);
        Ok(TY_U32)
    }

    /// The unary operators: `!` and negation, over a numeric-hinted operand.
    /// A negated literal is folded into a single typed `Kind::Lit` node.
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
        if op == UnOp::Neg {
            if let ExprRef::Lit(lh) = expr {
                let lit = lh.get(self.ast()).lit.clone();
                let m = self.recorder.mark();
                let (ty, lit_val) = match self.resolve_literal(lit, true, expected, sp) {
                    Ok(v) => v,
                    Err(e) => {
                        self.recorder.abort(m);
                        return Err(e);
                    }
                };
                let key = self.compile.types.key_of(ty);
                self.recorder
                    .node(crate::typed::Kind::Lit { lit: lit_val }, key, m, sp);
                return Ok(ty);
            }
        }
        let m = self.recorder.mark();
        let ty = match self.compile_unary_inner(uh, expected, sp) {
            Ok(t) => t,
            Err(e) => {
                self.recorder.abort(m);
                return Err(e);
            }
        };
        let ch = self.recorder.peek_children(m);
        let kind = crate::typed::Kind::Unary {
            op: match op {
                UnOp::Neg => crate::typed::UnKind::Neg,
                UnOp::Not => crate::typed::UnKind::Not,
            },
            operand: ch[0],
        };
        self.recorder
            .node(kind, self.compile.types.key_of(ty), m, sp);
        Ok(ty)
    }

    fn compile_unary_inner(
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
            return Ok(out);
        }
        // the quiet-audit law: a poison operand already
        // diagnosed at its own failure — the prim/bool verdicts
        // stay silent
        let poison = self.compile.types.is_err(t);
        match op {
            Neg => {
                let prim = if let TyKind::Prim(p) = self.compile.types.table().kind(t) {
                    Some(*p)
                } else {
                    None
                };
                let Some(_prim) = prim else {
                    if !poison {
                        self.compile.build.err(sp, "negation needs a number");
                        return Err(());
                    }
                    return Ok(t);
                };
                Ok(t)
            }
            Not => {
                if t != TY_BOOL && !poison {
                    self.compile.build.err(sp, "`!` needs a bool");
                }
                Ok(TY_BOOL)
            }
        }
    }

    /// The numeric `as` cast between primitives (lowering emits the `Conv` op).
    fn compile_cast(&mut self, ch: Handle<CastNode>, sp: ModuleFileSpan) -> TcResult<TypeId> {
        let m = self.recorder.mark();
        let ty = match self.compile_cast_inner(ch, sp) {
            Ok(t) => t,
            Err(e) => {
                self.recorder.abort(m);
                return Err(e);
            }
        };
        let kids = self.recorder.peek_children(m);
        let from = self.recorder.node_ty(kids[0]);
        let kind = crate::typed::Kind::Cast {
            operand: kids[0],
            from,
            to: self.compile.types.key_of(ty),
        };
        self.recorder
            .node(kind, self.compile.types.key_of(ty), m, sp);
        Ok(ty)
    }

    fn compile_cast_inner(&mut self, ch: Handle<CastNode>, sp: ModuleFileSpan) -> TcResult<TypeId> {
        let (expr, ty) = {
            let n = ch.get(self.ast());
            (n.expr, n.ty)
        };
        // `expr as T`: the numeric cast — truncating,
        // C/Rust semantics, one conversion op. The RHS is a naming
        // position restricted to the numeric primitives.
        let from = self.compile_expr(expr, None)?;
        // the law: the cast operand never peels — `m as i64`
        // on `m: ?i32` demands the assert (`m! as i64`)
        self.demand_assert(from, sp)?;
        let want = self.resolve_type_now(ty);
        // the quiet-audit law: a poison cast side already
        // diagnosed at its own failure — the numeric-prim
        // verdicts against `<err>` stay silent (the cast cannot
        // lower)
        if self.compile.types.is_err(want) || self.compile.types.is_err(from) {
            return Err(());
        }
        // the generic-body check's placeholder world: a cast whose
        // operand or target is a `#<param>` placeholder row is
        // deferred to the instantiating compile, where the concrete
        // type decides the conversion
        if self.placeholder_head(from) || self.placeholder_head(want) {
            return Ok(want);
        }
        let Some(to) = (if let TyKind::Prim(p) = self.compile.types.table().kind(want) {
            numeric_prim(*p).then_some(*p)
        } else {
            None
        }) else {
            self.compile.build.err(
                sp,
                format!(
                    "`as` converts between numeric primitives — `{}` is not one",
                    self.ty_name(want)
                ),
            );
            return Err(());
        };
        let Some(from_prim) = (if let TyKind::Prim(p) = self.compile.types.table().kind(from) {
            numeric_prim(*p).then_some(*p)
        } else {
            None
        }) else {
            self.compile.build.err(
                sp,
                format!(
                    "`as` converts between numeric primitives — found `{}`",
                    self.ty_name(from)
                ),
            );
            return Err(());
        };
        let _ = (from_prim, to);
        Ok(want)
    }
}
