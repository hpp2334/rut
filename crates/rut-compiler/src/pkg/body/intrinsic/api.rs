//! The intrinsic lowering table: typecheck half (targets recorded;
//! lowering expands each row).

use crate::pkg::body::*;
use crate::pkg::state::TypeComposing;
use rut_ir::sym::{self, IdentId};

use crate::keyed::{NativeEntry, NativeShape, NativeTable};

fn entry(owner: Option<IdentId>, name: IdentId) -> Option<&'static NativeEntry> {
    NativeTable::get().lookup(owner, name)
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// Mint (or reuse) the bodyless native host row under the engine's
    /// scope and record its signature.
    fn intrinsic_host_row(&mut self, host: &str, params: Vec<TypeId>, ret: TypeId) -> u32 {
        let full: Box<str> = format!("{}::{host}", sym::ENGINE_PKG).into();
        self.build.record_host_sig(full.clone(), (params, ret));
        0
    }

    #[allow(clippy::too_many_arguments)] // the call site's whole shape
    pub(crate) fn lower_intrinsic_method(
        &mut self,
        owner: IdentId,
        name: IdentId,
        recv: Option<u16>,
        _aregs: &[u16],
        ptys: &[TypeId],
        ret_ty: TypeId,
        sp: ModuleFileSpan,
    ) -> Option<TcResult<TypeId>> {
        let e = entry(Some(owner), name)?;
        Some(self.run_intrinsic_entry(e, recv, ptys, ret_ty, sp))
    }

    fn run_intrinsic_entry(
        &mut self,
        e: &'static NativeEntry,
        recv: Option<u16>,
        ptys: &[TypeId],
        ret_ty: TypeId,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let _ = sp;
        match e.shape {
            NativeShape::SlotHost => {
                let _ = recv.ok_or(())?;
                let mut params = vec![TY_OPAQUE];
                params.extend_from_slice(ptys);
                self.intrinsic_host_row(e.host, params, ret_ty);
            }
            NativeShape::Mint => {
                self.intrinsic_host_row(e.host, vec![], TY_OPAQUE);
            }
            NativeShape::MintFromArg => {
                self.intrinsic_host_row(e.host, vec![TY_OPAQUE], TY_OPAQUE);
            }
            NativeShape::SlotDowncast => {
                let _ = recv.ok_or(())?;
                self.intrinsic_host_row(e.host, vec![TY_OPAQUE], TY_OPT_OPAQUE);
            }
            NativeShape::Free => unreachable!("a method lookup never answers a free row"),
        }
        Ok(ret_ty)
    }

    pub(crate) fn lower_intrinsic_free(
        &mut self,
        name: IdentId,
        generics: &[TyRef],
        args: &[ExprRef],
        sp: ModuleFileSpan,
    ) -> Option<TcResult<TypeId>> {
        let name_text = self.pkg_scope.fn_text(self.build, name);
        if let Some(e) = entry(None, name) {
            if super::launcher::launcher_native(e.name).is_none() {
                self.recorder
                    .note_target(crate::keyed::CallTarget::Intrinsic(e.id));
            }
            return Some(self.run_intrinsic_free(e, generics, args, sp));
        }
        let sig = self.local_intrinsic_sig(name)?;
        let res = self.lower_intrinsic_host_free(&name_text, sig, args, sp);
        if res.is_ok() {
            if let Some(fnode) = self.build.intrinsic_fn_decl(self.pkg_scope, name) {
                self.recorder.note_target(crate::keyed::CallTarget::Free {
                    decl: self.pkg_scope.node_key(fnode.file, fnode.value.any()),
                    type_args: Vec::new(),
                });
            }
        }
        Some(res)
    }

    fn local_intrinsic_sig(&mut self, name: IdentId) -> Option<(Vec<TypeId>, TypeId)> {
        let fnode = self.build.intrinsic_fn_decl(self.pkg_scope, name)?;
        let fd = fnode.get(self.pkg_scope.files()).clone();
        if fd.linkage() != rut_ast::Linkage::Intrinsic || !fd.generics.is_empty() {
            return None;
        }
        self.in_module(fnode.file, |this| {
            let mut params = Vec::with_capacity(fd.params.len());
            for p in &fd.params {
                let t = this.param_ty(*p)?;
                params.push(this.types.resolve_sig_ty_deep(
                    this.build,
                    this.pkg_scope,
                    this.names,
                    &mut AskCtx::new(this.inputs, this.pkg_scope, this.hosts),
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
                        &mut AskCtx::new(this.inputs, this.pkg_scope, this.hosts),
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
        for (a, p) in args.iter().zip(params.iter()) {
            let t = self.compile_expr(*a, Some(*p))?;
            if !self.widens(t, *p) {
                self.build.err(
                    self.at_any(a.any()),
                    format!(
                        "argument is `{}`, `{}` expected",
                        self.ty_name(t),
                        self.ty_name(*p)
                    ),
                );
            }
        }
        self.intrinsic_host_row(host, params, ret);
        Ok(ret)
    }

    fn run_intrinsic_free(
        &mut self,
        e: &'static NativeEntry,
        generics: &[TyRef],
        args: &[ExprRef],
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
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
                self.recorder.set_terminated(true);
                Ok(TY_NIL)
            }
            id if id == sym::ENCODE_UTF8 => {
                if args.len() != 1 {
                    self.build.err(sp, "encode_utf8(s) takes one `str`");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_STR))?;
                if t != TY_STR && !self.placeholder_mentions(t) {
                    self.build.err(
                        sp,
                        format!("encode_utf8 expects a `str` — found `{}`", self.ty_name(t)),
                    );
                    return Err(());
                }
                Ok(TY_BYTES)
            }
            id if id == sym::DECODE_UTF8 => {
                if args.len() != 1 {
                    self.build.err(sp, "decode_utf8(b) takes one `bytes`");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_BYTES))?;
                if t != TY_BYTES && !self.placeholder_mentions(t) {
                    self.build.err(
                        sp,
                        format!("decode_utf8 expects `bytes` — found `{}`", self.ty_name(t)),
                    );
                    return Err(());
                }
                let os = TypeComposing::opt(TY_STR).intern(self.types, self.names);
                let tty = TypeComposing::tuple(vec![os, os]).intern(self.types, self.names);
                Ok(tty)
            }
            id if id == sym::DECODE_UTF8_LOSSY => {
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
                            self.ty_name(t)
                        ),
                    );
                    return Err(());
                }
                Ok(TY_STR)
            }
            _ => {
                self.build.err(
                    sp,
                    format!(
                        "`{}` has no intrinsic lowering",
                        self.pkg_scope.fn_text(self.build, e.name)
                    ),
                );
                Err(())
            }
        }
    }
}
