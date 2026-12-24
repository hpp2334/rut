//! Sequence lowering: `s.len()`, `s[i]`, `s[i] = v`,
//! and `for (x of s)` lower to the fused element ops — there is no
//! `Index` trait and no accessor inlining.
//!
//! Recognized sequences (the one-sequence law — nominal only):
//! - `Array<T>` — fused `arrget`/`arrlen`/`arrset`.
//! - `str` / `bytes` — the primitive cells (`strcodeat`/`strlen`,
//!   `bytesget`/`byteslen`).
//!
//! A record does not become a sequence by having `buf` and `len`.
//!
//! Elements are ordinary slots: a `[?T]` backing stores the
//! nullable handles directly — loads yield the `?T` (uses auto-deref),
//! stores take the boxed handle the `T → ?T` coercion minted. There is
//! no deref-on-load/box-on-store special case.
//!
//! `str`/`bytes` are immutable: element assignment traps at compile
//! time on them.

use super::*;

#[derive(Clone)]
pub(crate) enum SliceSource {
    /// builtin `Array<T>` — fused element ops
    Array,
    /// builtin `str` — one-codepoint `str` elements
    Str,
    /// builtin `bytes` — `u8` elements
    Bytes,
}

#[derive(Clone)]
pub(crate) struct SliceInfo {
    pub(crate) source: SliceSource,
    pub(crate) elem: TypeId,
}

