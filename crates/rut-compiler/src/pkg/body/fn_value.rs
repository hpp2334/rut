//! The fn-value lanes: a qualified head, a dep module, a bare fn name — each answers the empty-closure mint over the shared instantiation.

use super::*;
use crate::pkg::state::TypeComposing;

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// The qualified VALUE path (`layout::LIMIT`, `mod::Color::Red`):
    /// the head names a child `mod` of the current module or of an
    /// ancestor; further segments walk child mods until one names an
    /// ENUM of the walked module (the trailing `Enum.Member` pair), or
    /// the leaf resolves among that module's decls (a fn value, a
    /// module const, a type — which is no value). Gated by the crossing
    /// predicate. `None` = the head is not a module — the caller's
    /// ladder carries on (the dep-module consts, plain unknown-name).
    pub(crate) fn compile_qualified_value(
        &mut self,
        segs: &[PathSeg],
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> Option<TcResult<TypeId>> {
        if segs.len() < 2 || !segs[0].generics.is_empty() {
            return None;
        }
        let from = self.module();
        let Some(mut m) = self.pkg_scope.resolve_mod_head(from, segs[0].name) else {
            // the dep-module lane (`math::PI` after `use calc::{ math }`,
            // or `calc::math::PI` off the pkg-name root)
            return self.compile_dep_mod_value(segs, sp);
        };
        for (i, seg) in segs.iter().enumerate().skip(1) {
            // a child mod extends the walk
            if let Some((child, _)) = self.pkg_scope.modules().child(m, self.spelling(seg.name)) {
                m = child;
                continue;
            }
            // a non-mod segment: the trailing `Enum.Member` pair, or
            // the leaf
            if i != segs.len() - 1 {
                if i == segs.len() - 2 {
                    let member = segs[segs.len() - 1].name.ident;
                    // the enum variant namespace keeps precedence: a
                    // variant is the enum's value; a miss falls through
                    // to the member lane below (`m::Color::red`).
                    if let Some(e) = self.pkg_scope.enum_in(m, seg.name.ident) {
                        if !self.pkg_scope.vis_crosses(from, m, e.vis) {
                            self.build.err(
                                sp,
                                format!(
                                    "`{}::{}` — {}",
                                    self.pkg_scope.modules().key(m),
                                    self.spelling(seg.name),
                                    self.pkg_scope.vis_hint(
                                        self.spelling(seg.name),
                                        from,
                                        m,
                                        e.vis
                                    )
                                ),
                            );
                            return Some(Err(()));
                        }
                        let members: Vec<IdentId> = e.members.iter().map(|m| m.id).collect();
                        if let Some(idx) = members.iter().position(|&mm| mm == member) {
                            let _ = idx;
                            let reg = self.new_reg(e.ty);
                            let mi = members.iter().position(|&mm| mm == member).unwrap();
                            self.emit(
                                Op::EnumNew {
                                    dst: reg,
                                    ty: e.ty,
                                    member: mi as u32,
                                },
                                sp,
                            );
                            return Some(Ok(e.ty));
                        }
                    }
                    // a type + member pair: `m::Bar::g` — the member value.
                    // The type's visibility gates the member exactly as on
                    // the call lane (an enum's was checked above).
                    if let Some(d) = self.pkg_scope.data_in(m, seg.name.ident) {
                        if !self.pkg_scope.vis_crosses(from, m, d.vis) {
                            self.build.err(
                                sp,
                                format!(
                                    "`{}::{}` — {}",
                                    self.pkg_scope.modules().key(m),
                                    self.spelling(seg.name),
                                    self.pkg_scope.vis_hint(
                                        self.spelling(seg.name),
                                        from,
                                        m,
                                        d.vis
                                    )
                                ),
                            );
                            return Some(Err(()));
                        }
                    }
                    if seg.generics.is_empty()
                        && (self.pkg_scope.data_in(m, seg.name.ident).is_some()
                            || self.pkg_scope.enum_in(m, seg.name.ident).is_some())
                    {
                        let proj =
                            match self.project_path(seg, &segs[segs.len() - 1], m, expected, sp) {
                                Ok(p) => p,
                                Err(()) => return Some(Err(())),
                            };
                        let fid = proj.mint(
                            self.pkg_scope,
                            self.module(),
                            self.types,
                            self.build,
                            self.names,
                            self.emit,
                            vec![],
                        );
                        return Some(self.make_fn_value(fid, proj.ptys, proj.ret, sp));
                    }
                }
                self.build.err(
                    sp,
                    format!(
                        "`{}` is not a module under `{}` — only `mod` children extend a qualified path",
                        self.spelling(seg.name),
                        self.pkg_scope.modules().key(m)
                    ),
                );
                return Some(Err(()));
            }
            // the leaf: a fn value, a module const, or a type (not a value)
            let name = seg.name.ident;
            if !seg.generics.is_empty() {
                self.build
                    .err(sp, "type arguments are not valid in a value path");
                return Some(Err(()));
            }
            if let Some(fnode) = self.pkg_scope.fn_in(m, name) {
                let vis = fnode.get(self.pkg_scope.files()).vis();
                if !self.pkg_scope.vis_crosses(from, m, vis) {
                    self.build.err(
                        sp,
                        format!(
                            "`{}::{}` — {}",
                            self.pkg_scope.modules().key(m),
                            self.spelling(seg.name),
                            self.pkg_scope
                                .vis_hint(self.spelling(seg.name), from, m, vis)
                        ),
                    );
                    return Some(Err(()));
                }
                return Some(self.fn_value_of_node(name, fnode, sp));
            }
            if let Some((_, ty_node, init, lvis)) = self.pkg_scope.const_in(m, name) {
                if !self.pkg_scope.vis_crosses(from, m, lvis) {
                    self.build.err(
                        sp,
                        format!(
                            "`{}::{}` — {}",
                            self.pkg_scope.modules().key(m),
                            self.spelling(seg.name),
                            self.pkg_scope
                                .vis_hint(self.spelling(seg.name), from, m, lvis)
                        ),
                    );
                    return Some(Err(()));
                }
                // the const's annotation and initializer are the
                // DECLARING file's nodes — resolve and load under that
                // file's scope; the window names it
                let (ty, loaded) = self.in_module(init.file, |this| {
                    let ty = ty_node
                        .map(|t| this.resolve_type_now(t.value))
                        .unwrap_or(TY_I32);
                    let loaded = this.load_module_const(init, ty, expected, sp);
                    (ty, loaded)
                });
                match loaded {
                    Ok(_) => return Some(Ok(ty)),
                    Err(()) => return Some(Err(())),
                }
            }
            if let Some(e) = self.pkg_scope.enum_in(m, name) {
                if !self.pkg_scope.vis_crosses(from, m, e.vis) {
                    self.build.err(
                        sp,
                        format!(
                            "`{}::{}` — {}",
                            self.pkg_scope.modules().key(m),
                            self.spelling(seg.name),
                            self.pkg_scope
                                .vis_hint(self.spelling(seg.name), from, m, e.vis)
                        ),
                    );
                    return Some(Err(()));
                }
                self.build.err(
                    sp,
                    format!(
                        "`{}` is an enum — construct a member: `{}.Member`",
                        self.spelling(seg.name),
                        self.spelling(seg.name)
                    ),
                );
                return Some(Err(()));
            }
            if self.pkg_scope.data_in(m, name).is_some() {
                self.build.err(sp, format!(
                    "`{}` is a type — construct it (a record literal or a struct method call), never name it bare",
                    self.spelling(seg.name)
                ));
                return Some(Err(()));
            }
            self.build.err(
                sp,
                format!(
                    "`{}` is not declared in module `{}` ({})",
                    self.spelling(seg.name),
                    self.pkg_scope.modules().key(m),
                    self.pkg_scope.modules().display(m),
                ),
            );
            return Some(Err(()));
        }
        // the receiver was ALL mods — a module is not a value
        self.build.err(
            sp,
            format!(
                "`{}` is a module — modules are not values",
                self.spelling(segs[segs.len() - 1].name)
            ),
        );
        Some(Err(()))
    }

    /// The dep-module VALUE lane (`math::PI`, `calc::math::PI`): the
    /// head names a module of a dep (a use binding of this file, or a
    /// declared dep's ambient pkg-name root); interior segments walk
    /// `pub mod` children; the leaf materializes the module's exported
    /// constant. `None` = the head names no dep module (the caller's
    /// ladder carries on).
    fn compile_dep_mod_value(
        &mut self,
        segs: &[PathSeg],
        sp: ModuleFileSpan,
    ) -> Option<TcResult<TypeId>> {
        let mut m = self
            .pkg_scope
            .find_foreign_mod(self.module(), segs[0].name.ident)?;
        let walked = |up_to: usize| -> String {
            segs[..up_to]
                .iter()
                .map(|s| self.spelling(s.name).to_string())
                .collect::<Vec<_>>()
                .join("::")
        };
        // the INTERIOR segments walk children; the LAST segment is the
        // member (a const) — the path is `mod..mod::CONST`
        for (i, seg) in segs.iter().enumerate().skip(1).take(segs.len() - 2) {
            match m.children.get(&seg.name.ident).cloned() {
                Some(child) => {
                    // the gated tombstone (the call lane's twin): the
                    // row names its capability, the gate message
                    // renders from the key
                    if let Some(key) = child.gated {
                        self.build.err(sp, crate::pkg::scope::gate_msg(key));
                        return Some(Err(()));
                    }
                    m = child;
                }
                None => {
                    self.build.err(
                        sp,
                        format!(
                            "`{}` is not a module of `{}` — only `pub mod` children extend a dep module path",
                            self.spelling(seg.name),
                            walked(i)
                        ),
                    );
                    return Some(Err(()));
                }
            }
        }
        let path = walked(segs.len() - 1);
        let name = segs[segs.len() - 1].name.ident;
        if let Some(&(ty, bits)) = m.consts.get(&name) {
            let reg = self.new_reg(ty);
            self.emit(Op::ConstRaw { dst: reg, bits }, sp);
            return Some(Ok(ty));
        }
        if m.fns.contains_key(&name) || m.generic_fns.contains_key(&name) {
            self.build.err(
                sp,
                format!(
                    "`{path}::{}` is a fn — call it (`{path}::{}(..)`), never name it bare",
                    self.spelling(segs[segs.len() - 1].name),
                    self.spelling(segs[segs.len() - 1].name)
                ),
            );
            return Some(Err(()));
        }
        self.build.err(
            sp,
            format!(
                "`{}` is not exported by the dep module `{path}` — a module's exports are its `pub` names only",
                self.spelling(segs[segs.len() - 1].name)
            ),
        );
        Some(Err(()))
    }

    /// The fn value of a resolved free-fn node (the local lane's body,
    /// shared with the own-package import lane): the async/generic
    /// refusals, the fn's own signature, the SAME instantiation key the
    /// direct-call lane mints — the value and every direct call share
    /// one compiled body.
    pub(crate) fn fn_value_of_node(
        &mut self,
        name: IdentId,
        fnode: InFile<Handle<FnNode>>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let fd = fnode.get(self.pkg_scope.files()).clone();
        // the compile law: a host row used as a value mints the SAME
        // thunk the call lane aims at — the bodyless `FuncCode`'s fid
        // over the row's value signature (the same lowering
        // `local_host_as_foreign` spells for the call lane)
        if fd.linkage() == rut_ast::Linkage::Host {
            // a generic row's wire leads with one linked type id per
            // declared type parameter — a VALUE cannot supply those
            // (a call through a value prepends nothing), so the
            // generic refusal answers exactly like the plain lane's
            if !fd.generics.is_empty() {
                self.build.err(sp, format!(
                    "`{}` is generic — call it (spelling the type arguments there); a bare fn path has none to give",
                    self.pkg_scope.fn_text(name)
                ));
                return Err(());
            }
            if fd.is_async() {
                self.build.err(
                    sp,
                    format!(
                        "`{}` is async — call it; async fns have no value in this build",
                        self.pkg_scope.fn_text(name)
                    ),
                );
                return Err(());
            }
            let ef = self.local_host_as_foreign(name, fnode, sp)?;
            return self.make_fn_value(ef.func, ef.params, ef.ret, sp);
        }
        if fd.is_async() {
            self.build.err(
                sp,
                format!(
                    "`{}` is async — call it; async fns have no value in this build",
                    self.pkg_scope.fn_text(name)
                ),
            );
            return Err(());
        }
        if !fd.generics.is_empty() {
            self.build.err(sp, format!(
                "`{}` is generic — call it (spelling the type arguments there); a bare fn path has none to give",
                self.pkg_scope.fn_text(name)
            ));
            return Err(());
        }
        // the fn's own signature — a non-generic fn spells no free
        // generics, so this env resolves it exactly — under the FN's own
        // file (the declaration's scope; the qualified path may reach a
        // fn of another module)
        let (ptys, ret_ty) = self.in_module(fnode.file, |this| {
            let param_tys: Vec<TyRef> =
                fd.params.iter().filter_map(|p| this.param_ty(*p)).collect();
            let ptys: Vec<TypeId> = param_tys
                .iter()
                .map(|&t| this.resolve_type_now(t))
                .collect();
            let ret_ty = fd.ret.map(|r| this.resolve_type_now(r)).unwrap_or(TY_NIL);
            (ptys, ret_ty)
        });
        let inst = crate::pkg::state::Inst {
            key: crate::pkg::state::FnKey::Free(
                self.pkg_scope
                    .fn_label(name)
                    .unwrap_or_else(|| rut_ir::Name::new(name, "")),
            ),
            subst: vec![],
            iface_origins: vec![],
        };
        let fid = crate::pkg::mono::ensure_inst(self.pkg_scope, self.types, self.build, inst);
        self.make_fn_value(fid, ptys, ret_ty, sp)
    }

    /// The fn value itself: an empty-capture closure over `fid`, typed
    /// `fn(params) -> ret` — minted once per USE (never per call), the
    /// exact register shape a fn-typed param, local or field carries.
    pub(super) fn make_fn_value(
        &mut self,
        fid: u32,
        ptys: Vec<TypeId>,
        ret: TypeId,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let fty = TypeComposing::fn_(ptys, ret).intern(self.types, self.names);
        let dst = self.new_reg(fty);
        {
            let (argv_off, argc) = self.pool_args(&[]);
            self.emit(
                Op::MakeClosure {
                    dst,
                    func: fid,
                    argv_off,
                    argc,
                },
                sp,
            );
        }
        Ok(fty)
    }

    /// An imported fn's VALUE (the row rides in — the chain's answer,
    /// not a re-ask): async and generic rows have no value; the plain
    /// row binds the exporter's scope-qualified fn.
    pub(crate) fn foreign_fn_value(
        &mut self,
        ef: &crate::pkg::scope::ForeignFn,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        if ef.is_async {
            self.build.err(
                sp,
                format!(
                    "`{}` is async — call it; async fns have no value in this build",
                    self.pkg_scope.fn_text(ef.name.id)
                ),
            );
            return Err(());
        }
        // a generic row's wire leads with one linked type id per
        // declared type parameter — a VALUE cannot supply those
        // (a call through a value prepends nothing; the thunk's
        // argv would swallow the first argument into the type-id
        // slot), so the generic refusal answers exactly like the
        // local lane's (`fn_value_of_node`'s host arm)
        if ef.type_params != 0 {
            self.build.err(sp, format!(
                "`{}` is generic — call it (spelling the type arguments there); a bare fn path has none to give",
                self.pkg_scope.fn_text(ef.name.id)
            ));
            return Err(());
        }
        self.make_fn_value(ef.func, ef.params.clone(), ef.ret, sp)
    }
}
