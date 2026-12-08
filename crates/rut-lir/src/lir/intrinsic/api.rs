//! The intrinsic lowering table (v36): the compiler's ONE home mapping
//! each engine item to its implementation. The `builtin` package's
//! declaration is the surface; this table never re-declares a signature
//! — it lowers a call site from the item's linkage flag.
//!
//! Entries are keyed by the type's well-known name (`RunContext`,
//! `StackTrace`, `Weak`, `Future`, `DisposalContext`) plus the member
//! name, or by the free fn's name. `Future` and `DisposalContext` have
//! no members (the weave and the VM mint them), so they carry no rows.
//!
//! The host-row names here are the VM's internal row names, spelled
//! under [`sym::ENGINE_PKG`] (the engine is their only registrant).

use crate::lir::*;

/// How one intrinsic item lowers at the call site.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// a receiver method: read the hidden slot 0, call the host row.
    SlotHost,
    /// a static capture: the host row answers an `opaque` box, mint the
    /// declared return type around slot 0.
    Mint,
    /// a static `Weak::new(v)`: box the argument, call the host row,
    /// mint the declared return type.
    MintFromArg,
    /// an instance `Weak::upgrade`: read slot 0, call the host row for a
    /// `?opaque`, then `downcast<T>` (nil stays nil).
    SlotDowncast,
    /// a free fn: the op sequence lives in `lower_intrinsic_free`.
    Free,
}

struct Entry {
    owner: Option<&'static str>,
    name: &'static str,
    /// the host registration row's bare suffix (`run_checkpoint`); empty
    /// for a free fn.
    host: &'static str,
    shape: Shape,
}

const ENTRIES: &[Entry] = &[
    // ---- RunContext ----
    Entry {
        owner: Some("RunContext"),
        name: "checkpoint",
        host: "run_checkpoint",
        shape: Shape::SlotHost,
    },
    Entry {
        owner: Some("RunContext"),
        name: "cancelled",
        host: "run_cancelled",
        shape: Shape::SlotHost,
    },
    // ---- StackTrace ----
    Entry {
        owner: Some("StackTrace"),
        name: "capture",
        host: "capture_stacktrace",
        shape: Shape::Mint,
    },
    Entry {
        owner: Some("StackTrace"),
        name: "len",
        host: "trace_len",
        shape: Shape::SlotHost,
    },
    Entry {
        owner: Some("StackTrace"),
        name: "name",
        host: "trace_name",
        shape: Shape::SlotHost,
    },
    Entry {
        owner: Some("StackTrace"),
        name: "line",
        host: "trace_line",
        shape: Shape::SlotHost,
    },
    Entry {
        owner: Some("StackTrace"),
        name: "col",
        host: "trace_col",
        shape: Shape::SlotHost,
    },
    Entry {
        owner: Some("StackTrace"),
        name: "render",
        host: "trace_render",
        shape: Shape::SlotHost,
    },
    // ---- Weak ----
    Entry {
        owner: Some("Weak"),
        name: "new",
        host: "weak_new",
        shape: Shape::MintFromArg,
    },
    Entry {
        owner: Some("Weak"),
        name: "upgrade",
        host: "weak_upgrade",
        shape: Shape::SlotDowncast,
    },
    // ---- the free codec family ----
    Entry {
        owner: None,
        name: "panic",
        host: "",
        shape: Shape::Free,
    },
    Entry {
        owner: None,
        name: "encode_utf8",
        host: "",
        shape: Shape::Free,
    },
    Entry {
        owner: None,
        name: "decode_utf8",
        host: "",
        shape: Shape::Free,
    },
    Entry {
        owner: None,
        name: "decode_utf8_lossy",
        host: "",
        shape: Shape::Free,
    },
];

