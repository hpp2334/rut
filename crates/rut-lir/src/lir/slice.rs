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
    pub source: SliceSource,
    pub elem: TypeId,
}

impl SliceInfo {
    /// The loop reads the length ONCE at entry (the snapshot-iteration
    /// law): `str`/`bytes` are immutable, and a growable `[T]`'s body
    /// pushes do not extend the walk. Every sequence is snapshot-length.
    pub(crate) fn snapshot_len(&self) -> bool {
        true
    }
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// Resolve the `Iter` impl for `ty`, if any.
    pub(crate) fn slice_info(&mut self, ty: TypeId) -> Option<SliceInfo> {
        match self.ctx.types.kind(ty).clone() {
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

    /// Resolve the `Iterable` impl for `ty`, if any: `(impl index, Item,
    /// target subst)`. The subst resolves the `next` body and its return
    /// `s.len()` — the element count.
    pub(crate) fn emit_slice_len(&mut self, recv: u16, info: &SliceInfo, sp: u32) -> TcResult<u16> {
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
    /// refine it to `OptPrimLoad` when the only use is the payload read.
    pub(crate) fn emit_slice_get(
        &mut self,
        recv: u16,
        idx: u16,
        info: &SliceInfo,
        sp: u32,
    ) -> TcResult<u16> {
        match &info.source {
            SliceSource::Array => {
                let repr = rut_core::types::arr_elem_repr(&self.ctx.types, info.elem);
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
                let repr = self.ctx.types.repr_of(TY_U8);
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
        sp: u32,
    ) -> TcResult<()> {
        match &info.source {
            SliceSource::Array => {
                let repr = rut_core::types::arr_elem_repr(&self.ctx.types, info.elem);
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
                self.ctx.err(
                    Span::new(sp, sp + 1),
                    "`str`/`bytes` are immutable — element assignment is not allowed",
                );
                Err(())
            }
        }
    }
}
