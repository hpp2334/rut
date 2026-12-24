//! Builtin receivers: `bytes(n)` allocation and the `?T` erasure-box recovery.

use super::method::{member_call_shape, recv_name};
use crate::pkg::body::*;
use crate::pkg::state::TypeComposing;

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    /// `bytes(n)` — a zeroed immutable buffer of `n` octets.
    pub(crate) fn compile_bytes_alloc(
        &mut self,
        args: Vec<ExprRef>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let len_reg = match args.len() {
            0 => {
                let z = self.new_reg(TY_I32);
                self.emit(Op::ConstRaw { dst: z, bits: 0 }, sp);
                z
            }
            1 => {
                let t = self.compile_expr(args[0], Some(TY_I32))?;
                if t != TY_I32 && !self.placeholder_mentions(t) {
                    self.build.err(
                        sp,
                        format!(
                            "bytes(n) takes an `i32` length, found `{}`",
                            self.types.name(t)
                        ),
                    );
                }
                self.code.last_reg()
            }
            _ => {
                self.build.err(sp, "bytes() or bytes(n)");
                return Err(());
            }
        };
        let dst = self.new_reg(TY_BYTES);
        self.emit(
            Op::ArrNew {
                dst,
                ty: TY_BYTES,
                len: len_reg,
            },
            sp,
        );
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
        orecv: u16,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // refval-round2: downcast yields `?T` — nil on a mismatch (RFC
        // 0014 amended); the zero-value-on-false `(T, bool)` is gone
        let nty = TypeComposing::opt(want).intern(self.types, self.names);
        let eq = self.new_reg(TY_BOOL);
        self.emit(
            Op::Holds {
                dst: eq,
                obj: orecv,
                ty: want,
            },
            sp,
        );
        let dst = self.new_reg(nty);
        let l_some = self.new_label();
        let l_none = self.new_label();
        let l_end = self.new_label();
        self.br(eq, l_some, l_none);
        self.bind(l_some);
        // the ALIAS handoff: the result register takes the box's handle
        // (MovRef = one retain). The box is the `?T` — its payload slot
        // IS field 0 to every nullable use (deref, nil check).
        self.emit(Op::MovRef { dst, src: orecv }, sp);
        self.jmp(l_end);
        self.bind(l_none);
        // the mismatch: the null slot — no cell, no zero value
        self.emit(Op::ConstRaw { dst, bits: 0 }, sp);
        self.bind(l_end);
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
        match self.types.table().kind(rt).clone() {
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

    /// The map receiver's members: `put`/`get`/`has`/`remove`/`len` over the keyed table.
    #[allow(clippy::too_many_arguments)] // the lane's baseline locals — plumbing, not an API to nest
    fn compile_map_member(
        &mut self,
        key: TypeId,
        val: TypeId,
        rreg: u16,
        name: IdentId,
        name_text: &str,
        args: &[ExprRef],
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        // the keyed table's seven members lower to the one
        // `Table*` family: `put` boxes `V → ?V` (a unit map
        // stores the key alone), `get` answers the stored box,
        // and `has`/`remove`/`len` are raw answers.
        let compile_key = |this: &mut Self, a: ExprRef| -> TcResult<u16> {
            let t = this.compile_expr(a, Some(key))?;
            if t != key
                && !this.types.is_err(t)
                && !this.types.is_err(key)
                && !this.placeholder_mentions(t)
                && !this.placeholder_mentions(key)
            {
                this.build.err(
                    this.at_any(a.any()),
                    format!(
                        "map key is `{}`, found `{}`",
                        this.types.name(key),
                        this.types.name(t)
                    ),
                );
            }
            Ok(this.code.last_reg())
        };
        match name {
            sym::PUT => {
                if args.len() != 2 {
                    self.build.err(sp, "map.put(k, v) takes two arguments");
                    return Err(());
                }
                let kreg = compile_key(self, args[0])?;
                let mut argv = vec![kreg];
                if val == TY_NIL {
                    // the unit map: the value is still checked
                    // as `nil`, but the table stores no column
                    let vt = self.compile_expr(args[1], Some(TY_NIL))?;
                    if vt != TY_NIL && !self.types.is_err(vt) && !self.placeholder_mentions(vt) {
                        self.build.err(
                            self.at_any(args[1].any()),
                            format!("map value is `nil`, found `{}`", self.types.name(vt)),
                        );
                    }
                } else {
                    let vt = self.compile_expr(args[1], Some(val))?;
                    if vt != val
                        && !self.types.is_err(vt)
                        && !self.types.is_err(val)
                        && !self.placeholder_mentions(vt)
                        && !self.placeholder_mentions(val)
                    {
                        self.build.err(
                            self.at_any(args[1].any()),
                            format!(
                                "map value is `{}`, found `{}`",
                                self.types.name(val),
                                self.types.name(vt)
                            ),
                        );
                    }
                    let vreg = self.code.last_reg();
                    let opt = TypeComposing::opt(val).intern(self.types, self.names);
                    let box_reg = self.new_reg(opt);
                    self.emit(
                        Op::MakeOpt {
                            dst: box_reg,
                            src: vreg,
                            ty: opt,
                        },
                        sp,
                    );
                    argv.push(box_reg);
                }
                let dst = self.new_reg(TY_BOOL);
                {
                    let (argv_off, argc) = self.pool_args(&argv);
                    self.emit(
                        Op::CallNat {
                            nat: Nat::TablePut,
                            recv: rreg,
                            argv_off,
                            argc,
                            dst,
                        },
                        sp,
                    );
                }
                Ok(Some(TY_BOOL))
            }
            sym::GET => {
                if args.len() != 1 {
                    self.build.err(sp, "map.get(k) takes one argument");
                    return Err(());
                }
                let kreg = compile_key(self, args[0])?;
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
                Ok(Some(answer))
            }
            sym::HAS | sym::REMOVE => {
                if args.len() != 1 {
                    self.build
                        .err(sp, format!("map.{} takes one argument", name_text));
                    return Err(());
                }
                let kreg = compile_key(self, args[0])?;
                let nat = if name == sym::HAS {
                    Nat::TableHas
                } else {
                    Nat::TableRemove
                };
                let dst = self.new_reg(TY_BOOL);
                {
                    let (argv_off, argc) = self.pool_args(&[kreg]);
                    self.emit(
                        Op::CallNat {
                            nat,
                            recv: rreg,
                            argv_off,
                            argc,
                            dst,
                        },
                        sp,
                    );
                }
                Ok(Some(TY_BOOL))
            }
            sym::LEN => {
                if !args.is_empty() {
                    self.build.err(sp, "map.len() takes no arguments");
                    return Err(());
                }
                let dst = self.new_reg(TY_I32);
                {
                    let (argv_off, argc) = self.pool_args(&[]);
                    self.emit(
                        Op::CallNat {
                            nat: Nat::TableLen,
                            recv: rreg,
                            argv_off,
                            argc,
                            dst,
                        },
                        sp,
                    );
                }
                Ok(Some(TY_I32))
            }
            _ => {
                self.build.err(
                    sp,
                    format!(
                        "`map<K, V>` has no method `{}` — its members are `put`/`get`/`has`/`remove`/`len` (and the `map<K, V>::new`/`with_capacity` statics)",
                        name_text
                    ),
                );
                Err(())
            }
        }
    }

    /// The `str` receiver's members: slice, len, code_at and starts_with.
    #[allow(clippy::too_many_arguments)] // the lane's baseline locals — plumbing, not an API to nest
    fn compile_str_member(
        &mut self,
        recv: ExprRef,
        rt: TypeId,
        rreg: u16,
        name: IdentId,
        name_text: &str,
        args: &[ExprRef],
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        if name == sym::SLICE && args.len() == 2 {
            // s.slice(from, to) — an O(1) view
            let ft = self.compile_expr(args[0], Some(TY_I32))?;
            if ft != TY_I32 && !self.placeholder_mentions(ft) {
                self.build.err(sp, "slice(from, to) takes `i32` bounds");
                return Err(());
            }
            let fr = self.code.last_reg();
            let tt = self.compile_expr(args[1], Some(TY_I32))?;
            if tt != TY_I32 && !self.placeholder_mentions(tt) {
                self.build.err(sp, "slice(from, to) takes `i32` bounds");
                return Err(());
            }
            let tr = self.code.last_reg();
            let dst = self.new_reg(TY_STR);
            {
                let (argv_off, argc) = self.pool_args(&[fr, tr]);
                self.emit(
                    Op::CallNat {
                        nat: Nat::StrSlice,
                        recv: rreg,
                        argv_off,
                        argc,
                        dst,
                    },
                    sp,
                );
            }
            return Ok(Some(TY_STR));
        }
        if name == sym::LEN && args.is_empty() {
            if let Some(info) = self.slice_info(rt) {
                self.emit_slice_len(rreg, &info, sp)?;
                return Ok(Some(TY_I32));
            }
        }
        if name == sym::CODE_AT && args.len() == 1 {
            // s.code_at(i) -> u32 (json-perf phase 2) — the
            // codepoint at codepoint index i; out-of-bounds traps
            // (the index is a bug, not data — the `slice` law)
            let it = self.compile_expr(args[0], Some(TY_I32))?;
            if it != TY_I32 && !self.placeholder_mentions(it) {
                self.build.err(sp, "code_at(i) takes an `i32` index");
                return Err(());
            }
            let ir = self.code.last_reg();
            // ONE op — the u32 codepoint (the char exorcism's
            // re-spell; see s.code())
            let dst = self.new_reg(TY_U32);
            self.emit(
                Op::StrCodeAt {
                    dst,
                    s: rreg,
                    idx: ir,
                },
                sp,
            );
            self.code.set_last_reg(dst);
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
                self.build.err(sp, "starts_with(head) takes a `str` head");
                return Err(());
            }
            let hr = self.code.last_reg();
            let dst = self.new_reg(TY_BOOL);
            {
                let (argv_off, argc) = self.pool_args(&[hr]);
                self.emit(
                    Op::CallNat {
                        nat: Nat::StrStartsWith,
                        recv: rreg,
                        argv_off,
                        argc,
                        dst,
                    },
                    sp,
                );
            }
            return Ok(Some(TY_BOOL));
        }
        // a registered trait impl on the ref target dispatches
        // statically on the bare receiver — the
        // concrete and slot ABIs coincide for ref targets (P1.1),
        // so the raw register crosses as-is (`k.hash()` /
        // `k.hash_eq(..)` in a monomorphized map body, P4)
        let who = recv_name(self.pkg_scope, self.module(), recv);
        self.build.err(sp, format!(
            "`str` has no method `{}` — its members are `len`/`code_at`/`slice`/`starts_with` (the type-methods `str::join`/`str::from_code`; the codec `encode_utf8`/`decode_utf8` are gated free fns; receiver `{who}`)",
            name_text
        ));
        Err(())
    }

    /// The `bytes` receiver's members: len and slice.
    #[allow(clippy::too_many_arguments)] // the lane's baseline locals — plumbing, not an API to nest
    fn compile_bytes_member(
        &mut self,
        recv: ExprRef,
        rt: TypeId,
        rreg: u16,
        name: IdentId,
        name_text: &str,
        args: &[ExprRef],
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        if name == sym::LEN && args.is_empty() {
            if let Some(info) = self.slice_info(rt) {
                self.emit_slice_len(rreg, &info, sp)?;
                return Ok(Some(TY_I32));
            }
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
                self.build.err(sp, "slice(from, to) takes `i32` bounds");
                return Err(());
            }
            let fr = self.code.last_reg();
            let tt = self.compile_expr(args[1], Some(TY_I32))?;
            if tt != TY_I32 && !self.placeholder_mentions(tt) {
                self.build.err(sp, "slice(from, to) takes `i32` bounds");
                return Err(());
            }
            let tr = self.code.last_reg();
            let live = self.new_reg(TY_I32);
            {
                let (argv_off, argc) = self.pool_args(&[]);
                self.emit(
                    Op::CallNat {
                        nat: Nat::ArrLen,
                        recv: rreg,
                        argv_off,
                        argc,
                        dst: live,
                    },
                    sp,
                );
            }
            let dst = self.new_reg(TY_BYTES);
            {
                let (argv_off, argc) = self.pool_args(&[fr, tr, live]);
                self.emit(
                    Op::CallNat {
                        nat: Nat::ArrSlice,
                        recv: rreg,
                        argv_off,
                        argc,
                        dst,
                    },
                    sp,
                );
            }
            self.code.set_last_reg(dst);
            return Ok(Some(TY_BYTES));
        }
        // a registered trait impl on the ref target dispatches
        // statically on the bare receiver (same law as `str`
        // above — one ABI variant, the raw register crosses)
        let who = recv_name(self.pkg_scope, self.module(), recv);
        self.build.err(sp, format!(
            "`bytes` has no method `{}` — its members are `len`/`slice` (`decode_utf8`/`decode_utf8_lossy` are the gated free fns; `bytes::concat` is the one materializer; receiver `{who}`)",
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
        rreg: u16,
        name: IdentId,
        name_text: &str,
        args: &[ExprRef],
        recv: ExprRef,
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        // the float math surface (the primitive law): `x.sqrt()` on
        // an `f64`/`f32` receiver — ambient like the integers'
        // numeric methods, lowered to the per-width `Nat` off the
        // ONE table (`rut_ir::primitives::float_member`), the width
        // riding the receiver. The receiver is compiled once above;
        // its register is reused, so a side-effecting receiver
        // still evaluates exactly once.
        let prim_id = if matches!(p, PrimTy::F32) {
            sym::F32
        } else {
            sym::F64
        };
        let Some(nat) = rut_ir::primitives::float_member(prim_id, name) else {
            let who = recv_name(self.pkg_scope, self.module(), recv);
            self.build.err(sp, format!(
                "`{}` has no method `{}` — its members are the float math surface: sqrt/floor/ceil/round/trunc/exp/ln/log2/log10/sin/cos/tan/asin/acos/atan/sinh/cosh/tanh/abs/signum/pow/atan2/hypot/copysign/fma/min/max (compiler-lowered; receiver `{who}`)",
                self.types.name(rt),
                name_text
            ));
            return Err(());
        };
        // the signature: the receiver's width is every
        // argument's width (the arity data rides the table's
        // lane — `float_member_args`)
        let want = rut_ir::primitives::float_member_args(nat) as usize;
        if args.len() != want {
            let call = member_call_shape(name_text, want);
            let count = match want {
                0 => "no arguments",
                1 => "one argument",
                _ => "two arguments",
            };
            self.build.err(sp, format!("`{call}` takes {count}"));
            return Err(());
        }
        let mut argv = Vec::with_capacity(want);
        for a in args {
            let t = self.compile_expr(*a, Some(rt))?;
            if t != rt
                && !self.types.is_err(t)
                && !self.types.is_err(rt)
                && !self.placeholder_mentions(t)
                && !self.placeholder_mentions(rt)
            {
                let call = member_call_shape(name_text, want);
                let s = if want == 1 { "" } else { "s" };
                let count = if want == 1 { "one " } else { "two " };
                self.build.err(
                    self.at_any(a.any()),
                    format!(
                        "`{call}` takes {count}`{}` argument{s} — the receiver's width",
                        self.types.name(rt)
                    ),
                );
            }
            argv.push(self.code.last_reg());
        }
        let dst = self.new_reg(rt);
        {
            let (argv_off, argc) = self.pool_args(&argv);
            self.emit(
                Op::CallNat {
                    nat,
                    recv: rreg,
                    argv_off,
                    argc,
                    dst,
                },
                sp,
            );
        }
        Ok(Some(rt))
    }
}
