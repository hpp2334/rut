//! Expression compilation: the value-in-last_reg convention, literals with
//! bidirectional inference, path/field-chain reads,
//! enum members, and module-const loads.

use super::*;
use crate::check::{float_suffix_ty, int_suffix_ty, numeric_prim, TcResult};
use crate::lir::call::ResolvedHead;
use crate::module_tree::ModId;
use rut_ir::program::ConstVal;
use rut_ir::sym;

/// The member-value law's one projection: a resolved member's concrete
/// signature (receiver first) plus everything the mint needs. The value
/// lane and the call lane are the only consumers.
pub(crate) struct MemberProj {
    pub(crate) dname: IdentId,
    pub(crate) mname: IdentId,
    /// struct substitution ++ the member's own (already spelled) args
    pub(crate) subst: Vec<(rut_ir::Name, TypeId)>,
    /// [self_ty?, ...declared] — the callee body's own `params` rows
    pub(crate) ptys: Vec<TypeId>,
    pub(crate) ret: TypeId,
    /// the exporter's fn for a plain used struct; `None` = mint locally
    pub(crate) fixed: Option<u32>,
    /// a used struct's generic row: the body lives in the owner's unit,
    /// so the mint requests a mirror instead of compiling here
    pub(crate) mirror: bool,
}

