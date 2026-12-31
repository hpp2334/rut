//! Builtin receivers: `bytes(n)` allocation and the `?T` erasure-box recovery.

use super::method::{member_call_shape, recv_name};
use crate::keyed::{BuiltinOp, CallTarget};
use crate::pkg::body::*;
use crate::pkg::state::TypeComposing;

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// `bytes(n)` — a zeroed immutable buffer of `n` octets.
    pub(crate) fn compile_bytes_alloc(
        &mut self,
        args: Vec<ExprRef>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let ty = self.compile_bytes_alloc_inner(args, sp)?;
        self.note_builtin_target(sym::BYTES);
        Ok(ty)
    }

    fn compile_bytes_alloc_inner(
        &mut self,
        args: Vec<ExprRef>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        match args.len() {
            0 => {}
            1 => {
                let t = self.compile_expr(args[0], Some(TY_I32))?;
                if t != TY_I32 && !self.placeholder_mentions(t) {
                    self.compile.build.err(
                        sp,
                        format!(
                            "bytes(n) takes an `int32` length, found `{}`",
                            self.ty_name(t)
                        ),
                    );
                }
            }
            _ => {
                self.compile.build.err(sp, "bytes() or bytes(n)");
                return Err(());
            }
        }
        Ok(TY_BYTES)
    }

    /// The `?T` erasure-box recovery (refval-round2): `Holds` + br
    /// (the typed box check) + the ALIAS handoff. No allocation on
    /// EITHER branch — the `(T, bool)` tuple's `MakeRecord` mint (a
    /// record cell + field copy + bool + rc per call, ~175 ns/get in the
    /// round-1 attribution) is gone: a match hands the box ITSELF back
    /// as the `?T` (one `MovRef` retain — the box shares its inner cell,
    /// the one-cell law; a prim payload's bits were copied at
    /// `opaque(v)` construction, so the handoff is value semantics for
    /// free), a mismatch is the null slot (nil). The `?T` auto-deref
    /// (`GetF` field 0) reads through the box.
    pub(crate) fn emit_opaque_downcast(
        &mut self,
        want: TypeId,
        _orecv: u16,
        _sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // refval-round2: downcast yields `?T` — nil on a mismatch (RFC
        // 0014 amended); the zero-value-on-false `(T, bool)` is gone
        let nty = TypeComposing::opt(want).intern(&mut self.compile.types, &mut self.compile.names);
        // the ALIAS handoff: the result register takes the box's handle
        // (MovRef = one retain). The box is the `?T` — its payload slot
        // IS field 0 to every nullable use (deref, nil check).
        // the mismatch: the null slot — no cell, no zero value
        Ok(nty)
    }

    /// The builtin receiver's members: the map/str/bytes arms and the float math surface.
    #[allow(clippy::too_many_arguments)] // the lane's baseline locals — plumbing, not an API to nest
    pub(crate) fn compile_builtin_member(
        &mut self,
        recv: ExprRef,
        rt: TypeId,
        rreg: u16,
        name: IdentId,
        name_text: &str,
        args: &[ExprRef],
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        let res = self.compile_builtin_member_inner(recv, rt, rreg, name, name_text, args, sp)?;
        if res.is_some() {
            self.note_builtin_target(name);
        }
        Ok(res)
    }

    #[allow(clippy::too_many_arguments)] // the lane's baseline locals — plumbing
    fn compile_builtin_member_inner(
        &mut self,
        recv: ExprRef,
        rt: TypeId,
        rreg: u16,
        name: IdentId,
        name_text: &str,
        args: &[ExprRef],
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        match self.compile.types.table().kind(rt).clone() {
            TyKind::Map { key, val } => {
                self.compile_map_member(key, val, rreg, name, name_text, args, sp)
            }
            TyKind::Str => self.compile_str_member(recv, rt, rreg, name, name_text, args, sp),
            TyKind::Bytes => self.compile_bytes_member(recv, rt, rreg, name, name_text, args, sp),
            TyKind::Prim(p) if matches!(p, PrimTy::F32 | PrimTy::F64) => {
                self.compile_float_member(p, rt, rreg, name, name_text, args, recv, sp)
            }
            _ => Ok(None),
        }
    }

    /// The map receiver's members: `put`/`get`/`has`/`remove`/`length` over the keyed table.
    #[allow(clippy::too_many_arguments)] // the lane's baseline locals — plumbing, not an API to nest
    fn compile_map_member(
        &mut self,
        key: TypeId,
        val: TypeId,
        _rreg: u16,
        name: IdentId,
        name_text: &str,
        args: &[ExprRef],
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        // the keyed table's seven members lower to the one
        // `Table*` family: `put` boxes `V → ?V` (a unit map
        // stores the key alone), `get` answers the stored box,
        // and `has`/`remove`/`length` are raw answers.
        let compile_key = |this: &mut Self, a: ExprRef| -> TcResult<()> {
            let t = this.compile_expr(a, Some(key))?;
            if t != key
                && !this.compile.types.is_err(t)
                && !this.compile.types.is_err(key)
                && !this.placeholder_mentions(t)
                && !this.placeholder_mentions(key)
            {
                this.compile.build.err(
                    this.at_any(a.any()),
                    format!(
                        "map key is `{}`, found `{}`",
                        this.ty_name(key),
                        this.ty_name(t)
                    ),
                );
            }
            Ok(())
        };
        match name {
            sym::PUT => {
                if args.len() != 2 {
                    self.compile
                        .build
                        .err(sp, "map.put(k, v) takes two arguments");
                    return Err(());
                }
                compile_key(self, args[0])?;
                if val == TY_NIL {
                    // the unit map: the value is still checked
                    // as `nil`, but the table stores no column
                    let vt = self.compile_expr(args[1], Some(TY_NIL))?;
                    if vt != TY_NIL
                        && !self.compile.types.is_err(vt)
                        && !self.placeholder_mentions(vt)
                    {
                        self.compile.build.err(
                            self.at_any(args[1].any()),
                            format!("map value is `nil`, found `{}`", self.ty_name(vt)),
                        );
                    }
                } else {
                    let vt = self.compile_expr(args[1], Some(val))?;
                    if vt != val
                        && !self.compile.types.is_err(vt)
                        && !self.compile.types.is_err(val)
                        && !self.placeholder_mentions(vt)
                        && !self.placeholder_mentions(val)
                    {
                        self.compile.build.err(
                            self.at_any(args[1].any()),
                            format!(
                                "map value is `{}`, found `{}`",
                                self.ty_name(val),
                                self.ty_name(vt)
                            ),
                        );
                    }
                }
                Ok(Some(TY_BOOL))
            }
            sym::GET => {
                if args.len() != 1 {
                    self.compile.build.err(sp, "map.get(k) takes one argument");
                    return Err(());
                }
                compile_key(self, args[0])?;
                let answer = TypeComposing::opt(val)
                    .intern(&mut self.compile.types, &mut self.compile.names);
                Ok(Some(answer))
            }
            sym::HAS | sym::REMOVE => {
                if args.len() != 1 {
                    self.compile
                        .build
                        .err(sp, format!("map.{} takes one argument", name_text));
                    return Err(());
                }
                compile_key(self, args[0])?;
                Ok(Some(TY_BOOL))
            }
            sym::LEN => {
                if !args.is_empty() {
                    self.compile
                        .build
                        .err(sp, "map.length() takes no arguments");
                    return Err(());
                }
                Ok(Some(TY_I32))
            }
            _ => {
                self.compile.build.err(
                    sp,
                    format!(
                        "`map<K, V>` has no method `{}` — its members are `put`/`get`/`has`/`remove`/`length` (and the `map::<K, V>::new`/`with_capacity` statics)",
                        name_text
                    ),
                );
                Err(())
            }
        }
    }

    /// The `string` receiver's members: slice, length, code_at and starts_with.
    #[allow(clippy::too_many_arguments)] // the lane's baseline locals — plumbing, not an API to nest
    fn compile_str_member(
        &mut self,
        recv: ExprRef,
        rt: TypeId,
        _rreg: u16,
        name: IdentId,
        name_text: &str,
        args: &[ExprRef],
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        if name == sym::SLICE && args.len() == 2 {
            // s.slice(from, to) — an O(1) view
            let ft = self.compile_expr(args[0], Some(TY_I32))?;
            if ft != TY_I32 && !self.placeholder_mentions(ft) {
                self.compile
                    .build
                    .err(sp, "slice(from, to) takes `int32` bounds");
                return Err(());
            }
            let tt = self.compile_expr(args[1], Some(TY_I32))?;
            if tt != TY_I32 && !self.placeholder_mentions(tt) {
                self.compile
                    .build
                    .err(sp, "slice(from, to) takes `int32` bounds");
                return Err(());
            }
            return Ok(Some(TY_STR));
        }
        if name == sym::LEN && args.is_empty() && self.slice_info(rt).is_some() {
            return Ok(Some(TY_I32));
        }
        if name == sym::CODE_AT && args.len() == 1 {
            // s.code_at(i) -> u32 (json-perf phase 2) — the
            // codepoint at codepoint index i; out-of-bounds traps
            // (the index is a bug, not data — the `slice` law)
            let it = self.compile_expr(args[0], Some(TY_I32))?;
            if it != TY_I32 && !self.placeholder_mentions(it) {
                self.compile
                    .build
                    .err(sp, "code_at(i) takes an `int32` index");
                return Err(());
            }
            // ONE op — the u32 codepoint (the char exorcism's
            // re-spell; see s.code())
            return Ok(Some(TY_U32));
        }
        if name == sym::STARTS_WITH && args.len() == 1 {
            // s.starts_with(head) -> bool — the prefix test at the
            // string's start, compared host-side (no per-char str
            // cells). The old `from` offset rode the same call
            // until the ambient-vocabulary flip; offset cases
            // spell `s.slice(pos, s.len()).starts_with(head)`.
            let ht = self.compile_expr(args[0], Some(TY_STR))?;
            if ht != TY_STR && !self.placeholder_mentions(ht) {
                self.compile
                    .build
                    .err(sp, "starts_with(head) takes a `string` head");
                return Err(());
            }
            return Ok(Some(TY_BOOL));
        }
        // a registered trait impl on the ref target dispatches
        // statically on the bare receiver — the
        // concrete and slot ABIs coincide for ref targets (P1.1),
        // so the raw register crosses as-is (`k.hash()` /
        // `k.hash_eq(..)` in a monomorphized map body, P4)
        let who = recv_name(&self.compile.scope, self.module(), recv);
        self.compile.build.err(sp, format!(
            "`string` has no method `{}` — its members are `length`/`code_at`/`slice`/`starts_with` (the type-methods `string::join`/`string::from_code`; the codec `encode_utf8`/`decode_utf8` are gated free fns; receiver `{who}`)",
            name_text
        ));
        Err(())
    }

    /// The `bytes` receiver's members: length and slice.
    #[allow(clippy::too_many_arguments)] // the lane's baseline locals — plumbing, not an API to nest
    fn compile_bytes_member(
        &mut self,
        recv: ExprRef,
        rt: TypeId,
        _rreg: u16,
        name: IdentId,
        name_text: &str,
        args: &[ExprRef],
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        if name == sym::LEN && args.is_empty() && self.slice_info(rt).is_some() {
            return Ok(Some(TY_I32));
        }
        if name == sym::SLICE && args.len() == 2 {
            // b.slice(from, to) -> bytes — an O(1) share: the
            // native mints an ordinary `bytes` cell over the
            // receiver's block and answers it unboxed. Bounds
            // are OCTET bounds, validated by the native against
            // the live octet count — the same emission as the
            // Array-source share (`ArrLen` for live, then
            // `ArrSlice`).
            let ft = self.compile_expr(args[0], Some(TY_I32))?;
            if ft != TY_I32 && !self.placeholder_mentions(ft) {
                self.compile
                    .build
                    .err(sp, "slice(from, to) takes `int32` bounds");
                return Err(());
            }
            let tt = self.compile_expr(args[1], Some(TY_I32))?;
            if tt != TY_I32 && !self.placeholder_mentions(tt) {
                self.compile
                    .build
                    .err(sp, "slice(from, to) takes `int32` bounds");
                return Err(());
            }
            return Ok(Some(TY_BYTES));
        }
        // a registered trait impl on the ref target dispatches
        // statically on the bare receiver (same law as `string`
        // above — one ABI variant, the raw register crosses)
        let who = recv_name(&self.compile.scope, self.module(), recv);
        self.compile.build.err(sp, format!(
            "`bytes` has no method `{}` — its members are `length`/`slice` (`decode_utf8`/`decode_utf8_lossy` are the gated free fns; `bytes::concat` is the one materializer; receiver `{who}`)",
            name_text
        ));
        Err(())
    }

    /// The float receiver's math surface: the per-width `Nat` off the one table.
    #[allow(clippy::too_many_arguments)] // the lane's baseline locals — plumbing, not an API to nest
    fn compile_float_member(
        &mut self,
        p: PrimTy,
        rt: TypeId,
        _rreg: u16,
        name: IdentId,
        name_text: &str,
        args: &[ExprRef],
        recv: ExprRef,
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        // the float math surface (the primitive law): `x.sqrt()` on
        // a `float64`/`float32` receiver — ambient like the integers'
        // numeric methods, lowered to the per-width `Nat` off the
        // ONE table (`crate::vocab::primitives::float_member`), the width
        // riding the receiver. The receiver is compiled once above;
        // its register is reused, so a side-effecting receiver
        // still evaluates exactly once.
        let prim_id = if matches!(p, PrimTy::F32) {
            sym::F32
        } else {
            sym::F64
        };
        let Some(nat) = crate::vocab::primitives::float_member(prim_id, name) else {
            let who = recv_name(&self.compile.scope, self.module(), recv);
            self.compile.build.err(sp, format!(
                "`{}` has no method `{}` — its members are the float math surface: sqrt/floor/ceil/round/trunc/exp/ln/log2/log10/sin/cos/tan/asin/acos/atan/sinh/cosh/tanh/abs/signum/pow/atan2/hypot/copysign/fma/min/max (compiler-lowered; receiver `{who}`)",
                self.ty_name(rt),
                name_text
            ));
            return Err(());
        };
        // the signature: the receiver's width is every
        // argument's width (the arity data rides the table's
        // lane — `float_member_args`)
        let want = crate::vocab::primitives::float_member_args(nat) as usize;
        if args.len() != want {
            let call = member_call_shape(name_text, want);
            let count = match want {
                0 => "no arguments",
                1 => "one argument",
                _ => "two arguments",
            };
            self.compile
                .build
                .err(sp, format!("`{call}` takes {count}"));
            return Err(());
        }
        for a in args {
            let t = self.compile_expr(*a, Some(rt))?;
            if t != rt
                && !self.compile.types.is_err(t)
                && !self.compile.types.is_err(rt)
                && !self.placeholder_mentions(t)
                && !self.placeholder_mentions(rt)
            {
                let call = member_call_shape(name_text, want);
                let s = if want == 1 { "" } else { "s" };
                let count = if want == 1 { "one " } else { "two " };
                self.compile.build.err(
                    self.at_any(a.any()),
                    format!(
                        "`{call}` takes {count}`{}` argument{s} — the receiver's width",
                        self.ty_name(rt)
                    ),
                );
            }
        }
        Ok(Some(rt))
    }

    pub(crate) fn note_builtin_target(&mut self, symbol: IdentId) {
        self.recorder
            .note_target(CallTarget::Builtin(BuiltinOp { symbol }));
    }

    /// The erasure primitive's static member: `opaque.downcast::<T>(o)`.
    pub(super) fn static_opaque_member(
        &mut self,
        base: IdentId,
        member: IdentId,
        args: &[ExprRef],
        member_generics: &[TyRef],
        sp: ModuleFileSpan,
        mtext: &str,
    ) -> TcResult<Option<TypeId>> {
        // the erasure primitive's member static:
        // `opaque.downcast::<T>(o)` — construction is the call form
        // `opaque(v)`. The lowercase spelling IS the interner's
        // own (`sym::OPAQUE`).
        if base == sym::OPAQUE {
            match member {
                sym::DOWNCAST => {
                    if args.len() != 1 || member_generics.len() != 1 {
                        self.compile.build.err(
                            sp,
                            "opaque.downcast::<T>(o) takes one explicit type argument and one value",
                        );
                        return Err(());
                    }
                    let want = self.resolve_type_now(member_generics[0]);
                    // The erasure box recovers by the seal's
                    // EXACT inversion: the box stores the
                    // construction site's spelling (a concrete
                    // type or an interface object's own spelling
                    // — the reflect plan's seal amendment), and
                    // the tid compare matches it by the same id.
                    // An interface spelling recovers a box
                    // sealed AS that interface; every other
                    // content answers nil at runtime (the
                    // recovery stays exact — the effective-type
                    // resolution is `get::<T>`'s, not this lane's).
                    let t = self.compile_expr(args[0], Some(TY_OPAQUE))?;
                    if t != TY_OPAQUE && !self.placeholder_mentions(t) {
                        self.compile.build.err(sp, "downcast takes an `opaque` box");
                        return Err(());
                    }
                    let r = self.emit_opaque_downcast(want, 0, sp);
                    if r.is_ok() {
                        self.note_builtin_target(sym::DOWNCAST);
                    }
                    return r.map(Some);
                }
                _ => {
                    self.compile.build.err(sp, format!(
                "`opaque` has no member `{}` — the primitive's member is `downcast::<T>`; construct with `opaque(v)`",
                mtext
            ));
                    return Err(());
                }
            }
        }
        Ok(None)
    }
}
