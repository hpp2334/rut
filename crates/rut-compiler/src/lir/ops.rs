//! Operators (equal widths, traps by default; the wrapping
//! &op family) and assignment: the const law (a `const` binding's
//! direct reassign refuses; writes through stay legal),
//! compound forms, field/index targets.

use super::*;
use crate::check::TcResult;

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// `a == b` / `a != b` for two `?U` registers — the optional compare:
    /// nil equals only nil; two present values compare by `U`'s law. One
    /// optional layer is one `OptCmp`; a `??V` chain composes in
    /// `emit_opt_chain` (an op bakes one flat law and cannot recurse).
    fn emit_opt_cmp(
        &mut self,
        eq: bool,
        dst: Reg,
        opt_ty: TypeId,
        a: Reg,
        b: Reg,
        sp: rut_ast::lexer::span::Span,
    ) {
        let TyKind::Opt { elem: u } = self.ctx.types.kind(opt_ty).clone() else {
            unreachable!("the optional compare on a non-optional type");
        };
        let law = match self.ctx.types.eq_law_of(u) {
            EqLaw::Prim(p) => OptLaw::Prim(p),
            EqLaw::Str => OptLaw::Str,
            EqLaw::Bytes => OptLaw::Bytes,
            EqLaw::Ref => OptLaw::Ref,
            EqLaw::Opt => return self.emit_opt_chain(eq, dst, u, a, b, sp),
        };
        self.emit(Op::OptCmp { eq, dst, a, b, law }, sp.lo);
        self.last_reg = dst;
    }

    /// The optional compare over `??V`: `a == b` is
    /// `a nil ? (b nil) : b nil ? false : a! == b!`. The outer guards are
    /// `RefEq` against the null slot; the peeled registers are compared
    /// by `emit_opt_cmp` again. `dst` is written on every path.
    fn emit_opt_chain(
        &mut self,
        eq: bool,
        dst: Reg,
        v: TypeId,
        a: Reg,
        b: Reg,
        sp: rut_ast::lexer::span::Span,
    ) {
        let null = self.emit_null(sp.lo);
        let a_nil = self.new_reg(TY_BOOL);
        self.emit(
            Op::RefEq {
                eq: true,
                dst: a_nil,
                a,
                b: null,
            },
            sp.lo,
        );
        let b_nil = self.new_reg(TY_BOOL);
        self.emit(
            Op::RefEq {
                eq: true,
                dst: b_nil,
                a: b,
                b: null,
            },
            sp.lo,
        );
        let l_a_nil = self.new_label();
        let l_a_present = self.new_label();
        let l_one_nil = self.new_label();
        let l_both = self.new_label();
        let l_end = self.new_label();
        self.br(a_nil, l_a_nil, l_a_present);
        // a is nil: the answer is `(b == nil) == eq`
        self.bind(l_a_nil);
        self.emit(
            Op::RefEq {
                eq,
                dst,
                a: b,
                b: null,
            },
            sp.lo,
        );
        self.jmp(l_end);
        self.bind(l_a_present);
        self.br(b_nil, l_one_nil, l_both);
        // exactly one is nil: `!eq`
        self.bind(l_one_nil);
        self.emit(
            Op::ConstRaw {
                dst,
                bits: (!eq) as u64,
            },
            sp.lo,
        );
        self.jmp(l_end);
        // both present: compare the peeled `?V` values
        self.bind(l_both);
        let repr = self.ctx.types.repr_of(v);
        let pa = self.new_reg(v);
        self.emit(
            Op::GetF {
                dst: pa,
                obj: a,
                field: 0,
                repr,
            },
            sp.lo,
        );
        let pb = self.new_reg(v);
        self.emit(
            Op::GetF {
                dst: pb,
                obj: b,
                field: 0,
                repr,
            },
            sp.lo,
        );
        self.emit_opt_cmp(eq, dst, v, pa, pb, sp);
        self.last_reg = dst;
        self.bind(l_end);
    }

    // ---- operators (equal widths; traps by default) ----

    pub(crate) fn compile_binary(
        &mut self,
        _node: ExprRef,
        op: rut_ast::BinOp,
        lhs: ExprRef,
        rhs: ExprRef,
        expected: Option<TypeId>,
        sp: rut_ast::lexer::span::Span,
    ) -> TcResult<TypeId> {
        use rut_ast::BinOp::*;
        if matches!(op, And | Or) {
            return self.compile_shortcircuit(op, lhs, rhs, sp);
        }
        // bidirectional unification: an expected type from the
        // enclosing position (return/assignment/argument) seeds the lhs, then
        // rhs adapts to the lhs. Without it, `1.0 / x as f64` and unannotated
        // `4.0 * pi` would default the lhs to f32 and mismatch.
        // `==`/`!=` EXCLUDE the seed: the comparison's result is `bool`, and
        // seeding an operand with it would funnel a `?bool` lhs into its
        // payload before the null-test sees the nullable (`if (b == nil)`,
        // the store's lane probes) — the operands type by the shapes at
        // hand, the pointer-vs-pointee law below decides. The seed sees
        // through one nullable layer (numeric_hint): a `?T` store hint
        // seeds the PAYLOAD — the operand's own peel law decides (the
        // demand), never a silent box-then-peel around the operator.
        let seed = if matches!(op, Eq | Ne) {
            None
        } else {
            self.numeric_hint(expected)
        };
        let lt = self.compile_expr(lhs, seed)?;
        let lhs_reg = self.last_reg;
        // the typeid-const mark: the lhs compile ended on a `typeid T`
        // Const producing exactly this register?
        let lhs_tid = self.typeid_tail;
        // arithmetic/ordinal: a nullable lhs demands the assert —
        // the law, one site (`m + 1` on `m: ?i32` spells `m! + 1`).
        // The rhs demands through the funnel's own arm. `==`/`!=`
        // keep the pointer-vs-pointee law below.
        if !matches!(op, Eq | Ne) {
            self.demand_assert(lt, sp)?;
        }
        // the rhs hint: an expected `?T` boxes values at let/arg/return/
        // field-store positions, but a `==` operand is NOT such a position.
        // The null-slot compare keeps its hint — the `nil` literal types
        // as the nullable itself (`f == nil`, THE guard). Every other
        // `==` rhs compiles WITHOUT a hint: the old paylee hint peeled a
        // nullable rhs through the funnel (the `?T == ?T` compare must
        // stay) or would now demand there; the mixed verdict below
        // decides the paylee rhs honestly.
        let rhs_is_nil = match rhs {
            ExprRef::Lit(lh) => matches!(lh.get(self.ctx.ast).lit, Lit::Nil),
            _ => false,
        };
        let rhs_hint = match (op, self.ctx.types.kind(lt).clone()) {
            (Eq | Ne, TyKind::Opt { .. }) => rhs_is_nil.then_some(lt),
            _ => Some(lt),
        };
        let rt_ = self.compile_expr(rhs, rhs_hint)?;
        let rhs_reg = self.last_reg;
        // snapshot the typeid-const marks BEFORE anything else can
        // emit: lhs's mark survived only if the rhs compile left the
        // lhs register's Const as the defining op of the whole lhs side
        // (any op after it cleared the tail — conservative)
        let lhs_mark = lhs_tid.filter(|(r, _)| *r == lhs_reg);
        let rhs_mark = self.typeid_tail.filter(|(r, _)| *r == rhs_reg);
        // `==`/`!=`: a paylee rhs against a nullable lhs is the MIXED
        // compare — the law: the lhs never peels, the assert is the
        // author's to spell (`f! == t`). A nullable rhs (the shared-cell
        // compare, `?T == ?T`) and the nil literal (the null-slot
        // compare) equal the lhs type and pass untouched.
        if matches!(op, Eq | Ne) && rt_ != lt {
            if let TyKind::Opt { elem } = self.ctx.types.kind(lt).clone() {
                if rt_ == elem {
                    self.demand_assert(lt, sp)?;
                }
            }
        }
        // the quiet-audit law: a poison operand already diagnosed at
        // its own failure — the equal-width verdict against `<err>`
        // would read as a false second error (the poison is inert:
        // either side skips the verdict)
        if lt != rt_ && !self.ctx.ty_is_err(lt) && !self.ctx.ty_is_err(rt_) {
            self.ctx.err(
                sp,
                format!(
                    "operands must have equal width: `{}` vs `{}` — convert first",
                    self.ctx.type_name(lt),
                    self.ctx.type_name(rt_)
                ),
            );
            return Err(());
        }
        let ty = lt;
        match op {
            Eq | Ne => {
                // the `==` law — `TypeTable::eq_law_of` is its one home:
                // primitives by value, text by content, every other type
                // by reference. An optional is exactly `T | nil`: the
                // guard is the null-slot test, everything else the
                // optional compare.
                let eq = op == Eq;
                let dst = self.new_reg(TY_BOOL);
                // the typeid-comparison fold: BOTH operands are
                // `typeid` constants — the static type question answers
                // at compile time (`typeid T == typeid U`). The fold
                // re-marks the pruning tail (mark_cond_fold), so the if
                // lowerings drop the dead arm per instantiation —
                // `calc::sqrt<T>`'s dispatch. Mirror rows of one
                // instantiation (distinct ids pre-link, one row at
                // link) fold through same_ty — the same answer the
                // linked runtime compare would give. A template
                // placeholder side keeps the runtime compare: the
                // template body compiles ONCE for every T, and the
                // materialization remaps both const rows through the
                // substitution — a baked fold there would prune the arm
                // that another instantiation needs.
                if let (Some((_, a)), Some((_, b))) = (lhs_mark, rhs_mark) {
                    if !self.ctx.is_template_param(a) && !self.ctx.is_template_param(b) {
                        let bits = self.same_ty(a, b) == eq;
                        self.emit(
                            Op::ConstRaw {
                                dst,
                                bits: bits as u64,
                            },
                            sp.lo,
                        );
                        self.mark_cond_fold(dst, bits);
                        return Ok(TY_BOOL);
                    }
                }
                match self.ctx.types.eq_law_of(ty) {
                    EqLaw::Prim(p) => {
                        let cop = if eq { CmpOp::Eq } else { CmpOp::Ne };
                        self.emit(cmpop(cop, p, dst, lhs_reg, rhs_reg), sp.lo);
                    }
                    EqLaw::Str => {
                        self.emit(
                            Op::StrCmp {
                                eq,
                                dst,
                                a: lhs_reg,
                                b: rhs_reg,
                            },
                            sp.lo,
                        );
                    }
                    EqLaw::Bytes => {
                        self.emit(
                            Op::ArrayCmp {
                                eq,
                                dst,
                                a: lhs_reg,
                                b: rhs_reg,
                            },
                            sp.lo,
                        );
                    }
                    EqLaw::Ref => {
                        self.emit(
                            Op::RefEq {
                                eq,
                                dst,
                                a: lhs_reg,
                                b: rhs_reg,
                            },
                            sp.lo,
                        );
                    }
                    EqLaw::Opt => {
                        if rhs_is_nil {
                            // the guard — the null-slot test
                            self.emit(
                                Op::RefEq {
                                    eq,
                                    dst,
                                    a: lhs_reg,
                                    b: rhs_reg,
                                },
                                sp.lo,
                            );
                        } else {
                            self.emit_opt_cmp(eq, dst, ty, lhs_reg, rhs_reg, sp);
                        }
                    }
                }
                Ok(TY_BOOL)
            }
            Lt | Gt | Le | Ge => {
                let prim = if let TyKind::Prim(p) = self.ctx.types.kind(ty) {
                    Some(*p)
                } else {
                    None
                };
                let Some(prim) = prim else {
                    // the quiet-audit law: the poison row has no prims
                    // to consult — silent
                    if !self.ctx.ty_is_err(ty) {
                        self.ctx.err(
                            sp,
                            format!(
                                "ordering comparisons need numbers — `{}` has none",
                                self.ctx.type_name(ty)
                            ),
                        );
                    }
                    return Err(());
                };
                let cmp = match op {
                    Lt => CmpOp::Lt,
                    Gt => CmpOp::Gt,
                    Le => CmpOp::Le,
                    _ => CmpOp::Ge,
                };
                let dst = self.new_reg(TY_BOOL);
                self.emit(cmpop(cmp, prim, dst, lhs_reg, rhs_reg), sp.lo);
                Ok(TY_BOOL)
            }
            Add | Sub | Mul | Div | Mod => {
                let prim = if let TyKind::Prim(p) = self.ctx.types.kind(ty) {
                    Some(*p)
                } else {
                    None
                };
                let Some(prim) = prim.filter(|p| p.is_int() || p.is_float()) else {
                    // the quiet-audit law: the poison row is silent
                    if !self.ctx.ty_is_err(ty) {
                        self.ctx.err(
                            sp,
                            format!(
                                "arithmetic needs numbers — found `{}`",
                                self.ctx.type_name(ty)
                            ),
                        );
                    }
                    return Err(());
                };
                let aop = match op {
                    Add => ArithOp::Add,
                    Sub => ArithOp::Sub,
                    Mul => ArithOp::Mul,
                    Div => ArithOp::Div,
                    _ => ArithOp::Mod,
                };
                let dst = self.new_reg(ty);
                self.emit(arith(aop, prim, dst, lhs_reg, rhs_reg), sp.lo);
                Ok(ty)
            }
            BitAnd | BitOr | BitXor | Shl | Shr => {
                let prim = if let TyKind::Prim(p) = self.ctx.types.kind(ty) {
                    Some(*p)
                } else {
                    None
                };
                let Some(prim) = prim.filter(|p| p.is_int()) else {
                    // the quiet-audit law: the poison row is silent
                    if !self.ctx.ty_is_err(ty) {
                        self.ctx.err(
                            sp,
                            format!(
                                "bit operations need integers — found `{}`",
                                self.ctx.type_name(ty)
                            ),
                        );
                    }
                    return Err(());
                };
                let bop = match op {
                    BitAnd => BitOp::And,
                    BitOr => BitOp::Or,
                    BitXor => BitOp::Xor,
                    Shl => BitOp::Shl,
                    _ => BitOp::Shr,
                };
                let dst = self.new_reg(ty);
                self.emit(bitop(bop, prim, dst, lhs_reg, rhs_reg), sp.lo);
                Ok(ty)
            }
            And | Or => unreachable!(),
        }
    }

    pub(crate) fn compile_shortcircuit(
        &mut self,
        op: rut_ast::BinOp,
        lhs: ExprRef,
        rhs: ExprRef,
        sp: rut_ast::lexer::span::Span,
    ) -> TcResult<TypeId> {
        let lt = self.compile_expr(lhs, Some(TY_BOOL))?;
        if lt != TY_BOOL && !self.ctx.ty_is_err(lt) {
            // the quiet-audit law: a poison operand skips the verdict
            self.ctx.err(
                sp,
                format!(
                    "`&&`/`||` need `bool` operands, found `{}`",
                    self.ctx.type_name(lt)
                ),
            );
        }
        let lreg = self.last_reg;
        let dst = self.new_reg(TY_BOOL);
        // short-circuit: `&&` false short-circuits; `||` true short-circuits.
        // The rhs's CODE sits under l_rhs, so it only evaluates (or traps)
        // on the path that needs it; each path writes the result into dst.
        let l_short = self.new_label(); // value already decided here
        let l_rhs = self.new_label();
        let l_end = self.new_label();
        match op {
            rut_ast::BinOp::And => self.br(lreg, l_rhs, l_short),
            _ => self.br(lreg, l_short, l_rhs),
        }
        self.bind(l_short);
        let short_reg = self.new_reg(TY_BOOL);
        let is_and = op == rut_ast::BinOp::And;
        self.emit(
            Op::ConstRaw {
                dst: short_reg,
                bits: (!is_and) as u64,
            },
            sp.lo,
        );
        self.emit(
            Op::Mov {
                dst,
                src: short_reg,
            },
            sp.lo,
        );
        self.jmp(l_end);
        self.bind(l_rhs);
        let rt_ = self.compile_expr(rhs, Some(TY_BOOL))?;
        if rt_ != TY_BOOL && !self.ctx.ty_is_err(rt_) {
            // the quiet-audit law: a poison operand skips the verdict
            self.ctx.err(
                sp,
                format!(
                    "`&&`/`||` need `bool` operands, found `{}`",
                    self.ctx.type_name(rt_)
                ),
            );
        }
        self.emit(
            Op::Mov {
                dst,
                src: self.last_reg,
            },
            sp.lo,
        );
        self.bind(l_end);
        // the value lives in `dst`; move it out so last_reg holds it
        let out = self.new_reg(TY_BOOL);
        self.emit(Op::Mov { dst: out, src: dst }, sp.lo);
        Ok(TY_BOOL)
    }

    // ---- assignment (the const law) ----

    pub(crate) fn compile_assign(
        &mut self,
        _node: ExprRef,
        op: Option<rut_ast::BinOp>,
        target: ExprRef,
        value: ExprRef,
        sp: rut_ast::lexer::span::Span,
    ) -> TcResult<()> {
        let target_segs: Option<Vec<PathSeg>> = match target {
            ExprRef::Path(h) => Some(h.get(self.ctx.ast).segs.clone()),
            _ => None,
        };
        if let Some(segs) = target_segs {
            if segs.len() >= 2 {
                // `p.x = 4`: the head must be a local; build the GetF chain,
                // assign the last field
                if segs[0].generics.is_empty() {
                    if let Some(l) = self.lookup(segs[0].name.ident).cloned() {
                        // the chain head: a promoted binding loads its
                        // shared cell's value first (the capture law's
                        // accessor); an ordinary one chains off its
                        // register raw, as before. The const law is
                        // SHALLOW: writes through the binding are not
                        // the binding's own reassignment — no head
                        // check here.
                        let mut cur = if l.cell.is_some() {
                            self.read_local(&l, sp.lo)
                        } else {
                            l.reg
                        };
                        let mut cur_ty = l.ty;
                        // the law: the chain never peels — a nullable
                        // head demands the assert (`f!.x = 4`; the
                        // assert rides the chain head)
                        self.demand_assert(cur_ty, sp)?;
                        for seg in &segs[1..segs.len() - 1] {
                            // the law: a nullable mid-chain demands the
                            // assert at its own layer (`p!.next!.f = v`)
                            self.demand_assert(cur_ty, sp)?;
                            let TyKind::Struct { fields } = self.ctx.types.kind(cur_ty).clone()
                            else {
                                // the quiet-audit law: a poison chain
                                // head (or a poison mid-chain field)
                                // already diagnosed at its own failure —
                                // the non-record verdict stays silent
                                if !self.ctx.ty_is_err(cur_ty) {
                                    self.ctx.err(sp, "field assignment through a non-record");
                                }
                                return Err(());
                            };
                            let Some(fidx) =
                                fields.iter().position(|f| f.name.id == seg.name.ident)
                            else {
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
                            // the visibility law rides each GetF hop too
                            if let Some(msg) = self.ctx.field_vis_err(
                                cur_ty,
                                seg.name.ident,
                                self.ctx.spelling(seg.name),
                            ) {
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
                                sp.lo,
                            );
                            cur = dst;
                            cur_ty = fty;
                        }
                        let last = &segs[segs.len() - 1];
                        let TyKind::Struct { fields } = self.ctx.types.kind(cur_ty).clone() else {
                            // the quiet-audit law: a poison chain is silent
                            if !self.ctx.ty_is_err(cur_ty) {
                                self.ctx.err(sp, "field assignment through a non-record");
                            }
                            return Err(());
                        };
                        let Some(fidx) = fields.iter().position(|f| f.name.id == last.name.ident)
                        else {
                            self.ctx.err(
                                sp,
                                format!(
                                    "`{}` has no field `{}`",
                                    self.ctx.type_name(cur_ty),
                                    self.ctx.spelling(last.name)
                                ),
                            );
                            return Err(());
                        };
                        // the final SetF target takes the dial: the WRITE
                        // is the visibility's test; then THE CONST FIELD
                        // LAW's gate — placed before `match op`, so plain
                        // `=` and compound `op=` refuse identically
                        if let Some(msg) = self.ctx.field_vis_err(
                            cur_ty,
                            last.name.ident,
                            self.ctx.spelling(last.name),
                        ) {
                            self.ctx.err(sp, msg);
                            return Err(());
                        }
                        if let Some(msg) = self.ctx.field_write_err(cur_ty, last.name.ident) {
                            self.ctx.err(sp, msg);
                            return Err(());
                        }
                        let fty = fields[fidx].ty;
                        match op {
                            None => {
                                let t = self.compile_expr(value, Some(fty))?;
                                // the quiet-audit law: a poison field
                                // (or a poison value) skips the verdict
                                if !self.same_ty(t, fty)
                                    && !self.ctx.ty_is_err(t)
                                    && !self.ctx.ty_is_err(fty)
                                {
                                    self.ctx.err(sp, "field assignment type mismatch");
                                }
                                self.emit(
                                    Op::SetF {
                                        obj: cur,
                                        field: fidx as u32,
                                        val: self.last_reg,
                                        repr: self.ctx.types.repr_of(fty),
                                    },
                                    sp.lo,
                                );
                            }
                            Some(bin) => {
                                let cur_v = self.new_reg(fty);
                                self.emit(
                                    Op::GetF {
                                        dst: cur_v,
                                        obj: cur,
                                        field: fidx as u32,
                                        repr: self.ctx.types.repr_of(fty),
                                    },
                                    sp.lo,
                                );
                                // the law: the accumulator never
                                // peels — a `?T` field's compound
                                // assign demands the assert first
                                self.demand_assert(fty, sp)?;
                                let cty = fty;
                                let t = self.compile_expr(value, Some(cty))?;
                                // the quiet-audit law: a poison field
                                // (or a poison value) skips the verdict
                                if !self.same_ty(t, cty)
                                    && !self.ctx.ty_is_err(t)
                                    && !self.ctx.ty_is_err(cty)
                                {
                                    self.ctx.err(sp, "assignment type mismatch");
                                }
                                let val_reg = self.last_reg;
                                let res = self.new_reg(cty);
                                self.emit_compound(bin, cty, cur_v, val_reg, res, sp)?;
                                let res = self.coerce_to(cty, fty, res, sp.lo);
                                self.emit(
                                    Op::SetF {
                                        obj: cur,
                                        field: fidx as u32,
                                        val: res,
                                        repr: self.ctx.types.repr_of(fty),
                                    },
                                    sp.lo,
                                );
                            }
                        }
                        return Ok(());
                    }
                }
                self.ctx.err(sp, "invalid assignment target");
                Err(())
            } else if segs.len() == 1 {
                let name_sp = segs[0].name;
                let name = name_sp.ident;
                let Some(l) = self.lookup(name).cloned() else {
                    if self.ctx.poisoned(name) {
                        return Err(()); // the failed `let` is already diagnosed
                    }
                    self.ctx
                        .err(sp, format!("unknown name `{}`", self.ctx.spelling(name_sp)));
                    return Err(());
                };
                if l.is_const {
                    // the const law: the DIRECT reassign lane is the
                    // only error — `x = ..` on a `const` binding.
                    self.ctx.err(
                        sp,
                        format!(
                            "cannot reassign `{}` — a `const` binding is not reassignable",
                            self.ctx.spelling(name_sp)
                        ),
                    );
                    return Err(());
                }
                match op {
                    None => {
                        // `s = f"{s}{..}"` builds into `s` in place (amortized
                        // growth, no copy of the growing prefix each step);
                        // see `compile_fstr_into`. A promoted binding skips
                        // the in-place form: the concat must land in the
                        // cell, not in the register that holds the cell.
                        if l.cell.is_none()
                            && l.ty == TY_STR
                            && self.try_accumulate_fstr(value, name, l.reg, sp)?
                        {
                            return Ok(());
                        }
                        let t = self.compile_expr(value, Some(l.ty))?;
                        // implicit widening at the assignment:
                        // a concrete value coerces to a trait-typed binding
                        if !self.widens_val(value, t, l.ty) {
                            self.ctx.err(
                                sp,
                                format!(
                                    "assignment type mismatch: `{}` vs `{}`",
                                    self.ctx.type_name(l.ty),
                                    self.ctx.type_name(t)
                                ),
                            );
                        }
                        // concrete → slot widening boxes scalars (the slot
                        // ABI): the binding always holds a cell
                        self.widen_to_slot(t, l.ty, sp.lo);
                        // the capture law's write path: a promoted
                        // binding stores into its shared cell (`SetF`),
                        // an ordinary one takes the value's handle (the
                        // sharing law — a share, never a copy)
                        let src = self.last_reg;
                        self.write_local(name, src, sp.lo);
                        // origin counting: a concrete value
                        // re-pins the origin; anything else erases it —
                        // a stale origin could statically bind the WRONG
                        // impl, which must be unrepresentable
                        let origins = if t != l.ty
                            && !matches!(self.ctx.types.kind(t), TyKind::IfaceObj { .. })
                        {
                            vec![t]
                        } else {
                            Vec::new()
                        };
                        self.set_origins(name, origins);
                        // async weave: mirror the write into
                        // the frame cell — the park's ret releases
                        // registers, the fields are what survive
                        self.mirror_local(name, sp.lo);
                    }
                    Some(bin) => {
                        // compound form: the accumulator reads through
                        // the capture law's accessor, the result stores
                        // through the write path
                        let cur = self.read_local(&l, sp.lo);
                        let t = self.compile_expr(value, Some(l.ty))?;
                        // the quiet-audit law: a poison binding skips
                        // the verdict (the plain form above rides the
                        // widens door, already silent)
                        if t != l.ty && !self.ctx.ty_is_err(t) && !self.ctx.ty_is_err(l.ty) {
                            self.ctx.err(
                                sp,
                                format!(
                                    "assignment type mismatch: `{}` vs `{}`",
                                    self.ctx.type_name(l.ty),
                                    self.ctx.type_name(t)
                                ),
                            );
                        }
                        let val_reg = self.last_reg;
                        let res = self.new_reg(l.ty);
                        self.emit_compound(bin, l.ty, cur, val_reg, res, sp)?;
                        // res is freshly computed (arith) — a handle move
                        self.write_local(name, res, sp.lo);
                        // async weave: mirror the write (above)
                        self.mirror_local(name, sp.lo);
                    }
                }
                Ok(())
            } else {
                self.ctx.err(sp, "invalid assignment target");
                Err(())
            }
        } else if let ExprRef::Field(fh) = target {
            let (recv, name_sp) = {
                let f = fh.get(self.ctx.ast);
                (f.recv, f.name)
            };
            let name = name_sp.ident;
            let rt = self.compile_expr(recv, None)?;
            let rreg = self.last_reg;
            // the law: the write never peels — `p.f = ..` through a
            // nullable demands the assert (`p!.f = ..`, the assert
            // rides the chain head)
            self.demand_assert(rt, sp)?;
            // the quiet-audit law (receiver silence): a field WRITE on
            // the poison row resolves nothing, diagnoses nothing
            if self.ctx.ty_is_err(rt) {
                return Err(());
            }
            let TyKind::Struct { fields } = self.ctx.types.kind(rt).clone() else {
                self.ctx.err(sp, "field assignment needs a struct receiver");
                return Err(());
            };
            let Some(fidx) = fields.iter().position(|f| f.name.id == name) else {
                self.ctx.err(
                    sp,
                    format!(
                        "`{}` has no field `{}`",
                        self.ctx.type_name(rt),
                        self.ctx.spelling(name_sp)
                    ),
                );
                return Err(());
            };
            // the member-visibility law: the postfix write takes the
            // dial like the path form (structs exempt by law); then THE
            // CONST FIELD LAW's gate — before `match op`, so `=` and
            // `op=` refuse identically
            if let Some(msg) = self.ctx.field_vis_err(rt, name, self.ctx.spelling(name_sp)) {
                self.ctx.err(sp, msg);
                return Err(());
            }
            if let Some(msg) = self.ctx.field_write_err(rt, name) {
                self.ctx.err(sp, msg);
                return Err(());
            }
            let fty = fields[fidx].ty;
            match op {
                None => {
                    let t = self.compile_expr(value, Some(fty))?;
                    // the quiet-audit law: a poison field (or a poison
                    // value) skips the verdict
                    if !self.same_ty(t, fty) && !self.ctx.ty_is_err(t) && !self.ctx.ty_is_err(fty) {
                        self.ctx.err(sp, "field assignment type mismatch");
                    }
                    self.emit(
                        Op::SetF {
                            obj: rreg,
                            field: fidx as u32,
                            val: self.last_reg,
                            repr: self.ctx.types.repr_of(fty),
                        },
                        sp.lo,
                    );
                }
                Some(bin) => {
                    let cur = self.new_reg(fty);
                    self.emit(
                        Op::GetF {
                            dst: cur,
                            obj: rreg,
                            field: fidx as u32,
                            repr: self.ctx.types.repr_of(fty),
                        },
                        sp.lo,
                    );
                    // the law: the accumulator never peels — a
                    // `?T` field's compound assign demands the
                    // assert first
                    self.demand_assert(fty, sp)?;
                    let cty = fty;
                    let t = self.compile_expr(value, Some(cty))?;
                    // the quiet-audit law: a poison field (or a poison
                    // value) skips the verdict
                    if !self.same_ty(t, cty) && !self.ctx.ty_is_err(t) && !self.ctx.ty_is_err(cty) {
                        self.ctx.err(sp, "assignment type mismatch");
                    }
                    let val_reg = self.last_reg;
                    let res = self.new_reg(cty);
                    self.emit_compound(bin, cty, cur, val_reg, res, sp)?;
                    let res = self.coerce_to(cty, fty, res, sp.lo);
                    self.emit(
                        Op::SetF {
                            obj: rreg,
                            field: fidx as u32,
                            val: res,
                            repr: self.ctx.types.repr_of(fty),
                        },
                        sp.lo,
                    );
                }
            }
            Ok(())
        } else if let ExprRef::Index(ih) = target {
            let (recv, idx) = {
                let f = ih.get(self.ctx.ast);
                (f.recv, f.idx)
            };
            let rt = self.compile_expr(recv, None)?;
            let rreg = self.last_reg;
            // the law: the indexee never peels — `xs[i] = ..` through
            // a nullable demands the assert (`xs![i] = ..`)
            self.demand_assert(rt, sp)?;
            // the quiet-audit law: a poison indexee already diagnosed at
            // its own failure — the sequence verdict stays silent
            if self.ctx.ty_is_err(rt) {
                return Err(());
            }
            // a map target is the keyed table: the index is `K`, the
            // written value is `V`. The write is exactly `put` (the
            // unit map takes the key alone); a compound is exactly
            // `t[k] = t[k]! op v` — the ordinary `?V` assert, the
            // operator on `V`, the `MakeOpt` box, the `TablePut`.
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
                match op {
                    None => {
                        let t = self.compile_expr(value, Some(val))?;
                        if !self.ctx.spells_same(t, val)
                            && !self.ctx.ty_is_err(t)
                            && !self.ctx.ty_is_err(val)
                        {
                            self.ctx.err(
                                sp,
                                format!(
                                    "map value is `{}`, found `{}`",
                                    self.ctx.type_name(val),
                                    self.ctx.type_name(t)
                                ),
                            );
                        }
                        let mut argv = vec![kreg];
                        if val != TY_NIL {
                            let vreg = self.last_reg;
                            let opt = self.ctx.mk_opt(val);
                            let box_reg = self.new_reg(opt);
                            self.emit(
                                Op::MakeOpt {
                                    dst: box_reg,
                                    src: vreg,
                                    ty: opt,
                                },
                                sp.lo,
                            );
                            argv.push(box_reg);
                        }
                        let (argv_off, argc) = self.pool_args(&argv);
                        self.emit(
                            Op::CallNat {
                                nat: Nat::TablePut,
                                recv: rreg,
                                argv_off,
                                argc,
                                dst: NOREG,
                            },
                            sp.lo,
                        );
                    }
                    Some(bin) => {
                        if val == TY_NIL {
                            self.ctx.err(sp, "a unit map has no value to compound");
                            return Err(());
                        }
                        // the read half: `TableGet` answers the stored
                        // `?V`; the ordinary assert peels it (a missing
                        // key traps `NilDeref` at the map index)
                        let opt = self.ctx.mk_opt(val);
                        let box_reg = self.new_reg(opt);
                        {
                            let (argv_off, argc) = self.pool_args(&[kreg]);
                            self.emit(
                                Op::CallNat {
                                    nat: Nat::TableGet,
                                    recv: rreg,
                                    argv_off,
                                    argc,
                                    dst: box_reg,
                                },
                                sp.lo,
                            );
                        }
                        let (payload_ty, payload) = self.deref_one(opt, box_reg, sp)?;
                        let t = self.compile_expr(value, Some(val))?;
                        if !self.ctx.spells_same(t, val)
                            && !self.ctx.ty_is_err(t)
                            && !self.ctx.ty_is_err(val)
                        {
                            self.ctx.err(
                                sp,
                                format!(
                                    "map value is `{}`, found `{}`",
                                    self.ctx.type_name(val),
                                    self.ctx.type_name(t)
                                ),
                            );
                        }
                        let val_reg = self.last_reg;
                        let res = self.new_reg(payload_ty);
                        self.emit_compound(bin, payload_ty, payload, val_reg, res, sp)?;
                        let boxed = self.new_reg(opt);
                        self.emit(
                            Op::MakeOpt {
                                dst: boxed,
                                src: res,
                                ty: opt,
                            },
                            sp.lo,
                        );
                        let (argv_off, argc) = self.pool_args(&[kreg, boxed]);
                        self.emit(
                            Op::CallNat {
                                nat: Nat::TablePut,
                                recv: rreg,
                                argv_off,
                                argc,
                                dst: NOREG,
                            },
                            sp.lo,
                        );
                    }
                }
                return Ok(());
            }
            let Some(info) = self.slice_info(rt) else {
                self.ctx.err(
                    sp,
                    format!(
                        "index assignment needs a sequence ([T]) — found `{}`",
                        self.ctx.type_name(rt)
                    ),
                );
                return Err(());
            };
            let elem = info.elem;
            let it = self.compile_expr(idx, Some(TY_I32))?;
            if it != TY_I32 && !self.ctx.ty_is_err(it) {
                self.ctx.err(sp, "index must be i32");
            }
            let ireg = self.last_reg;
            match op {
                None => {
                    let t = self.compile_expr(value, Some(elem))?;
                    // the quiet-audit law: a poison element skips the verdict
                    if !self.same_ty(t, elem) && !self.ctx.ty_is_err(t) && !self.ctx.ty_is_err(elem)
                    {
                        self.ctx.err(sp, "element assignment type mismatch");
                    }
                    let vreg = self.last_reg;
                    self.emit_slice_set(rreg, ireg, vreg, &info, sp.lo)?;
                }
                Some(bin) => {
                    let cur = self.emit_slice_get(rreg, ireg, &info, sp.lo)?;
                    // the law: the accumulator never peels — a
                    // `?T` element's compound assign demands the
                    // assert first
                    self.demand_assert(elem, sp)?;
                    let cty = elem;
                    let t = self.compile_expr(value, Some(cty))?;
                    // the quiet-audit law: a poison element skips the verdict
                    if !self.same_ty(t, cty) && !self.ctx.ty_is_err(t) && !self.ctx.ty_is_err(cty) {
                        self.ctx.err(sp, "element assignment type mismatch");
                    }
                    let val_reg = self.last_reg;
                    let res = self.new_reg(cty);
                    self.emit_compound(bin, cty, cur, val_reg, res, sp)?;
                    let res = self.coerce_to(cty, elem, res, sp.lo);
                    self.emit_slice_set(rreg, ireg, res, &info, sp.lo)?;
                }
            }
            Ok(())
        } else {
            self.ctx.err(sp, "invalid assignment target");
            Err(())
        }
    }

    /// Validate a compound-assignment operator against `ty`, answering
    /// the primitive it computes on. The quiet-audit law: the poison
    /// row is silent. Shared by the lowering emitter and the Phase 2
    /// map type check (which must not emit the op).
    fn compound_prim(
        &mut self,
        bin: rut_ast::BinOp,
        ty: TypeId,
        sp: rut_ast::lexer::span::Span,
    ) -> TcResult<PrimTy> {
        use rut_ast::BinOp::*;
        let prim = if let TyKind::Prim(p) = self.ctx.types.kind(ty) {
            Some(*p)
        } else {
            None
        };
        match bin {
            Add | Sub | Mul | Div | Mod => {
                let Some(prim) = prim.filter(|p| p.is_int() || p.is_float()) else {
                    // the quiet-audit law: the poison row is silent
                    if !self.ctx.ty_is_err(ty) {
                        self.ctx.err(
                            sp,
                            format!(
                                "arithmetic needs numbers — found `{}`",
                                self.ctx.type_name(ty)
                            ),
                        );
                    }
                    return Err(());
                };
                Ok(prim)
            }
            BitAnd | BitOr | BitXor | Shl | Shr => {
                let Some(prim) = prim.filter(|p| p.is_int()) else {
                    // the quiet-audit law: the poison row is silent
                    if !self.ctx.ty_is_err(ty) {
                        self.ctx.err(
                            sp,
                            format!(
                                "bit operations need integers — found `{}`",
                                self.ctx.type_name(ty)
                            ),
                        );
                    }
                    return Err(());
                };
                Ok(prim)
            }
            And | Or | Eq | Ne | Lt | Gt | Le | Ge => {
                self.ctx
                    .err(sp, "this operator has no compound-assignment form");
                Err(())
            }
        }
    }

    pub(crate) fn emit_compound(
        &mut self,
        bin: rut_ast::BinOp,
        ty: TypeId,
        a: u16,
        b: u16,
        dst: u16,
        sp: rut_ast::lexer::span::Span,
    ) -> TcResult<()> {
        use rut_ast::BinOp::*;
        let prim = self.compound_prim(bin, ty, sp)?;
        match bin {
            Add | Sub | Mul | Div | Mod => {
                let aop = match bin {
                    Add => ArithOp::Add,
                    Sub => ArithOp::Sub,
                    Mul => ArithOp::Mul,
                    Div => ArithOp::Div,
                    _ => ArithOp::Mod,
                };
                self.emit(arith(aop, prim, dst, a, b), sp.lo);
            }
            BitAnd | BitOr | BitXor | Shl | Shr => {
                let bop = match bin {
                    BitAnd => BitOp::And,
                    BitOr => BitOp::Or,
                    BitXor => BitOp::Xor,
                    Shl => BitOp::Shl,
                    _ => BitOp::Shr,
                };
                self.emit(bitop(bop, prim, dst, a, b), sp.lo);
            }
            // `compound_prim` already refused this family
            And | Or | Eq | Ne | Lt | Gt | Le | Ge => unreachable!(),
        }
        Ok(())
    }

    pub(crate) fn check_formattable(
        &mut self,
        ty: TypeId,
        sp: rut_ast::lexer::span::Span,
    ) -> TcResult<()> {
        // the quiet-audit law: a poison interpolation already diagnosed
        // at its own failure — the formattable verdict stays silent
        if self.ctx.ty_is_err(ty) {
            return Ok(());
        }
        // Table: ints, floats, bool, char, string, enum
        match self.ctx.types.kind(ty) {
            TyKind::Prim(_) | TyKind::Str | TyKind::Enum { .. } => Ok(()),
            _ => {
                self.ctx.err(sp, format!(
                    "`{}` is not formattable inside f\"...\" — use `debug.str(x)` or a `to_string()` method",
                    self.ctx.type_name(ty)
                ));
                Err(())
            }
        }
    }
}
