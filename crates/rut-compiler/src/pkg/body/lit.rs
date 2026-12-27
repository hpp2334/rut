//! Scalar and array literals: `load_lit`'s bidirectional
//! inference (`numeric_hint`'s nullable peel), the array
//! literal, and the `[v; n]` repeat fill.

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
            // f64-bit form of 0.0/0f32 — all-zero bits
            Lit::Float(0, _) => true,
            Lit::Bool(false) => true,
            _ => false,
        },
        _ => false,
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
        let ty = match self.load_lit(lit.clone(), expected, sp) {
            Ok(v) => v,
            Err(e) => {
                self.recorder.abort(m);
                return Err(e);
            }
        };
        let key = self.compile.types.key_of(ty);
        self.recorder.node(
            crate::typed::Kind::Lit {
                lit: crate::typed::LitVal::from(lit),
            },
            key,
            m,
            sp,
        );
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
        // first element; uncontextualized int elements default to i32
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
                    "the repeat count must be `i32`, found `{}`",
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

    pub(crate) fn load_lit(
        &mut self,
        lit: Lit,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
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
                            let hint = match expected
                                .map(|e| self.compile.types.table().kind(e).clone())
                            {
                                Some(TyKind::Prim(p)) if p.is_float() => {
                                    format!(" — in a float position write `{v}.0`")
                                }
                                _ => String::new(),
                            };
                            self.compile.build.err(sp, format!(
                                "integer literal {v} exceeds the `i32` default — add an explicit suffix like `u64`{hint}"
                            ));
                        }
                        match self.numeric_hint(expected) {
                            // bidirectional inference: an int
                            // literal adapts to the expected numeric type — int
                            // widths AND float positions (`x: f32 = 1`)
                            Some(e) if matches!(self.compile.types.table().kind(e), TyKind::Prim(p) if p.is_int()) => {
                                e
                            }
                            Some(e) if matches!(self.compile.types.table().kind(e), TyKind::Prim(p) if p.is_float()) =>
                            {
                                return Ok(e);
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
                if let TyKind::Prim(p) = self.compile.types.table().kind(ty) {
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
                        self.compile.build.err(
                            sp,
                            format!("integer literal {v} does not fit `{}`", self.ty_name(ty)),
                        );
                    }
                }
                Ok(ty)
            }
            Lit::Float(bits, sfx) => {
                // the same law as the ints above, for the `f32` default: an
                // unsuffixed literal whose magnitude only exists in f64
                // must say so (precision is not the trigger — range is)
                if sfx.is_none() {
                    let x = f64::from_bits(bits);
                    if !x.is_finite() || x.abs() > f32::MAX as f64 {
                        self.compile.build.err(sp, format!(
                            "float literal {:e} exceeds the `f32` default — add an explicit `f64` suffix",
                            x
                        ));
                    }
                }
                let ty = match sfx {
                    Some(s) => float_suffix_ty(s),
                    None => match self.numeric_hint(expected) {
                        Some(e) if matches!(self.compile.types.table().kind(e), TyKind::Prim(p) if p.is_float()) => {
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
                let _ = bits;
                Ok(ty)
            }
            Lit::Str(_) | Lit::RawStr(_) => Ok(TY_STR),
            Lit::Bool(_) => Ok(TY_BOOL),
            Lit::Nil => {
                // `nil`: typed by the expected position —
                // `let p: *T = nil`, `p == nil` — and otherwise the `nil`
                // type's own value. The null slot IS zero bits (Slot::null).
                let ty = match expected {
                    Some(e) if matches!(self.compile.types.table().kind(e), TyKind::Opt { .. }) => {
                        e
                    }
                    _ => TY_NIL,
                };
                Ok(ty)
            }
        }
    }
}
