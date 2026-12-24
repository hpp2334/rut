//! Operators (equal widths, traps by default; the wrapping
//! `&op` family): the binary operators, the short-circuit
//! forms, and the optional compare.

use super::*;
use crate::pkg::state::TcResult;

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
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
        sp: ModuleFileSpan,
    ) {
        let TyKind::Opt { elem: u } = self.types.table().kind(opt_ty).clone() else {
            unreachable!("the optional compare on a non-optional type");
        };
        let law = match self.types.table().eq_law_of(u) {
            EqLaw::Prim(p) => OptLaw::Prim(p),
            EqLaw::Str => OptLaw::Str,
            EqLaw::Bytes => OptLaw::Bytes,
            EqLaw::Ref => OptLaw::Ref,
            EqLaw::Opt => return self.emit_opt_chain(eq, dst, u, a, b, sp),
        };
        self.emit(Op::OptCmp { eq, dst, a, b, law }, sp);
        self.code.set_last_reg(dst);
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
        sp: ModuleFileSpan,
    ) {
        let null = self.emit_null(sp);
        let a_nil = self.new_reg(TY_BOOL);
        self.emit(
            Op::RefEq {
                eq: true,
                dst: a_nil,
                a,
                b: null,
            },
            sp,
        );
        let b_nil = self.new_reg(TY_BOOL);
        self.emit(
            Op::RefEq {
                eq: true,
                dst: b_nil,
                a: b,
                b: null,
            },
            sp,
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
            sp,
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
            sp,
        );
        self.jmp(l_end);
        // both present: compare the peeled `?V` values
        self.bind(l_both);
        let repr = self.types.table().repr_of(v);
        let pa = self.new_reg(v);
        self.emit(
            Op::GetF {
                dst: pa,
                obj: a,
                field: 0,
                repr,
            },
            sp,
        );
        let pb = self.new_reg(v);
        self.emit(
            Op::GetF {
                dst: pb,
                obj: b,
                field: 0,
                repr,
            },
            sp,
        );
        self.emit_opt_cmp(eq, dst, v, pa, pb, sp);
        self.code.set_last_reg(dst);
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
        sp: ModuleFileSpan,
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
        let lhs_reg = self.code.last_reg();
        // the typeid-const mark: the lhs compile ended on a `typeid T`
        // Const producing exactly this register?
        let lhs_tid = self.code.typeid_tail();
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
            ExprRef::Lit(lh) => matches!(lh.get(self.ast()).lit, Lit::Nil),
            _ => false,
        };
        let rhs_hint = match (op, self.types.table().kind(lt).clone()) {
            (Eq | Ne, TyKind::Opt { .. }) => rhs_is_nil.then_some(lt),
            _ => Some(lt),
        };
        let rt_ = self.compile_expr(rhs, rhs_hint)?;
        let rhs_reg = self.code.last_reg();
        // snapshot the typeid-const marks BEFORE anything else can
        // emit: lhs's mark survived only if the rhs compile left the
        // lhs register's Const as the defining op of the whole lhs side
        // (any op after it cleared the tail — conservative)
        let lhs_mark = lhs_tid.filter(|(r, _)| *r == lhs_reg);
        let rhs_mark = self.code.typeid_tail().filter(|(r, _)| *r == rhs_reg);
        // `==`/`!=`: a paylee rhs against a nullable lhs is the MIXED
        // compare — the law: the lhs never peels, the assert is the
        // author's to spell (`f! == t`). A nullable rhs (the shared-cell
        // compare, `?T == ?T`) and the nil literal (the null-slot
        // compare) equal the lhs type and pass untouched.
        if matches!(op, Eq | Ne) && rt_ != lt {
            if let TyKind::Opt { elem } = self.types.table().kind(lt).clone() {
                if rt_ == elem {
                    self.demand_assert(lt, sp)?;
                }
            }
        }
        // the quiet-audit law: a poison operand already diagnosed at
        // its own failure — the equal-width verdict against `<err>`
        // would read as a false second error; the check's placeholder
        // world: a width verdict with a `#<param>` side defers to the
        // instantiating compile (the concrete substitution decides it)
        if lt != rt_ && !self.verdict_deferred(lt, rt_) {
            self.build.err(
                sp,
                format!(
                    "operands must have equal width: `{}` vs `{}` — convert first",
                    self.types.name(lt),
                    self.types.name(rt_)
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
                // linked runtime compare would give. A placeholder
                // side keeps the runtime compare: the generic-body
                // check compiles ONCE against the `#<param>` rows, and
                // a baked fold there would answer for one concrete T.
                if let (Some((_, a)), Some((_, b))) = (lhs_mark, rhs_mark) {
                    // a placeholder side keeps the runtime compare (the
                    // generic-body check compiles once against
                    // `#<param>` rows)
                    if !self.types.is_own_placeholder(a) && !self.types.is_own_placeholder(b) {
                        let bits = (a == b) == eq;
                        self.emit(
                            Op::ConstRaw {
                                dst,
                                bits: bits as u64,
                            },
                            sp,
                        );
                        self.mark_cond_fold(dst, bits);
                        return Ok(TY_BOOL);
                    }
                }
                match self.types.table().eq_law_of(ty) {
                    EqLaw::Prim(p) => {
                        let cop = if eq { CmpOp::Eq } else { CmpOp::Ne };
                        self.emit(cmpop(cop, p, dst, lhs_reg, rhs_reg), sp);
                    }
                    EqLaw::Str => {
                        self.emit(
                            Op::StrCmp {
                                eq,
                                dst,
                                a: lhs_reg,
                                b: rhs_reg,
                            },
                            sp,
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
                            sp,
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
                            sp,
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
                                sp,
                            );
                        } else {
                            self.emit_opt_cmp(eq, dst, ty, lhs_reg, rhs_reg, sp);
                        }
                    }
                }
                Ok(TY_BOOL)
            }
            Lt | Gt | Le | Ge => {
                let prim = if let TyKind::Prim(p) = self.types.table().kind(ty) {
                    Some(*p) // PROBE1
                } else {
                    None
                };
                let Some(prim) = prim else {
                    // the check's placeholder world: ordering a
                    // `#<param>` value defers to the instantiating
                    // compile
                    if self.placeholder_head(ty) {
                        return Ok(self.defer_value(TY_BOOL, sp));
                    }
                    // the quiet-audit law: the poison row has no prims
                    // to consult — silent
                    if !self.types.is_err(ty) {
                        self.build.err(
                            sp,
                            format!(
                                "ordering comparisons need numbers — `{}` has none",
                                self.types.name(ty)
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
                self.emit(cmpop(cmp, prim, dst, lhs_reg, rhs_reg), sp);
                Ok(TY_BOOL)
            }
            Add | Sub | Mul | Div | Mod => {
                let prim = if let TyKind::Prim(p) = self.types.table().kind(ty) {
                    Some(*p)
                } else {
                    None
                };
                let Some(prim) = prim.filter(|p| p.is_int() || p.is_float()) else {
                    // the check's placeholder world: arithmetic on a
                    // `#<param>` value defers to the instantiating
                    // compile
                    if self.placeholder_head(ty) {
                        return Ok(self.defer_value(ty, sp));
                    }
                    // the quiet-audit law: the poison row is silent
                    if !self.types.is_err(ty) {
                        self.build.err(
                            sp,
                            format!("arithmetic needs numbers — found `{}`", self.types.name(ty)),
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
                self.emit(arith(aop, prim, dst, lhs_reg, rhs_reg), sp);
                Ok(ty)
            }
            BitAnd | BitOr | BitXor | Shl | Shr => {
                let prim = if let TyKind::Prim(p) = self.types.table().kind(ty) {
                    Some(*p)
                } else {
                    None
                };
                let Some(prim) = prim.filter(|p| p.is_int()) else {
                    // the check's placeholder world: a bit operation on
                    // a `#<param>` value defers to the instantiating
                    // compile
                    if self.placeholder_head(ty) {
                        return Ok(self.defer_value(ty, sp));
                    }
                    // the quiet-audit law: the poison row is silent
                    if !self.types.is_err(ty) {
                        self.build.err(
                            sp,
                            format!(
                                "bit operations need integers — found `{}`",
                                self.types.name(ty)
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
                self.emit(bitop(bop, prim, dst, lhs_reg, rhs_reg), sp);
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
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let lt = self.compile_expr(lhs, Some(TY_BOOL))?;
        if lt != TY_BOOL && !self.types.is_err(lt) && !self.placeholder_head(lt) {
            // the quiet-audit law: a poison operand skips the verdict
            self.build.err(
                sp,
                format!(
                    "`&&`/`||` need `bool` operands, found `{}`",
                    self.types.name(lt)
                ),
            );
        }
        let lreg = self.code.last_reg();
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
            sp,
        );
        self.emit(
            Op::Mov {
                dst,
                src: short_reg,
            },
            sp,
        );
        self.jmp(l_end);
        self.bind(l_rhs);
        let rt_ = self.compile_expr(rhs, Some(TY_BOOL))?;
        if rt_ != TY_BOOL && !self.types.is_err(rt_) && !self.placeholder_head(rt_) {
            // the quiet-audit law: a poison operand skips the verdict
            self.build.err(
                sp,
                format!(
                    "`&&`/`||` need `bool` operands, found `{}`",
                    self.types.name(rt_)
                ),
            );
        }
        self.emit(
            Op::Mov {
                dst,
                src: self.code.last_reg(),
            },
            sp,
        );
        self.bind(l_end);
        // the value lives in `dst`; move it out so last_reg holds it
        let out = self.new_reg(TY_BOOL);
        self.emit(Op::Mov { dst: out, src: dst }, sp);
        Ok(TY_BOOL)
    }
}
