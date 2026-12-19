//! The pass-2 member walk (`members`): a type's own body declares its
//! methods, so marker validation and the disposal registration read
//! the DataDecl directly.

use super::*;

impl<'a> Ctx<'a> {
    /// Pass 2 — a struct decl's body members: the marker
    /// validation (the closed set and the disposal contract's
    /// signature), the duplicate-method check, and the eager
    /// `[disposal]` queue.
    pub(crate) fn validate_data_members(&mut self, name: IdentId, d: &DataDecl) {
        let mut mths: Vec<(rut_ir::Name, Handle<MethodDeclNode>)> = Vec::new();
        for (n, mh) in &d.methods {
            mths.push((n.clone(), *mh));
        }
        // THE MEMBER LAW — an intrinsic struct's layout and implementation
        // belong to the engine: its head carries no user contract (no
        // `impl` list, no bracket markers); the members are bodiless
        // signatures only (the parser refuses bodies and fields).
        if d.linkage == Linkage::Intrinsic {
            if !d.impl_nodes.is_empty() {
                self.err(
                    d.node.module_file_span(self.ast),
                    "an intrinsic struct carries no user contract",
                );
            }
            for (_, mh) in &mths {
                if mh.get(self.ast).marker().is_some() {
                    self.err(
                        mh.module_file_span(self.ast),
                        "an intrinsic struct carries no user contract",
                    );
                }
            }
        }
        let param_env: Vec<(rut_ir::Name, TypeId)> = d
            .generics
            .iter()
            .cloned()
            .map(|p| (p.clone(), self.param_placeholder(p)))
            .collect();
        let sp = mths
            .first()
            .map(|(_, m)| m.module_file_span(self.ast))
            .unwrap_or(self.files.module_file_span(ModuleFileId::ROOT));
        self.validate_markers(d, &mths, &param_env, sp);
        // duplicate method names within the one body
        for (i, (n, mnode)) in mths.iter().enumerate() {
            if mths[..i].iter().any(|(pn, _)| pn == n) {
                self.err(
                    mnode.module_file_span(self.ast),
                    format!("duplicate method `{}` on `{}`", n.text, d.name.text),
                );
            }
        }
        // the head's declared contracts: resolve each named interface and
        // prove the whole body against it ONCE, here (the declared-
        // conformance law — use sites never re-run the member-set search)
        self.validate_impls(name, d, &param_env);
        // the engine calls a `[disposal]` member with NO call site: its
        // body queues eagerly, so the per-type disposal row finds a
        // compiled fn
        let disposal = sym::DISPOSAL_MARKER;
        let marked: Vec<rut_ir::Name> = mths
            .iter()
            .filter(|(_, m)| m.get(self.ast).marker().map(|w| w.ident) == Some(disposal))
            .map(|(n, _)| n.clone())
            .collect();
        for n in marked {
            self.ensure_inst(Inst {
                key: FnKey::Method {
                    data: d.name.clone(),
                    name: n.clone(),
                },
                subst: vec![],
                iface_origins: vec![],
            });
        }
    }

