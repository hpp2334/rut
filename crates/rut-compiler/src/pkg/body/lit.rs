//! Scalar and array literals: the one typed-literal door
//! (`resolve_literal`'s target inference, sign folding and checks),
//! the array literal, and the `[v; n]` repeat fill.

use super::*;
use crate::pkg::state::TypeComposing;
use crate::pkg::state::{float_suffix_ty, int_suffix_ty, TcResult};
use rut_ast::Lit;

/// A `[v; n]` fill whose value is a compile-time all-zero literal —
/// `nil`, `0` (any int suffix), `0.0`, `false`. The array block arrives
/// zeroed, so these constructions need no fill loop. `-0.0` (a `Neg` of
/// a literal) does NOT match: its bits are not zero.
fn is_zero_fill(ast: &rut_ast::Ast, e: ExprRef) -> bool {
    match e {
        ExprRef::Lit(lh) => match &lh.get(ast).lit {
            Lit::Nil => true,
            Lit::Int(0, _) => true,
            // float64-bit form of 0.0/0.0float32 — all-zero bits
            Lit::Float(0, _) => true,
            Lit::Bool(false) => true,
            _ => false,
        },
        _ => false,
    }
}

/// The inclusive signed range of an integer primitive.
fn int_range(p: PrimTy) -> (i128, i128) {
    match p {
        PrimTy::U8 => (0, u8::MAX as i128),
        PrimTy::U16 => (0, u16::MAX as i128),
        PrimTy::U32 => (0, u32::MAX as i128),
        PrimTy::U64 => (0, u64::MAX as i128),
        PrimTy::I8 => (i8::MIN as i128, i8::MAX as i128),
        PrimTy::I16 => (i16::MIN as i128, i16::MAX as i128),
        PrimTy::I32 => (i32::MIN as i128, i32::MAX as i128),
        PrimTy::I64 => (i64::MIN as i128, i64::MAX as i128),
        _ => (i64::MIN as i128, i64::MAX as i128),
    }
}

