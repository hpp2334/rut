//! The fn-value lanes: a qualified head, a dep module, a bare fn name — each answers the empty-closure mint over the shared instantiation.

use super::*;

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
        let from = self.ctx.cur_mod;
        let Some(mut m) = self.ctx.resolve_mod_head(from, segs[0].name) else {
            // the dep-module lane (`math::PI` after `use calc::{ math }`,
            // or `calc::math::PI` off the pkg-name root)
            return self.compile_dep_mod_value(segs, sp);
        };
        for (i, seg) in segs.iter().enumerate().skip(1) {
            // a child mod extends the walk
            if let Some((child, _)) = self.ctx.mods.child(m, self.ctx.spelling(seg.name)) {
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
                    if let Some(e) = self.ctx.enum_in(m, seg.name.ident) {
                        if !self.ctx.vis_crosses(from, m, e.vis) {
                            self.ctx.err(
                                sp,
                                format!(
                                    "`{}::{}` — {}",
                                    self.ctx.mods.key(m),
                                    self.ctx.spelling(seg.name),
                                    self.ctx
                                        .vis_hint(self.ctx.spelling(seg.name), from, m, e.vis)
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
                    if let Some(d) = self.ctx.data_in(m, seg.name.ident) {
                        if !self.ctx.vis_crosses(from, m, d.vis) {
                            self.ctx.err(
                                sp,
                                format!(
                                    "`{}::{}` — {}",
                                    self.ctx.mods.key(m),
                                    self.ctx.spelling(seg.name),
                                    self.ctx
                                        .vis_hint(self.ctx.spelling(seg.name), from, m, d.vis)
                                ),
                            );
                            return Some(Err(()));
                        }
                    }
                    if seg.generics.is_empty()
                        && (self.ctx.data_in(m, seg.name.ident).is_some()
                            || self.ctx.enum_in(m, seg.name.ident).is_some())
                    {
                        let proj =
                            match self.project_path(seg, &segs[segs.len() - 1], m, expected, sp) {
                                Ok(p) => p,
                                Err(()) => return Some(Err(())),
                            };
                        let fid = proj.mint(self.ctx, vec![]);
                        return Some(self.make_fn_value(fid, proj.ptys, proj.ret, sp));
                    }
                }
                self.ctx.err(
                    sp,
                    format!(
                        "`{}` is not a module under `{}` — only `mod` children extend a qualified path",
                        self.ctx.spelling(seg.name),
                        self.ctx.mods.key(m)
                    ),
                );
                return Some(Err(()));
            }
            // the leaf: a fn value, a module const, or a type (not a value)
            let name = seg.name.ident;
            if !seg.generics.is_empty() {
                self.ctx
                    .err(sp, "type arguments are not valid in a value path");
                return Some(Err(()));
            }
            if let Some(fnode) = self.ctx.fn_in(m, name) {
                let vis = fnode.get(self.ctx.files).vis();
                if !self.ctx.vis_crosses(from, m, vis) {
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}::{}` — {}",
                            self.ctx.mods.key(m),
                            self.ctx.spelling(seg.name),
                            self.ctx.vis_hint(self.ctx.spelling(seg.name), from, m, vis)
                        ),
                    );
                    return Some(Err(()));
                }
                return Some(self.fn_value_of_node(name, fnode, sp));
            }
            if let Some((_, ty_node, init, lvis)) = self.ctx.const_in(m, name) {
                if !self.ctx.vis_crosses(from, m, lvis) {
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}::{}` — {}",
                            self.ctx.mods.key(m),
                            self.ctx.spelling(seg.name),
                            self.ctx
                                .vis_hint(self.ctx.spelling(seg.name), from, m, lvis)
                        ),
                    );
                    return Some(Err(()));
                }
                // the const's annotation and initializer are the
                // DECLARING file's nodes — resolve and load under that
                // file's scope (the declaration's own scope)
                let saved_mod = self.ctx.cur_mod;
                self.ctx.enter(init.file);
                let ty = ty_node
                    .map(|t| self.resolve_type_now(t.value))
                    .unwrap_or(TY_I32);
                let loaded = self.load_module_const(init, ty, expected, sp);
                self.ctx.cur_mod = saved_mod;
                match loaded {
                    Ok(_) => return Some(Ok(ty)),
                    Err(()) => return Some(Err(())),
                }
            }
            if let Some(e) = self.ctx.enum_in(m, name) {
                if !self.ctx.vis_crosses(from, m, e.vis) {
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}::{}` — {}",
                            self.ctx.mods.key(m),
                            self.ctx.spelling(seg.name),
                            self.ctx
                                .vis_hint(self.ctx.spelling(seg.name), from, m, e.vis)
                        ),
                    );
                    return Some(Err(()));
                }
                self.ctx.err(
                    sp,
                    format!(
                        "`{}` is an enum — construct a member: `{}.Member`",
                        self.ctx.spelling(seg.name),
                        self.ctx.spelling(seg.name)
                    ),
                );
                return Some(Err(()));
            }
            if self.ctx.data_in(m, name).is_some() {
                self.ctx.err(sp, format!(
                    "`{}` is a type — construct it (a record literal or a struct method call), never name it bare",
                    self.ctx.spelling(seg.name)
                ));
                return Some(Err(()));
            }
            self.ctx.err(
                sp,
                format!(
                    "`{}` is not declared in module `{}` ({})",
                    self.ctx.spelling(seg.name),
                    self.ctx.mods.key(m),
                    self.ctx.mods.display(m),
                ),
            );
            return Some(Err(()));
        }
        // the receiver was ALL mods — a module is not a value
        self.ctx.err(
            sp,
            format!(
                "`{}` is a module — modules are not values",
                self.ctx.spelling(segs[segs.len() - 1].name)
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
        let mut m = self.ctx.foreign_mod(segs[0].name.ident)?;
        let walked = |up_to: usize| -> String {
            segs[..up_to]
                .iter()
                .map(|s| self.ctx.spelling(s.name).to_string())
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
                        self.ctx.err(sp, crate::pkg::state::gate_msg(key));
                        return Some(Err(()));
                    }
                    m = child;
                }
                None => {
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}` is not a module of `{}` — only `pub mod` children extend a dep module path",
                            self.ctx.spelling(seg.name),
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
            self.ctx.err(
                sp,
                format!(
                    "`{path}::{}` is a fn — call it (`{path}::{}(..)`), never name it bare",
                    self.ctx.spelling(segs[segs.len() - 1].name),
                    self.ctx.spelling(segs[segs.len() - 1].name)
                ),
            );
            return Some(Err(()));
        }
        self.ctx.err(
            sp,
            format!(
                "`{}` is not exported by the dep module `{path}` — a module's exports are its `pub` names only",
                self.ctx.spelling(segs[segs.len() - 1].name)
            ),
        );
        Some(Err(()))
    }

    /// A fn NAME in value position resolves to the fn's value — the
    /// closure shape the fn-typed indirect-call lane already consumes.
    /// Resolution mirrors the call path: the enclosing unit's fns, then
    /// imported fns; `None` falls through to the ladder's unknown-name
    /// diagnostic (the name is not a fn).
    pub(crate) fn compile_fn_path_value(
        &mut self,
        name: IdentId,
        sp: ModuleFileSpan,
    ) -> Option<TcResult<TypeId>> {
        // the enclosing unit's fn (compile_free_fn_call's own lookup) —
        // single names resolve in the CURRENT module (phase 3; flat
        // packages gate identically: every fn is the root's)
        if self.ctx.fn_is_here(name) {
            let fnode = self
                .ctx
                .fn_nodes
                .iter()
                .find(|(n, _)| n.id == name)
                .map(|(_, n)| *n)
                .unwrap();
            return Some(self.fn_value_of_node(name, fnode, sp));
        }
        // an own-package use binding: the TARGET module's fn — the
        // crossing predicate gates, the same value mints (names are
        // package-unique, so the instantiation key is the name either way)
        if let Some(target) = self.ctx.own_use_target(name) {
            if let Some(fnode) = self.ctx.fn_in(target, name) {
                let from = self.ctx.cur_mod;
                let vis = fnode.get(self.ctx.files).vis();
                if !self.ctx.vis_crosses(from, target, vis) {
                    self.ctx.err(
                        sp,
                        format!(
                            "`{}::{}` — {}",
                            self.ctx.mods.key(target),
                            self.ctx.fn_text(name),
                            self.ctx
                                .vis_hint(&self.ctx.fn_text(name), from, target, vis)
                        ),
                    );
                    return Some(Err(()));
                }
                return Some(self.fn_value_of_node(name, fnode, sp));
            }
        }
        // an imported fn (`use pkg::name`): the value binds the
        // exporter's scope-qualified fn — the same id the direct-call
        // lane emits; the link relocates closure targets like call ones
        if let Some(ef) = self.ctx.foreign_fn(name).cloned() {
            if ef.is_async {
                self.ctx.err(
                    sp,
                    format!(
                        "`{}` is async — call it; async fns have no value in this build",
                        self.ctx.fn_text(name)
                    ),
                );
                return Some(Err(()));
            }
            // a generic row's wire leads with one linked type id per
            // declared type parameter — a VALUE cannot supply those
            // (a call through a value prepends nothing; the thunk's
            // argv would swallow the first argument into the type-id
            // slot), so the generic refusal answers exactly like the
            // local lane's (`fn_value_of_node`'s host arm)
            if ef.type_params != 0 {
                self.ctx.err(sp, format!(
                    "`{}` is generic — call it (spelling the type arguments there); a bare fn path has none to give",
                    self.ctx.fn_text(name)
                ));
                return Some(Err(()));
            }
            return Some(self.make_fn_value(ef.func, ef.params, ef.ret, sp));
        }
        // a used GENERIC fn has no monomorphic value — diagnose at the
        // use site instead of the fallthrough's unknown-name
        if self.ctx.foreign_generic_fn(name).is_some() {
            self.ctx.err(
                sp,
                format!(
                    "`{}` is generic — call it; generic fns have no value without type arguments",
                    self.ctx.fn_text(name)
                ),
            );
            return Some(Err(()));
        }
        None
    }

    /// The fn value of a resolved free-fn node (the local lane's body,
    /// shared with the own-package import lane): the async/generic
    /// refusals, the fn's own signature, the SAME instantiation key the
    /// direct-call lane mints — the value and every direct call share
    /// one compiled body.
    fn fn_value_of_node(
        &mut self,
        name: IdentId,
        fnode: InFile<Handle<FnNode>>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let fd = fnode.get(self.ctx.files).clone();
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
                self.ctx.err(sp, format!(
                    "`{}` is generic — call it (spelling the type arguments there); a bare fn path has none to give",
                    self.ctx.fn_text(name)
                ));
                return Err(());
            }
            if fd.is_async() {
                self.ctx.err(
                    sp,
                    format!(
                        "`{}` is async — call it; async fns have no value in this build",
                        self.ctx.fn_text(name)
                    ),
                );
                return Err(());
            }
            let ef = self.local_host_as_foreign(name, fnode, sp)?;
            return self.make_fn_value(ef.func, ef.params, ef.ret, sp);
        }
        if fd.is_async() {
            self.ctx.err(
                sp,
                format!(
                    "`{}` is async — call it; async fns have no value in this build",
                    self.ctx.fn_text(name)
                ),
            );
            return Err(());
        }
        if !fd.generics.is_empty() {
            self.ctx.err(sp, format!(
                "`{}` is generic — call it (spelling the type arguments there); a bare fn path has none to give",
                self.ctx.fn_text(name)
            ));
            return Err(());
        }
        // the fn's own signature — a non-generic fn spells no free
        // generics, so this env resolves it exactly — under the FN's own
        // file (the declaration's scope; the qualified path may reach a
        // fn of another module)
        let saved_mod = self.ctx.cur_mod;
        self.ctx.enter(fnode.file);
        let param_tys: Vec<TyRef> = fd
            .params
            .iter()
            .filter_map(|p| self.ctx.param_ty(*p))
            .collect();
        let ptys: Vec<TypeId> = param_tys
            .iter()
            .map(|&t| self.resolve_type_now(t))
            .collect();
        let ret_ty = fd.ret.map(|r| self.resolve_type_now(r)).unwrap_or(TY_NIL);
        self.ctx.cur_mod = saved_mod;
        let inst = crate::pkg::state::Inst {
            key: crate::pkg::state::FnKey::Free(
                self.ctx
                    .fn_label(name)
                    .unwrap_or_else(|| rut_ir::Name::new(name, "")),
            ),
            subst: vec![],
            iface_origins: vec![],
        };
        let fid = self.ctx.ensure_inst(inst);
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
        let fty = self.ctx.mk_fn_ty(ptys, ret);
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
}
