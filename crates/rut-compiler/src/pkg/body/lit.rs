//! Scalar and array literals: `load_lit`'s bidirectional
//! inference (`numeric_hint`'s nullable peel), the array
//! literal, and the `[v; n]` repeat fill.

use super::*;
use crate::pkg::state::TypeComposing;
use crate::pkg::state::{float_suffix_ty, int_suffix_ty, TcResult};
use rut_ast::Lit;
use rut_ir::program::ConstVal;

/// A `[v; n]` fill whose value is a compile-time all-zero literal —
/// `nil`, `0` (any int suffix), `0.0`, `false`. The array block arrives
/// zeroed, so these constructions need no fill loop. `-0.0` (a `Neg` of
/// a literal) does NOT match: its bits are not zero.
fn is_zero_fill(ast: &rut_ast::Ast, e: ExprRef) -> bool {
    match e {
        ExprRef::Lit(lh) => match &lh.get(ast).lit {
            Lit::Nil => true,
            Lit::Int(0, _) => true,
            // f64-bit form of 0.0/0f32 — all-zero bits
            Lit::Float(0, _) => true,
            Lit::Bool(false) => true,
            _ => false,
        },
        _ => false,
    }
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn compile_array_lit(
        &mut self,
        elems: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // `[e1, .., en] : [T]`; T from expected or the
        // first element; uncontextualized int elements default to i32
        let elem_hint = match expected.map(|e| self.types.table().kind(e).clone()) {
            Some(TyKind::Array { elem }) => Some(elem),
            _ => None,
        };
        let mut eregs = Vec::new();
        let mut ety = elem_hint;
        for (i, e) in elems.iter().enumerate() {
            let t = self.compile_expr(*e, ety)?;
            if i == 0 {
                // keep the expected element when the first element widens to it
                ety = match ety {
                    Some(u) if self.widens(t, u) => Some(u),
                    _ => Some(t),
                };
            } else if let Some(u) = ety {
                // heterogeneous elements unify through trait objects
                if self.widens(u, t) {
                    ety = Some(t);
                } else if !self.widens(t, u) {
                    self.build.err(
                        self.at_any(e.any()),
                        "array literal elements must agree on one type",
                    );
                }
            }
            eregs.push(self.code.last_reg());
        }
        let elem = ety.unwrap_or(TY_I32);
        let aty = TypeComposing::array(elem).intern(self.types, self.names);
        let dst = self.new_reg(aty);
        {
            let (argv_off, argc) = self.pool_args(&(eregs));
            self.emit(
                Op::ArrLit {
                    dst,
                    ty: aty,
                    argv_off,
                    argc,
                },
                sp,
            );
        }
        Ok(aty)
    }

    /// `[v; n]` — the repeat construction: `ArrNew` for n
    /// slots, then a fill loop storing `v` into each. A scalar/nil fill is
    /// the memset-struct op (the store is a plain slot move); a ref fill
    /// copies the cell handle n times — every slot aliases the one cell.
    pub(crate) fn compile_array_repeat(
        &mut self,
        value: ExprRef,
        count: ExprRef,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let elem_hint = match expected.map(|e| self.types.table().kind(e).clone()) {
            Some(TyKind::Array { elem }) => Some(elem),
            _ => None,
        };
        // the value first (its type names the element; the hint flows in
        // from the annotation — `[nil; cap]` over a `[*T]`), then the count
        let vt = self.compile_expr(value, elem_hint)?;
        let elem = match elem_hint {
            Some(u) if self.widens(vt, u) => u,
            _ => vt,
        };
        let val = self.code.last_reg();
        let ct = self.compile_expr(count, Some(TY_I32))?;
        if ct != TY_I32 {
            self.build.err(
                sp,
                format!(
                    "the repeat count must be `i32`, found `{}`",
                    self.types.name(ct)
                ),
            );
        }
        let len = self.code.last_reg();
        let aty = TypeComposing::array(elem).intern(self.types, self.names);
        let dst = self.new_reg(aty);
        self.emit(Op::ArrNew { dst, ty: aty, len }, sp);
        // a `nil` fill IS the zero-fill — ArrNew alone is the memset. Any
        // all-zero literal is too (0, 0u64, 0u8, false, 0.0): the block
        // arrives zeroed, so the fill loop would rewrite zero with zero
        if is_zero_fill(self.ast(), value) {
            self.code.set_last_reg(dst);
            return Ok(aty);
        }
        // fill: `for i in 0..len { dst[i] = val }`
        let zero = self.new_reg(TY_I32);
        self.emit(Op::ConstRaw { dst: zero, bits: 0 }, sp);
        let idx = self.new_reg(TY_I32);
        self.emit(
            Op::Mov {
                dst: idx,
                src: zero,
            },
            sp,
        );
        let one = self.new_reg(TY_I32);
        self.emit(Op::ConstRaw { dst: one, bits: 1 }, sp);
        let l_head = self.new_label();
        let l_body = self.new_label();
        let l_end = self.new_label();
        self.bind(l_head);
        self.emit(Op::LoopHead, sp);
        let more = self.new_reg(TY_BOOL);
        self.emit(cmpop(CmpOp::Lt, PrimTy::I32, more, idx, len), sp);
        self.br(more, l_body, l_end);
        self.bind(l_body);
        let repr = self.types.table().elem_of(elem);
        self.emit(
            Op::ArrSet {
                arr: dst,
                idx,
                val,
                repr,
            },
            sp,
        );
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
        self.code.set_last_reg(dst);
        Ok(aty)
    }

    /// Bidirectional inference sees through one nullable
    /// layer: in an expected `?T` position an unsuffixed numeric literal
    /// adapts to `T`, and the funnel's `T → ?T` coercion boxes it.
    pub(crate) fn numeric_hint(&self, expected: Option<TypeId>) -> Option<TypeId> {
        match expected {
            Some(e) => match self.types.table().kind(e).clone() {
                TyKind::Opt { elem }
                    if matches!(self.types.table().kind(elem), TyKind::Prim(_)) =>
                {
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
                            let hint = match expected.map(|e| self.types.table().kind(e).clone()) {
                                Some(TyKind::Prim(p)) if p.is_float() => {
                                    format!(" — in a float position write `{v}.0`")
                                }
                                _ => String::new(),
                            };
                            self.build.err(sp, format!(
                                "integer literal {v} exceeds the `i32` default — add an explicit suffix like `u64`{hint}"
                            ));
                        }
                        match self.numeric_hint(expected) {
                            // bidirectional inference: an int
                            // literal adapts to the expected numeric type — int
                            // widths AND float positions (`x: f32 = 1`)
                            Some(e) if matches!(self.types.table().kind(e), TyKind::Prim(p) if p.is_int()) => {
                                e
                            }
                            Some(e) if matches!(self.types.table().kind(e), TyKind::Prim(p) if p.is_float()) =>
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
                if let TyKind::Prim(p) = self.types.table().kind(ty) {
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
                        self.build.err(
                            sp,
                            format!("integer literal {v} does not fit `{}`", self.types.name(ty)),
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
                        self.build.err(sp, format!(
                            "float literal {:e} exceeds the `f32` default — add an explicit `f64` suffix",
                            x
                        ));
                    }
                }
                let ty = match sfx {
                    Some(s) => float_suffix_ty(s),
                    None => match self.numeric_hint(expected) {
                        Some(e) if matches!(self.types.table().kind(e), TyKind::Prim(p) if p.is_float()) => {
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
                    Some(e) if matches!(self.types.table().kind(e), TyKind::Opt { .. }) => e,
                    _ => TY_NIL,
                };
                let reg = self.new_reg(ty);
                self.emit(Op::ConstRaw { dst: reg, bits: 0 }, sp);
                Ok((ty, reg))
            }
        }
    }
}
