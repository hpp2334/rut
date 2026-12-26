//! The intrinsic lowering table (v36): the compiler's ONE home mapping
//! each engine item to its implementation. The `builtin` package's
//! declaration is the surface; this table never re-declares a signature
//! — it lowers a call site from the item's linkage flag.
//!
//! Entries are keyed by the type's well-known id (`StackTrace`,
//! `Weak`, `Future`, `DisposalContext`) plus the member id, or by the
//! free function's id — ids compare, labels only speak. `Future` and `DisposalContext` have
//! no members (the engine and the VM mint them), so they carry no rows.
//!
//! The host-row names here are the VM's internal row names, spelled
//! under [`sym::ENGINE_PKG`] (the engine is their only registrant).

use crate::pkg::body::*;
use crate::pkg::state::TypeComposing;
use rut_ir::sym::{self, IdentId};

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
    /// a free function: the op sequence lives in `lower_intrinsic_free`.
    Free,
}

/// One row of the intrinsic lowering table; `host`/`shape` stay the
/// lowering's own vocabulary. `pub(super)`: the launcher family's
/// lowering (`intrinsic/launcher.rs`) reads its row's fields.
pub(crate) struct Entry {
    pub(crate) owner: Option<IdentId>,
    pub(crate) name: IdentId,
    /// the host registration row's bare suffix (`trace_len`); empty
    /// for a free function.
    host: &'static str,
    shape: Shape,
}

const ENTRIES: &[Entry] = &[
    // ---- StackTrace ----
    Entry {
        owner: Some(sym::STACK_TRACE),
        name: sym::CAPTURE,
        host: "capture_stacktrace",
        shape: Shape::Mint,
    },
    Entry {
        owner: Some(sym::STACK_TRACE),
        name: sym::LEN,
        host: "trace_len",
        shape: Shape::SlotHost,
    },
    Entry {
        owner: Some(sym::STACK_TRACE),
        name: sym::NAME,
        host: "trace_name",
        shape: Shape::SlotHost,
    },
    Entry {
        owner: Some(sym::STACK_TRACE),
        name: sym::LINE,
        host: "trace_line",
        shape: Shape::SlotHost,
    },
    Entry {
        owner: Some(sym::STACK_TRACE),
        name: sym::COL,
        host: "trace_col",
        shape: Shape::SlotHost,
    },
    Entry {
        owner: Some(sym::STACK_TRACE),
        name: sym::RENDER,
        host: "trace_render",
        shape: Shape::SlotHost,
    },
    // ---- Weak ----
    Entry {
        owner: Some(sym::WEAK),
        name: sym::NEW,
        host: "weak_new",
        shape: Shape::MintFromArg,
    },
    Entry {
        owner: Some(sym::WEAK),
        name: sym::UPGRADE,
        host: "weak_upgrade",
        shape: Shape::SlotDowncast,
    },
    // ---- the launcher family (the parked-stack law): the engine's
    // own async vocabulary, `builtin`'s private launcher rows — each
    // lowers to ONE `Op::CallNat`
    Entry {
        owner: None,
        name: sym::LAUNCH,
        host: "",
        shape: Shape::Free,
    },
    Entry {
        owner: None,
        name: sym::ABORT,
        host: "",
        shape: Shape::Free,
    },
    Entry {
        owner: None,
        name: sym::SLEEP,
        host: "",
        shape: Shape::Free,
    },
    Entry {
        owner: None,
        name: sym::RACE2,
        host: "",
        shape: Shape::Free,
    },
    Entry {
        owner: None,
        name: sym::RACE_ALL,
        host: "",
        shape: Shape::Free,
    },
    Entry {
        owner: None,
        name: sym::COMPLETER,
        host: "",
        shape: Shape::Free,
    },
    Entry {
        owner: None,
        name: sym::RESOLVE,
        host: "",
        shape: Shape::Free,
    },
    // ---- the free codec family ----
    Entry {
        owner: None,
        name: sym::PANIC,
        host: "",
        shape: Shape::Free,
    },
    Entry {
        owner: None,
        name: sym::ENCODE_UTF8,
        host: "",
        shape: Shape::Free,
    },
    Entry {
        owner: None,
        name: sym::DECODE_UTF8,
        host: "",
        shape: Shape::Free,
    },
    Entry {
        owner: None,
        name: sym::DECODE_UTF8_LOSSY,
        host: "",
        shape: Shape::Free,
    },
];

