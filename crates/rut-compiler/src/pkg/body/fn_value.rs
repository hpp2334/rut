//! The function-value lanes: a qualified head, a dep namespace, a bare function name — each answers the empty-closure mint over the shared instantiation.

use super::*;
use crate::pkg::state::TypeComposing;

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// The qualified VALUE path (`layout::LIMIT`, `ns::Color::Red`):
    /// the head names a namespace this file imported; further segments
    /// walk namespace re-export children until one names an ENUM of the
    /// walked module (the trailing `Enum.Member` pair), or the leaf
    /// resolves among that module's decls (a function value, a module
    /// const, a type — which is no value). Gated by the crossing
    /// predicate. `None` = the head is not a namespace — the caller's
    /// ladder carries on (the dep-namespace consts, plain
    /// unknown-name).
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
        let Some(mut m) = self.compile.scope.resolve_ns_head(from, segs[0].name) else {
            // the dep-namespace lane (`math::PI` after
            // `import * as math from "calc"`)
            return self.compile_dep_mod_value(segs, sp);
        };
        for (i, seg) in segs.iter().enumerate().skip(1) {
            // a namespace child extends the walk — the crossing
            // predicate gates each step
            if let Some((child, vis)) = self
                .compile
                .scope
                .modules()
                .namespace_child(m, self.spelling(seg.name))
            {
                if !self.compile.scope.vis_crosses(from, m, vis) {
                    self.compile.build.err(
                        sp,
                        format!(
                            "`{}::{}(..)` — {}",
                            self.compile.scope.modules().name(m),
                            self.spelling(seg.name),
                            self.compile
                                .scope
                                .vis_hint(self.spelling(seg.name), from, m, vis)
                        ),
                    );
                    return Some(Err(()));
                }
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
                    if let Some(e) =
                        self.compile
                            .build
                            .enum_in(&self.compile.scope, m, seg.name.ident)
                    {
                        if !self.compile.scope.vis_crosses(from, m, e.vis) {
                            self.compile.build.err(
                                sp,
                                format!(
                                    "`{}::{}` — {}",
                                    self.compile.scope.modules().name(m),
                                    self.spelling(seg.name),
                                    self.compile.scope.vis_hint(
                                        self.spelling(seg.name),
                                        from,
                                        m,
                                        e.vis
                                    )
                                ),
                            );
                            return Some(Err(()));
                        }
                        let ety = self.compile.types.decl_ty(e);
                        let members: Vec<IdentId> = match &e.kind {
                            crate::keyed::DeclSpec::Enum { members, .. } => {
                                members.iter().map(|(m, _)| m.id).collect()
                            }
                            _ => Vec::new(),
                        };
                        if let Some(idx) = members.iter().position(|&mm| mm == member) {
                            self.recorder.note_path(crate::typed::PathPlan::EnumNew {
                                ty: self.compile.types.key_of(ety),
                                member: idx as u32,
                            });
                            return Some(Ok(ety));
                        }
                    }
                    // a type + member pair: `m::Bar::g` — the member value.
                    // The type's visibility gates the member exactly as on
                    // the call lane (an enum's was checked above).
                    if let Some(d) =
                        self.compile
                            .build
                            .data_in(&self.compile.scope, m, seg.name.ident)
                    {
                        if !self.compile.scope.vis_crosses(from, m, d.vis) {
                            self.compile.build.err(
                                sp,
                                format!(
                                    "`{}::{}` — {}",
                                    self.compile.scope.modules().name(m),
                                    self.spelling(seg.name),
                                    self.compile.scope.vis_hint(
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
                        && (self
                            .compile
                            .build
                            .data_in(&self.compile.scope, m, seg.name.ident)
                            .is_some()
                            || self
                                .compile
                                .build
                                .enum_in(&self.compile.scope, m, seg.name.ident)
                                .is_some())
                    {
                        let proj =
                            match self.project_path(seg, &segs[segs.len() - 1], m, expected, sp) {
                                Ok(p) => p,
                                Err(()) => return Some(Err(())),
                            };
                        let key = proj.mint();
                        return Some(self.make_fn_value(key, proj.ptys, proj.ret, sp));
                    }
                }
                self.compile.build.err(
                    sp,
                    format!(
                        "`{}` is not a namespace under `{}` — only namespace re-exports extend a qualified path",
                        self.spelling(seg.name),
                        self.compile.scope.modules().name(m)
                    ),
                );
                return Some(Err(()));
            }
            // the leaf: a function value, a module const, or a type (not a value)
            let name = seg.name.ident;
            if !seg.generics.is_empty() {
                self.compile
                    .build
                    .err(sp, "type arguments are not valid in a value path");
                return Some(Err(()));
            }
            if let Some(fnode) = self.compile.build.fn_in(&self.compile.scope, m, name) {
                let vis = fnode.get(self.compile.scope.files()).vis();
                if !self.compile.scope.vis_crosses(from, m, vis) {
                    self.compile.build.err(
                        sp,
                        format!(
                            "`{}::{}` — {}",
                            self.compile.scope.modules().name(m),
                            self.spelling(seg.name),
                            self.compile
                                .scope
                                .vis_hint(self.spelling(seg.name), from, m, vis)
                        ),
                    );
                    return Some(Err(()));
                }
                return Some(self.fn_value_of_node(name, fnode, sp));
            }
            if let Some(key) = self
                .compile
                .build
                .const_key_in(&self.compile.scope, m, name)
            {
                let Some(entry) = self.compile.build.decl(&key).cloned() else {
                    return Some(Err(()));
                };
                let crate::keyed::DeclSpec::Const { ty: ty_key, value } = &entry.kind else {
                    return Some(Err(()));
                };
                let lvis = entry.vis;
                if !self.compile.scope.vis_crosses(from, m, lvis) {
                    self.compile.build.err(
                        sp,
                        format!(
                            "`{}::{}` — {}",
                            self.compile.scope.modules().name(m),
                            self.spelling(seg.name),
                            self.compile
                                .scope
                                .vis_hint(self.spelling(seg.name), from, m, lvis)
                        ),
                    );
                    return Some(Err(()));
                }
                let ty = self.compile.types.lookup_key(ty_key).unwrap_or(TY_ERR);
                return match self.emit_const_path(ty, value, &key, sp) {
                    Ok(()) => Some(Ok(ty)),
                    Err(()) => Some(Err(())),
                };
            }
            if let Some(e) = self.compile.build.enum_in(&self.compile.scope, m, name) {
                if !self.compile.scope.vis_crosses(from, m, e.vis) {
                    self.compile.build.err(
                        sp,
                        format!(
                            "`{}::{}` — {}",
                            self.compile.scope.modules().name(m),
                            self.spelling(seg.name),
                            self.compile
                                .scope
                                .vis_hint(self.spelling(seg.name), from, m, e.vis)
                        ),
                    );
                    return Some(Err(()));
                }
                self.compile.build.err(
                    sp,
                    format!(
                        "`{}` is an enum — construct a member: `{}.Member`",
                        self.spelling(seg.name),
                        self.spelling(seg.name)
                    ),
                );
                return Some(Err(()));
            }
            if self
                .compile
                .build
                .data_in(&self.compile.scope, m, name)
                .is_some()
            {
                self.compile.build.err(sp, format!(
                    "`{}` is a type — construct it (a record literal or a struct method call), never name it bare",
                    self.spelling(seg.name)
                ));
                return Some(Err(()));
            }
            self.compile.build.err(
                sp,
                format!(
                    "`{}` is not declared in `{}` ({})",
                    self.spelling(seg.name),
                    self.compile.scope.modules().name(m),
                    self.compile.scope.modules().module_path(m),
                ),
            );
            return Some(Err(()));
        }
        // the receiver was ALL namespaces — a namespace is not a value
        self.compile.build.err(
            sp,
            format!(
                "`{}` is a namespace — namespaces are not values",
                self.spelling(segs[segs.len() - 1].name)
            ),
        );
        Some(Err(()))
    }

    /// The dep-namespace VALUE lane (`math::PI`): the head names a
    /// namespace of a dep (a namespace this file's `import` bound);
    /// interior segments walk the namespace rows' children; the leaf
    /// materializes the namespace's exported constant. `None` = the
    /// head names no dep namespace (the caller's ladder carries on).
    fn compile_dep_mod_value(
        &mut self,
        segs: &[PathSeg],
        sp: ModuleFileSpan,
    ) -> Option<TcResult<TypeId>> {
        let mut m = self
            .compile
            .scope
            .find_foreign_mod(self.module(), segs[0].name.ident)?;
        // the gated tombstone on the head surface itself
        if let Some(key) = &m.gated {
            self.compile
                .build
                .err(sp, crate::pkg::scope::gate_msg(&key.0));
            return Some(Err(()));
        }
        let walked = |up_to: usize| -> String {
            segs[..up_to]
                .iter()
                .map(|s| self.spelling(s.name).to_string())
                .collect::<Vec<_>>()
                .join("::")
        };
        // the segments between the head and the leaf walk children;
        // the PENULTIMATE segment may be an enum type (an enum member
        // path `reflect::Kind::Array`) — a missing child there is
        // allowed through to the enum-member check below, a miss
        // earlier is a namespace-path error
        for (i, seg) in segs
            .iter()
            .enumerate()
            .skip(1)
            .take(segs.len().saturating_sub(2))
        {
            match m.children.get(&seg.name.ident).cloned() {
                Some(child) => {
                    // the gated tombstone (the call lane's twin): the
                    // row names its capability, the gate message
                    // renders from the key
                    if let Some(key) = &child.gated {
                        self.compile
                            .build
                            .err(sp, crate::pkg::scope::gate_msg(&key.0));
                        return Some(Err(()));
                    }
                    m = child;
                }
                None if i == segs.len() - 2 => break,
                None => {
                    self.compile.build.err(
                        sp,
                        format!(
                            "`{}` is not a namespace of `{}` — only namespace re-exports extend a namespace path",
                            self.spelling(seg.name),
                            walked(i)
                        ),
                    );
                    return Some(Err(()));
                }
            }
        }
        // an enum member path (`reflect::Kind::Array`): the enum sits
        // at the penultimate segment, the member is the leaf
        if segs.len() >= 2 {
            let en = &segs[segs.len() - 2];
            let member = segs[segs.len() - 1].name.ident;
            if let Some(&t) = m.types.get(&en.name.ident) {
                if let TyKind::Enum { members } = self.compile.types.table().kind(t).clone() {
                    if let Some((mi, _)) = members
                        .iter()
                        .enumerate()
                        .find(|(_, (n, _))| n.id == member)
                    {
                        self.recorder.note_path(crate::typed::PathPlan::EnumNew {
                            ty: self.compile.types.key_of(t),
                            member: mi as u32,
                        });
                        return Some(Ok(t));
                    }
                }
            }
        }
        let path = walked(segs.len() - 1);
        let name = segs[segs.len() - 1].name.ident;
        if let Some(key) = m.decls.get(&name).cloned() {
            let entry = if key.pkg == *self.compile.scope.own_spec() {
                self.compile.build.decl(&key).cloned()
            } else {
                self.compile
                    .inputs
                    .data(&key.pkg)
                    .and_then(|d| d.decl(&key))
                    .cloned()
            };
            if let Some(entry) = entry {
                if let crate::keyed::DeclSpec::Const { ty: ty_key, value } = &entry.kind {
                    if crate::keyed::const_crossable(ty_key, value) {
                        let bits = match value {
                            crate::keyed::ConstValue::Float(b) => *b,
                            crate::keyed::ConstValue::Int(v) => *v as u64,
                            crate::keyed::ConstValue::Bool(b) => u64::from(*b),
                            _ => 0,
                        };
                        self.recorder.note_path(crate::typed::PathPlan::ConstBits {
                            ty: ty_key.clone(),
                            bits,
                            decl: key.clone(),
                        });
                        let ty = self.compile.types.lookup_key(ty_key).unwrap_or(TY_ERR);
                        return Some(Ok(ty));
                    }
                }
            }
        }
        if m.fns.contains_key(&name) || m.generic_fns.contains_key(&name) {
            self.compile.build.err(
                sp,
                format!(
                    "`{path}::{}` is a function — call it (`{path}::{}(..)`), never name it bare",
                    self.spelling(segs[segs.len() - 1].name),
                    self.spelling(segs[segs.len() - 1].name)
                ),
            );
            return Some(Err(()));
        }
        // S9: the leaf is not exported by the walked namespace's file
        let ns = path.replace("::", ".");
        let leaf = self.spelling(segs[segs.len() - 1].name);
        let file = m
            .module_path
            .clone()
            .map(|f| f.to_string())
            .unwrap_or_else(|| ns.clone());
        self.compile.build.err(
            sp,
            format!("`{ns}.{leaf}` — `{leaf}` is not exported by `{file}`"),
        );
        Some(Err(()))
    }

    /// The function value of a resolved free-function node (the local lane's body,
    /// shared with the own-package import lane): the async/generic
    /// refusals, the function's own signature, the SAME instantiation key the
    /// direct-call lane mints — the value and every direct call share
    /// one compiled body.
    pub(crate) fn fn_value_of_node(
        &mut self,
        name: IdentId,
        fnode: InFile<Handle<FnNode>>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let fd = fnode.get(self.compile.scope.files()).clone();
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
                self.compile.build.err(sp, format!(
                    "`{}` is generic — call it (spelling the type arguments there); a bare function path has none to give",
                    self.compile.scope.fn_text(&self.compile.build, name)
                ));
                return Err(());
            }
            let ef = self.local_host_as_foreign(name, fnode, sp)?;
            let key = crate::keyed::BodyKey::Node {
                node: self.compile.scope.node_key(fnode.file, fnode.value.any()),
                type_args: Vec::new(),
            };
            return self.make_fn_value(key, ef.params, ef.ret, sp);
        }
        if !fd.generics.is_empty() {
            self.compile.build.err(sp, format!(
                "`{}` is generic — call it (spelling the type arguments there); a bare function path has none to give",
                self.compile.scope.fn_text(&self.compile.build, name)
            ));
            return Err(());
        }
        // the fn's own signature — a non-generic function spells no free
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
            let ret_ty = this.future_ret(fd.is_async(), ret_ty);
            (ptys, ret_ty)
        });
        let key = crate::keyed::BodyKey::Node {
            node: self.compile.scope.node_key(fnode.file, fnode.value.any()),
            type_args: Vec::new(),
        };
        self.make_fn_value(key, ptys, ret_ty, sp)
    }

    /// The function value itself: an empty-capture closure over `fid`, typed
    /// `fn(params) -> ret` — minted once per USE (never per call), the
    /// exact register shape a fn-typed param, local or field carries.
    pub(super) fn make_fn_value(
        &mut self,
        key: crate::keyed::BodyKey,
        ptys: Vec<TypeId>,
        ret: TypeId,
        _sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        self.recorder
            .note_path(crate::typed::PathPlan::FnValue { key });
        let fty =
            TypeComposing::fn_(ptys, ret).intern(&mut self.compile.types, &mut self.compile.names);
        Ok(fty)
    }

    /// An imported function's VALUE (the row rides in — the chain's answer,
    /// not a re-ask): the plain row binds the exporter's scope-qualified
    /// fn, its ret already the composed signature.
    pub(crate) fn foreign_fn_value(
        &mut self,
        ef: &crate::pkg::scope::ForeignFn,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // a generic row's wire leads with one linked type id per
        // declared type parameter — a VALUE cannot supply those
        // (a call through a value prepends nothing; the thunk's
        // argv would swallow the first argument into the type-id
        // slot), so the generic refusal answers exactly like the
        // local lane's (`fn_value_of_node`'s host arm)
        if ef.type_params != 0 {
            self.compile.build.err(sp, format!(
                "`{}` is generic — call it (spelling the type arguments there); a bare function path has none to give",
                self.compile.scope.fn_text(&self.compile.build, ef.name.id)
            ));
            return Err(());
        }
        let decl = ef.decl.clone().ok_or(())?;
        let key = crate::keyed::BodyKey::Node {
            node: decl,
            type_args: Vec::new(),
        };
        self.make_fn_value(key, ef.params.clone(), ef.ret, sp)
    }
}
