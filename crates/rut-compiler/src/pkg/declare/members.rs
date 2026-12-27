//! The pass-2 member walk (`members`): a type's own body declares its
//! methods, so marker validation and the disposal registration read
//! the keyed `DeclSpec` rows directly.

use super::*;
use crate::keyed::DeclSpec;
use crate::pkg::scope::PkgScope;
use crate::pkg::state::Types;
use rut_ir::Interner;

impl PkgScope<'_> {
    /// Pass 2 — a struct decl's body members: the marker
    /// validation (the closed set and the disposal contract's
    /// signature), the duplicate-method check, and the eager
    /// `[disposal]` queue.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn validate_data_members(
        &mut self,
        m: ModuleId,
        names: &mut Interner,
        emit: &mut dyn TypeAsker,
        types: &mut Types,
        build: &mut Build,
        name: IdentId,
    ) {
        let Some(entry) = build.find_data(self, name).cloned() else {
            return;
        };
        let DeclSpec::Struct {
            generics,
            linkage,
            methods,
            ..
        } = &entry.kind
        else {
            return;
        };
        let generics = generics.clone();
        let linkage = match linkage {
            rut_ir::program::Linkage::Plain => Linkage::Plain,
            rut_ir::program::Linkage::Host => Linkage::Host,
            rut_ir::program::Linkage::Intrinsic => Linkage::Intrinsic,
        };
        let struct_node = {
            let any = rut_ast::AnyHandle {
                kind: entry.key.node.kind,
                idx: entry.key.node.idx,
            };
            any.downcast::<rut_ast::StructNode>()
                .map(|h| h.get(self.ast(m)).clone())
        };
        let Some(struct_node) = struct_node else {
            return;
        };
        let mths: Vec<(rut_ir::Name, InFile<Handle<MethodDeclNode>>)> = methods
            .iter()
            .filter_map(|mk| {
                let md = build.decl(mk)?;
                let any = rut_ast::AnyHandle {
                    kind: mk.node.kind,
                    idx: mk.node.idx,
                };
                let h = any.downcast::<rut_ast::MethodDeclNode>()?;
                Some((md.name.clone(), InFile::new(mk.module, h)))
            })
            .collect();
        let impl_nodes: Vec<InFile<TyRef>> = struct_node
            .impls
            .iter()
            .map(|t| InFile::new(m, *t))
            .collect();
        if linkage == Linkage::Intrinsic {
            if !impl_nodes.is_empty() {
                build.err(
                    self.files().module_file_span(entry.key.module),
                    "an intrinsic struct carries no user contract",
                );
            }
            for (_, mh) in &mths {
                if mh.get(self.files()).marker().is_some() {
                    build.err(
                        mh.span(self.files()),
                        "an intrinsic struct carries no user contract",
                    );
                }
            }
        }
        let param_env: Vec<(rut_ir::Name, TypeId)> = generics
            .iter()
            .cloned()
            .map(|p| {
                (
                    p.clone(),
                    types.param_placeholder(self.pkg_filed_key(&entry.key), p),
                )
            })
            .collect();
        let sp = mths
            .first()
            .map(|(_, mm)| mm.span(self.files()))
            .unwrap_or(self.files().module_file_span(ModuleId::ROOT));
        self.validate_markers(
            m,
            names,
            emit,
            build,
            &entry,
            &struct_node,
            &generics,
            &mths,
            &param_env,
            sp,
            types,
        );
        // duplicate method names within the one body
        for (i, (n, mnode)) in mths.iter().enumerate() {
            if mths[..i].iter().any(|(pn, _)| pn == n) {
                build.err(
                    mnode.span(self.files()),
                    format!("duplicate method `{}` on `{}`", n.text, entry.name.text),
                );
            }
        }
        // the head's declared contracts: resolve each named interface and
        // prove the whole body against it ONCE, here (the declared-
        // conformance law — import sites never re-run the member-set search)
        self.validate_impls(
            m,
            names,
            emit,
            build,
            name,
            &entry,
            &struct_node,
            &impl_nodes,
            &param_env,
            types,
        );
    }

    /// Resolve the head's `implement` list and prove each contract
    /// against the type's own body. The list is a naming position: each
    /// entry resolves at the type's file under the ordinary
    /// import/visibility gate.
    #[allow(clippy::too_many_arguments)]
    fn validate_impls(
        &mut self,
        m: ModuleId,
        names: &mut Interner,
        emit: &mut dyn TypeAsker,
        build: &mut Build,
        name: IdentId,
        entry: &crate::keyed::DeclEntry,
        _struct_node: &rut_ast::StructNode,
        impl_nodes: &[InFile<TyRef>],
        param_env: &[(rut_ir::Name, TypeId)],
        types: &mut Types,
    ) {
        if impl_nodes.is_empty() {
            return;
        }
        let DeclSpec::Struct { generics, .. } = &entry.kind else {
            return;
        };
        let generics = generics.clone();
        let ty = types.decl_ty(entry);
        let sp = self.files().module_file_span(entry.key.module);
        let self_ty = if generics.is_empty() {
            ty
        } else {
            let args: Vec<TypeId> = generics
                .iter()
                .map(|g| {
                    param_env
                        .iter()
                        .find(|(p, _)| p.id == g.id)
                        .map(|(_, t)| *t)
                        .unwrap_or(TY_ERR)
                })
                .collect();
            types.instantiate(self, build, names, emit, name, args, sp)
        };
        let mut resolved: Vec<TypeId> = Vec::new();
        for node in impl_nodes {
            let nsp = node.span(self.files());
            if self.impl_node_is_self(m, node.value) {
                build.err(
                    nsp,
                    "`Self` is not an interface — spell the head's type name",
                );
                continue;
            }
            let t = types.resolve(build, self, names, emit, m, node.value, param_env, None);
            if types.is_err(t) {
                continue;
            }
            let TyKind::IfaceObj { iface_id, .. } = *types.table().kind(t) else {
                build.err(
                    nsp,
                    format!(
                        "`{}`'s `implement` list names `{}`, which is not an interface",
                        entry.name.text,
                        emit.ty_label(self, types, t),
                    ),
                );
                continue;
            };
            if resolved.contains(&t) {
                build.err(
                    nsp,
                    format!(
                        "`{}` names `{}` twice in its `implement` list",
                        entry.name.text,
                        types.iface_display(build, iface_id),
                    ),
                );
                continue;
            }
            if let Err(msg) = self.check_impl_members(
                m, names, emit, build, entry, iface_id, param_env, self_ty, types,
            ) {
                build.err(nsp, msg);
            }
            resolved.push(t);
        }
        let cross: Vec<TypeId> = resolved
            .iter()
            .copied()
            .filter(|t| self.impl_row_crosses(build, types, *t, &entry.key))
            .collect();
        let impl_keys: Vec<crate::keyed::IfaceKey> = resolved
            .iter()
            .filter_map(|t| match *types.table().kind(*t) {
                TyKind::IfaceObj { iface_id, .. } => types.iface_key(iface_id).cloned(),
                _ => None,
            })
            .collect();
        let cross_keys: Vec<crate::keyed::IfaceKey> = cross
            .iter()
            .filter_map(|t| match *types.table().kind(*t) {
                TyKind::IfaceObj { iface_id, .. } => types.iface_key(iface_id).cloned(),
                _ => None,
            })
            .collect();
        if let Some(entry) = build.decl_mut(&entry.key) {
            if let DeclSpec::Struct {
                impls,
                crossable_impls,
                ..
            } = &mut entry.kind
            {
                *impls = impl_keys;
                *crossable_impls = cross_keys;
            }
        }
        let _ = name;
        if generics.is_empty() {
            if !types.mentions_placeholder(ty) {
                for t in resolved {
                    if let TyKind::IfaceObj { iface_id, .. } = *types.table().kind(t) {
                        types.record_impl(ty, iface_id);
                    }
                }
            }
        } else {
            // the generic decl's pairs substitute per instantiation. Most
            // mint AFTER this validation (a body spelling, `mk_data_inst`'s
            // own eager record); these substitute at their mint. The
            // instantiations that minted BEFORE it — a pass-1b field
            // spelling resolves while sibling decls' impl lists are still
            // unrecorded — substitute HERE, so the declared table is
            // complete by the time `build_vtables` walks it. The walk is
            // sorted on the type id (the packed `(scope, local)` bits —
            // the same order the flat row id gave): the substitution (and the
            // interface interning it mints) stays deterministic;
            // `record_type_impl` excludes the template row itself.
            let impls = resolved.clone();
            let decl = self.pkg_filed_key(&entry.key);
            let mut minted: Vec<(TypeId, Vec<TypeId>)> = types.insts_of(&decl);
            #[allow(clippy::unnecessary_sort_by)]
            // the plan's grep gate forbids the key-sorting method spelling here
            minted.sort_by(|a, b| a.0.cmp(&b.0));
            for (ty, args) in minted {
                if types.mentions_placeholder(ty) {
                    continue;
                }
                let env = types.impl_env(decl.clone(), &generics, &args);
                for id in types.subst_impl_rows(build, self, names, emit, &impls, &env) {
                    types.record_impl(ty, id);
                }
            }
        }
    }

    /// Is the impl entry the bare `Self` spelling (a type, never an
    /// interface)? `m` is the file the entry was written in.
    fn impl_node_is_self(&self, m: ModuleId, node: TyRef) -> bool {
        match node {
            TyRef::Self_(_) => true,
            TyRef::Path(h) => {
                let segs = &h.get(self.ast(m)).segs;
                segs.len() == 1 && segs[0].generics.is_empty() && segs[0].name.ident == sym::SELF_TY
            }
            _ => false,
        }
    }

    /// Is this resolved impl row exportable — the interface fully
    /// `export` and every member it requires fully `public`?
    fn impl_row_crosses(
        &self,
        build: &Build,
        types: &Types,
        row: TypeId,
        owner: &crate::keyed::NodeKey,
    ) -> bool {
        let TyKind::IfaceObj { iface_id, .. } = *types.table().kind(row) else {
            return false;
        };
        if !self.iface_is_pub(build, types, iface_id) {
            return false;
        }
        let desc = types.iface(iface_id).clone();
        desc.methods.iter().all(|m| {
            let any = rut_ast::AnyHandle {
                kind: owner.node.kind,
                idx: owner.node.idx,
            };
            let Some(h) = any.downcast::<rut_ast::StructNode>() else {
                return false;
            };
            h.get(self.ast(owner.module))
                .methods
                .iter()
                .filter_map(|r| match *r {
                    MethodRef::Method(mh) => Some(mh.get(self.ast(owner.module))),
                    _ => None,
                })
                .find(|md| md.name.ident == m.name.id)
                .is_some_and(|md| md.vis() == Some(Vis::Pub))
        })
    }

    /// The interface's declared visibility (foreign interfaces are
    /// assumed public — their export row only exports the crossable
    /// ones).
    fn iface_is_pub(&self, build: &Build, types: &Types, iface_id: u32) -> bool {
        let hid = types.iface_base(iface_id);
        if let Some(entry) = build.find_iface(self, hid) {
            return entry.vis == Vis::Pub;
        }
        true
    }

    /// Prove one listed interface against the type's body: every member
    /// present and public, receiver/async matching, and the signature
    /// matching under the head's parameters with `Self` the applied head.
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    fn check_impl_members(
        &mut self,
        m: ModuleId,
        names: &mut Interner,
        emit: &mut dyn TypeAsker,
        build: &mut Build,
        entry: &crate::keyed::DeclEntry,
        iface_id: u32,
        param_env: &[(rut_ir::Name, TypeId)],
        self_ty: TypeId,
        types: &mut Types,
    ) -> Result<(), String> {
        let type_text = entry.name.text.to_string();
        let iface_text = types.iface_display(build, iface_id);
        let desc = types.iface(iface_id).clone();
        for tm in &desc.methods {
            let mtext = tm.name.text.to_string();
            let mh = {
                let any = rut_ast::AnyHandle {
                    kind: entry.key.node.kind,
                    idx: entry.key.node.idx,
                };
                let Some(h) = any.downcast::<rut_ast::StructNode>() else {
                    return Err(format!(
                        "`{type_text}` implements `{iface_text}` but has no member `{mtext}` — declare it in the body, or remove the head's `implement {iface_text}`"
                    ));
                };
                let found = h
                    .get(self.ast(entry.key.module))
                    .methods
                    .iter()
                    .filter_map(|r| match *r {
                        MethodRef::Method(m) => Some(m),
                        _ => None,
                    })
                    .find(|mh| mh.get(self.ast(entry.key.module)).name.ident == tm.name.id);
                let Some(mh) = found else {
                    return Err(format!(
                        "`{type_text}` implements `{iface_text}` but has no member `{mtext}` — declare it in the body, or remove the head's `implement {iface_text}`"
                    ));
                };
                mh
            };
            let md = mh.get(self.ast(entry.key.module));
            if md.vis().is_none() {
                return Err(format!(
                    "`{type_text}` implements `{iface_text}` but member `{mtext}` is not `public` — mark it `public`"
                ));
            }
            if md.is_async() != tm.is_async {
                return Err(format!(
                    "`{type_text}` implements `{iface_text}` but member `{mtext}`'s asyncness differs from the interface's"
                ));
            }
            // the full signature, receiver included (the one-signature
            // law): the impl's receiver IS `self` — the applied head
            let mut got_ptys = Vec::new();
            for (i, p) in md.params.iter().enumerate() {
                match *p {
                    ParamRef::SelfParam(_) => {
                        if i != 0 {
                            // the declaration already diagnosed the position
                        }
                        got_ptys.push(self_ty);
                    }
                    ParamRef::Param(ph) => {
                        if let Some(t) = ph.get(self.ast(m)).ty {
                            got_ptys.push(types.resolve(
                                build,
                                self,
                                names,
                                emit,
                                m,
                                t,
                                param_env,
                                Some(self_ty),
                            ));
                        } else {
                            got_ptys.push(TY_I32);
                        }
                    }
                    ParamRef::Error(_) => got_ptys.push(TY_I32),
                }
            }
            let got_ret = md
                .ret
                .map(|r| types.resolve(build, self, names, emit, m, r, param_env, Some(self_ty)))
                .unwrap_or(TY_NIL);
            // the quiet-audit law: a poison side carries no signature to
            // compare — its real diagnostic is already recorded
            if !types.is_err(self_ty)
                && !got_ptys.iter().copied().any(|t| types.is_err(t))
                && !types.is_err(got_ret)
            {
                if got_ptys.len() != tm.params.len() {
                    return Err(self.impl_sig_mismatch(&type_text, &iface_text, &mtext));
                }
                for (want, got) in tm.params.iter().zip(got_ptys.iter()) {
                    if types.is_err(*want) {
                        continue;
                    }
                    if !types.sig_leaf_matches(*want, *got, iface_id, self_ty) {
                        return Err(self.impl_sig_mismatch(&type_text, &iface_text, &mtext));
                    }
                }
                if !types.is_err(tm.ret)
                    && !types.sig_leaf_matches(tm.ret, got_ret, iface_id, self_ty)
                {
                    return Err(self.impl_sig_mismatch(&type_text, &iface_text, &mtext));
                }
            }
        }
        Ok(())
    }

    fn impl_sig_mismatch(&self, ty: &str, iface: &str, member: &str) -> String {
        format!(
            "`{ty}` implements `{iface}` but member `{member}`'s signature differs from the interface's"
        )
    }

    /// The bracket markers' CHECKER half: the parser accepts any
    /// `[word]`, this validates the DESIGNATED SURFACE's closed set
    /// and its law.
    ///
    /// - the set: `[disposal]` — the one designated surface (v31
    ///   retired `[iterable]` and `[constructor]`), nothing else
    ///   marks;
    /// - at most one per struct (a second `[disposal]` member has no
    ///   slot to fill);
    /// - body-members-only (a type carries its own members, nowhere
    ///   else);
    /// - the signature: `[disposal] fn <free>(mut self,
    ///   cx: DisposalContext)` — the name is FREE, the bracket
    ///   designates; the engine calls it at refcount zero, so the
    ///   target must be a CONCRETE struct (the row keys the
    ///   cell's type id; a generic type has no single concrete cell
    ///   type).
    #[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
    fn validate_markers(
        &mut self,
        m: ModuleId,
        names: &mut Interner,
        emit: &mut dyn TypeAsker,
        build: &mut Build,
        entry: &crate::keyed::DeclEntry,
        _struct_node: &rut_ast::StructNode,
        generics: &[rut_ir::Name],
        mths: &[(rut_ir::Name, InFile<Handle<MethodDeclNode>>)],
        param_env: &[(rut_ir::Name, TypeId)],
        sp: ModuleFileSpan,
        types: &mut Types,
    ) {
        let ty = types.decl_ty(entry);
        let disposal = sym::DISPOSAL_MARKER;
        for (i, (n, mnode)) in mths.iter().enumerate() {
            let md = mnode.get(self.files());
            let Some(word) = md.marker() else { continue };
            let word_id = word.ident;
            // the marker's own spelling: the method's file's text —
            // the filed node carries it
            let word_text = self
                .files()
                .text(InFile::new(mnode.file, word.span))
                .to_string();
            if word_id != disposal {
                build.err(
                    mnode.span(self.files()),
                    format!(
                        "`[{word_text}]` is not a designated surface — the only marker is `[disposal]`"
                    ),
                );
                continue;
            }
            if md.is_async() {
                build.err(
                    mnode.span(self.files()),
                    format!(
                        "`[{word_text}]` marks a synchronous contract — `async` is not allowed here"
                    ),
                );
            }
            // at most one per type — only an EARLIER member makes this
            // one a duplicate (the later member is the one the
            // diagnostic names)
            let already = mths[..i].iter().any(|(pn, mh)| {
                let other = mh.get(self.files());
                pn.id != n.id && other.marker().map(|w| w.ident) == Some(word_id)
            });
            if already {
                build.err(
                    mnode.span(self.files()),
                    format!(
                        "`{}` already carries a `[{}]` member — at most one per contract per struct (the engine's slot is singular)",
                        entry.name.text,
                        word_text
                    ),
                );
            }
            match word_id {
                w if w == disposal => {
                    if !generics.is_empty() {
                        build.err(
                            sp,
                            format!(
                                "`{}` cannot carry `[disposal]` — a generic type has no single concrete cell type; declare it on a concrete struct's own body (the engine's row keys the cell's type id)",
                                entry.name.text
                            ),
                        );
                        continue;
                    }
                    if !matches!(types.table().kind(ty), TyKind::Struct { .. }) {
                        build.err(
                            sp,
                            format!(
                                "`{}` cannot carry `[disposal]` — only a struct can (the engine calls the member on the record's cell at refcount zero)",
                                entry.name.text
                            ),
                        );
                        continue;
                    }
                    // signature: `(self, cx: DisposalContext)` -> nil
                    let mut params = md.params.iter();
                    let takes_self = params.next().is_some_and(|p| self.is_self_param(*p));
                    if !takes_self {
                        build.err(
                            mnode.span(self.files()),
                            "a `[disposal]` member takes `self` first — the engine calls it on the pinned cell",
                        );
                    }
                    let cx_ok = match params.next().and_then(|p| self.param_ty(m, *p)) {
                        Some(t) => {
                            let ty = types.resolve(build, self, names, emit, m, t, param_env, None);
                            types.table().type_at(ty).name.id == sym::DISPOSAL_CONTEXT
                        }
                        None => false,
                    };
                    if !cx_ok {
                        build.err(
                            mnode.span(self.files()),
                            "a `[disposal]` member's second parameter is `cx: DisposalContext` — the engine mints it per call",
                        );
                    }
                    if params.next().is_some() {
                        build.err(
                            mnode.span(self.files()),
                            "a `[disposal]` member takes exactly `(self, cx: DisposalContext)`",
                        );
                    }
                    if md
                        .ret
                        .map(|r| types.resolve(build, self, names, emit, m, r, param_env, None))
                        .unwrap_or(TY_NIL)
                        != TY_NIL
                    {
                        build.err(
                            mnode.span(self.files()),
                            "a `[disposal]` member returns nil — the engine ignores any answer",
                        );
                    }
                    // (the engine calls the member with NO call site;
                    // the eager queue happens in validate_data_members)
                }
                _ => {}
            }
        }
    }
}