    /// Resolve the head's `impl` list and prove each contract against the
    /// type's own body. The list is a naming position: each entry resolves
    /// at the type's module under the ordinary use/visibility gate.
    fn validate_impls(
        &mut self,
        name: IdentId,
        d: &DataDecl,
        param_env: &[(rut_ir::Name, TypeId)],
    ) {
        if d.impl_nodes.is_empty() {
            return;
        }
        let sp = d.node.module_file_span(self.ast);
        let self_ty = if d.generics.is_empty() {
            d.ty
        } else {
            let args: Vec<TypeId> = d
                .generics
                .iter()
                .map(|g| {
                    param_env
                        .iter()
                        .find(|(p, _)| p.id == g.id)
                        .map(|(_, t)| *t)
                        .unwrap_or(TY_ERR)
                })
                .collect();
            self.mk_data_inst(name, args, sp)
        };
        let mut resolved: Vec<TypeId> = Vec::new();
        for &node in &d.impl_nodes {
            let nsp = node.module_file_span(self.ast);
            if self.impl_node_is_self(node) {
                self.err(
                    nsp,
                    "`Self` is not an interface — spell the head's type name",
                );
                continue;
            }
            let t = self.resolve_type(node, param_env);
            if self.ty_is_err(t) {
                continue;
            }
            let TyKind::IfaceObj { iface_id, .. } = *self.types.kind(t) else {
                self.err(
                    nsp,
                    format!(
                        "`{}`'s `impl` list names `{}`, which is not an interface",
                        d.name.text,
                        self.type_name(t),
                    ),
                );
                continue;
            };
            if resolved.contains(&t) {
                self.err(
                    nsp,
                    format!(
                        "`{}` names `{}` twice in its `impl` list",
                        d.name.text,
                        self.iface_display(iface_id),
                    ),
                );
                continue;
            }
            if let Err(msg) = self.check_impl_members(d, iface_id, param_env, self_ty) {
                self.err(nsp, msg);
            }
            resolved.push(t);
        }
        let cross: Vec<TypeId> = resolved
            .iter()
            .copied()
            .filter(|t| self.impl_row_crosses(*t, d))
            .collect();
        if let Some((_, row)) = self.datas.iter_mut().find(|(n, _)| *n == name) {
            row.impls = resolved.clone();
            row.impls_cross = cross;
        }
        if d.generics.is_empty() {
            for t in resolved {
                if let TyKind::IfaceObj { iface_id, .. } = *self.types.kind(t) {
                    self.record_type_impl(d.ty, iface_id);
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
            let generics = d.generics.clone();
            let mut minted: Vec<(TypeId, Vec<TypeId>)> = self
                .type_inst
                .iter()
                .filter(|((n, _), _)| *n == name)
                .map(|((_, args), &ty)| (ty, args.clone()))
                .collect();
            #[allow(clippy::unnecessary_sort_by)]
            // the plan's grep gate forbids the key-sorting method spelling here
            minted.sort_by(|a, b| a.0.cmp(&b.0));
            for (ty, args) in minted {
                let env = self.impl_env(&generics, &args);
                for id in self.subst_impl_rows(&impls, &env) {
                    self.record_type_impl(ty, id);
                }
            }
        }
    }

    /// Is the impl entry the bare `Self` spelling (a type, never an
    /// interface)?
    fn impl_node_is_self(&self, node: TyRef) -> bool {
        match node {
            TyRef::Self_(_) => true,
            TyRef::Path(h) => {
                let segs = &h.get(self.ast).segs;
                segs.len() == 1 && segs[0].generics.is_empty() && segs[0].name.ident == sym::SELF_TY
            }
            _ => false,
        }
    }

    /// Is this resolved impl row exportable — the interface fully `pub`
    /// and every member it requires fully `pub`?
    fn impl_row_crosses(&self, row: TypeId, d: &DataDecl) -> bool {
        let TyKind::IfaceObj { iface_id, .. } = *self.types.kind(row) else {
            return false;
        };
        if !self.iface_is_pub(iface_id) {
            return false;
        }
        let desc = self.iface_by_id(iface_id).clone();
        desc.methods.iter().all(|m| {
            d.methods
                .iter()
                .find(|(n, _)| n.id == m.name.id)
                .is_some_and(|(_, mh)| mh.get(self.ast).vis() == Some(Vis::Pub))
        })
    }

    /// The interface's declared visibility (extern interfaces are
    /// assumed public — their export row only exports the crossable
    /// ones).
    fn iface_is_pub(&self, iface_id: u32) -> bool {
        let hid = self.iface_base(iface_id);
        if let Some((_, info)) = self.iface_decls.iter().find(|(n, _)| *n == hid) {
            return info.vis == Vis::Pub;
        }
        true
    }

    /// Prove one listed interface against the type's body: every member
    /// present and public, receiver/async matching, and the signature
    /// matching under the head's parameters with `Self` the applied head.
    fn check_impl_members(
        &mut self,
        d: &DataDecl,
        iface_id: u32,
        param_env: &[(rut_ir::Name, TypeId)],
        self_ty: TypeId,
    ) -> Result<(), String> {
        let type_text = d.name.text.to_string();
        let iface_text = self.iface_display(iface_id);
        let desc = self.iface_by_id(iface_id).clone();
        for tm in &desc.methods {
            let mtext = tm.name.text.to_string();
            let Some((_, mh)) = d.methods.iter().find(|(n, _)| n.id == tm.name.id) else {
                return Err(format!(
                    "`{type_text}` implements `{iface_text}` but has no member `{mtext}`"
                ));
            };
            let md = mh.get(self.ast);
            if md.vis().is_none() {
                return Err(format!(
                    "`{type_text}` implements `{iface_text}` but member `{mtext}` is not public"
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
                        if let Some(t) = ph.get(self.ast).ty {
                            got_ptys.push(self.resolve_sig_ty(t, param_env, Some(self_ty)));
                        } else {
                            got_ptys.push(TY_I32);
                        }
                    }
                    ParamRef::Error(_) => got_ptys.push(TY_I32),
                }
            }
            let got_ret = md
                .ret
                .map(|r| self.resolve_sig_ty(r, param_env, Some(self_ty)))
                .unwrap_or(TY_NIL);
            // the quiet-audit law: a poison side carries no signature to
            // compare — its real diagnostic is already recorded
            if !self.ty_is_err(self_ty)
                && !got_ptys.iter().copied().any(|t| self.ty_is_err(t))
                && !self.ty_is_err(got_ret)
            {
                if got_ptys.len() != tm.params.len() {
                    return Err(self.impl_sig_mismatch(&type_text, &iface_text, &mtext));
                }
                for (want, got) in tm.params.iter().zip(got_ptys.iter()) {
                    if self.ty_is_err(*want) {
                        continue;
                    }
                    if !self.sig_leaf_matches(*want, *got, iface_id, self_ty) {
                        return Err(self.impl_sig_mismatch(&type_text, &iface_text, &mtext));
                    }
                }
                if !self.ty_is_err(tm.ret)
                    && !self.sig_leaf_matches(tm.ret, got_ret, iface_id, self_ty)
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
    fn validate_markers(
        &mut self,
        d: &DataDecl,
        mths: &[(rut_ir::Name, Handle<MethodDeclNode>)],
        param_env: &[(rut_ir::Name, TypeId)],
        sp: ModuleFileSpan,
    ) {
        let disposal = sym::DISPOSAL_MARKER;
        for (i, (n, mnode)) in mths.iter().enumerate() {
            let md = mnode.get(self.ast);
            let Some(word) = md.marker() else { continue };
            let word_id = word.ident;
            let word_text = self.spelling(word).to_string();
            if word_id != disposal {
                self.err(
                    mnode.module_file_span(self.ast),
                    format!(
                        "`[{word_text}]` is not a designated surface — the only marker is `[disposal]`"
                    ),
                );
                continue;
            }
            if md.is_async() {
                self.err(
                    mnode.module_file_span(self.ast),
                    format!(
                        "`[{word_text}]` marks a synchronous contract — `async` is not allowed here"
                    ),
                );
            }
            // at most one per type — only an EARLIER member makes this
            // one a duplicate (the later member is the one the
            // diagnostic names)
            let already = mths[..i].iter().any(|(pn, mh)| {
                let other = mh.get(self.ast);
                pn.id != n.id && other.marker().map(|w| w.ident) == Some(word_id)
            });
            if already {
                self.err(
                    mnode.module_file_span(self.ast),
                    format!(
                        "`{}` already carries a `[{}]` member — at most one per contract per struct (the engine's slot is singular)",
                        d.name.text,
                        word_text
                    ),
                );
            }
            match word_id {
                w if w == disposal => {
                    if !d.generics.is_empty() {
                        self.err(
                            sp,
                            format!(
                                "`{}` cannot carry `[disposal]` — a generic type has no single concrete cell type; declare it on a concrete struct's own body (the engine's row keys the cell's type id)",
                                d.name.text
                            ),
                        );
                        continue;
                    }
                    if !matches!(self.types.kind(d.ty), TyKind::Struct { .. }) {
                        self.err(
                            sp,
                            format!(
                                "`{}` cannot carry `[disposal]` — only a struct can (the engine calls the member on the record's cell at refcount zero)",
                                d.name.text
                            ),
                        );
                        continue;
                    }
                    // signature: `(self, cx: DisposalContext)` -> nil
                    let mut params = md.params.iter();
                    let takes_self = params.next().is_some_and(|p| self.is_self_param(*p));
                    if !takes_self {
                        self.err(
                            mnode.module_file_span(self.ast),
                            "a `[disposal]` member takes `self` first — the engine calls it on the pinned cell",
                        );
                    }
                    let cx_ok = match params.next().and_then(|p| self.param_ty(*p)) {
                        Some(t) => {
                            let ty = self.resolve_sig_ty(t, param_env, None);
                            self.types.type_at(ty).name.id == sym::DISPOSAL_CONTEXT
                        }
                        None => false,
                    };
                    if !cx_ok {
                        self.err(
                            mnode.module_file_span(self.ast),
                            "a `[disposal]` member's second parameter is `cx: DisposalContext` — the engine mints it per call",
                        );
                    }
                    if params.next().is_some() {
                        self.err(
                            mnode.module_file_span(self.ast),
                            "a `[disposal]` member takes exactly `(self, cx: DisposalContext)`",
                        );
                    }
                    if md
                        .ret
                        .map(|r| self.resolve_sig_ty(r, param_env, None))
                        .unwrap_or(TY_NIL)
                        != TY_NIL
                    {
                        self.err(
                            mnode.module_file_span(self.ast),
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