/// The table's row for `(owner, name)` — `owner` is the well-known type
/// name (`None` for a free fn).
fn entry(owner: Option<&str>, name: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| e.owner == owner && e.name == name)
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// Mint (or reuse) the bodyless native host row under the engine's
    /// scope and answer its fn id. The `(params, ret)` ride
    /// `Ctx::native_thunks`, which `compile_host_thunk` reads.
    fn intrinsic_host_row(&mut self, host: &str, params: Vec<TypeId>, ret: TypeId) -> u32 {
        let name = self.ctx.intern(&format!("{}::{host}", sym::ENGINE_PKG));
        self.ctx.native_thunks.insert(name, (params, ret));
        self.ctx.ensure_inst(Inst {
            key: FnKey::HostThunk(name),
            subst: vec![],
            iface_origins: vec![],
        })
    }

    /// Emit `Call` to a native host row over already-compiled args.
    fn intrinsic_host_call(
        &mut self,
        host: &str,
        params: Vec<TypeId>,
        ret: TypeId,
        args: &[u16],
        sp: Span,
    ) -> u16 {
        let fid = self.intrinsic_host_row(host, params, ret);
        let dst = self.new_reg(ret);
        let (argv_off, argc) = self.pool_args(args);
        self.emit(
            Op::Call {
                func: fid,
                argv_off,
                argc,
                dst,
            },
            sp.lo,
        );
        dst
    }

    /// Wrap an `opaque` payload in the intrinsic type's hidden slot 0.
    fn intrinsic_mint(&mut self, ty: TypeId, payload: u16, sp: Span) -> u16 {
        let dst = self.new_reg(ty);
        self.emit(Op::NewCell { dst, ty }, sp.lo);
        self.emit(
            Op::SetF {
                obj: dst,
                field: 0,
                val: payload,
                repr: Repr::Ref,
            },
            sp.lo,
        );
        dst
    }

    /// Read an intrinsic receiver's hidden slot 0.
    fn intrinsic_slot(&mut self, recv: u16, sp: Span) -> u16 {
        let dst = self.new_reg(TY_OPAQUE);
        self.emit(
            Op::GetF {
                dst,
                obj: recv,
                field: 0,
                repr: self.ctx.types.repr_of(TY_OPAQUE),
            },
            sp.lo,
        );
        dst
    }

    /// Lower an intrinsic member call. `owner` names the declaring type
    /// (the well-known base name), `recv` the receiver register for an
    /// instance member, `ptys` the declared params (receiver excluded)
    /// and `ret_ty` the projected return. `None` = the table has no row
    /// (the caller reports the missing lowering).
    #[allow(clippy::too_many_arguments)] // the call site's whole shape — plumbing
    pub(crate) fn lower_intrinsic_method(
        &mut self,
        owner: IdentId,
        name: IdentId,
        recv: Option<u16>,
        aregs: &[u16],
        ptys: &[TypeId],
        ret_ty: TypeId,
        sp: Span,
    ) -> Option<TcResult<TypeId>> {
        let owner_text = self.ctx.name(owner).to_string();
        let name_text = self.ctx.name(name).to_string();
        let e = entry(Some(&owner_text), &name_text)?;
        Some(self.run_intrinsic_entry(e, recv, aregs, ptys, ret_ty, sp))
    }

    #[allow(clippy::too_many_arguments)]
    fn run_intrinsic_entry(
        &mut self,
        e: &'static Entry,
        recv: Option<u16>,
        aregs: &[u16],
        ptys: &[TypeId],
        ret_ty: TypeId,
        sp: Span,
    ) -> TcResult<TypeId> {
        match e.shape {
            Shape::SlotHost => {
                let recv = recv.ok_or(())?;
                let slot = self.intrinsic_slot(recv, sp);
                let mut params = vec![TY_OPAQUE];
                params.extend_from_slice(ptys);
                let mut args = vec![slot];
                args.extend_from_slice(aregs);
                let out = self.intrinsic_host_call(e.host, params, ret_ty, &args, sp);
                self.last_reg = out;
                Ok(ret_ty)
            }
            Shape::Mint => {
                let payload = self.intrinsic_host_call(e.host, vec![], TY_OPAQUE, &[], sp);
                let dst = self.intrinsic_mint(ret_ty, payload, sp);
                self.last_reg = dst;
                Ok(ret_ty)
            }
            Shape::MintFromArg => {
                let src = *aregs.first().ok_or(())?;
                let boxed = self.new_reg(TY_OPAQUE);
                self.emit(
                    Op::Box {
                        dst: boxed,
                        val: src,
                        ty: ptys.first().copied().unwrap_or(TY_OPAQUE),
                    },
                    sp.lo,
                );
                let payload =
                    self.intrinsic_host_call(e.host, vec![TY_OPAQUE], TY_OPAQUE, &[boxed], sp);
                let dst = self.intrinsic_mint(ret_ty, payload, sp);
                // the construction consumes its argument (the old source
                // wrapper's by-value parameter): release the caller's
                // temporary and the erasure box that carried it, so a
                // weak never keeps its referent alive. The caller's OWN
                // binding (a copy into `src`) keeps its reference.
                let null = self.emit_null(sp.lo);
                self.emit(
                    Op::MovRef {
                        dst: src,
                        src: null,
                    },
                    sp.lo,
                );
                self.emit(
                    Op::MovRef {
                        dst: boxed,
                        src: null,
                    },
                    sp.lo,
                );
                self.last_reg = dst;
                Ok(ret_ty)
            }
            Shape::SlotDowncast => {
                let recv = recv.ok_or(())?;
                let slot = self.intrinsic_slot(recv, sp);
                let opt =
                    self.intrinsic_host_call(e.host, vec![TY_OPAQUE], TY_OPT_OPAQUE, &[slot], sp);
                let elem = match self.ctx.types.kind(ret_ty) {
                    TyKind::Opt { elem } => *elem,
                    _ => TY_OPAQUE,
                };
                let result = self.new_reg(ret_ty);
                let l_some = self.new_label();
                let l_none = self.new_label();
                let l_end = self.new_label();
                let nul = self.emit_null(sp.lo);
                let some = self.new_reg(TY_BOOL);
                self.emit(
                    Op::RefEq {
                        eq: false,
                        dst: some,
                        a: opt,
                        b: nul,
                    },
                    sp.lo,
                );
                self.br(some, l_some, l_none);
                self.bind(l_some);
                let boxed = self.new_reg(TY_OPAQUE);
                self.emit(
                    Op::GetF {
                        dst: boxed,
                        obj: opt,
                        field: 0,
                        repr: self.ctx.types.repr_of(TY_OPAQUE),
                    },
                    sp.lo,
                );
                self.emit_opaque_downcast(elem, boxed, sp)?;
                let recovered = self.last_reg;
                self.emit(
                    Op::MovRef {
                        dst: result,
                        src: recovered,
                    },
                    sp.lo,
                );
                self.jmp(l_end);
                self.bind(l_none);
                self.emit(
                    Op::ConstRaw {
                        dst: result,
                        bits: 0,
                    },
                    sp.lo,
                );
                self.bind(l_end);
                self.last_reg = result;
                Ok(ret_ty)
            }
            Shape::Free => unreachable!("a method lookup never answers a free row"),
        }
    }

    /// Lower an intrinsic free fn (`panic`, the codec family).
    /// `None` = the name is not an intrinsic free fn.
    pub(crate) fn lower_intrinsic_free(
        &mut self,
        name: IdentId,
        args: &[ExprRef],
        sp: Span,
    ) -> Option<TcResult<TypeId>> {
        let name_text = self.ctx.name(name).to_string();
        if let Some(e) = entry(None, &name_text) {
            return Some(self.run_intrinsic_free(e, args, sp));
        }
        let sig = self.local_intrinsic_sig(name)?;
        Some(self.lower_intrinsic_host_free(&name_text, sig, args, sp))
    }

    /// The local (engine-package) bodyless intrinsic fn's signature. The
    /// engine's own source calls its rows directly (e.g. `builtin`'s
    /// `reflect.rut` doors); the declaration's linkage is the lane key.
    fn local_intrinsic_sig(&mut self, name: IdentId) -> Option<(Vec<TypeId>, TypeId)> {
        let (_, fnode) = self
            .ctx
            .fn_nodes
            .iter()
            .find(|(n, _)| *n == name)
            .copied()?;
        let fd = fnode.get(self.ctx.ast).clone();
        if fd.linkage() != rut_ast::Linkage::Intrinsic || !fd.generics.is_empty() {
            return None;
        }
        let callee_mod = self.ctx.mod_of(fnode.span(self.ctx.ast)).to_string();
        let saved = std::mem::replace(&mut self.ctx.cur_mod, callee_mod);
        let mut params = Vec::with_capacity(fd.params.len());
        for p in &fd.params {
            let t = self.ctx.param_ty(*p)?;
            params.push(self.ctx.resolve_type(t, &[]));
        }
        let ret = fd
            .ret
            .map(|r| self.ctx.resolve_type(r, &[]))
            .unwrap_or(TY_NIL);
        self.ctx.cur_mod = saved;
        Some((params, ret))
    }

    /// A host-backed intrinsic free fn: the engine's pre-bound row under
    /// the engine scope. Arguments compile under their declared params.
    fn lower_intrinsic_host_free(
        &mut self,
        host: &str,
        (params, ret): (Vec<TypeId>, TypeId),
        args: &[ExprRef],
        sp: Span,
    ) -> TcResult<TypeId> {
        if args.len() != params.len() {
            self.ctx.err(
                sp,
                format!(
                    "`{host}` takes {} argument(s), {} given",
                    params.len(),
                    args.len()
                ),
            );
            return Err(());
        }
        let mut aregs = Vec::with_capacity(args.len());
        for (a, p) in args.iter().zip(params.iter()) {
            let t = self.compile_expr(*a, Some(*p))?;
            if !self.widens(t, *p) {
                self.ctx.err(
                    a.span(self.ctx.ast),
                    format!(
                        "argument is `{}`, `{}` expected",
                        self.ctx.type_name(t),
                        self.ctx.type_name(*p)
                    ),
                );
            }
            aregs.push(self.last_reg);
        }
        let dst = self.intrinsic_host_call(host, params, ret, &aregs, sp);
        self.last_reg = dst;
        Ok(ret)
    }

    fn run_intrinsic_free(
        &mut self,
        e: &'static Entry,
        args: &[ExprRef],
        sp: Span,
    ) -> TcResult<TypeId> {
        match e.name {
            "panic" => {
                if args.len() != 1 {
                    self.ctx.err(sp, "panic(msg) takes a message");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_STR))?;
                if t != TY_STR {
                    self.ctx.err(sp, "panic takes a `str`");
                }
                self.emit(Op::Panic { msg: self.last_reg }, sp.lo);
                Ok(TY_NIL)
            }
            "encode_utf8" => {
                // `encode_utf8(s) -> bytes`: the UTF-8 octets. The
                // lowering is the EXISTING inline two-pass walker.
                if args.len() != 1 {
                    self.ctx.err(sp, "encode_utf8(s) takes one `str`");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_STR))?;
                if t != TY_STR {
                    self.ctx.err(
                        sp,
                        format!(
                            "encode_utf8 expects a `str` — found `{}`",
                            self.ctx.type_name(t)
                        ),
                    );
                    return Err(());
                }
                let src = self.last_reg;
                let dst = self.emit_string_encode(src, sp.lo);
                self.last_reg = dst;
                Ok(TY_BYTES)
            }
            "decode_utf8" => {
                // `decode_utf8(b) -> (?str, ?str)`: the STRICT decode —
                // `(str, nil)` on success, `(nil, "invalid UTF-8 at
                // octet {i}")` on failure, exactly one leg non-nil.
                if args.len() != 1 {
                    self.ctx.err(sp, "decode_utf8(b) takes one `bytes`");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_BYTES))?;
                if t != TY_BYTES {
                    self.ctx.err(
                        sp,
                        format!(
                            "decode_utf8 expects `bytes` — found `{}`",
                            self.ctx.type_name(t)
                        ),
                    );
                    return Err(());
                }
                let src = self.last_reg;
                let os = self.ctx.mk_opt(TY_STR);
                let tty = self.ctx.mk_tuple(vec![os, os]);
                let dst = self.new_reg(tty);
                self.emit(Op::DecodeUtf8 { dst, src, ty: tty }, sp.lo);
                self.last_reg = dst;
                Ok(tty)
            }
            "decode_utf8_lossy" => {
                // `decode_utf8_lossy(b) -> str`: the lossy decode —
                // invalid octets yield U+FFFD.
                if args.len() != 1 {
                    self.ctx.err(sp, "decode_utf8_lossy(b) takes one `bytes`");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_BYTES))?;
                if t != TY_BYTES {
                    self.ctx.err(
                        sp,
                        format!(
                            "decode_utf8_lossy expects `bytes` — found `{}`",
                            self.ctx.type_name(t)
                        ),
                    );
                    return Err(());
                }
                let src = self.last_reg;
                let dst = self.new_reg(TY_STR);
                {
                    let (argv_off, argc) = self.pool_args(&[]);
                    self.emit(
                        Op::CallNat {
                            nat: rut_core::ops::Nat::DecodeUtf8Lossy,
                            recv: src,
                            argv_off,
                            argc,
                            dst,
                        },
                        sp.lo,
                    );
                }
                Ok(TY_STR)
            }
            _ => {
                self.ctx
                    .err(sp, format!("`{}` has no intrinsic lowering", e.name));
                Err(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The completeness half: every intrinsic item the live engine
    /// surface declares has exactly one row; every row names a declared
    /// item. The two "no members" types carry none — the weave and the VM
    /// mint them.
    #[test]
    fn every_intrinsic_item_has_one_lowering() {
        let items: &[(Option<&str>, &str)] = &[
            (Some("RunContext"), "checkpoint"),
            (Some("RunContext"), "cancelled"),
            (Some("StackTrace"), "capture"),
            (Some("StackTrace"), "len"),
            (Some("StackTrace"), "name"),
            (Some("StackTrace"), "line"),
            (Some("StackTrace"), "col"),
            (Some("StackTrace"), "render"),
            (Some("Weak"), "new"),
            (Some("Weak"), "upgrade"),
            (None, "panic"),
            (None, "encode_utf8"),
            (None, "decode_utf8"),
            (None, "decode_utf8_lossy"),
        ];
        for &(owner, name) in items {
            assert!(
                entry(owner, name).is_some(),
                "intrinsic item `{owner:?}::{name}` has no lowering"
            );
        }
        for e in ENTRIES {
            assert!(
                items.iter().any(|&(o, n)| o == e.owner && n == e.name),
                "lowering `{:?}::{}` names no declared item",
                e.owner,
                e.name
            );
        }
        // exactly one row per item — no duplicate keys
        for (i, a) in ENTRIES.iter().enumerate() {
            assert!(
                !ENTRIES[..i]
                    .iter()
                    .any(|b| a.owner == b.owner && a.name == b.name),
                "duplicate lowering for `{:?}::{}`",
                a.owner,
                a.name
            );
        }
        // the memberless types have no rows
        assert!(ENTRIES.iter().all(|e| e.owner != Some("Future")));
        assert!(ENTRIES.iter().all(|e| e.owner != Some("DisposalContext")));
    }
}