impl SliceInfo {
    /// The loop reads the length ONCE at entry (the snapshot-iteration
    /// law): `str`/`bytes` are immutable, and a growable `[T]`'s body
    /// pushes do not extend the walk. Every sequence is snapshot-length.
    pub(crate) fn snapshot_len(&self) -> bool {
        true
    }
}

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    /// Resolve the `Iter` impl for `ty`, if any.
    pub(crate) fn slice_info(&mut self, ty: TypeId) -> Option<SliceInfo> {
        match self.types.table().kind(ty).clone() {
            TyKind::Array { elem } => Some(SliceInfo {
                source: SliceSource::Array,
                elem,
            }),
            TyKind::Str => Some(SliceInfo {
                source: SliceSource::Str,
                elem: TY_STR,
            }),
            TyKind::Bytes => Some(SliceInfo {
                source: SliceSource::Bytes,
                elem: TY_U8,
            }),
            _ => None,
        }
    }

    /// Emit `ty`'s sequence length: the element count (`[T]`'s
    /// `s.len()`, `str`'s, `bytes`'s).
    pub(crate) fn emit_slice_len(
        &mut self,
        recv: u16,
        info: &SliceInfo,
        sp: ModuleFileSpan,
    ) -> TcResult<u16> {
        match &info.source {
            SliceSource::Array => {
                let dst = self.new_reg(TY_I32);
                {
                    let (argv_off, argc) = self.pool_args(&[]);
                    self.emit(
                        Op::CallNat {
                            nat: Nat::ArrLen,
                            recv,
                            argv_off,
                            argc,
                            dst,
                        },
                        sp,
                    );
                }
                Ok(dst)
            }
            SliceSource::Str => {
                let dst = self.new_reg(TY_I32);
                {
                    let (argv_off, argc) = self.pool_args(&[]);
                    self.emit(
                        Op::CallNat {
                            nat: Nat::StrLen,
                            recv,
                            argv_off,
                            argc,
                            dst,
                        },
                        sp,
                    );
                }
                Ok(dst)
            }
            SliceSource::Bytes => {
                let dst = self.new_reg(TY_I32);
                {
                    let (argv_off, argc) = self.pool_args(&[]);
                    self.emit(
                        Op::CallNat {
                            nat: Nat::ArrLen,
                            recv,
                            argv_off,
                            argc,
                            dst,
                        },
                        sp,
                    );
                }
                Ok(dst)
            }
        }
    }

    /// `s[i]` — element read; the VM bounds-traps. The shared slot comes
    /// out as-is: a `?T` element yields its handle, and every
    /// use auto-derefs. A `[?prim]` backing carries the primitive-optional
    /// element repr (the raw payload + nil-tag store): the read mints a
    /// fresh opt value (value semantics), and the deref-fold peephole may
    /// refine it to the raw form, `OptRaw`, when the only use is the payload read.
    pub(crate) fn emit_slice_get(
        &mut self,
        recv: u16,
        idx: u16,
        info: &SliceInfo,
        sp: ModuleFileSpan,
    ) -> TcResult<u16> {
        match &info.source {
            SliceSource::Array => {
                let repr = self.types.table().elem_of(info.elem);
                let dst = self.new_reg(info.elem);
                self.emit(
                    Op::ArrGet {
                        dst,
                        arr: recv,
                        idx,
                        repr,
                    },
                    sp,
                );
                Ok(dst)
            }
            SliceSource::Str => {
                // StrCodeAt yields the u32 codepoint (the char exorcism's
                // re-spell); StrFromCode mints the 1-codepoint str from it
                let cp = self.new_reg(TY_U32);
                self.emit(
                    Op::StrCodeAt {
                        dst: cp,
                        s: recv,
                        idx,
                    },
                    sp,
                );
                let dst = self.new_reg(TY_STR);
                {
                    let (argv_off, argc) = self.pool_args(&[cp]);
                    self.emit(
                        Op::CallNat {
                            nat: Nat::StrFromCode,
                            recv: NOREG,
                            argv_off,
                            argc,
                            dst,
                        },
                        sp,
                    );
                }
                Ok(dst)
            }
            SliceSource::Bytes => {
                let repr = self.types.table().elem_of(TY_U8);
                let dst = self.new_reg(TY_U8);
                self.emit(
                    Op::ArrGet {
                        dst,
                        arr: recv,
                        idx,
                        repr,
                    },
                    sp,
                );
                Ok(dst)
            }
        }
    }

    /// `s[i] = val` — element write. Only the concrete `Array` path
    /// has a mutable element; `str`/`bytes` are immutable. A `[?prim]`
    /// backing encodes the stored `?prim` value into the raw payload +
    /// nil tag (no rc on either side).
    pub(crate) fn emit_slice_set(
        &mut self,
        recv: u16,
        idx: u16,
        val: u16,
        info: &SliceInfo,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        match &info.source {
            SliceSource::Array => {
                let repr = self.types.table().elem_of(info.elem);
                self.emit(
                    Op::ArrSet {
                        arr: recv,
                        idx,
                        val,
                        repr,
                    },
                    sp,
                );
                Ok(())
            }
            SliceSource::Str | SliceSource::Bytes => {
                self.build.err(
                    sp.range(sp.value.lo, sp.value.lo + 1),
                    "`str`/`bytes` are immutable — element assignment is not allowed",
                );
                Err(())
            }
        }
    }

    /// The sequence receiver's members: `len`, `slice`, `push` and `pop` over the one-sequence law.
    #[allow(clippy::too_many_arguments)] // the lane's baseline locals — plumbing, not an API to nest
    pub(crate) fn compile_sequence_member(
        &mut self,
        rt: TypeId,
        rreg: u16,
        name: IdentId,
        name_text: &str,
        args: &[ExprRef],
        generics: &[TyRef],
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        // `s.len()` — the Slice surface member shared by every sequence;
        // lowered fused (`[T]`, `str`, `bytes`)
        if name == sym::LEN && args.is_empty() {
            if let Some(info) = self.slice_info(rt) {
                // the fused member declares no binders — the arity gate
                self.check_method_generics(name_text, 0, generics)?;
                self.emit_slice_len(rreg, &info, sp)?;
                return Ok(Some(TY_I32));
            }
        }
        // `a.slice(from, to)` — an O(1) array share: mints an ordinary
        // `[T]` cell sharing the receiver's block. Reads go through the
        // window; the first write on either side copies that side's
        // window into a fresh block. str has its own slice (handled
        // above).
        if name == sym::SLICE && args.len() == 2 {
            if let Some(info) = self.slice_info(rt) {
                // the fused member declares no binders — the arity gate
                self.check_method_generics(name_text, 0, generics)?;
                match &info.source {
                    SliceSource::Array => {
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
                        let dst = self.new_reg(rt);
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
                        return Ok(Some(rt));
                    }
                    _ => {
                        self.build
                            .err(sp, "`slice` on this sequence is not supported");
                        return Err(());
                    }
                }
            }
        }
        // `a.push(v)` / `a.pop()` — the growable `[T]` surface (the
        // one-sequence law). Only the builtin array arm: `str`/`bytes`
        // never grow (their own arms above diagnose the member miss).
        if let Some(info) = self.slice_info(rt) {
            if matches!(info.source, SliceSource::Array) {
                if name == sym::PUSH {
                    if args.len() != 1 {
                        self.build.err(
                            sp,
                            format!(
                                "`push` takes one argument — `a.push(v)` (got {})",
                                args.len()
                            ),
                        );
                        return Err(());
                    }
                    self.check_method_generics(name_text, 0, generics)?;
                    let at = self.compile_expr(args[0], Some(info.elem))?;
                    let arg = self.code.last_reg();
                    if !self.widens_val(args[0], at, info.elem) {
                        self.build.err(
                            self.at_any(args[0].any()),
                            format!(
                                "argument 1 is `{}`, `{}` expected",
                                self.types.name(at),
                                self.types.name(info.elem)
                            ),
                        );
                    }
                    let dst = self.new_reg(TY_NIL);
                    {
                        let (argv_off, argc) = self.pool_args(&[arg]);
                        self.emit(
                            Op::CallNat {
                                nat: Nat::ArrPush,
                                recv: rreg,
                                argv_off,
                                argc,
                                dst,
                            },
                            sp,
                        );
                    }
                    return Ok(Some(TY_NIL));
                }
                if name == sym::POP {
                    if !args.is_empty() {
                        self.build
                            .err(sp, format!("`pop` takes no arguments (got {})", args.len()));
                        return Err(());
                    }
                    self.check_method_generics(name_text, 0, generics)?;
                    let dst = self.new_reg(info.elem);
                    {
                        let (argv_off, argc) = self.pool_args(&[]);
                        self.emit(
                            Op::CallNat {
                                nat: Nat::ArrPop,
                                recv: rreg,
                                argv_off,
                                argc,
                                dst,
                            },
                            sp,
                        );
                    }
                    self.code.set_last_reg(dst);
                    return Ok(Some(info.elem));
                }
            }
        }
        Ok(None)
    }
}
