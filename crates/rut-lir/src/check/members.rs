//! The pass-2 member walk (`members`): a type's own body declares its
//! methods, so marker validation and the constructor / disposal
//! registration read the DataDecl directly.

use super::*;

impl<'a> Ctx<'a> {
    /// Pass 2 — a struct/class decl's body members: the marker
    /// validation (the closed set and each contract's signature), the
    /// duplicate-method check, the `[constructor]` designation, and the
    /// eager `[disposal]` queue.
    pub(crate) fn validate_data_members(&mut self, name: IdentId, d: &DataDecl) {
        let mut mths: Vec<(IdentId, Handle<MethodDeclNode>)> = Vec::new();
        for &(n, mh) in &d.methods {
            mths.push((n, mh));
        }
        let param_env: Vec<(IdentId, TypeId)> = d
            .generics
            .iter()
            .map(|&p| (p, self.param_placeholder(p)))
            .collect();
        let sp = mths
            .first()
            .map(|(_, m)| m.span(self.ast))
            .unwrap_or(self.ast.root().span(self.ast));
        self.validate_markers(name, d, &mths, &param_env, sp);
        // duplicate method names within the one body
        for (i, (n, mnode)) in mths.iter().enumerate() {
            if mths[..i].iter().any(|(pn, _)| pn == n) {
                self.err(
                    mnode.span(self.ast),
                    format!(
                        "duplicate method `{}` on `{}`",
                        self.name(*n),
                        self.name(name)
                    ),
                );
            }
        }
        // the head's declared contracts: resolve each named interface and
        // prove the whole body against it ONCE, here (the declared-
        // conformance law — use sites never re-run the member-set search)
        self.validate_impls(name, d, &param_env);
        // the engine calls a `[disposal]` member with NO call site: its
        // body queues eagerly, so the per-type disposal row finds a
        // compiled fn (an `[iterable]` member binds at its for-of sites
        // like any method)
        let disposal = sym::DISPOSAL_MARKER;
        let marked: Vec<IdentId> = mths
            .iter()
            .filter(|(_, m)| m.get(self.ast).marker() == Some(disposal))
            .map(|(n, _)| *n)
            .collect();
        // the `[constructor]` designation registers here — the 1-seg
        // call's fallback reads it (`Point(..)` lowers exactly like
        // `Point.<member>(..)`); a call-site consumer, so no eager
        // queue and no engine row
        let constructor = sym::CONSTRUCTOR_MARKER;
        if let Some((cn, _)) = mths
            .iter()
            .find(|(_, m)| m.get(self.ast).marker() == Some(constructor))
        {
            self.class_ctors.insert(name, *cn);
        }
        for n in marked {
            self.ensure_inst(Inst {
                key: FnKey::Method {
                    data: name,
                    name: n,
                },
                subst: vec![],
                iface_origins: vec![],
            });
        }
    }