impl MemberProj {
    /// The one mint: `ensure_inst` is keyed on (method, subst), so a
    /// value and a direct call of the same member share one body.
    pub(crate) fn mint(&self, ctx: &mut Ctx, iface_origins: Vec<TypeId>) -> u32 {
        if let Some(fid) = self.fixed {
            return fid;
        }
        let inst = crate::check::Inst {
            key: crate::check::FnKey::Method {
                data: ctx.any_label(self.dname),
                name: ctx
                    .method_label(self.dname, self.mname)
                    .unwrap_or_else(|| rut_ir::Name::new(self.mname, "")),
            },
            subst: self.subst.clone(),
            iface_origins,
        };
        if self.mirror {
            ctx.mirror_inst(inst)
        } else {
            ctx.ensure_inst(inst)
        }
    }
}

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
        if !self.enter() {
            self.leave();
            return Err(());
        }
        let mut r = self.compile_expr_inner(node, expected);
        self.leave();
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
                if !self.ctx.spells_same(e, t) {
                    let sp = self.ctx.at_any(node.any());
                    while !self.ctx.spells_same(t, e) {
                        let step = match (
                            self.ctx.types.kind(t).clone(),
                            self.ctx.types.kind(e).clone(),
                        ) {
                            (TyKind::Opt { elem }, _) if self.ctx.spells_same(elem, e) => {
                                // the law: the implicit peel is dead —
                                // the payload the position expects is
                                // the author's assert to spell (`v!`)
                                self.demand_assert(t, sp)?;
                                None
                            }
                            (_, TyKind::Opt { elem }) if self.ctx.spells_same(elem, t) => {
                                let src = self.last_reg;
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
        let sp = self.ctx.at_any(node.any());
        self.span = sp;
        match node {
            ExprRef::Lit(lh) => {
                let (ty, reg) = self.load_lit(lh.get(self.ctx.ast()).lit.clone(), expected, sp)?;
                let _ = reg;
                Ok(ty)
            }
            ExprRef::Path(ph) => {
                self.compile_path(node, ph.get(self.ctx.ast()).segs.clone(), expected, sp)
            }
            ExprRef::Self_(sh) => {
                // the receiver reads through the same single-name lane a
                // `self` path did (the synthesized binding; `Self` in
                // value position keeps its old unknown-name diagnostic)
                let is_ty = sh.get(self.ctx.ast()).is_ty;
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
                    let n = ch.get(self.ctx.ast());
                    (n.callee, n.args.clone())
                };
                self.compile_call(node, callee, args, expected, sp)
            }
            ExprRef::Method(mh) => {
                let (recv, name, generics, args) = {
                    let n = mh.get(self.ctx.ast());
                    let name = n
                        .member
                        .expect("a broken tree never lowers — is_clean gates first");
                    (n.recv, name, n.generics.clone(), n.args.clone())
                };
                self.compile_method(recv, name.ident, name, generics, args, expected, sp)
            }
            ExprRef::Field(fh) => {
                let (recv, name) = {
                    let n = fh.get(self.ctx.ast());
                    (n.recv, n.name)
                };
                self.compile_field(recv, name, sp)
            }
            ExprRef::Tuple(th) => {
                let elems = th.get(self.ctx.ast()).elems.clone();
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
                    expected.and_then(|e| match self.ctx.types.kind(e).clone() {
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
                    vals.push(self.last_reg);
                }
                let ty = self.ctx.mk_tuple(etys);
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
            ExprRef::Index(ih) => {
                let (recv, idx) = {
                    let n = ih.get(self.ctx.ast());
                    (n.recv, n.idx)
                };
                let rt = self.compile_expr(recv, None)?;
                let rreg = self.last_reg;
                // `p[i]` never peels — the law: the indexee's assert
                // is the author's to spell (`p![i]`). The quiet-audit
                // law: a poison indexee already diagnosed at its own
                // failure — the sequence/index verdicts stay silent
                self.demand_assert(rt, sp)?;
                if self.ctx.ty_is_err(rt) {
                    return Err(());
                }
                // a map receiver is the keyed table: the index is `K`
                // and the read answers the stored `?V` box (nil =
                // absent). The sequence/i32 lanes never answer for a map.
                if let TyKind::Map { key, val } = *self.ctx.types.kind(rt) {
                    let it = self.compile_expr(idx, Some(key))?;
                    if !self.ctx.spells_same(it, key)
                        && !self.ctx.ty_is_err(it)
                        && !self.ctx.ty_is_err(key)
                    {
                        self.ctx.err(
                            sp,
                            format!(
                                "map key is `{}`, found `{}`",
                                self.ctx.type_name(key),
                                self.ctx.type_name(it)
                            ),
                        );
                    }
                    let kreg = self.last_reg;
                    let answer = self.ctx.mk_opt(val);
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
                if it != TY_I32 && !self.ctx.ty_is_err(it) {
                    self.ctx.err(
                        sp,
                        format!("index must be `i32`, found `{}`", self.ctx.type_name(it)),
                    );
                }
                let ireg = self.last_reg;
                if let Some(info) = self.slice_info(rt) {
                    self.emit_slice_get(rreg, ireg, &info, sp)?;
                    return Ok(info.elem);
                }
                self.ctx.err(
                    sp,
                    format!(
                        "indexing needs a sequence ([T], str, or bytes) — found `{}`",
                        self.ctx.type_name(rt)
                    ),
                );
                Err(())
            }
            ExprRef::Unary(uh) => {
                let (op, expr) = {
                    let n = uh.get(self.ctx.ast());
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
                // capture the operand's register BEFORE new_reg — it
                // overwrites last_reg with the destination
                let src = self.last_reg;
                let dst = self.new_reg(t);
                // the quiet-audit law: a poison operand already
                // diagnosed at its own failure — the prim/bool verdicts
                // stay silent (the op still lowers; the poison is inert)
                let poison = self.ctx.ty_is_err(t);
                match op {
                    Neg => {
                        let prim = if let TyKind::Prim(p) = self.ctx.types.kind(t) {
                            Some(*p)
                        } else {
                            None
                        };
                        let Some(prim) = prim else {
                            if !poison {
                                self.ctx.err(sp, "negation needs a number");
                                return Err(());
                            }
                            return Ok(t);
                        };
                        self.emit(negop(prim, dst, src), sp);
                    }
                    Not => {
                        if t != TY_BOOL && !poison {
                            self.ctx.err(sp, "`!` needs a bool");
                        }
                        self.emit(Op::Not { dst, a: src }, sp);
                    }
                }
                Ok(t)
            }
            ExprRef::Binary(bh) => {
                let (op, lhs, rhs) = {
                    let n = bh.get(self.ctx.ast());
                    (n.op, n.lhs, n.rhs)
                };
                self.compile_binary(node, op, lhs, rhs, expected, sp)
            }
            ExprRef::Assign(ah) => {
                let (op, target, value) = {
                    let n = ah.get(self.ctx.ast());
                    (n.op, n.target, n.value)
                };
                self.compile_assign(node, op, target, value, sp)?;
                Ok(TY_NIL)
            }
            ExprRef::Lambda(lh) => {
                let (params, ret, body) = {
                    let n = lh.get(self.ctx.ast());
                    (n.params.clone(), n.ret, n.body)
                };
                self.compile_lambda(
                    InFile::new(self.ctx.cur_file(), lh),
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
                let expr = ah.get(self.ctx.ast()).expr;
                crate::lir::asyncfn::compile_await(self, expr, sp)
            }
            ExprRef::Assert(nh) => {
                // the explicit-deref law's `e!`: the operand compiles,
                // then ONE `?` layer peels at the `!`'s own site — the
                // ONE GetF this assert emits. A nil operand traps
                // `NilDeref` HERE (GetF-on-nil, the engine's law); a
                // non-Opt operand diagnoses inside `deref_one`; the
                // poison row answers poison, silent
                let expr = nh.get(self.ctx.ast()).expr;
                let t = self.compile_expr(expr, None)?;
                let (t, _) = self.deref_one(t, self.last_reg, sp)?;
                Ok(t)
            }
            ExprRef::AsyncBlock(ah) => {
                // the async primitive (v20): mint the frame, answer
                // `Future<T>`. Legal everywhere — minting is pure; only
                // `await` needs an async body.
                crate::lir::asyncfn::compile_async_block(
                    self,
                    InFile::new(self.ctx.cur_file(), ah),
                    expected,
                    sp,
                )
            }
            ExprRef::FStr(fsh) => {
                self.compile_fstr(fsh.get(self.ctx.ast()).parts.clone(), expected, sp)
            }
            ExprRef::Record(sh) => {
                let (ty, fields) = {
                    let n = sh.get(self.ctx.ast());
                    (n.ty, n.fields.clone())
                };
                self.compile_record_lit(ty, fields, expected, sp)
            }
            ExprRef::ArrayLit(ah) => {
                let elems = ah.get(self.ctx.ast()).elems.clone();
                let arr_ty = self.compile_array_lit(elems, expected, sp)?;
                Ok(arr_ty)
            }
            ExprRef::ArrayRepeat(ah) => {
                let (value, count) = {
                    let n = ah.get(self.ctx.ast());
                    (n.value, n.count)
                };
                self.compile_array_repeat(value, count, expected, sp)
            }
            ExprRef::WhenExpr(wh) => {
                let (scrut, arms) = {
                    let n = wh.get(self.ctx.ast());
                    (n.scrut, n.arms.clone())
                };
                self.compile_when(scrut, &arms, expected, sp, false)
            }
            ExprRef::If(ih) => {
                // the if ATOM — the expression form; `Ok(None)` (both arms
                // terminated) reads as the nil value here, the funnel's
                // business
                let (cond, then, els) = {
                    let n = ih.get(self.ctx.ast());
                    (n.cond, n.then, n.els)
                };
                self.compile_if_expr(cond, then, els, expected, sp)
                    .map(|v| v.unwrap_or(TY_NIL))
            }
            ExprRef::Typeid(th) => {
                // the `__builtin_*` namespace law: the raw type-id word
                // is compiler-internal — only the engine's own tree
                // spells it
                if let Some(msg) = self.ctx.builtin_spelling_err_id(sym::BUILTIN_TYPEOF) {
                    self.ctx.err(sp, msg);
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
                let t = self.resolve_type_now(th.get(self.ctx.ast()).ty);
                let dst = self.new_reg(TY_U32);
                let k = self.konst(ConstVal::TypeId(t));
                self.emit(Op::Const { dst, k: k as u32 }, sp);
                self.typeid_tail = Some((dst, t));
                Ok(TY_U32)
            }
            ExprRef::Cast(ch) => {
                let (expr, ty) = {
                    let n = ch.get(self.ctx.ast());
                    (n.expr, n.ty)
                };
                // `expr as T`: the numeric cast — truncating,
                // C/Rust semantics, one `Op::Conv`. The RHS is a naming
                // position restricted to the numeric primitives.
                let from = self.compile_expr(expr, None)?;
                // the law: the cast operand never peels — `m as i64`
                // on `m: ?i32` demands the assert (`m! as i64`)
                self.demand_assert(from, sp)?;
                let src = self.last_reg;
                let want = self.resolve_type_now(ty);
                // the quiet-audit law: a poison cast side already
                // diagnosed at its own failure — the numeric-prim
                // verdicts against `<err>` stay silent (the cast cannot
                // lower)
                if self.ctx.ty_is_err(want) || self.ctx.ty_is_err(from) {
                    return Err(());
                }
                let Some(to) = (if let TyKind::Prim(p) = self.ctx.types.kind(want) {
                    numeric_prim(*p).then_some(*p)
                } else {
                    None
                }) else {
                    self.ctx.err(
                        sp,
                        format!(
                            "`as` converts between numeric primitives — `{}` is not one",
                            self.ctx.type_name(want)
                        ),
                    );
                    return Err(());
                };
                let TyKind::Prim(from_prim) = self.ctx.types.kind(from).clone() else {
                    self.ctx.err(
                        sp,
                        format!(
                            "`as` converts between numeric primitives — found `{}`",
                            self.ctx.type_name(from)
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
                self.ctx.err(sp, "malformed expression");
                Err(())
            }
        }
    }

    // last register allocated (the value produced by compile_expr)
    // NOTE: maintained by every producing helper via self.new_reg

    /// Bidirectional inference sees through one nullable
    /// layer: in an expected `?T` position an unsuffixed numeric literal
    /// adapts to `T`, and the funnel's `T → ?T` coercion boxes it.
    pub(crate) fn numeric_hint(&self, expected: Option<TypeId>) -> Option<TypeId> {
        match expected {
            Some(e) => match self.ctx.types.kind(e).clone() {
                TyKind::Opt { elem } if matches!(self.ctx.types.kind(elem), TyKind::Prim(_)) => {
                    Some(elem)
                }
                _ => Some(e),
            },
            None => None,
        }
    }

    pub(crate) fn load_lit(
        &mut self,
        lit: Lit,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<(TypeId, u16)> {
        match lit {
            Lit::Int(v, sfx) => {
                let ty = match sfx {
                    Some(s) => int_suffix_ty(s),
                    None => {
                        // an unsuffixed literal defaults to
                        // `i32` and adapts bidirectionally — but only while
                        // it FITS that default. Past it the literal must
                        // declare itself: `Vec<u64>.from([..])` no longer
                        // silently absorbs a 20-digit literal, so a dropped
                        // or doubled digit can't masquerade as a value.
                        let over_default = v > i32::MAX as u64;
                        if over_default {
                            let hint = match expected.map(|e| self.ctx.types.kind(e).clone()) {
                                Some(TyKind::Prim(p)) if p.is_float() => {
                                    format!(" — in a float position write `{v}.0`")
                                }
                                _ => String::new(),
                            };
                            self.ctx.err(sp, format!(
                                "integer literal {v} exceeds the `i32` default — add an explicit suffix like `u64`{hint}"
                            ));
                        }
                        match self.numeric_hint(expected) {
                            // bidirectional inference: an int
                            // literal adapts to the expected numeric type — int
                            // widths AND float positions (`x: f32 = 1`)
                            Some(e) if matches!(self.ctx.types.kind(e), TyKind::Prim(p) if p.is_int()) => {
                                e
                            }
                            Some(e) if matches!(self.ctx.types.kind(e), TyKind::Prim(p) if p.is_float()) =>
                            {
                                let f = v as f64;
                                let reg = self.new_reg(e);
                                if e == TY_F32 {
                                    self.emit(
                                        Op::ConstRaw {
                                            dst: reg,
                                            bits: ((f as f32) as f64).to_bits(),
                                        },
                                        sp,
                                    );
                                } else {
                                    self.emit(
                                        Op::ConstRaw {
                                            dst: reg,
                                            bits: f.to_bits(),
                                        },
                                        sp,
                                    );
                                }
                                return Ok((e, reg));
                            }
                            // past the default without a suffix there is no
                            // honest type left — `u64` is the smallest width
                            // that holds the value and keeps codegen going
                            // for the remaining diagnostics
                            _ if over_default => TY_U64,
                            _ => TY_I32,
                        }
                    }
                };
                // range check
                if let TyKind::Prim(p) = self.ctx.types.kind(ty) {
                    let (min, max): (i128, i128) = match p {
                        PrimTy::U8 => (0, u8::MAX as i128),
                        PrimTy::U16 => (0, u16::MAX as i128),
                        PrimTy::U32 => (0, u32::MAX as i128),
                        PrimTy::U64 => (0, u64::MAX as i128),
                        PrimTy::I8 => (i8::MIN as i128, i8::MAX as i128),
                        PrimTy::I16 => (i16::MIN as i128, i16::MAX as i128),
                        PrimTy::I32 => (i32::MIN as i128, i32::MAX as i128),
                        PrimTy::I64 => (i64::MIN as i128, i64::MAX as i128),
                        _ => (i64::MIN as i128, i64::MAX as i128),
                    };
                    if (v as i128) < min || (v as i128) > max {
                        self.ctx.err(
                            sp,
                            format!(
                                "integer literal {v} does not fit `{}`",
                                self.ctx.type_name(ty)
                            ),
                        );
                    }
                }
                let reg = self.new_reg(ty);
                self.emit(Op::ConstRaw { dst: reg, bits: v }, sp);
                Ok((ty, reg))
            }
            Lit::Float(bits, sfx) => {
                // the same law as the ints above, for the `f32` default: an
                // unsuffixed literal whose magnitude only exists in f64
                // must say so (precision is not the trigger — range is)
                if sfx.is_none() {
                    let x = f64::from_bits(bits);
                    if !x.is_finite() || x.abs() > f32::MAX as f64 {
                        self.ctx.err(sp, format!(
                            "float literal {:e} exceeds the `f32` default — add an explicit `f64` suffix",
                            x
                        ));
                    }
                }
                let ty = match sfx {
                    Some(s) => float_suffix_ty(s),
                    None => match self.numeric_hint(expected) {
                        Some(e) if matches!(self.ctx.types.kind(e), TyKind::Prim(p) if p.is_float()) => {
                            e
                        }
                        _ => TY_F32,
                    },
                };
                // The lexer stores literals as f64 bits. Narrow that payload
                // to the register's width so an `f32` literal actually carries
                // f32 precision in its slot — arithmetic and `str()` re-narrow,
                // but float comparisons read the slot back as f64.
                let bits = if ty == TY_F32 {
                    (f64::from_bits(bits) as f32 as f64).to_bits()
                } else {
                    bits
                };
                let reg = self.new_reg(ty);
                self.emit(Op::ConstRaw { dst: reg, bits }, sp);
                Ok((ty, reg))
            }
            Lit::Str(s) | Lit::RawStr(s) => {
                let k = self.konst(ConstVal::Str(s));
                let reg = self.new_reg(TY_STR);
                self.emit(
                    Op::Const {
                        dst: reg,
                        k: k as u32,
                    },
                    sp,
                );
                Ok((TY_STR, reg))
            }
            Lit::Bool(b) => {
                let reg = self.new_reg(TY_BOOL);
                self.emit(
                    Op::ConstRaw {
                        dst: reg,
                        bits: b as u64,
                    },
                    sp,
                );
                Ok((TY_BOOL, reg))
            }
            Lit::Nil => {
                // `nil`: typed by the expected position —
                // `let p: *T = nil`, `p == nil` — and otherwise the `nil`
                // type's own value. The null slot IS zero bits (Slot::null).
                let ty = match expected {
                    Some(e) if matches!(self.ctx.types.kind(e), TyKind::Opt { .. }) => e,
                    _ => TY_NIL,
                };
                let reg = self.new_reg(ty);
                self.emit(Op::ConstRaw { dst: reg, bits: 0 }, sp);
                Ok((ty, reg))
            }
        }
    }

    pub(crate) fn compile_path(
        &mut self,
        _node: ExprRef,
        segs: Vec<PathSeg>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // single name: local / module const / enum member of... / builtin value
        if segs.len() == 1 && segs[0].generics.is_empty() {
            let src_name = segs[0].name;
            let name = src_name.ident;
            if let Some(l) = self.lookup(name).cloned() {
                // inlined `Slice` accessor: `self` is the receiver register
                // itself — no copy (sequence access)
                if let Some((sid, reg)) = self.inline_self {
                    if sid == name {
                        self.last_reg = reg;
                        return Ok(l.ty);
                    }
                }
                // the capture law's read accessor: a promoted binding
                // reads its shared cell, an ordinary one copies its
                // register — ONE funnel for every read
                let _reg = self.read_local(&l, sp);
                return Ok(l.ty);
            }
            // a bound intrinsic fn in value position — point at the call
            // form
            if name == sym::PANIC && self.ctx.extern_fn(name).is_some_and(|ef| ef.is_intrinsic) {
                self.ctx.err(
                    sp,
                    format!(
                        "`{}` is a function — call it: `{}(..)`",
                        self.ctx.spelling(src_name),
                        self.ctx.spelling(src_name)
                    ),
                );
                return Err(());
            }
            // an own-package use binding: the TARGET module's let — the
            // crossing predicate gates, the load-time lane loads (this
            // rung rides ABOVE the module-const arm: `find_module_const` reads the
            // whole unit and would refuse with the qualify error first)
            if let Some(target) = self.ctx.own_use_target(name) {
                if let Some((_, ty_node, init, lvis)) = self.ctx.const_in(target, name) {
                    let from = self.ctx.cur_mod;
                    if !self.ctx.vis_crosses(from, target, lvis) {
                        self.ctx.err(
                            sp,
                            format!(
                                "`{}::{}` — {}",
                                self.ctx.mods.key(target),
                                self.ctx.spelling(src_name),
                                self.ctx
                                    .vis_hint(self.ctx.spelling(src_name), from, target, lvis)
                            ),
                        );
                        return Err(());
                    }
                    // the const's annotation and initializer are the
                    // DECLARING file's nodes — resolve and load under
                    // that file's scope (the declaration's own scope)
                    let saved_mod = self.ctx.cur_mod;
                    self.ctx.enter(init.file);
                    let ty = ty_node
                        .map(|t| self.resolve_type_now(t.value))
                        .unwrap_or(TY_I32);
                    let _reg = self.load_module_const(init, ty, expected, sp)?;
                    self.ctx.cur_mod = saved_mod;
                    return Ok(ty);
                }
            }
            // module const (load-time, M1: literals only)
            if let Some((_, ty_node, init, lvis)) = self.ctx.find_module_const(name).cloned() {
                // a module const of ANOTHER module is not in scope bare
                // (single names resolve in the current module only) —
                // the use fix first (the law's spelling for a legal
                // sibling name), the qualified spelling second
                if self.ctx.mod_of(init.span(self.ctx.files)) != self.ctx.cur_mod {
                    let home = self.ctx.mod_of(init.span(self.ctx.files));
                    let home_key = self.ctx.mods.key(home);
                    let q = home_key.replace('/', "::");
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}` is declared in module `{home_key}` — bind it with `use {q}::{{ {} }}` (or qualify: `{q}::{}`)",
                            self.ctx.spelling(src_name),
                            self.ctx.spelling(src_name),
                            self.ctx.spelling(src_name)
                        ),
                    );
                    return Err(());
                }
                let _ = lvis;
                let ty = ty_node
                    .map(|t| self.resolve_type_now(t.value))
                    .unwrap_or(TY_I32);
                let _reg = self.load_module_const(init, ty, expected, sp)?;
                return Ok(ty);
            }
            // used constant (native modules: `calc::PI`)
            if let Some((ty, bits)) = self.ctx.extern_const(name) {
                let reg = self.new_reg(ty);
                self.emit(Op::ConstRaw { dst: reg, bits }, sp);
                return Ok(ty);
            }
            // a fn name in VALUE position: the bare fn-path lane —
            // the fn's own value (call-position resolution keeps its
            // fast path; only this fallthrough gains the arm)
            if let Some(r) = self.compile_fn_path_value(name, sp) {
                return r;
            }
            if self.ctx.poisoned(name) {
                return Err(()); // the failed `let` is already diagnosed
            }
            // the terminal miss carries the binding hints: another
            // file's `use` bound it (write the use here), or nobody's
            // did (no `use` statement names it)
            let msg = self
                .ctx
                .builtin_spelling_err(src_name)
                .or_else(|| self.ctx.not_in_prelude_scope(src_name))
                .or_else(|| self.ctx.use_elsewhere_hint(src_name))
                .or_else(|| self.ctx.unbound_hint(src_name))
                .unwrap_or_else(|| format!("unknown name `{}`", self.ctx.spelling(src_name)));
            self.ctx.err(sp, msg);
            return Err(());
        }
        // `<namespace>::CONST` died with the namespace mechanism —
        // `math::PI` rides the qualified VALUE path's dep-module lane
        // below (`compile_qualified_value`)
        // two segments: local field chain `p.x`, `req.value.reply` — locals
        // shadow type names (a local is a value position)
        if segs.len() >= 2 && segs[0].generics.is_empty() {
            if let Some(l) = self.lookup(segs[0].name.ident).cloned() {
                // the chain head: a promoted binding loads its shared
                // cell's value first (the capture law's accessor); an
                // ordinary one chains off its register raw, as before
                let mut cur = if l.cell.is_some() {
                    self.read_local(&l, sp)
                } else {
                    l.reg
                };
                let mut cur_ty = l.ty;
                for seg in &segs[1..] {
                    if !seg.generics.is_empty() {
                        self.ctx.err(sp, "type arguments are not valid on a field");
                        return Err(());
                    }
                    // the law: the chain never peels — `p.x` through
                    // a nullable demands the assert (`p!.x`)
                    self.demand_assert(cur_ty, sp)?;
                    let TyKind::Struct { fields } = self.ctx.types.kind(cur_ty).clone() else {
                        self.ctx.err(
                            sp,
                            format!(
                                "`{}` has no field `{}` — `{}` is not a record",
                                self.ctx.type_name(cur_ty),
                                self.ctx.spelling(seg.name),
                                self.ctx.type_name(cur_ty)
                            ),
                        );
                        return Err(());
                    };
                    let Some(fidx) = fields.iter().position(|f| f.name.id == seg.name.ident) else {
                        self.ctx.err(
                            sp,
                            format!(
                                "`{}` has no field `{}`",
                                self.ctx.type_name(cur_ty),
                                self.ctx.spelling(seg.name)
                            ),
                        );
                        return Err(());
                    };
                    // the member-visibility law rides each hop: a plain
                    // field is module-private
                    if let Some(msg) =
                        self.ctx
                            .field_vis_err(cur_ty, seg.name.ident, self.ctx.spelling(seg.name))
                    {
                        self.ctx.err(sp, msg);
                        return Err(());
                    }
                    let fty = fields[fidx].ty;
                    let dst = self.new_reg(fty);
                    self.emit(
                        Op::GetF {
                            dst,
                            obj: cur,
                            field: fidx as u32,
                            repr: self.ctx.types.repr_of(fty),
                        },
                        sp,
                    );
                    cur = dst;
                    cur_ty = fty;
                }
                return Ok(cur_ty);
            }
        }
        // two segments: Enum.Member value
        if segs.len() == 2 {
            let base = segs[0].name.ident;
            let member = segs[1].name.ident;
            // a LOCAL enum (the decl's member list) or a USED enum (the
            // carried descriptor row — the member values ride it), with
            // the own-package import lane between: the name binds
            // through its target module, the crossing predicate gating
            let enum_hit: Option<(TypeId, Vec<(IdentId, i64)>)> =
                if let Some(e) = self.ctx.enum_here(base) {
                    Some((e.ty, e.members.iter().map(|m| (m.id, 0)).collect()))
                } else if let Some(target) = self.ctx.own_use_target(base) {
                    match self.ctx.enum_in(target, base) {
                        Some(e) => {
                            let from = self.ctx.cur_mod;
                            if !self.ctx.vis_crosses(from, target, e.vis) {
                                self.ctx.err(
                                    sp,
                                    format!(
                                        "`{}::{}` — {}",
                                        self.ctx.mods.key(target),
                                        self.ctx.spelling(segs[0].name),
                                        self.ctx.vis_hint(
                                            self.ctx.spelling(segs[0].name),
                                            from,
                                            target,
                                            e.vis
                                        )
                                    ),
                                );
                                return Err(());
                            }
                            Some((e.ty, e.members.iter().map(|m| (m.id, 0)).collect()))
                        }
                        None => None,
                    }
                } else {
                    // the per-file key IS the gate: only the files
                    // whose `use` bound the enum name resolve it
                    self.ctx.extern_enum(base)
                };
            if let Some((ty, members)) = enum_hit {
                if let Some(i) = members.iter().position(|(m, _)| *m == member) {
                    if !segs[0].generics.is_empty() || !segs[1].generics.is_empty() {
                        self.ctx
                            .err(sp, "generic paths are not supported in this build");
                        return Err(());
                    }
                    let reg = self.new_reg(ty);
                    self.emit(
                        Op::EnumNew {
                            dst: reg,
                            ty,
                            member: i as u32,
                        },
                        sp,
                    );
                    return Ok(ty);
                }
                // NOT a variant — the member lane answers below (`Color::red`)
            }
        }
        // ---- the member-value lane: `T::m` is the member's function
        // pointer (the receiver is its first parameter) ----
        if segs.len() == 2 {
            let (head, member) = (&segs[0], &segs[1]);
            // law 4 — the head is available exactly where the call
            // lane's is: a bare type name resolves in the CURRENT
            // module, another module's type names its qualified spelling.
            if let Some(home) = self.ctx.type_home(head.name.ident) {
                if home != self.ctx.cur_mod {
                    let home_key = self.ctx.mods.key(home);
                    let q = home_key.replace('/', "::");
                    let prefix = if q.is_empty() {
                        String::new()
                    } else {
                        format!("{q}::")
                    };
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}` is declared in module `{home_key}` ({}) — bind it with `use {q}::{{ {} }}` (or qualify: `{}{}::{}`)",
                            self.ctx.spelling(head.name),
                            self.ctx.mods.display(home),
                            self.ctx.spelling(head.name),
                            prefix,
                            self.ctx.spelling(head.name),
                            self.ctx.spelling(member.name),
                        ),
                    );
                    return Err(());
                }
            }
            if self.ctx.find_iface(head.name.ident).is_some() {
                self.ctx.err(
                    sp,
                    format!(
                        "`{}` is an interface — its members are signatures; call one on a value (`x.{}(..)`)",
                        self.ctx.spelling(head.name),
                        self.ctx.spelling(member.name)
                    ),
                );
                return Err(());
            }
            // the lane answers the heads the one door resolves: local
            // data, local enum, builtin, and the used structs (a plain
            // struct binds the exporter's fn, a generic one mirrors).
            if matches!(
                self.resolve_static_head(head.name.ident),
                ResolvedHead::Data(..)
                    | ResolvedHead::Enum(..)
                    | ResolvedHead::Native
                    | ResolvedHead::ExternData(_)
                    | ResolvedHead::ExternGeneric(_)
            ) {
                let home = self.ctx.cur_mod;
                let proj = self.project_path(head, member, home, expected, sp)?;
                let fid = proj.mint(self.ctx, vec![]);
                return self.make_fn_value(fid, proj.ptys, proj.ret, sp);
            }
        }
        // qualified value path (`mod.CONST`, `mod.Enum.Member`) —
        // the mod walk (phase 3); `None` falls through when the head
        // is not a module of the current scope or its ancestors
        if let Some(r) = self.compile_qualified_value(&segs, expected, sp) {
            return r;
        }
        // a used package's head: uses are the only cross-package door
        if self.ctx.used_pkgs.contains(self.ctx.spelling(segs[0].name)) {
            self.package_head_error(&segs, segs[segs.len() - 1].name, sp);
            return Err(());
        }
        if self.ctx.poisoned(segs[0].name.ident) {
            return Err(()); // the failed `let` is already diagnosed
        }
        self.ctx.err(
            sp,
            format!(
                "unknown name `{}`",
                segs.iter()
                    .map(|s| self.ctx.spelling(s.name).to_string())
                    .collect::<Vec<_>>()
                    .join("::")
            ),
        );
        Err(())
    }

    /// The qualified VALUE path (`layout::LIMIT`, `mod::Color::Red`):
    /// the head names a child `mod` of the current module or of an
    /// ancestor; further segments walk child mods until one names an
    /// ENUM of the walked module (the trailing `Enum.Member` pair), or
    /// the leaf resolves among that module's decls (a fn value, a
    /// module const, a type — which is no value). Gated by the crossing
    /// predicate. `None` = the head is not a module — the caller's
    /// ladder carries on (the dep-module consts, plain unknown-name).
    pub(crate) fn compile_qualified_value(
        &mut self,
        segs: &[PathSeg],
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> Option<TcResult<TypeId>> {
        if segs.len() < 2 || !segs[0].generics.is_empty() {
            return None;
        }
        let from = self.ctx.cur_mod;
        let Some(mut m) = self.ctx.resolve_mod_head(from, segs[0].name) else {
            // the dep-module lane (`math::PI` after `use calc::{ math }`,
            // or `calc::math::PI` off the pkg-name root)
            return self.compile_dep_mod_value(segs, sp);
        };
        for (i, seg) in segs.iter().enumerate().skip(1) {
            // a child mod extends the walk
            if let Some((child, _)) = self.ctx.mods.child(m, self.ctx.spelling(seg.name)) {
                m = child;
                continue;
            }
            // a non-mod segment: the trailing `Enum.Member` pair, or
            // the leaf
            if i != segs.len() - 1 {
                if i == segs.len() - 2 {
                    let member = segs[segs.len() - 1].name.ident;
                    // the enum variant namespace keeps precedence: a
                    // variant is the enum's value; a miss falls through
                    // to the member lane below (`m::Color::red`).
                    if let Some(e) = self.ctx.enum_in(m, seg.name.ident) {
                        if !self.ctx.vis_crosses(from, m, e.vis) {
                            self.ctx.err(
                                sp,
                                format!(
                                    "`{}::{}` — {}",
                                    self.ctx.mods.key(m),
                                    self.ctx.spelling(seg.name),
                                    self.ctx
                                        .vis_hint(self.ctx.spelling(seg.name), from, m, e.vis)
                                ),
                            );
                            return Some(Err(()));
                        }
                        let members: Vec<IdentId> = e.members.iter().map(|m| m.id).collect();
                        if let Some(idx) = members.iter().position(|&mm| mm == member) {
                            let _ = idx;
                            let reg = self.new_reg(e.ty);
                            let mi = members.iter().position(|&mm| mm == member).unwrap();
                            self.emit(
                                Op::EnumNew {
                                    dst: reg,
                                    ty: e.ty,
                                    member: mi as u32,
                                },
                                sp,
                            );
                            return Some(Ok(e.ty));
                        }
                    }
                    // a type + member pair: `m::Bar::g` — the member value.
                    // The type's visibility gates the member exactly as on
                    // the call lane (an enum's was checked above).
                    if let Some(d) = self.ctx.data_in(m, seg.name.ident) {
                        if !self.ctx.vis_crosses(from, m, d.vis) {
                            self.ctx.err(
                                sp,
                                format!(
                                    "`{}::{}` — {}",
                                    self.ctx.mods.key(m),
                                    self.ctx.spelling(seg.name),
                                    self.ctx
                                        .vis_hint(self.ctx.spelling(seg.name), from, m, d.vis)
                                ),
                            );
                            return Some(Err(()));
                        }
                    }
                    if seg.generics.is_empty()
                        && (self.ctx.data_in(m, seg.name.ident).is_some()
                            || self.ctx.enum_in(m, seg.name.ident).is_some())
                    {
                        let proj =
                            match self.project_path(seg, &segs[segs.len() - 1], m, expected, sp) {
                                Ok(p) => p,
                                Err(()) => return Some(Err(())),
                            };
                        let fid = proj.mint(self.ctx, vec![]);
                        return Some(self.make_fn_value(fid, proj.ptys, proj.ret, sp));
                    }
                }
                self.ctx.err(
                    sp,
                    format!(
                        "`{}` is not a module under `{}` — only `mod` children extend a qualified path",
                        self.ctx.spelling(seg.name),
                        self.ctx.mods.key(m)
                    ),
                );
                return Some(Err(()));
            }
            // the leaf: a fn value, a module const, or a type (not a value)
            let name = seg.name.ident;
            if !seg.generics.is_empty() {
                self.ctx
                    .err(sp, "type arguments are not valid in a value path");
                return Some(Err(()));
            }
            if let Some(fnode) = self.ctx.fn_in(m, name) {
                let vis = fnode.get(self.ctx.files).vis();
                if !self.ctx.vis_crosses(from, m, vis) {
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}::{}` — {}",
                            self.ctx.mods.key(m),
                            self.ctx.spelling(seg.name),
                            self.ctx.vis_hint(self.ctx.spelling(seg.name), from, m, vis)
                        ),
                    );
                    return Some(Err(()));
                }
                return Some(self.fn_value_of_node(name, fnode, sp));
            }
            if let Some((_, ty_node, init, lvis)) = self.ctx.const_in(m, name) {
                if !self.ctx.vis_crosses(from, m, lvis) {
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}::{}` — {}",
                            self.ctx.mods.key(m),
                            self.ctx.spelling(seg.name),
                            self.ctx
                                .vis_hint(self.ctx.spelling(seg.name), from, m, lvis)
                        ),
                    );
                    return Some(Err(()));
                }
                // the const's annotation and initializer are the
                // DECLARING file's nodes — resolve and load under that
                // file's scope (the declaration's own scope)
                let saved_mod = self.ctx.cur_mod;
                self.ctx.enter(init.file);
                let ty = ty_node
                    .map(|t| self.resolve_type_now(t.value))
                    .unwrap_or(TY_I32);
                let loaded = self.load_module_const(init, ty, expected, sp);
                self.ctx.cur_mod = saved_mod;
                match loaded {
                    Ok(_) => return Some(Ok(ty)),
                    Err(()) => return Some(Err(())),
                }
            }
            if let Some(e) = self.ctx.enum_in(m, name) {
                if !self.ctx.vis_crosses(from, m, e.vis) {
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}::{}` — {}",
                            self.ctx.mods.key(m),
                            self.ctx.spelling(seg.name),
                            self.ctx
                                .vis_hint(self.ctx.spelling(seg.name), from, m, e.vis)
                        ),
                    );
                    return Some(Err(()));
                }
                self.ctx.err(
                    sp,
                    format!(
                        "`{}` is an enum — construct a member: `{}.Member`",
                        self.ctx.spelling(seg.name),
                        self.ctx.spelling(seg.name)
                    ),
                );
                return Some(Err(()));
            }
            if self.ctx.data_in(m, name).is_some() {
                self.ctx.err(sp, format!(
                    "`{}` is a type — construct it (a record literal or a struct method call), never name it bare",
                    self.ctx.spelling(seg.name)
                ));
                return Some(Err(()));
            }
            self.ctx.err(
                sp,
                format!(
                    "`{}` is not declared in module `{}` ({})",
                    self.ctx.spelling(seg.name),
                    self.ctx.mods.key(m),
                    self.ctx.mods.display(m),
                ),
            );
            return Some(Err(()));
        }
        // the receiver was ALL mods — a module is not a value
        self.ctx.err(
            sp,
            format!(
                "`{}` is a module — modules are not values",
                self.ctx.spelling(segs[segs.len() - 1].name)
            ),
        );
        Some(Err(()))
    }

    /// The dep-module VALUE lane (`math::PI`, `calc::math::PI`): the
    /// head names a module of a dep (a use binding of this file, or a
    /// declared dep's ambient pkg-name root); interior segments walk
    /// `pub mod` children; the leaf materializes the module's exported
    /// constant. `None` = the head names no dep module (the caller's
    /// ladder carries on).
    fn compile_dep_mod_value(
        &mut self,
        segs: &[PathSeg],
        sp: ModuleFileSpan,
    ) -> Option<TcResult<TypeId>> {
        let mut m = self.ctx.extern_mod(segs[0].name.ident)?;
        let walked = |up_to: usize| -> String {
            segs[..up_to]
                .iter()
                .map(|s| self.ctx.spelling(s.name).to_string())
                .collect::<Vec<_>>()
                .join("::")
        };
        // the INTERIOR segments walk children; the LAST segment is the
        // member (a const) — the path is `mod..mod::CONST`
        for (i, seg) in segs.iter().enumerate().skip(1).take(segs.len() - 2) {
            match m.children.get(&seg.name.ident).cloned() {
                Some(child) => {
                    // the gated tombstone (the call lane's twin): the
                    // row names its capability, the gate message
                    // renders from the key
                    if let Some(key) = child.gated {
                        self.ctx.err(sp, crate::compile::gate_msg(key));
                        return Some(Err(()));
                    }
                    m = child;
                }
                None => {
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}` is not a module of `{}` — only `pub mod` children extend a dep module path",
                            self.ctx.spelling(seg.name),
                            walked(i)
                        ),
                    );
                    return Some(Err(()));
                }
            }
        }
        let path = walked(segs.len() - 1);
        let name = segs[segs.len() - 1].name.ident;
        if let Some(&(ty, bits)) = m.consts.get(&name) {
            let reg = self.new_reg(ty);
            self.emit(Op::ConstRaw { dst: reg, bits }, sp);
            return Some(Ok(ty));
        }
        if m.fns.contains_key(&name) || m.generic_fns.contains_key(&name) {
            self.ctx.err(
                sp,
                format!(
                    "`{path}::{}` is a fn — call it (`{path}::{}(..)`), never name it bare",
                    self.ctx.spelling(segs[segs.len() - 1].name),
                    self.ctx.spelling(segs[segs.len() - 1].name)
                ),
            );
            return Some(Err(()));
        }
        self.ctx.err(
            sp,
            format!(
                "`{}` is not exported by the dep module `{path}` — a module's exports are its `pub` names only",
                self.ctx.spelling(segs[segs.len() - 1].name)
            ),
        );
        Some(Err(()))
    }

    // ---- the bare fn-path lane ----

    /// A fn NAME in value position resolves to the fn's value — the
    /// closure shape the fn-typed indirect-call lane already consumes.
    /// Resolution mirrors the call path: the enclosing unit's fns, then
    /// imported fns; `None` falls through to the ladder's unknown-name
    /// diagnostic (the name is not a fn).
    pub(crate) fn compile_fn_path_value(
        &mut self,
        name: IdentId,
        sp: ModuleFileSpan,
    ) -> Option<TcResult<TypeId>> {
        // the enclosing unit's fn (compile_free_fn_call's own lookup) —
        // single names resolve in the CURRENT module (phase 3; flat
        // packages gate identically: every fn is the root's)
        if self.ctx.fn_is_here(name) {
            let fnode = self
                .ctx
                .fn_nodes
                .iter()
                .find(|(n, _)| n.id == name)
                .map(|(_, n)| *n)
                .unwrap();
            return Some(self.fn_value_of_node(name, fnode, sp));
        }
        // an own-package use binding: the TARGET module's fn — the
        // crossing predicate gates, the same value mints (names are
        // package-unique, so the instantiation key is the name either way)
        if let Some(target) = self.ctx.own_use_target(name) {
            if let Some(fnode) = self.ctx.fn_in(target, name) {
                let from = self.ctx.cur_mod;
                let vis = fnode.get(self.ctx.files).vis();
                if !self.ctx.vis_crosses(from, target, vis) {
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}::{}` — {}",
                            self.ctx.mods.key(target),
                            self.ctx.fn_text(name),
                            self.ctx
                                .vis_hint(&self.ctx.fn_text(name), from, target, vis)
                        ),
                    );
                    return Some(Err(()));
                }
                return Some(self.fn_value_of_node(name, fnode, sp));
            }
        }
        // an imported fn (`use pkg::name`): the value binds the
        // exporter's scope-qualified fn — the same id the direct-call
        // lane emits; the link relocates closure targets like call ones
        if let Some(ef) = self.ctx.extern_fn(name).cloned() {
            if ef.is_async {
                self.ctx.err(
                    sp,
                    format!(
                        "`{}` is async — call it; async fns have no value in this build",
                        self.ctx.fn_text(name)
                    ),
                );
                return Some(Err(()));
            }
            // a generic row's wire leads with one linked type id per
            // declared type parameter — a VALUE cannot supply those
            // (a call through a value prepends nothing; the thunk's
            // argv would swallow the first argument into the type-id
            // slot), so the generic refusal answers exactly like the
            // local lane's (`fn_value_of_node`'s host arm)
            if ef.type_params != 0 {
                self.ctx.err(sp, format!(
                    "`{}` is generic — call it (spelling the type arguments there); a bare fn path has none to give",
                    self.ctx.fn_text(name)
                ));
                return Some(Err(()));
            }
            return Some(self.make_fn_value(ef.func, ef.params, ef.ret, sp));
        }
        // a used GENERIC fn has no monomorphic value — diagnose at the
        // use site instead of the fallthrough's unknown-name
        if self.ctx.extern_generic_fn(name).is_some() {
            self.ctx.err(
                sp,
                format!(
                    "`{}` is generic — call it; generic fns have no value without type arguments",
                    self.ctx.fn_text(name)
                ),
            );
            return Some(Err(()));
        }
        None
    }

    /// The fn value of a resolved free-fn node (the local lane's body,
    /// shared with the own-package import lane): the async/generic
    /// refusals, the fn's own signature, the SAME instantiation key the
    /// direct-call lane mints — the value and every direct call share
    /// one compiled body.
    fn fn_value_of_node(
        &mut self,
        name: IdentId,
        fnode: InFile<Handle<FnNode>>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let fd = fnode.get(self.ctx.files).clone();
        // the compile law: a host row used as a value mints the SAME
        // thunk the call lane aims at — the bodyless `FuncCode`'s fid
        // over the row's value signature (the same lowering
        // `local_host_extern` spells for the call lane)
        if fd.linkage() == rut_ast::Linkage::Host {
            // a generic row's wire leads with one linked type id per
            // declared type parameter — a VALUE cannot supply those
            // (a call through a value prepends nothing), so the
            // generic refusal answers exactly like the plain lane's
            if !fd.generics.is_empty() {
                self.ctx.err(sp, format!(
                    "`{}` is generic — call it (spelling the type arguments there); a bare fn path has none to give",
                    self.ctx.fn_text(name)
                ));
                return Err(());
            }
            if fd.is_async() {
                self.ctx.err(
                    sp,
                    format!(
                        "`{}` is async — call it; async fns have no value in this build",
                        self.ctx.fn_text(name)
                    ),
                );
                return Err(());
            }
            let ef = self.local_host_extern(name, fnode, sp)?;
            return self.make_fn_value(ef.func, ef.params, ef.ret, sp);
        }
        if fd.is_async() {
            self.ctx.err(
                sp,
                format!(
                    "`{}` is async — call it; async fns have no value in this build",
                    self.ctx.fn_text(name)
                ),
            );
            return Err(());
        }
        if !fd.generics.is_empty() {
            self.ctx.err(sp, format!(
                "`{}` is generic — call it (spelling the type arguments there); a bare fn path has none to give",
                self.ctx.fn_text(name)
            ));
            return Err(());
        }
        // the fn's own signature — a non-generic fn spells no free
        // generics, so this env resolves it exactly — under the FN's own
        // file (the declaration's scope; the qualified path may reach a
        // fn of another module)
        let saved_mod = self.ctx.cur_mod;
        self.ctx.enter(fnode.file);
        let param_tys: Vec<TyRef> = fd
            .params
            .iter()
            .filter_map(|p| self.ctx.param_ty(*p))
            .collect();
        let ptys: Vec<TypeId> = param_tys
            .iter()
            .map(|&t| self.resolve_type_now(t))
            .collect();
        let ret_ty = fd.ret.map(|r| self.resolve_type_now(r)).unwrap_or(TY_NIL);
        self.ctx.cur_mod = saved_mod;
        let inst = crate::check::Inst {
            key: crate::check::FnKey::Free(
                self.ctx
                    .fn_label(name)
                    .unwrap_or_else(|| rut_ir::Name::new(name, "")),
            ),
            subst: vec![],
            iface_origins: vec![],
        };
        let fid = self.ctx.ensure_inst(inst);
        self.make_fn_value(fid, ptys, ret_ty, sp)
    }

    /// The fn value itself: an empty-capture closure over `fid`, typed
    /// `fn(params) -> ret` — minted once per USE (never per call), the
    /// exact register shape a fn-typed param, local or field carries.
    fn make_fn_value(
        &mut self,
        fid: u32,
        ptys: Vec<TypeId>,
        ret: TypeId,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let fty = self.ctx.mk_fn_ty(ptys, ret);
        let dst = self.new_reg(fty);
        {
            let (argv_off, argc) = self.pool_args(&[]);
            self.emit(
                Op::MakeClosure {
                    dst,
                    func: fid,
                    argv_off,
                    argc,
                },
                sp,
            );
        }
        Ok(fty)
    }

    // ---- the member-value law's projection ----

    #[allow(clippy::too_many_arguments)] // the law's one face: owner, subst, span
    pub(crate) fn project_member(
        &mut self,
        dname: IdentId,
        struct_subst: &[(rut_ir::Name, TypeId)],
        self_ty: TypeId,
        mnode: InFile<Handle<MethodDeclNode>>,
        method_generics: &[TyRef],
        sp: ModuleFileSpan,
        member_span: ModuleFileSpan,
        as_value: bool,
    ) -> TcResult<MemberProj> {
        let md = mnode.get(self.ctx.files).clone();
        let mname = md.name.ident;
        let dtext = self.ctx.type_text(dname);
        // the method's name spells against ITS file's text (the member
        // may live in another module than this call)
        let mtext = self
            .ctx
            .files
            .text(InFile::new(mnode.file, md.name.span))
            .to_string();
        // the member dial, exactly as on a call
        if let Some(msg) =
            self.ctx
                .member_vis_err(&dtext, mnode.span(self.ctx.files), &mtext, md.vis())
        {
            self.ctx.err(sp, msg);
            return Err(());
        }
        // an async member has no value (the free-fn rule)
        if md.is_async() {
            self.ctx.err(
                sp,
                format!("`{dtext}::{mtext}` is async — async methods have no value in this build"),
            );
            return Err(());
        }
        // the member's own binders are spelled at the site
        let site_args = self.check_method_generics(&mtext, md.generics.len(), method_generics)?;
        if site_args.len() != md.generics.len() {
            let msg = if as_value {
                // the value grammar cannot spell member generics, so the
                // fix is the CALL form — the one spelling that parses.
                let binders = md
                    .generics
                    .iter()
                    .map(|g| self.ctx.spelling(*g).to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "`{dtext}::{mtext}` is generic — a generic member has no value; call it with its type arguments (`{dtext}::{mtext}<{binders}>(..)`)",
                )
            } else {
                format!(
                    "`{dtext}::{mtext}` is generic — spell the type arguments (`{dtext}::{mtext}<..>`)"
                )
            };
            self.ctx.err(member_span, msg);
            return Err(());
        }
        let mut subst = struct_subst.to_vec();
        subst.extend(
            md.generics
                .iter()
                .map(|g| self.ctx.ir_name(*g))
                .zip(site_args),
        );
        // the callee's module and instantiation own the signature —
        // the filed method node's own file
        let saved_mod = self.ctx.cur_mod;
        let saved_self = self.self_ty;
        let saved_subst = std::mem::replace(&mut self.subst, subst.clone());
        self.ctx.enter(mnode.file);
        self.self_ty = Some(self_ty);
        let mbounds: Vec<(rut_ir::Name, InFile<TyRef>)> = md
            .bounds
            .iter()
            .map(|(g, t)| (self.ctx.ir_name(*g), InFile::new(mnode.file, *t)))
            .collect();
        self.ctx.admit_bounds(&mbounds, &subst, sp);
        let mut ptys = Vec::with_capacity(md.params.len());
        for p in &md.params {
            ptys.push(if self.ctx.is_self_param(*p) {
                self_ty // `param_ty` is None for `self`
            } else {
                self.ctx
                    .param_ty(*p)
                    .map(|t| self.resolve_type_now(t))
                    .unwrap_or(TY_I32)
            });
        }
        let ret = md.ret.map(|r| self.resolve_type_now(r)).unwrap_or(TY_NIL);
        self.self_ty = saved_self;
        self.subst = saved_subst;
        self.ctx.cur_mod = saved_mod;
        Ok(MemberProj {
            dname,
            mname,
            subst,
            ptys,
            ret,
            fixed: None,
            mirror: false,
        })
    }

    /// The path face: `T::m` segments → the projection. The head comes
    /// through the one head door, scoped to `head_mod` (the current
    /// module for a bare head, the walked module for `m::T::m`); the
    /// struct arguments are the head's spelled generics, else the
    /// expected `fn` type's receiver slot.
    pub(crate) fn project_path(
        &mut self,
        head: &PathSeg,
        member: &PathSeg,
        head_mod: ModId,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<MemberProj> {
        let dname = head.name.ident;
        let mname = member.name.ident;
        match self.resolve_member_head(dname, head_mod) {
            ResolvedHead::Data(n, d) => {
                let Some((_, mnode)) = d.methods.iter().find(|(m, _)| m.id == mname).cloned()
                else {
                    self.ctx.err(
                        self.ctx.name_at(member.name),
                        format!(
                            "no member `{}` on struct `{}`",
                            self.ctx.spelling(member.name),
                            self.ctx.type_text(n)
                        ),
                    );
                    return Err(());
                };
                let takes_self = mnode
                    .get(self.ctx.files)
                    .params
                    .first()
                    .is_some_and(|p| self.ctx.is_self_param(*p));
                let args = self.struct_args(head, &d.generics, n, mname, takes_self, expected)?;
                let self_ty = if d.generics.is_empty() {
                    d.ty
                } else {
                    self.ctx.mk_data_inst(n, args.clone(), sp)
                };
                let subst: Vec<(rut_ir::Name, TypeId)> =
                    d.generics.iter().cloned().zip(args).collect();
                self.project_member(
                    n,
                    &subst,
                    self_ty,
                    mnode,
                    &member.generics,
                    sp,
                    self.ctx.name_at(member.name),
                    true,
                )
            }
            ResolvedHead::Enum(_) => {
                // enums declare no generics — the spelled head args are
                // refused exactly as on the call lane; and an enum is
                // variants only, so any member spelling is a miss
                if !head.generics.is_empty() {
                    self.ctx.err(
                        sp,
                        format!(
                            "generic type paths (`{}<..>::{}`) are not supported in this build",
                            self.ctx.spelling(head.name),
                            self.ctx.spelling(member.name)
                        ),
                    );
                    return Err(());
                }
                self.ctx.err(
                    self.ctx.name_at(member.name),
                    format!(
                        "no member `{}` on enum `{}`",
                        self.ctx.spelling(member.name),
                        self.ctx.spelling(head.name)
                    ),
                );
                Err(())
            }
            ResolvedHead::ExternData(t) => {
                let kind = if matches!(self.ctx.types.kind(t), TyKind::Enum { .. }) {
                    "enum"
                } else {
                    "struct"
                };
                let hit = self
                    .ctx
                    .extern_inherents
                    .iter()
                    .position(|x| x.target == t)
                    .and_then(|ih| {
                        self.ctx.extern_inherents[ih]
                            .methods
                            .iter()
                            .position(|m| m.name.id == mname)
                            .map(|midx| (ih, midx))
                    });
                let Some((ih, midx)) = hit else {
                    self.ctx.err(
                        self.ctx.name_at(member.name),
                        format!(
                            "no member `{}` on {} `{}`",
                            self.ctx.spelling(member.name),
                            kind,
                            self.ctx.spelling(head.name)
                        ),
                    );
                    return Err(());
                };
                // the receiver IS params[0] (the one-signature law): the
                // value's fn type spells it first
                let takes_self = self.ctx.exported_method_takes_self(
                    self.ctx.extern_inherents[ih].target,
                    &self.ctx.extern_inherents[ih].methods[midx],
                );
                let args = self.struct_args(head, &[], dname, mname, takes_self, expected)?;
                self.project_extern_member(
                    ih,
                    midx,
                    Some(dname),
                    &args,
                    t,
                    &member.generics,
                    self.ctx.name_at(member.name),
                    true,
                )
            }
            ResolvedHead::ExternGeneric(g) => {
                let hit = self
                    .ctx
                    .extern_inherents
                    .iter()
                    .position(|x| x.target == g.template)
                    .and_then(|ih| {
                        self.ctx.extern_inherents[ih]
                            .methods
                            .iter()
                            .position(|m| m.name.id == mname)
                            .map(|midx| (ih, midx))
                    });
                let Some((ih, midx)) = hit else {
                    self.ctx.err(
                        self.ctx.name_at(member.name),
                        format!(
                            "no member `{}` on {} `{}`",
                            self.ctx.spelling(member.name),
                            "struct",
                            self.ctx.spelling(head.name)
                        ),
                    );
                    return Err(());
                };
                // the receiver IS params[0] (the one-signature law): the
                // value's fn type spells it first
                let takes_self = self.ctx.exported_method_takes_self(
                    self.ctx.extern_inherents[ih].target,
                    &self.ctx.extern_inherents[ih].methods[midx],
                );
                let args = self.struct_args(head, &g.params, dname, mname, takes_self, expected)?;
                let self_ty = self.ctx.mk_data_inst(dname, args.clone(), sp);
                self.project_extern_member(
                    ih,
                    midx,
                    Some(dname),
                    &args,
                    self_ty,
                    &member.generics,
                    self.ctx.name_at(member.name),
                    true,
                )
            }
            ResolvedHead::Native => {
                // `str::len`, `bytes::from` — compiler-lowered, no body
                self.ctx.err(
                    self.ctx.name_at(member.name),
                    format!(
                        "no member `{}` on the builtin type `{}`",
                        self.ctx.spelling(member.name),
                        self.ctx.spelling(head.name)
                    ),
                );
                Err(())
            }
            // a head that binds nothing is the type tier's own miss — the
            // value lane gates on the arms it implements, so this never
            // rides a bare path.
            ResolvedHead::Nothing => Err(()),
        }
    }

    /// The member lane's head door at a scope: the current module uses
    /// the call lane's full ladder; a walked module answers its own
    /// types (`m::T::m`).
    fn resolve_member_head(&self, base: IdentId, head_mod: ModId) -> ResolvedHead {
        if head_mod == self.ctx.cur_mod {
            return self.resolve_static_head(base);
        }
        if let Some(d) = self.ctx.data_in(head_mod, base) {
            return ResolvedHead::Data(base, d);
        }
        if let Some(e) = self.ctx.enum_in(head_mod, base) {
            return ResolvedHead::Enum(e);
        }
        ResolvedHead::Nothing
    }

    /// `Box<i32>::g` spelled the arguments; `Box::get` in a value
    /// position takes them from the expected `fn` type's first
    /// parameter (the receiver slot — the only place the struct appears).
    #[allow(clippy::too_many_arguments)] // the law's face — head, member, expected, span
    fn struct_args(
        &mut self,
        head: &PathSeg,
        generics: &[rut_ir::Name],
        dname: IdentId,
        mname: IdentId,
        takes_self: bool,
        expected: Option<TypeId>,
    ) -> TcResult<Vec<TypeId>> {
        let dtext = self.ctx.type_text(dname);
        if !head.generics.is_empty() {
            // the spelled head args are the struct's binders, by arity —
            // the call lane's own text.
            if head.generics.len() != generics.len() {
                self.ctx.err(
                    self.ctx.name_at(head.name),
                    format!(
                        "`{dtext}`<..> takes {} type argument(s), {} given",
                        generics.len(),
                        head.generics.len()
                    ),
                );
                return Err(());
            }
            return Ok(head
                .generics
                .iter()
                .map(|g| self.resolve_type_now(*g))
                .collect());
        }
        if generics.is_empty() {
            return Ok(vec![]);
        }
        if takes_self {
            if let Some(e) = expected {
                if let TyKind::Fn { params, .. } = self.ctx.types.kind(e) {
                    let hit = params
                        .first()
                        .and_then(|p| self.ctx.inst_data.get(p))
                        .filter(|(ed, _)| *ed == dname)
                        .map(|(_, args)| args.clone());
                    if let Some(args) = hit {
                        return Ok(args);
                    }
                }
            }
        }
        self.ctx.err(
            self.ctx.name_at(head.name),
            format!(
                "cannot infer the type arguments for `{dtext}` — spell them (`{dtext}<..>::{}`)",
                self.ctx.method_text(dname, mname)
            ),
        );
        Err(())
    }

    pub(crate) fn load_module_const(
        &mut self,
        init: InFile<ExprRef>,
        ty: TypeId,
        _expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<u16> {
        // the shape gate is the CHECK layer's (`check::inst::compile_module_consts`,
        // the message the book quotes) — this arm never fires on a program
        // that reached codegen. A float literal's exact bit-level negation
        // rides too (the exports fold's `const_lit_bits` law — `-inf`
        // and `-0.0` included; the sign flip, nothing computed).
        let lit = match init.value {
            ExprRef::Lit(lh) => lh.get(self.ctx.ast()).lit.clone(),
            ExprRef::Unary(h) => {
                let n = h.get(self.ctx.ast());
                if n.op != UnOp::Neg {
                    return Err(());
                }
                let ExprRef::Lit(lh) = n.expr else {
                    return Err(());
                };
                match lh.get(self.ctx.ast()).lit.clone() {
                    Lit::Float(b, sfx) => Lit::Float((-f64::from_bits(b)).to_bits(), sfx),
                    _ => return Err(()),
                }
            }
            _ => return Err(()),
        };
        match lit {
            Lit::Int(v, sfx) => {
                // the same default-width law as `load_lit` — module scope
                // gets no free pass
                if sfx.is_none() && v > i32::MAX as u64 {
                    self.ctx.err(sp, format!(
                        "integer literal {v} exceeds the `i32` default — add an explicit suffix like `u64`"
                    ));
                }
                let reg = self.new_reg(ty);
                self.emit(Op::ConstRaw { dst: reg, bits: v }, sp);
                Ok(reg)
            }
            Lit::Float(b, _) => {
                // same f32 narrowing as `load_lit`
                let bits = if ty == TY_F32 {
                    (f64::from_bits(b) as f32 as f64).to_bits()
                } else {
                    b
                };
                let reg = self.new_reg(ty);
                self.emit(Op::ConstRaw { dst: reg, bits }, sp);
                Ok(reg)
            }
            Lit::Bool(v) => {
                let reg = self.new_reg(ty);
                self.emit(
                    Op::ConstRaw {
                        dst: reg,
                        bits: v as u64,
                    },
                    sp,
                );
                Ok(reg)
            }
            Lit::Str(s) => {
                let k = self.konst(ConstVal::Str(s));
                let reg = self.new_reg(TY_STR);
                self.emit(
                    Op::Const {
                        dst: reg,
                        k: k as u32,
                    },
                    sp,
                );
                Ok(reg)
            }
            // `RawStr`/`Nil` are rejected by the same check-layer gate
            Lit::RawStr(_) | Lit::Nil => Err(()),
        }
    }
}