/// The table's row for `(owner, name)` — `owner` is the well-known type
/// name (`None` for a free function).
fn entry(owner: Option<IdentId>, name: IdentId) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| e.owner == owner && e.name == name)
}

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    /// Mint (or reuse) the bodyless native host row under the engine's
    /// scope and answer its fn id. The `(params, ret)` ride the scope's
    /// `host_sig` records, which `compile_host_thunk` reads.
    fn intrinsic_host_row(&mut self, host: &str, params: Vec<TypeId>, ret: TypeId) -> u32 {
        let full: Box<str> = format!("{}::{host}", sym::ENGINE_PKG).into();
        let name = crate::pkg::state::intern(self.names, &full);
        self.build.record_host_sig(full.clone(), (params, ret));
        crate::pkg::mono::ensure_inst(
            self.pkg_scope,
            self.types,
            self.build,
            Inst {
                key: FnKey::HostThunk(rut_ir::Name::new(name, full.clone())),
                subst: vec![],
                iface_origins: vec![],
            },
        )
    }

    /// Emit `Call` to a native host row over already-compiled args.
    fn intrinsic_host_call(
        &mut self,
        host: &str,
        params: Vec<TypeId>,
        ret: TypeId,
        args: &[u16],
        sp: ModuleFileSpan,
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
            sp,
        );
        dst
    }

    /// Wrap an `opaque` payload in the intrinsic type's hidden slot 0.
    fn intrinsic_mint(&mut self, ty: TypeId, payload: u16, sp: ModuleFileSpan) -> u16 {
        let dst = self.new_reg(ty);
        self.emit(Op::NewCell { dst, ty }, sp);
        self.emit(
            Op::SetF {
                obj: dst,
                field: 0,
                val: payload,
                repr: Repr::Ref,
            },
            sp,
        );
        dst
    }

    /// Read an intrinsic receiver's hidden slot 0.
    fn intrinsic_slot(&mut self, recv: u16, sp: ModuleFileSpan) -> u16 {
        let dst = self.new_reg(TY_OPAQUE);
        self.emit(
            Op::GetF {
                dst,
                obj: recv,
                field: 0,
                repr: self.types.table().repr_of(TY_OPAQUE),
            },
            sp,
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
        sp: ModuleFileSpan,
    ) -> Option<TcResult<TypeId>> {
        let e = entry(Some(owner), name)?;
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
        sp: ModuleFileSpan,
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
                self.code.set_last_reg(out);
                Ok(ret_ty)
            }
            Shape::Mint => {
                let payload = self.intrinsic_host_call(e.host, vec![], TY_OPAQUE, &[], sp);
                let dst = self.intrinsic_mint(ret_ty, payload, sp);
                self.code.set_last_reg(dst);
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
                    sp,
                );
                let payload =
                    self.intrinsic_host_call(e.host, vec![TY_OPAQUE], TY_OPAQUE, &[boxed], sp);
                let dst = self.intrinsic_mint(ret_ty, payload, sp);
                // the construction consumes its argument (the old source
                // wrapper's by-value parameter): release the caller's
                // temporary and the erasure box that carried it, so a
                // weak never keeps its referent alive. The caller's OWN
                // binding (a copy into `src`) keeps its reference.
                let null = self.emit_null(sp);
                self.emit(
                    Op::MovRef {
                        dst: src,
                        src: null,
                    },
                    sp,
                );
                self.emit(
                    Op::MovRef {
                        dst: boxed,
                        src: null,
                    },
                    sp,
                );
                self.code.set_last_reg(dst);
                Ok(ret_ty)
            }
            Shape::SlotDowncast => {
                let recv = recv.ok_or(())?;
                let slot = self.intrinsic_slot(recv, sp);
                let opt =
                    self.intrinsic_host_call(e.host, vec![TY_OPAQUE], TY_OPT_OPAQUE, &[slot], sp);
                let elem = match self.types.table().kind(ret_ty) {
                    TyKind::Opt { elem } => *elem,
                    _ => TY_OPAQUE,
                };
                let result = self.new_reg(ret_ty);
                let l_some = self.new_label();
                let l_none = self.new_label();
                let l_end = self.new_label();
                let nul = self.emit_null(sp);
                let some = self.new_reg(TY_BOOL);
                self.emit(
                    Op::RefEq {
                        eq: false,
                        dst: some,
                        a: opt,
                        b: nul,
                    },
                    sp,
                );
                self.br(some, l_some, l_none);
                self.bind(l_some);
                let boxed = self.new_reg(TY_OPAQUE);
                self.emit(
                    Op::GetF {
                        dst: boxed,
                        obj: opt,
                        field: 0,
                        repr: self.types.table().repr_of(TY_OPAQUE),
                    },
                    sp,
                );
                self.emit_opaque_downcast(elem, boxed, sp)?;
                let recovered = self.code.last_reg();
                self.emit(
                    Op::MovRef {
                        dst: result,
                        src: recovered,
                    },
                    sp,
                );
                self.jmp(l_end);
                self.bind(l_none);
                self.emit(
                    Op::ConstRaw {
                        dst: result,
                        bits: 0,
                    },
                    sp,
                );
                self.bind(l_end);
                self.code.set_last_reg(result);
                Ok(ret_ty)
            }
            Shape::Free => unreachable!("a method lookup never answers a free row"),
        }
    }

    /// Lower an intrinsic free function (the launcher family, `panic`,
    /// the codec family). `generics` are the call's type arguments —
    /// the launcher's `completer` is the one row that takes them.
    /// `None` = the name is not an intrinsic free function.
    pub(crate) fn lower_intrinsic_free(
        &mut self,
        name: IdentId,
        generics: &[TyRef],
        args: &[ExprRef],
        sp: ModuleFileSpan,
    ) -> Option<TcResult<TypeId>> {
        let name_text = self.pkg_scope.fn_text(name);
        if let Some(e) = entry(None, name) {
            return Some(self.run_intrinsic_free(e, generics, args, sp));
        }
        let sig = self.local_intrinsic_sig(name)?;
        Some(self.lower_intrinsic_host_free(&name_text, sig, args, sp))
    }

    /// The local (engine-package) bodyless intrinsic fn's signature. The
    /// engine's own source calls its rows directly (e.g. `builtin`'s
    /// `reflect.rut` doors); the declaration's linkage is the lane key.
    fn local_intrinsic_sig(&mut self, name: IdentId) -> Option<(Vec<TypeId>, TypeId)> {
        let fnode = self.pkg_scope.intrinsic_fn_decl(name)?;
        let fd = fnode.get(self.pkg_scope.files()).clone();
        if fd.linkage() != rut_ast::Linkage::Intrinsic || !fd.generics.is_empty() {
            return None;
        }
        // the row's signature resolves in the CALLEE's file — the
        // filed decl's own scope, named by the window
        self.in_module(fnode.file, |this| {
            let mut params = Vec::with_capacity(fd.params.len());
            for p in &fd.params {
                let t = this.param_ty(*p)?;
                params.push(this.types.resolve_sig_ty_deep(
                    this.build,
                    this.pkg_scope,
                    this.names,
                    this.emit,
                    fnode.file,
                    t,
                    &[],
                    None,
                ));
            }
            let ret = fd
                .ret
                .map(|r| {
                    this.types.resolve_sig_ty_deep(
                        this.build,
                        this.pkg_scope,
                        this.names,
                        this.emit,
                        fnode.file,
                        r,
                        &[],
                        None,
                    )
                })
                .unwrap_or(TY_NIL);
            Some((params, ret))
        })
    }

    /// A host-backed intrinsic free function: the engine's pre-bound row under
    /// the engine scope. Arguments compile under their declared params.
    fn lower_intrinsic_host_free(
        &mut self,
        host: &str,
        (params, ret): (Vec<TypeId>, TypeId),
        args: &[ExprRef],
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        if args.len() != params.len() {
            self.build.err(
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
                self.build.err(
                    self.at_any(a.any()),
                    format!(
                        "argument is `{}`, `{}` expected",
                        self.types.name(t),
                        self.types.name(*p)
                    ),
                );
            }
            aregs.push(self.code.last_reg());
        }
        let dst = self.intrinsic_host_call(host, params, ret, &aregs, sp);
        self.code.set_last_reg(dst);
        Ok(ret)
    }

    fn run_intrinsic_free(
        &mut self,
        e: &'static Entry,
        generics: &[TyRef],
        args: &[ExprRef],
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // the launcher family: each row is ONE `Op::CallNat`. The
        // declared signatures live in `builtin`'s `launcher` module —
        // the checks here are the lowerings' own (arity, the Future
        // kinds, `completer`'s one explicit type argument).
        if super::launcher::launcher_native(e.name).is_some() {
            return self.run_launcher_entry(e, generics, args, sp);
        }
        match e.name {
            id if id == sym::PANIC => {
                if args.len() != 1 {
                    self.build.err(sp, "panic(msg) takes a message");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_STR))?;
                if t != TY_STR && !self.placeholder_mentions(t) {
                    self.build.err(sp, "panic takes a `str`");
                }
                self.emit(
                    Op::Panic {
                        msg: self.code.last_reg(),
                    },
                    sp,
                );
                Ok(TY_NIL)
            }
            id if id == sym::ENCODE_UTF8 => {
                // `encode_utf8(s) -> bytes`: the UTF-8 octets. The
                // lowering is the EXISTING inline two-pass walker.
                if args.len() != 1 {
                    self.build.err(sp, "encode_utf8(s) takes one `str`");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_STR))?;
                if t != TY_STR && !self.placeholder_mentions(t) {
                    self.build.err(
                        sp,
                        format!(
                            "encode_utf8 expects a `str` — found `{}`",
                            self.types.name(t)
                        ),
                    );
                    return Err(());
                }
                let src = self.code.last_reg();
                let dst = self.emit_string_encode(src, sp);
                self.code.set_last_reg(dst);
                Ok(TY_BYTES)
            }
            id if id == sym::DECODE_UTF8 => {
                // `decode_utf8(b) -> (?str, ?str)`: the STRICT decode —
                // `(str, nil)` on success, `(nil, "invalid UTF-8 at
                // octet {i}")` on failure, exactly one leg non-nil.
                if args.len() != 1 {
                    self.build.err(sp, "decode_utf8(b) takes one `bytes`");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_BYTES))?;
                if t != TY_BYTES && !self.placeholder_mentions(t) {
                    self.build.err(
                        sp,
                        format!(
                            "decode_utf8 expects `bytes` — found `{}`",
                            self.types.name(t)
                        ),
                    );
                    return Err(());
                }
                let src = self.code.last_reg();
                let os = TypeComposing::opt(TY_STR).intern(self.types, self.names);
                let tty = TypeComposing::tuple(vec![os, os]).intern(self.types, self.names);
                let dst = self.new_reg(tty);
                self.emit(Op::DecodeUtf8 { dst, src, ty: tty }, sp);
                self.code.set_last_reg(dst);
                Ok(tty)
            }
            id if id == sym::DECODE_UTF8_LOSSY => {
                // `decode_utf8_lossy(b) -> str`: the lossy decode —
                // invalid octets yield U+FFFD.
                if args.len() != 1 {
                    self.build.err(sp, "decode_utf8_lossy(b) takes one `bytes`");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_BYTES))?;
                if t != TY_BYTES && !self.placeholder_mentions(t) {
                    self.build.err(
                        sp,
                        format!(
                            "decode_utf8_lossy expects `bytes` — found `{}`",
                            self.types.name(t)
                        ),
                    );
                    return Err(());
                }
                let src = self.code.last_reg();
                let dst = self.new_reg(TY_STR);
                {
                    let (argv_off, argc) = self.pool_args(&[]);
                    self.emit(
                        Op::CallNat {
                            nat: rut_ir::ops::Nat::DecodeUtf8Lossy,
                            recv: src,
                            argv_off,
                            argc,
                            dst,
                        },
                        sp,
                    );
                }
                Ok(TY_STR)
            }
            _ => {
                self.build.err(
                    sp,
                    format!(
                        "`{}` has no intrinsic lowering",
                        self.pkg_scope.fn_text(e.name)
                    ),
                );
                Err(())
            }
        }
    }
}
