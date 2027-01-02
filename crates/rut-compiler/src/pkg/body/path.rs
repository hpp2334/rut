//! A path read as a value: the bare name, the field chain, the enum member, and the member-value lane — plus module-const loads.

use super::*;
use crate::pkg::body::call::ResolvedHead;
use crate::pkg::scope::{Binding, OwnBinding};

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn compile_path(
        &mut self,
        node: ExprRef,
        segs: Vec<PathSeg>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let m = self.recorder.mark();
        let ty = match self.compile_path_inner(node, segs, expected, sp) {
            Ok(t) => t,
            Err(e) => {
                self.recorder.abort(m);
                return Err(e);
            }
        };
        let plan = self
            .recorder
            .take_path()
            .unwrap_or(crate::typed::PathPlan::Defer);
        let kind = if let ExprRef::Self_(_) = node {
            crate::typed::Kind::SelfExpr { plan }
        } else {
            crate::typed::Kind::Path { plan }
        };
        self.recorder
            .node(kind, self.compile.types.key_of(ty), m, sp);
        Ok(ty)
    }

    fn compile_path_inner(
        &mut self,
        _node: ExprRef,
        segs: Vec<PathSeg>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // single name: local / module const / enum member of... / builtin value
        if let Some(r) = self.read_single_name(&segs, expected, sp)? {
            return Ok(r);
        }
        // `<namespace>::CONST` died with the namespace mechanism —
        // `math::PI` rides the qualified VALUE path's dep-namespace lane
        // below (`compile_qualified_value`)
        // two segments: local field chain `p.x`, `req.value.reply` — locals
        // shadow type names (a local is a value position)
        if let Some(r) = self.read_field_chain(&segs, sp)? {
            return Ok(r);
        }
        // two segments: Enum.Member value
        if let Some(r) = self.read_enum_member_value(&segs, sp)? {
            return Ok(r);
        }
        // ---- the member-value lane: `T::m` is the member's function
        // pointer (the receiver is its first parameter) ----
        if let Some(r) = self.read_member_value(&segs, expected, sp)? {
            return Ok(r);
        }
        // qualified value path (`mod.CONST`, `mod.Enum.Member`) —
        // the namespace walk (phase 3); `None` falls through when the head
        // is not a module of the current scope or its ancestors
        if let Some(r) = self.compile_qualified_value(&segs, expected, sp) {
            return r;
        }
        // a package's name as the head: packages are imported, never
        // spelled as heads — the S7 refusal names the fix
        if let Some(msg) = self
            .compile
            .scope
            .pkg_head_refusal(self.module(), segs[0].name)
        {
            self.compile.build.err(sp, msg);
            return Err(());
        }
        if self.fn_scope.is_poisoned(segs[0].name.ident) {
            return Err(()); // the failed `let` is already diagnosed
        }
        self.compile.build.err(
            sp,
            format!(
                "unknown name `{}`",
                segs.iter()
                    .map(|s| self.spelling(s.name).to_string())
                    .collect::<Vec<_>>()
                    .join("::")
            ),
        );
        Err(())
    }

    /// The single-name rung: the chain's one question. Level 0 — the
    /// body's locals — stays `FnScope`'s; levels 1–4 are
    /// [`PkgScope::lookup`]'s, dispatched on the `Binding`: the consts
    /// load, the fns mint their value, the terminal miss carries
    /// [`PkgScope::miss_hint`]'s hints. `Ok(None)` — the path is not a
    /// bare name; the caller's rungs carry on.
    fn read_single_name(
        &mut self,
        segs: &[PathSeg],
        _expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        if segs.len() == 1 {
            let src_name = segs[0].name;
            let name = src_name.ident;
            let generics = &segs[0].generics;
            if let Some((lr, l)) = self.fn_scope.lookup(name) {
                if !generics.is_empty() {
                    self.compile
                        .build
                        .err(sp, "type arguments are not valid in a value path");
                    return Err(());
                }
                let ty = l.ty();
                self.recorder.note_path(crate::typed::PathPlan::Local(lr));
                return Ok(Some(ty));
            }
            // levels 1–4 — one question, the precedence in the levels
            let binding = self.compile.scope.lookup(self.module(), name);
            match binding {
                // a `const` — an own-import binding (level 1), the module's
                // own (level 2): the crossing predicate gates, the
                // load-time lane loads. The const's annotation and
                // initializer are the DECLARING file's nodes — resolve
                // and load under that file's scope (the declaration's
                // own scope)
                Some(Binding::Const(home, key)) => {
                    if !generics.is_empty() {
                        self.compile
                            .build
                            .err(sp, "type arguments are not valid in a value path");
                        return Err(());
                    }
                    let Some(entry) = self.compile.build.decl(&key).cloned() else {
                        return Err(());
                    };
                    let crate::keyed::DeclSpec::Const { ty: ty_key, value } = &entry.kind else {
                        return Err(());
                    };
                    let lvis = entry.vis;
                    let from = self.module();
                    if !self.compile.scope.vis_crosses(from, home, lvis) {
                        self.compile.build.err(
                            sp,
                            format!(
                                "`{}::{}` — {}",
                                self.compile.scope.modules().name(home),
                                self.spelling(src_name),
                                self.compile.scope.vis_hint(
                                    self.spelling(src_name),
                                    from,
                                    home,
                                    lvis
                                )
                            ),
                        );
                        return Err(());
                    }
                    let ty = self.compile.types.lookup_key(ty_key).unwrap_or(TY_ERR);
                    self.emit_const_path(ty, value, &key, sp)?;
                    return Ok(Some(ty));
                }
                // an imported crossable constant: read its one
                // `DeclSpec::Const` row from the declaring package
                Some(Binding::ForeignConst(key)) => {
                    if !generics.is_empty() {
                        self.compile
                            .build
                            .err(sp, "type arguments are not valid in a value path");
                        return Err(());
                    }
                    let entry = if key.pkg == *self.compile.scope.own_spec() {
                        self.compile.build.decl(&key).cloned()
                    } else {
                        self.compile
                            .inputs
                            .data(&key.pkg)
                            .and_then(|d| d.decl(&key))
                            .cloned()
                    };
                    let Some(entry) = entry else {
                        return Err(());
                    };
                    let crate::keyed::DeclSpec::Const { ty: ty_key, value } = &entry.kind else {
                        return Err(());
                    };
                    let ty = self.compile.types.lookup_key(ty_key).unwrap_or(TY_ERR);
                    self.emit_const_path(ty, value, &key, sp)?;
                    return Ok(Some(ty));
                }
                // a function name in VALUE position: the function's own value — the
                // own node mints here (a function of ANOTHER file — the import
                // target's — crosses through the dial), an imported row
                // through its lane
                Some(Binding::Fn(node)) => {
                    let from = self.module();
                    let vis = node.get(self.compile.scope.files()).vis();
                    if !self.compile.scope.vis_crosses(from, node.file, vis) {
                        let shown = self.spelling(src_name).to_string();
                        self.compile.build.err(
                            sp,
                            format!(
                                "`{}::{}` — {}",
                                self.compile.scope.modules().name(node.file),
                                shown,
                                self.compile.scope.vis_hint(&shown, from, node.file, vis)
                            ),
                        );
                        return Err(());
                    }
                    let decl_nid = node.get(self.compile.scope.files()).name.ident;
                    return Ok(Some(self.fn_value_of_node(decl_nid, node, generics, sp)?));
                }
                Some(Binding::ForeignFn(ef)) => {
                    return Ok(Some(self.foreign_fn_value(&ef, generics, sp)?));
                }
                // no binding answered — the foreign-generic and miss
                // ladders below name the fix
                None => {}
            }
            if self.fn_scope.is_poisoned(name) {
                return Err(()); // the failed `let` is already diagnosed
            }
            // an imported GENERIC function mints its explicit instantiation
            // (or answers the spelling hint) — diagnose at the use site
            // instead of the fallthrough's unknown-name
            if let Some(gf) = self
                .compile
                .scope
                .find_foreign_generic_fn(self.module(), name)
                .cloned()
            {
                return Ok(Some(self.foreign_generic_fn_value(&gf, generics, sp)?));
            }
            if !generics.is_empty() && self.name_resolves_non_function(name) {
                self.compile
                    .build
                    .err(sp, "type arguments are not valid in a value path");
                return Err(());
            }
            // the terminal miss carries the binding hints, spelled once
            let msg = self
                .compile
                .scope
                .miss_hint(self.module(), src_name, &self.compile.inputs)
                .unwrap_or_else(|| format!("unknown name `{}`", self.spelling(src_name)));
            self.compile.build.err(sp, msg);
            return Err(());
        }
        Ok(None)
    }

    /// Whether a bare value-path name resolves to a non-function in this
    /// file's scope (a type, interface, enum, module or namespace) — the
    /// suffix-on-a-non-function diagnostic, distinct from an unresolved
    /// name's unknown-name terminal.
    fn name_resolves_non_function(&self, name: IdentId) -> bool {
        let m = self.module();
        let scope = &self.compile.scope;
        !matches!(self.resolve_static_head(name), ResolvedHead::Nothing)
            || scope.own_binding(m, name).is_some()
            || self.compile.build.iface_in(scope, m, name).is_some()
            || (scope.find_foreign_trait(name).is_some() && scope.import_bound_in_file(m, name))
            || scope.find_foreign_mod(m, name).is_some()
    }

    /// The field-chain rung: `p.x`, `req.value.reply` off a LOCAL chain
    /// head, the no-peel law and the member-visibility law riding each
    /// hop. `Ok(None)` — the head is not a local; the caller's rungs
    /// carry on.
    fn read_field_chain(
        &mut self,
        segs: &[PathSeg],
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        if segs.len() >= 2 && segs[0].generics.is_empty() {
            if let Some((head, l)) = self.fn_scope.lookup(segs[0].name.ident) {
                let mut cur_ty = l.ty();
                let mut hops: Vec<crate::typed::FieldHop> = Vec::new();
                for seg in &segs[1..] {
                    if !seg.generics.is_empty() {
                        self.compile
                            .build
                            .err(sp, "type arguments are not valid on a field");
                        return Err(());
                    }
                    // the law: the chain never peels — `p.x` through
                    // a nullable demands the assert (`p!.x`)
                    self.demand_assert(cur_ty, sp)?;
                    // the check's placeholder world: a field chain on a
                    // `#<param>` value defers to the instantiating
                    // compile
                    if self.placeholder_head(cur_ty) {
                        self.recorder.note_path(crate::typed::PathPlan::Defer);
                        return Ok(Some(cur_ty));
                    }
                    let TyKind::Struct { fields } = self.compile.types.table().kind(cur_ty).clone()
                    else {
                        self.compile.build.err(
                            sp,
                            format!(
                                "`{}` has no field `{}` — `{}` is not a record",
                                self.ty_name(cur_ty),
                                self.spelling(seg.name),
                                self.ty_name(cur_ty)
                            ),
                        );
                        return Err(());
                    };
                    let Some(fidx) = fields.iter().position(|f| f.name.id == seg.name.ident) else {
                        self.compile.build.err(
                            sp,
                            format!(
                                "`{}` has no field `{}`",
                                self.ty_name(cur_ty),
                                self.spelling(seg.name)
                            ),
                        );
                        return Err(());
                    };
                    // the member-visibility law rides each hop: a plain
                    // field is module-private
                    if let Some(msg) = self.compile.field_vis_err(
                        self.module(),
                        cur_ty,
                        seg.name.ident,
                        self.spelling(seg.name),
                    ) {
                        self.compile.build.err(sp, msg);
                        return Err(());
                    }
                    let fty = fields[fidx].ty;
                    hops.push(crate::typed::FieldHop {
                        index: fidx as u32,
                        ty: self.compile.types.key_of(fty),
                    });
                    cur_ty = fty;
                }
                self.recorder
                    .note_path(crate::typed::PathPlan::FieldChain { head, hops });
                return Ok(Some(cur_ty));
            }
        }
        Ok(None)
    }

    /// The enum-member rung: `Color::Red` as a value — a LOCAL enum's
    /// member list, an own-import enum behind the crossing predicate, or a
    /// imported enum's carried descriptor row. `Ok(None)` — the name is not
    /// a variant (a member lane answers below); the caller's rungs carry
    /// on.
    fn read_enum_member_value(
        &mut self,
        segs: &[PathSeg],
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        if segs.len() == 2 {
            let base = segs[0].name.ident;
            let member = segs[1].name.ident;
            // a LOCAL enum (the decl's member list) or a USED enum (the
            // carried descriptor row — the member values ride it), with
            // the own-package import lane between: the name binds
            // through its target module, the crossing predicate gating
            let enum_hit: Option<(TypeId, Vec<(IdentId, i64)>)> = if let Some(e) = self
                .compile
                .build
                .enum_in(&self.compile.scope, self.module(), base)
                .cloned()
            {
                let ety = self.compile.types.decl_ty(&e);
                let members = match &e.kind {
                    crate::keyed::DeclSpec::Enum { members, .. } => {
                        members.iter().map(|(m, _)| (m.id, 0)).collect()
                    }
                    _ => Vec::new(),
                };
                Some((ety, members))
            } else {
                match self.compile.scope.own_binding(self.module(), base) {
                    Some(OwnBinding::Decl { module, node }) => {
                        match self.compile.build.decl_at(module, node).cloned() {
                            Some(e) if matches!(&e.kind, crate::keyed::DeclSpec::Enum { .. }) => {
                                let from = self.module();
                                if !self.compile.scope.vis_crosses(from, module, e.vis) {
                                    self.compile.build.err(
                                        sp,
                                        format!(
                                            "`{}::{}` — {}",
                                            self.compile.scope.modules().name(module),
                                            self.spelling(segs[0].name),
                                            self.compile.scope.vis_hint(
                                                self.spelling(segs[0].name),
                                                from,
                                                module,
                                                e.vis
                                            )
                                        ),
                                    );
                                    return Err(());
                                }
                                let ety = self.compile.types.decl_ty(&e);
                                let members = match &e.kind {
                                    crate::keyed::DeclSpec::Enum { members, .. } => {
                                        members.iter().map(|(m, _)| (m.id, 0)).collect()
                                    }
                                    _ => Vec::new(),
                                };
                                Some((ety, members))
                            }
                            _ => None,
                        }
                    }
                    Some(OwnBinding::Module(_)) => None,
                    // the per-file key IS the gate: only the files
                    // whose `use` bound the enum name resolve it
                    None => self.compile.scope.find_foreign_enum(self.module(), base),
                }
            };
            if let Some((ty, members)) = enum_hit {
                if let Some(i) = members.iter().position(|(m, _)| *m == member) {
                    if !segs[0].generics.is_empty() || !segs[1].generics.is_empty() {
                        self.compile
                            .build
                            .err(sp, "generic paths are not supported in this build");
                        return Err(());
                    }
                    self.recorder.note_path(crate::typed::PathPlan::EnumNew {
                        ty: self.compile.types.key_of(ty),
                        member: i as u32,
                    });
                    return Ok(Some(ty));
                }
                // NOT a variant — the member lane answers below (`Color::red`)
            }
        }
        Ok(None)
    }

    /// The member-value lane: `T::m` is the member's function pointer
    /// (the receiver is its first parameter) — the one door's heads
    /// answered through a member projection. `Ok(None)` — the head is
    /// none of the lane's; the caller's rungs carry on.
    fn read_member_value(
        &mut self,
        segs: &[PathSeg],
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<Option<TypeId>> {
        if segs.len() == 2 {
            let (head, member) = (&segs[0], &segs[1]);
            if self
                .compile
                .build
                .find_iface(&self.compile.scope, head.name.ident)
                .is_some()
            {
                self.compile.build.err(
                    sp,
                    format!(
                        "`{}` is an interface — its members are signatures; call one on a value (`x.{}(..)`)",
                        self.spelling(head.name),
                        self.spelling(member.name)
                    ),
                );
                return Err(());
            }
            // the lane answers the heads the one door resolves: local
            // data, local enum, builtin, and the imported structs (a plain
            // struct binds the exporter's fn, a generic one mirrors).
            match self.resolve_static_head(head.name.ident) {
                ResolvedHead::Data(..)
                | ResolvedHead::Enum(..)
                | ResolvedHead::Native
                | ResolvedHead::ForeignData(_)
                | ResolvedHead::ForeignGeneric(_) => {
                    let home = self.module();
                    let proj = self.project_path(head, member, home, expected, sp)?;
                    let key = proj.mint();
                    return self.make_fn_value(key, proj.ptys, proj.ret, sp).map(Some);
                }
                ResolvedHead::Nothing => {
                    // a namespace head (`math::PI`, own or dep) is the
                    // qualified-value lane's — fall through, never a
                    // member-value miss.
                    let from = self.module();
                    let ns = self
                        .compile
                        .scope
                        .resolve_ns_head(from, head.name)
                        .is_some()
                        || self
                            .compile
                            .scope
                            .find_foreign_mod(from, head.name.ident)
                            .is_some();
                    if !ns
                        && self
                            .compile
                            .scope
                            .own_binding(from, head.name.ident)
                            .is_none()
                    {
                        let msg = self
                            .compile
                            .scope
                            .not_in_prelude_scope(self.module(), head.name)
                            .or_else(|| {
                                self.compile
                                    .scope
                                    .use_elsewhere_hint(self.module(), head.name)
                            })
                            .or_else(|| {
                                self.compile.scope.elsewhere_hint(self.module(), head.name)
                            });
                        if let Some(msg) = msg {
                            self.compile.build.err(sp, msg);
                            return Err(());
                        }
                    }
                }
            }
        }
        Ok(None)
    }

    /// Emit a module const's one stored value (`DeclSpec::Const`) —
    /// every own and foreign use reads that row, never re-resolving the
    /// initializer.
    pub(crate) fn emit_const_path(
        &mut self,
        ty: TypeId,
        value: &crate::keyed::ConstValue,
        decl: &crate::keyed::NodeKey,
        sp: ModuleFileSpan,
    ) -> TcResult<()> {
        use crate::keyed::ConstValue;
        let _ = sp;
        match value {
            ConstValue::Int(v) => {
                self.recorder.note_path(crate::typed::PathPlan::ConstBits {
                    ty: self.compile.types.key_of(ty),
                    bits: *v as u64,
                    decl: decl.clone(),
                });
                Ok(())
            }
            ConstValue::Float(bits) => {
                self.recorder.note_path(crate::typed::PathPlan::ConstBits {
                    ty: self.compile.types.key_of(ty),
                    bits: *bits,
                    decl: decl.clone(),
                });
                Ok(())
            }
            ConstValue::Bool(v) => {
                self.recorder.note_path(crate::typed::PathPlan::ConstBits {
                    ty: self.compile.types.key_of(ty),
                    bits: u64::from(*v),
                    decl: decl.clone(),
                });
                Ok(())
            }
            ConstValue::Str(s) => {
                self.recorder.note_path(crate::typed::PathPlan::ConstStr {
                    ty: self.compile.types.key_of(TY_STR),
                    s: s.clone(),
                    decl: decl.clone(),
                });
                Ok(())
            }
        }
    }
}