/// The smallest honest integer suffix for an unsuffixed value with no
/// numeric target: `int64` when it fits, else `uint64` for a non-negative
/// value; a negative value below `int64::MIN` fits no suffix.
fn honest_int_suffix(v: i128) -> Option<&'static str> {
    if (i64::MIN as i128..=i64::MAX as i128).contains(&v) {
        Some("int64")
    } else if v >= 0 && v <= u64::MAX as i128 {
        Some("uint64")
    } else {
        None
    }
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn compile_lit_expr(
        &mut self,
        lit: Lit,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let m = self.recorder.mark();
        let (ty, lit_val) = match self.resolve_literal(lit, false, expected, sp) {
            Ok(v) => v,
            Err(e) => {
                self.recorder.abort(m);
                return Err(e);
            }
        };
        let key = self.compile.types.key_of(ty);
        self.recorder
            .node(crate::typed::Kind::Lit { lit: lit_val }, key, m, sp);
        Ok(ty)
    }

    pub(crate) fn compile_array_lit(
        &mut self,
        elems: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let m = self.recorder.mark();
        let ty = match self.compile_array_lit_inner(elems, expected, sp) {
            Ok(t) => t,
            Err(e) => {
                self.recorder.abort(m);
                return Err(e);
            }
        };
        let ch = self.recorder.peek_children(m);
        let elem = match *self.compile.types.table().kind(ty) {
            TyKind::Array { elem } => elem,
            _ => ty,
        };
        let kind = crate::typed::Kind::ArrayLit {
            elems: ch,
            elem: self.compile.types.key_of(elem),
        };
        self.recorder
            .node(kind, self.compile.types.key_of(ty), m, sp);
        Ok(ty)
    }

    fn compile_array_lit_inner(
        &mut self,
        elems: Vec<ExprRef>,
        expected: Option<TypeId>,
        _sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // `[e1, .., en] : [T]`; T from expected or the
        // first element; uncontextualized int elements default to int32
        let elem_hint = match expected.map(|e| self.compile.types.table().kind(e).clone()) {
            Some(TyKind::Array { elem }) => Some(elem),
            _ => None,
        };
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
                    self.compile.build.err(
                        self.at_any(e.any()),
                        "array literal elements must agree on one type",
                    );
                }
            }
        }
        let elem = ety.unwrap_or(TY_I32);
        let aty =
            TypeComposing::array(elem).intern(&mut self.compile.types, &mut self.compile.names);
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
        let m = self.recorder.mark();
        let zero_fill = is_zero_fill(self.ast(), value);
        let ty = match self.compile_array_repeat_inner(value, count, expected, sp) {
            Ok(t) => t,
            Err(e) => {
                self.recorder.abort(m);
                return Err(e);
            }
        };
        let ch = self.recorder.peek_children(m);
        let elem = match *self.compile.types.table().kind(ty) {
            TyKind::Array { elem } => elem,
            _ => ty,
        };
        let kind = crate::typed::Kind::ArrayRepeat {
            value: ch[0],
            count: ch[1],
            elem: self.compile.types.key_of(elem),
            zero_fill,
        };
        self.recorder
            .node(kind, self.compile.types.key_of(ty), m, sp);
        Ok(ty)
    }

    fn compile_array_repeat_inner(
        &mut self,
        value: ExprRef,
        count: ExprRef,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let elem_hint = match expected.map(|e| self.compile.types.table().kind(e).clone()) {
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
        let ct = self.compile_expr(count, Some(TY_I32))?;
        if ct != TY_I32 {
            self.compile.build.err(
                sp,
                format!(
                    "the repeat count must be `int32`, found `{}`",
                    self.ty_name(ct)
                ),
            );
        }
        let aty =
            TypeComposing::array(elem).intern(&mut self.compile.types, &mut self.compile.names);
        Ok(aty)
    }

    /// Bidirectional inference sees through one nullable
    /// layer: in an expected `?T` position an unsuffixed numeric literal
    /// adapts to `T`, and the funnel's `T → ?T` coercion boxes it.
    pub(crate) fn numeric_hint(&self, expected: Option<TypeId>) -> Option<TypeId> {
        match expected {
            Some(e) => match self.compile.types.table().kind(e).clone() {
                TyKind::Opt { elem }
                    if matches!(self.compile.types.table().kind(elem), TyKind::Prim(_)) =>
                {
                    Some(elem)
                }
                _ => Some(e),
            },
            None => None,
        }
    }

    /// The one typed-literal door: resolve the target type (suffix
    /// wins, then `numeric_hint`, then the default), fold a leading
    /// sign into the value, apply the unsuffixed ceilings and the
    /// integer target's range, and answer target-shaped bits.
    pub(crate) fn resolve_literal(
        &mut self,
        lit: Lit,
        negated: bool,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<(TypeId, crate::typed::LitVal)> {
        use crate::typed::LitVal;
        if negated && !matches!(lit, Lit::Int(..) | Lit::Float(..)) {
            self.compile.build.err(sp, "negation needs a number");
            return Err(());
        }
        match lit {
            Lit::Int(v, sfx) => {
                let signed = if negated { -(v as i128) } else { v as i128 };
                let hint_ty = self.numeric_hint(expected);
                let expected_prim =
                    match hint_ty.map(|e| self.compile.types.table().kind(e).clone()) {
                        Some(TyKind::Prim(p)) => Some(p),
                        _ => None,
                    };
                let ty = match sfx {
                    Some(s) => int_suffix_ty(s),
                    None => {
                        let outside_i32 = signed < i32::MIN as i128 || signed > i32::MAX as i128;
                        match expected_prim {
                            // The annotated target owns the literal's range
                            // and its suffix hint: a value that does not fit
                            // names that target; a value that fits but is
                            // past the `int32` default hints the target's own
                            // spelling.
                            Some(p) if p.is_int() => {
                                let (min, max) = int_range(p);
                                if signed < min || signed > max {
                                    self.compile.build.err(
                                        sp,
                                        format!(
                                            "integer literal {signed} does not fit `{}`",
                                            p.name()
                                        ),
                                    );
                                    return Err(());
                                }
                                if outside_i32 {
                                    self.compile.build.err(sp, format!(
                                        "integer literal {signed} exceeds the `int32` default — add an explicit suffix like `{}`",
                                        p.name()
                                    ));
                                    return Err(());
                                }
                                hint_ty.expect("an int expected hint has a type")
                            }
                            // An integer literal in a float position suggests
                            // the float form, never an integer suffix.
                            Some(p) if p.is_float() => {
                                if outside_i32 {
                                    self.compile.build.err(sp, format!(
                                        "integer literal {signed} exceeds the `int32` default — in a float position write `{signed}.0`"
                                    ));
                                    return Err(());
                                }
                                hint_ty.expect("a float expected hint has a type")
                            }
                            // No numeric target: default `int32`, and past it
                            // name the smallest suffix that actually holds the
                            // value.
                            _ => {
                                if outside_i32 {
                                    let hint = match honest_int_suffix(signed) {
                                        Some(suffix) => {
                                            format!(" — add an explicit suffix like `{suffix}`")
                                        }
                                        None => " — no integer suffix fits it".to_string(),
                                    };
                                    self.compile.build.err(
                                        sp,
                                        format!(
                                            "integer literal {signed} exceeds the `int32` default{hint}"
                                        ),
                                    );
                                    return Err(());
                                }
                                TY_I32
                            }
                        }
                    }
                };
                let TyKind::Prim(p) = self.compile.types.table().kind(ty).clone() else {
                    return Ok((ty, LitVal::Int(signed as i64 as u64, sfx)));
                };
                if p.is_float() {
                    return Ok((ty, LitVal::Float((signed as f64).to_bits(), None)));
                }
                let (min, max) = int_range(p);
                if signed < min || signed > max {
                    self.compile.build.err(
                        sp,
                        format!(
                            "integer literal {signed} does not fit `{}`",
                            self.ty_name(ty)
                        ),
                    );
                    return Err(());
                }
                Ok((ty, LitVal::Int(signed as i64 as u64, sfx)))
            }
            Lit::Float(raw_bits, sfx) => {
                let val = f64::from_bits(raw_bits);
                let val = if negated { -val } else { val };
                // The same law as the ints above, for the `float32` default: an
                // unsuffixed literal whose magnitude only exists in float64
                // must say so (precision is not the trigger — range is)
                if sfx.is_none() && (!val.is_finite() || val.abs() > f32::MAX as f64) {
                    self.compile.build.err(sp, format!(
                        "float literal {:e} exceeds the `float32` default — add an explicit `float64` suffix",
                        val
                    ));
                    return Err(());
                }
                let ty = match sfx {
                    Some(s) => float_suffix_ty(s),
                    None => match self.numeric_hint(expected) {
                        Some(e)
                            if matches!(
                                self.compile.types.table().kind(e),
                                TyKind::Prim(p) if p.is_float()
                            ) =>
                        {
                            e
                        }
                        _ => TY_F32,
                    },
                };
                Ok((ty, LitVal::Float(val.to_bits(), sfx)))
            }
            // `nil`: typed by the expected position — `let p: *T = nil`,
            // `p == nil` — and otherwise the `nil` type's own value. The
            // null slot IS zero bits (Slot::null).
            Lit::Nil => {
                let ty = match expected {
                    Some(e) if matches!(self.compile.types.table().kind(e), TyKind::Opt { .. }) => {
                        e
                    }
                    _ => TY_NIL,
                };
                Ok((ty, LitVal::Nil))
            }
            Lit::Str(s) => Ok((TY_STR, LitVal::Str(s.into()))),
            Lit::RawStr(s) => Ok((TY_STR, LitVal::RawStr(s.into()))),
            Lit::Bool(b) => Ok((TY_BOOL, LitVal::Bool(b))),
        }
    }
}
