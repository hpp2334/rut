//! The intrinsic lowering table: typecheck half (targets recorded;
//! lowering expands each row).

use crate::pkg::body::*;
use crate::pkg::state::TypeComposing;
use rut_ast::sym;
use rut_ast::IdentId;

use crate::keyed::{
    BodyCode, BodyKey, HostBodyCode, IntrinsicCallShape, IntrinsicClass, IntrinsicEntry,
    IntrinsicTable,
};
use crate::session::HostKey;

fn entry(owner: Option<IdentId>, name: IdentId) -> Option<&'static IntrinsicEntry> {
    IntrinsicTable::get().lookup(owner, name)
}

impl<'a, 'b> FnCompiler<'a, 'b> {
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
        if e.class != IntrinsicClass::RuntimeBacked {
            return None;
        }
        Some(self.run_intrinsic_entry(e, recv, ptys, ret_ty, sp))
    }

    fn run_intrinsic_entry(
        &mut self,
        e: &'static IntrinsicEntry,
        recv: Option<u16>,
        _ptys: &[TypeId],
        ret_ty: TypeId,
        _sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        match e.shape {
            IntrinsicCallShape::SlotRuntime => {
                let _ = recv.ok_or(())?;
            }
            IntrinsicCallShape::Mint | IntrinsicCallShape::MintFromArg => {}
            IntrinsicCallShape::SlotDowncast => {
                let _ = recv.ok_or(())?;
            }
            IntrinsicCallShape::Free => unreachable!("a method lookup never answers a free row"),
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
        let name_text = self.compile.scope.fn_text(&self.compile.build, name);
        if let Some(e) = entry(None, name) {
            if e.class != IntrinsicClass::AsyncLauncher {
                self.recorder
                    .note_target(crate::keyed::CallTarget::Intrinsic(e.id));
            }
            return Some(self.run_intrinsic_free(e, generics, args, sp));
        }
        let sig = self.local_intrinsic_sig(name)?;
        let res = self.lower_intrinsic_host_free(&name_text, sig.clone(), args, sp);
        if res.is_ok() {
            if let Some(fnode) = self.compile.build.intrinsic_fn_decl(name) {
                let decl = self.compile.scope.node_key(fnode.file, fnode.value.any());
                self.recorder.note_target(crate::keyed::CallTarget::Free {
                    decl: decl.clone(),
                    type_args: Vec::new(),
                });
                let host_key = HostKey::for_decl(
                    self.compile.scope.own_spec(),
                    fnode.file,
                    &name_text,
                    self.compile.scope.engine_builtin(),
                );
                let key = BodyKey::Node {
                    node: decl,
                    type_args: Vec::new(),
                };
                self.compile.build.define_body(
                    key,
                    BodyCode::Host(HostBodyCode {
                        host_key,
                        params: sig.0,
                        ret: sig.1,
                    }),
                );
            }
        }
        Some(res)
    }

    fn local_intrinsic_sig(&mut self, name: IdentId) -> Option<(Vec<TypeId>, TypeId)> {
        let fnode = self.compile.build.intrinsic_fn_decl(name)?;
        let fd = fnode.get(self.compile.scope.files()).clone();
        if fd.linkage() != rut_ast::Linkage::Intrinsic || !fd.generics.is_empty() {
            return None;
        }
        self.in_module(fnode.file, |this| {
            let mut params = Vec::with_capacity(fd.params.len());
            for p in &fd.params {
                let t = this.param_ty(*p)?;
                params.push(this.compile.resolve_sig_ty_deep(fnode.file, t, &[], None));
            }
            let ret = fd
                .ret
                .map(|r| this.compile.resolve_sig_ty_deep(fnode.file, r, &[], None))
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
            self.compile.build.err(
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
                self.compile.build.err(
                    self.at_any(a.any()),
                    format!(
                        "argument is `{}`, `{}` expected",
                        self.ty_name(t),
                        self.ty_name(*p)
                    ),
                );
            }
        }
        Ok(ret)
    }

    fn run_intrinsic_free(
        &mut self,
        e: &'static IntrinsicEntry,
        generics: &[TyRef],
        args: &[ExprRef],
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        if e.class == IntrinsicClass::AsyncLauncher {
            return self.run_launcher_entry(e, generics, args, sp);
        }
        match e.name {
            id if id == sym::PANIC => {
                if args.len() != 1 {
                    self.compile
                        .build
                        .err(sp, "`panic(message)` takes one `string` argument");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_STR))?;
                if t != TY_STR && !self.placeholder_mentions(t) {
                    self.compile.build.err(sp, "`panic` takes a `string`");
                }
                self.recorder.set_terminated(true);
                Ok(TY_NIL)
            }
            id if id == sym::ENCODE_UTF8 => {
                if args.len() != 1 {
                    self.compile
                        .build
                        .err(sp, "`encode_utf8(s)` takes one `string`");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_STR))?;
                if t != TY_STR && !self.placeholder_mentions(t) {
                    self.compile.build.err(
                        sp,
                        format!(
                            "encode_utf8 expects a `string` — found `{}`",
                            self.ty_name(t)
                        ),
                    );
                    return Err(());
                }
                Ok(TY_BYTES)
            }
            id if id == sym::DECODE_UTF8 => {
                if args.len() != 1 {
                    self.compile
                        .build
                        .err(sp, "decode_utf8(b) takes one `bytes`");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_BYTES))?;
                if t != TY_BYTES && !self.placeholder_mentions(t) {
                    self.compile.build.err(
                        sp,
                        format!("decode_utf8 expects `bytes` — found `{}`", self.ty_name(t)),
                    );
                    return Err(());
                }
                let os = TypeComposing::opt(TY_STR)
                    .intern(&mut self.compile.types, &mut self.compile.names);
                let tty = TypeComposing::tuple(vec![os, os])
                    .intern(&mut self.compile.types, &mut self.compile.names);
                Ok(tty)
            }
            id if id == sym::DECODE_UTF8_LOSSY => {
                if args.len() != 1 {
                    self.compile
                        .build
                        .err(sp, "decode_utf8_lossy(b) takes one `bytes`");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_BYTES))?;
                if t != TY_BYTES && !self.placeholder_mentions(t) {
                    self.compile.build.err(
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
                self.compile.build.err(
                    sp,
                    format!(
                        "`{}` has no intrinsic lowering",
                        self.compile.scope.fn_text(&self.compile.build, e.name)
                    ),
                );
                Err(())
            }
        }
    }
}