    /// Resolve the head's `impl` list and prove each contract against the
    /// type's own body. The list is a naming position: each entry resolves
    /// at the type's module under the ordinary use/visibility gate.
    fn validate_impls(&mut self, name: IdentId, d: &DataDecl, param_env: &[(IdentId, TypeId)]) {
        if d.impl_nodes.is_empty() {
            return;
        }
        let sp = d.node.span(self.ast);
        let self_ty = if d.generics.is_empty() {
            d.ty
        } else {
            let args: Vec<TypeId> = d
                .generics
                .iter()
                .map(|g| {
                    param_env
                        .iter()
                        .find(|(p, _)| p == g)
                        .map(|(_, t)| *t)
                        .unwrap_or(TY_ERR)
                })
                .collect();
            self.mk_data_inst(name, args, sp)
        };
        let mut resolved: Vec<TypeId> = Vec::new();
        for &node in &d.impl_nodes {
            let nsp = node.span(self.ast);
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
            let TyKind::IfaceObj { iface_id } = *self.types.kind(t) else {
                self.err(
                    nsp,
                    format!(
                        "`{}`'s `impl` list names `{}`, which is not an interface",
                        self.name(name),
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
                        self.name(name),
                        self.iface_base_name(iface_id),
                    ),
                );
                continue;
            }
            if let Err(msg) = self.check_impl_members(name, d, iface_id, param_env, self_ty) {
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
                if let TyKind::IfaceObj { iface_id } = *self.types.kind(t) {
                    if !self
                        .type_impls
                        .iter()
                        .any(|&(ty, id)| ty == d.ty && id == iface_id)
                    {
                        self.type_impls.push((d.ty, iface_id));
                    }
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
        let TyKind::IfaceObj { iface_id } = *self.types.kind(row) else {
            return false;
        };
        if !self.iface_is_pub(iface_id) {
            return false;
        }
        let desc = self.iface_by_id(iface_id).clone();
        desc.methods.iter().all(|m| {
            d.methods
                .iter()
                .find(|(n, _)| *n == m.name)
                .is_some_and(|(_, mh)| mh.get(self.ast).vis() == Some(Vis::Pub))
        })
    }

    /// The interface's declared visibility (extern interfaces are
    /// assumed public — their surface row only exports the crossable
    /// ones).
    fn iface_is_pub(&self, iface_id: u32) -> bool {
        let desc = self.iface_by_id(iface_id);
        let text = self.interner.name(desc.name);
        let base = text.split('<').next().unwrap_or(text);
        if let Some(hid) = self.interner.lookup(base) {
            if let Some((_, info)) = self.iface_decls.iter().find(|(n, _)| *n == hid) {
                return info.vis == Vis::Pub;
            }
        }
        true
    }

    /// Prove one listed interface against the type's body: every member
    /// present and public, receiver/async matching, and the signature
    /// matching under the head's parameters with `Self` the applied head.
    fn check_impl_members(
        &mut self,
        tname: IdentId,
        d: &DataDecl,
        iface_id: u32,
        param_env: &[(IdentId, TypeId)],
        self_ty: TypeId,
    ) -> Result<(), String> {
        let type_text = self.name(tname).to_string();
        let iface_text = self.iface_base_name(iface_id);
        let desc = self.iface_by_id(iface_id).clone();
        for tm in &desc.methods {
            let mtext = self.name(tm.name).to_string();
            let Some((_, mh)) = d.methods.iter().find(|(n, _)| *n == tm.name) else {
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
            let has_self = matches!(md.params.first(), Some(ParamRef::SelfParam(_)));
            if has_self != tm.has_self {
                return Err(format!(
                    "`{type_text}` implements `{iface_text}` but member `{mtext}`'s receiver differs from the interface's"
                ));
            }
            if md.is_async() != tm.is_async {
                return Err(format!(
                    "`{type_text}` implements `{iface_text}` but member `{mtext}`'s asyncness differs from the interface's"
                ));
            }
            let mut got_ptys = Vec::new();
            for (i, p) in md.params.iter().enumerate() {
                match *p {
                    ParamRef::SelfParam(_) => {
                        if i != 0 {
                            // the declaration already diagnosed the position
                        }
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
    /// `[word]`, this validates the DESIGNATED SURFACES' closed set and
    /// each surface's law.
    ///
    /// - the set: `[disposal]`, `[iterable]`, `[constructor]` — the
    ///   three designated surfaces, nothing else marks;
    /// - at most one per surface per class (a second `[disposal]`
    ///   member has no slot to fill; a second `[constructor]` leaves
    ///   `Type(..)` ambiguous — the duplicate names both members);
    /// - body-members-only (a type carries its own members, nowhere
    ///   else);
    /// - the signature per surface: `[disposal] fn <free>(mut self,
    ///   cx: DisposalContext)` — the name is FREE, the bracket
    ///   designates; the engine calls it at refcount zero, so the
    ///   target must be a CONCRETE struct/class (the row keys the
    ///   cell's type id; a generic type has no single concrete cell
    ///   type); `[iterable] fn <free>(self, emit: fn(E) -> bool)` — the
    ///   element type falls out of the marked member's own signature;
    ///   `[constructor] fn <free>(..) -> Self | ?Self` — class targets
    ///   only, no receiver: the call form `Type(..)` lowers exactly
    ///   like `Type.<member>(..)` (a call-site consumer, not an engine
    ///   row), so the visibility seal rides the member's `pub` and a
    ///   `?Self` return makes the call a try-construction. A newtype
    ///   never carries it — the newtype's `Name(v)` surface already IS
    ///   the construction.
    fn validate_markers(
        &mut self,
        tname: IdentId,
        d: &DataDecl,
        mths: &[(IdentId, Handle<MethodDeclNode>)],
        param_env: &[(IdentId, TypeId)],
        sp: rut_lexer::span::Span,
    ) {
        let disposal = sym::DISPOSAL_MARKER;
        let iterable = sym::ITERABLE_MARKER;
        let constructor = sym::CONSTRUCTOR_MARKER;
        for (i, (n, mnode)) in mths.iter().enumerate() {
            let md = mnode.get(self.ast);
            let Some(word) = md.marker() else { continue };
            if word != disposal && word != iterable && word != constructor {
                self.err(
                    mnode.span(self.ast),
                    format!(
                        "`[{}]` is not a designated surface — the closed marker set is `[disposal]`, `[iterable]`, and `[constructor]`",
                        self.name(word)
                    ),
                );
                continue;
            }
            if md.is_async() {
                self.err(
                    mnode.span(self.ast),
                    format!(
                        "`[{}]` marks a synchronous contract — `async` is not allowed here",
                        self.name(word)
                    ),
                );
            }
            // at most one per surface per type — only an EARLIER member
            // makes this one a duplicate (the later member is the one
            // the diagnostic names)
            let already = mths[..i].iter().any(|(pn, mh)| {
                let other = mh.get(self.ast);
                *pn != *n && other.marker() == Some(word)
            });
            if already {
                if word == constructor {
                    // the duplicate names BOTH member spellings — the
                    // call form `Type(..)` has to pick one
                    let other = mths[..i].iter().find(|(pn, mh)| {
                        let o = mh.get(self.ast);
                        *pn != *n && o.marker() == Some(word)
                    });
                    match other {
                        Some((on, _)) => self.err(
                            mnode.span(self.ast),
                            format!(
                                "`{}` already carries a `[constructor]` member — `{}` and `{}` both designate the construction surface; at most one per class (`{}(..)` must lower to one member)",
                                self.name(tname),
                                self.name(*on),
                                self.name(*n),
                                self.name(tname)
                            ),
                        ),
                        None => self.err(
                            mnode.span(self.ast),
                            format!(
                                "`{}` already carries a `[constructor]` member — at most one per class (`{}(..)` must lower to one member)",
                                self.name(tname),
                                self.name(tname)
                            ),
                        ),
                    }
                } else {
                    self.err(
                        mnode.span(self.ast),
                        format!(
                            "`{}` already carries a `[{}]` member — at most one per contract per class (the engine's slot is singular)",
                            self.name(tname),
                            self.name(word)
                        ),
                    );
                }
            }
            match word {
                w if w == disposal => {
                    if !d.generics.is_empty() {
                        self.err(
                            sp,
                            format!(
                                "`{}` cannot carry `[disposal]` — a generic type has no single concrete cell type; declare it on a concrete struct or class's own body (the engine's row keys the cell's type id)",
                                self.name(tname)
                            ),
                        );
                        continue;
                    }
                    if !matches!(self.types.kind(d.ty), TyKind::Data { .. }) {
                        self.err(
                            sp,
                            format!(
                                "`{}` cannot carry `[disposal]` — only a struct or class can (the engine calls the member on the record's cell at refcount zero)",
                                self.name(tname)
                            ),
                        );
                        continue;
                    }
                    // signature: `(self, cx: DisposalContext)` -> nil
                    let mut params = md.params.iter();
                    let has_self = params.next().is_some_and(|p| self.is_self_param(*p));
                    if !has_self {
                        self.err(
                            mnode.span(self.ast),
                            "a `[disposal]` member takes `self` first — the engine calls it on the pinned cell",
                        );
                    }
                    let cx_ok = match params.next().and_then(|p| self.param_ty(*p)) {
                        Some(t) => {
                            let ty = self.resolve_sig_ty(t, param_env, None);
                            self.types.type_at(ty).name == sym::DISPOSAL_CONTEXT
                        }
                        None => false,
                    };
                    if !cx_ok {
                        self.err(
                            mnode.span(self.ast),
                            "a `[disposal]` member's second parameter is `cx: DisposalContext` — the engine mints it per call",
                        );
                    }
                    if params.next().is_some() {
                        self.err(
                            mnode.span(self.ast),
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
                            mnode.span(self.ast),
                            "a `[disposal]` member returns nil — the engine ignores any answer",
                        );
                    }
                    // (the engine calls the member with NO call site;
                    // the eager queue happens in validate_data_members)
                }
                w if w == iterable => {
                    // signature: `(self, emit: fn(E) -> bool)` -> nil —
                    // the element type falls out of the emit parameter
                    let mut params = md.params.iter();
                    let has_self = params.next().is_some_and(|p| self.is_self_param(*p));
                    if !has_self {
                        self.err(
                            mnode.span(self.ast),
                            "an `[iterable]` member takes a receiver — `fn <name>(self, emit: fn(E) -> bool)`",
                        );
                    }
                    let emit_ok = match params.next().and_then(|p| self.param_ty(*p)) {
                        Some(t) => {
                            let et = self.resolve_sig_ty(t, param_env, None);
                            // a fn type names the element directly; a
                            // target parameter (`emit: fn(E) -> bool`)
                            // falls out at instantiation
                            matches!(self.types.kind(et), TyKind::Fn { .. })
                                || param_env.iter().any(|(_, ph)| *ph == et)
                        }
                        None => false,
                    };
                    if !emit_ok {
                        self.err(
                            mnode.span(self.ast),
                            "an `[iterable]` member's second parameter is the emit callback — `emit: fn(E) -> bool` (`false` stops the iteration; the element type falls out of the marked member's signature)",
                        );
                    }
                    if params.next().is_some() {
                        self.err(
                            mnode.span(self.ast),
                            "an `[iterable]` member takes exactly `(self, emit: fn(E) -> bool)`",
                        );
                    }
                    if md
                        .ret
                        .map(|r| self.resolve_sig_ty(r, param_env, None))
                        .unwrap_or(TY_NIL)
                        != TY_NIL
                    {
                        self.err(
                            mnode.span(self.ast),
                            "an `[iterable]` member returns nil — the drive consumes through `emit`",
                        );
                    }
                }
                w if w == constructor => {
                    // NEWTYPES NEVER CARRY THE MARKER (Law 2a): the
                    // newtype's call surface (`Name(v)`) already IS the
                    // construction — the compile_newtype_ctor mint — and
                    // nothing designates it.
                    if d.newtype {
                        self.err(
                            sp,
                            format!(
                                "`{}` cannot carry `[constructor]` — the newtype's call surface (`{0}(v)`) already IS the construction; there is nothing to designate",
                                self.name(tname)
                            ),
                        );
                        continue;
                    }
                    // CLASS targets only (Law 4): a struct constructs by
                    // literal, an enum's members are its own singletons
                    match d.kind {
                        crate::check::DataKind::Class => {}
                        crate::check::DataKind::Struct => {
                            self.err(
                                sp,
                                format!(
                                    "`{}` cannot carry `[constructor]` — structs construct by literal (`{0} {{ .. }}`); the marker designates a class's call form",
                                    self.name(tname)
                                ),
                            );
                            continue;
                        }
                    }
                    // signature: NO receiver (the class itself is the
                    // call's subject) and the return is `Self` or `?Self`
                    if md.params.first().is_some_and(|p| self.is_self_param(*p)) {
                        self.err(
                            mnode.span(self.ast),
                            "a `[constructor]` member takes no receiver — `fn <free>(..) -> Self` (the call `Type(..)` spells the class, not a value)",
                        );
                    }
                    // the return resolves against the target's own
                    // binders as placeholders — `Self` binds the target
                    // type, `?Self` its nullable (the try-construction)
                    let target_ty = d.ty;
                    let ret_ok = md
                        .ret
                        .map(|r| {
                            let t = self.resolve_sig_ty(r, param_env, Some(target_ty));
                            t == target_ty || t == self.mk_opt(target_ty)
                        })
                        .unwrap_or(false);
                    if !ret_ok {
                        self.err(
                            mnode.span(self.ast),
                            "a `[constructor]` member returns `Self` (or `?Self` — the try-construction: `Type(..)` then yields `?Type`)",
                        );
                    }
                    // (the call sites lower the member like any class
                    // method — `Type(..)` IS `Type.<member>(..)`; the
                    // designation registry rides validate_data_members
                    // above, no eager queue, no engine row)
                }
                _ => {}
            }
        }
    }
}
