//! The function-value lanes: a qualified head, a dep namespace, a bare function name — each answers the empty-closure mint over the shared instantiation.

use super::*;
use crate::pkg::state::TypeComposing;
use std::collections::HashMap;

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// Explicit type arguments at a function-value site: the unspelled
    /// generic gets the spelling hint, a wrong count (including a suffix
    /// on a non-generic function) gets the count, and a full list resolves
    /// in the caller's scope.
    fn fn_value_type_args(
        &mut self,
        label: &str,
        declared: usize,
        generics: &[TyRef],
        sp: ModuleFileSpan,
    ) -> TcResult<Vec<TypeId>> {
        if generics.is_empty() && declared > 0 {
            self.compile.build.err(
                sp,
                format!("`{label}` is generic — spell the type arguments (`{label}::<..>`)"),
            );
            return Err(());
        }
        if generics.len() != declared {
            self.compile.build.err(
                sp,
                format!(
                    "`{label}` takes {declared} type argument(s), {} given",
                    generics.len()
                ),
            );
            return Err(());
        }
        Ok(generics.iter().map(|g| self.resolve_type_now(*g)).collect())
    }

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
        if segs.len() < 2 {
            return None;
        }
        let from = self.module();
        let Some(mut m) = self.compile.scope.resolve_ns_head(from, segs[0].name) else {
            // the dep-namespace lane (`math::PI` after
            // `import * as math from "calc"`)
            return self.compile_dep_mod_value(segs, sp);
        };
        if !segs[0].generics.is_empty() {
            self.compile
                .build
                .err(sp, "type arguments are not valid in a value path");
            return Some(Err(()));
        }
        for (i, seg) in segs.iter().enumerate().skip(1) {
            // a namespace child extends the walk — the crossing
            // predicate gates each step
            if let Some((child, vis)) = self
                .compile
                .scope
                .modules()
                .namespace_child(m, self.spelling(seg.name))
            {
                if !seg.generics.is_empty() {
                    self.compile
                        .build
                        .err(sp, "type arguments are not valid in a value path");
                    return Some(Err(()));
                }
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
                        if !seg.generics.is_empty() || !segs[segs.len() - 1].generics.is_empty() {
                            self.compile
                                .build
                                .err(sp, "type arguments are not valid in a value path");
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
                    if self
                        .compile
                        .build
                        .data_in(&self.compile.scope, m, seg.name.ident)
                        .is_some()
                        || self
                            .compile
                            .build
                            .enum_in(&self.compile.scope, m, seg.name.ident)
                            .is_some()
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
                return Some(self.fn_value_of_node(name, fnode, &seg.generics, sp));
            }
            if !seg.generics.is_empty() {
                self.compile
                    .build
                    .err(sp, "type arguments are not valid in a value path");
                return Some(Err(()));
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
        if !segs[0].generics.is_empty() {
            self.compile
                .build
                .err(sp, "type arguments are not valid in a value path");
            return Some(Err(()));
        }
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
                    if !seg.generics.is_empty() {
                        self.compile
                            .build
                            .err(sp, "type arguments are not valid in a value path");
                        return Some(Err(()));
                    }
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
        let leaf = &segs[segs.len() - 1];
        let name = leaf.name.ident;
        if let Some(gf) = m.generic_fns.get(&name).cloned() {
            return Some(self.foreign_generic_fn_value(&gf, &leaf.generics, sp));
        }
        if let Some(ef) = m.fns.get(&name).cloned() {
            return Some(self.foreign_fn_value(&ef, &leaf.generics, sp));
        }
        if !leaf.generics.is_empty() {
            self.compile
                .build
                .err(sp, "type arguments are not valid in a value path");
            return Some(Err(()));
        }
        // an enum member path (`reflect::Kind::Array`): the enum sits
        // at the penultimate segment, the member is the leaf
        if segs.len() >= 2 {
            let en = &segs[segs.len() - 2];
            let member = leaf.name.ident;
            if let Some(&t) = m.types.get(&en.name.ident) {
                if !en.generics.is_empty() {
                    self.compile
                        .build
                        .err(sp, "type arguments are not valid in a value path");
                    return Some(Err(()));
                }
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
        // S9: the leaf is not exported by the walked namespace's file
        let ns = path.replace("::", ".");
        let leaf_text = self.spelling(segs[segs.len() - 1].name);
        let file = m
            .module_path
            .clone()
            .map(|f| f.to_string())
            .unwrap_or_else(|| ns.clone());
        self.compile.build.err(
            sp,
            format!("`{ns}.{leaf_text}` — `{leaf_text}` is not exported by `{file}`"),
        );
        Some(Err(()))
    }

    /// The function value of a resolved free-function node (the local lane's body,
    /// shared with the own-package import lane): the call-only refusal,
    /// the function's own substituted signature, the SAME instantiation key
    /// the direct-call lane mints — the value and every direct call share
    /// one compiled body.
    pub(crate) fn fn_value_of_node(
        &mut self,
        name: IdentId,
        fnode: InFile<Handle<FnNode>>,
        generics: &[TyRef],
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let fd = fnode.get(self.compile.scope.files()).clone();
        let fn_text = self.compile.scope.fn_text(&self.compile.build, name);
        match fd.linkage() {
            rut_ast::Linkage::Host => {
                self.compile.build.err(
                    sp,
                    format!(
                        "`{fn_text}` is a host function row — call it; it has no function value"
                    ),
                );
                return Err(());
            }
            rut_ast::Linkage::Intrinsic => {
                self.compile.build.err(
                    sp,
                    format!(
                        "`{fn_text}` is an intrinsic function row — call it; it has no function value"
                    ),
                );
                return Err(());
            }
            rut_ast::Linkage::Plain => {}
        }
        let resolved = self.fn_value_type_args(&fn_text, fd.generics.len(), generics, sp)?;
        let decl_generics: Vec<crate::vocab::Name> = fd
            .generics
            .iter()
            .map(|g| self.compile.scope.ir_name(fnode.file, *g))
            .collect();
        let bounds: Vec<(crate::vocab::Name, InFile<TyRef>)> = fd
            .bounds
            .iter()
            .map(|(g, t)| {
                (
                    self.compile.scope.ir_name(fnode.file, *g),
                    InFile::new(fnode.file, *t),
                )
            })
            .collect();
        let subst: Vec<(crate::vocab::Name, TypeId)> =
            decl_generics.into_iter().zip(resolved).collect();
        // the fn's own signature under the completed substitution, in the
        // FN's own file (the declaration's scope; the qualified path may
        // reach a fn of another module)
        let (ptys, ret_ty) = self.in_module(fnode.file, |this| {
            this.compile.admit_bounds(&bounds, &subst, sp);
            let param_tys: Vec<TyRef> = fd
                .params
                .iter()
                .filter_map(|p| this.compile.scope.param_ty(fnode.file, *p))
                .collect();
            let ptys: Vec<TypeId> = param_tys
                .iter()
                .map(|&t| this.compile.resolve_type(fnode.file, t, &subst, None))
                .collect();
            let ret_ty = fd
                .ret
                .map(|r| this.compile.resolve_type(fnode.file, r, &subst, None))
                .unwrap_or(TY_NIL);
            let ret_ty = this.future_ret(fd.is_async(), ret_ty);
            (ptys, ret_ty)
        });
        let key = crate::keyed::BodyKey::Node {
            node: self.compile.scope.node_key(fnode.file, fnode.value.any()),
            type_args: subst
                .iter()
                .map(|(_, t)| self.compile.types.key_of(*t))
                .collect(),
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

    /// An imported generic function's VALUE: explicit type arguments in
    /// `params` order, the substituted signature over the row's carried
    /// placeholder rows, and the same instantiation key the call lane mints.
    pub(crate) fn foreign_generic_fn_value(
        &mut self,
        gf: &crate::pkg::scope::ForeignGenericFn,
        generics: &[TyRef],
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        if gf.is_intrinsic {
            self.compile.build.err(
                sp,
                format!(
                    "`{}` is an intrinsic function row — call it; it has no function value",
                    gf.name.text
                ),
            );
            return Err(());
        }
        let resolved = self.fn_value_type_args(&gf.name.text, gf.params.len(), generics, sp)?;
        let rows = self.compile.types.carried_param_rows_named(
            &gf.args
                .iter()
                .copied()
                .chain(Some(gf.ret))
                .collect::<Vec<_>>(),
            &gf.params,
        );
        let env = {
            let mut env: HashMap<TypeId, TypeId> = HashMap::new();
            for (p, t) in gf.params.iter().zip(resolved.iter()) {
                if let Some((_, row)) = rows.iter().find(|(n, _)| *n == p.id) {
                    env.insert(*row, *t);
                }
            }
            env
        };
        let ptys: Vec<TypeId> = gf
            .args
            .iter()
            .map(|&a| self.compile.subst_template_ty(a, &env))
            .collect();
        let ret = self.compile.subst_template_ty(gf.ret, &env);
        let decl = self.foreign_decl(gf.decl.clone(), &gf.name.text, sp)?;
        let key = crate::keyed::BodyKey::Node {
            node: decl,
            type_args: resolved
                .iter()
                .map(|t| self.compile.types.key_of(*t))
                .collect(),
        };
        self.make_fn_value(key, ptys, ret, sp)
    }

    /// An imported function's VALUE (the row rides in — the chain's answer,
    /// not a re-ask): the plain row binds the exporter's scope-qualified
    /// fn, its ret already the composed signature. Host and intrinsic rows
    /// are call-only.
    pub(crate) fn foreign_fn_value(
        &mut self,
        ef: &crate::pkg::scope::ForeignFn,
        generics: &[TyRef],
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        if ef.host_key.is_some() {
            self.compile.build.err(
                sp,
                format!(
                    "`{}` is a host function row — call it; it has no function value",
                    ef.name.text
                ),
            );
            return Err(());
        }
        if ef.is_intrinsic {
            self.compile.build.err(
                sp,
                format!(
                    "`{}` is an intrinsic function row — call it; it has no function value",
                    ef.name.text
                ),
            );
            return Err(());
        }
        debug_assert_eq!(
            ef.type_params, 0,
            "a non-host, non-intrinsic foreign function declares no value type parameters"
        );
        self.fn_value_type_args(&ef.name.text, 0, generics, sp)?;
        let decl = ef.decl.clone().ok_or(())?;
        let key = crate::keyed::BodyKey::Node {
            node: decl,
            type_args: Vec::new(),
        };
        self.make_fn_value(key, ef.params.clone(), ef.ret, sp)
    }
}
