//! Member projection (the member-value law): `MemberProj` — the value and call lanes' one mint — the projection walkers, and the struct-argument inference.

use super::*;
use crate::keyed::TypeKey;
use crate::module_tree::ModuleId;
use crate::pkg::body::call::ResolvedHead;

/// The member-value law's one projection: a resolved member's concrete
/// signature (receiver first) plus everything the mint needs. The value
/// lane and the call lane are the only consumers.
pub(crate) struct MemberProj {
    /// struct substitution ++ the member's own (already spelled) args
    pub(crate) subst: Vec<(rut_ir::Name, TypeId)>,
    /// [self_ty?, ...declared] — the callee body's own `params` rows
    pub(crate) ptys: Vec<TypeId>,
    pub(crate) ret: TypeId,
    /// the member body's program-wide key
    pub(crate) key: crate::keyed::BodyKey,
}

impl MemberProj {
    pub(crate) fn mint(&self) -> crate::keyed::BodyKey {
        self.key.clone()
    }
}

impl<'a, 'b> FnCompiler<'a, 'b> {
    #[allow(clippy::too_many_arguments)] // the law's one face: owner, subst, span
    pub(crate) fn project_member(
        &mut self,
        dname: IdentId,
        struct_subst: &[(rut_ir::Name, TypeId)],
        self_ty: TypeId,
        mnode: InFile<Handle<MethodDeclNode>>,
        method_generics: &[TyRef],
        sp: ModuleFileSpan,
        member_span: ModuleFileSpan,
        as_value: bool,
    ) -> TcResult<MemberProj> {
        let md = mnode.get(self.pkg_scope.files()).clone();
        let mname = md.name.ident;
        let dtext = self.type_label_text(dname);
        // the method's name spells against ITS file's text (the member
        // may live in another module than this call)
        let mtext = self
            .pkg_scope
            .files()
            .text(InFile::new(mnode.file, md.name.span))
            .to_string();
        // the member dial, exactly as on a call — asked from the
        // walk's module (the caller's side of the crossing predicate)
        if let Some(msg) = self.pkg_scope.member_vis_err(
            self.module(),
            &dtext,
            mnode.span(self.pkg_scope.files()),
            &mtext,
            md.vis(),
        ) {
            self.build.err(sp, msg);
            return Err(());
        }
        // an async member has no value (the free-function rule)
        if md.is_async() {
            self.build.err(
                sp,
                format!("`{dtext}::{mtext}` is async — async methods have no value in this build"),
            );
            return Err(());
        }
        // the member's own binders are spelled at the site
        let site_args = self.check_method_generics(&mtext, md.generics.len(), method_generics)?;
        if site_args.len() != md.generics.len() {
            let msg = if as_value {
                // the value grammar cannot spell member generics, so the
                // fix is the CALL form — the one spelling that parses.
                let binders = md
                    .generics
                    .iter()
                    .map(|g| self.pkg_scope.spelling(mnode.file, *g).to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "`{dtext}::{mtext}` is generic — a generic member has no value; call it with its type arguments (`{dtext}::{mtext}<{binders}>(..)`)",
                )
            } else {
                format!(
                    "`{dtext}::{mtext}` is generic — spell the type arguments (`{dtext}::{mtext}<..>`)"
                )
            };
            self.build.err(member_span, msg);
            return Err(());
        }
        let mut subst = struct_subst.to_vec();
        subst.extend(
            md.generics
                .iter()
                .map(|g| self.pkg_scope.ir_name(mnode.file, *g))
                .zip(site_args),
        );
        // the callee's module and instantiation own the signature —
        // the filed method node's own file, the window's module (BC5)
        let (ptys, ret) = self.in_module(mnode.file, |this| {
            let mbounds: Vec<(rut_ir::Name, InFile<TyRef>)> = md
                .bounds
                .iter()
                .map(|(g, t)| {
                    (
                        this.pkg_scope.ir_name(mnode.file, *g),
                        InFile::new(mnode.file, *t),
                    )
                })
                .collect();
            this.types.admit_bounds(
                this.pkg_scope,
                this.build,
                this.names,
                &mut AskCtx::new(this.inputs, this.pkg_scope, this.hosts),
                &mbounds,
                &subst,
                sp,
            );
            let mut ptys = Vec::with_capacity(md.params.len());
            for p in &md.params {
                ptys.push(if this.pkg_scope.is_self_param(*p) {
                    self_ty // `param_ty` is None for `self`
                } else {
                    this.pkg_scope
                        .param_ty(mnode.file, *p)
                        .map(|t| {
                            this.types.resolve(
                                this.build,
                                this.pkg_scope,
                                this.names,
                                &mut AskCtx::new(this.inputs, this.pkg_scope, this.hosts),
                                mnode.file,
                                t,
                                &subst,
                                Some(self_ty),
                            )
                        })
                        .unwrap_or(TY_I32)
                });
            }
            let ret = md
                .ret
                .map(|r| {
                    this.types.resolve(
                        this.build,
                        this.pkg_scope,
                        this.names,
                        &mut AskCtx::new(this.inputs, this.pkg_scope, this.hosts),
                        mnode.file,
                        r,
                        &subst,
                        Some(self_ty),
                    )
                })
                .unwrap_or(TY_NIL);
            (ptys, ret)
        });
        let type_args: Vec<TypeKey> = subst.iter().map(|(_, t)| self.types.key_of(*t)).collect();
        let key = crate::keyed::BodyKey::Node {
            node: self.pkg_scope.node_key(mnode.file, mnode.value.any()),
            type_args,
        };
        let _ = (dname, mname, mnode);
        Ok(MemberProj {
            subst,
            ptys,
            ret,
            key,
        })
    }

    /// The path face: `T::m` segments → the projection. The head comes
    /// through the one head door, scoped to `head_mod` (the current
    /// module for a bare head, the walked module for `m::T::m`); the
    /// struct arguments are the head's spelled generics, else the
    /// expected `function` type's receiver slot.
    pub(crate) fn project_path(
        &mut self,
        head: &PathSeg,
        member: &PathSeg,
        head_mod: ModuleId,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<MemberProj> {
        let dname = head.name.ident;
        let mname = member.name.ident;
        match self.resolve_member_head(dname, head_mod) {
            ResolvedHead::Data(n, d) => {
                let methods = self.local_struct_methods(&d);
                let generics = match &d.kind {
                    crate::keyed::DeclSpec::Struct { generics, .. } => generics.clone(),
                    _ => Vec::new(),
                };
                let dty = self.types.decl_ty(&d);
                let Some((_, mnode)) = methods.iter().find(|(m, _)| *m == mname).cloned() else {
                    self.build.err(
                        self.name_at(member.name),
                        format!(
                            "no member `{}` on struct `{}`",
                            self.spelling(member.name),
                            self.type_label_text(n)
                        ),
                    );
                    return Err(());
                };
                let takes_self = mnode
                    .get(self.pkg_scope.files())
                    .params
                    .first()
                    .is_some_and(|p| self.pkg_scope.is_self_param(*p));
                let args = self.struct_args(head, &generics, n, mname, takes_self, expected)?;
                let self_ty = if generics.is_empty() {
                    dty
                } else {
                    self.types.instantiate(
                        self.pkg_scope,
                        self.build,
                        self.names,
                        &mut AskCtx::new(self.inputs, self.pkg_scope, self.hosts),
                        n,
                        args.clone(),
                        sp,
                    )
                };
                let subst: Vec<(rut_ir::Name, TypeId)> = generics.into_iter().zip(args).collect();
                self.project_member(
                    n,
                    &subst,
                    self_ty,
                    mnode,
                    &member.generics,
                    sp,
                    self.name_at(member.name),
                    true,
                )
            }
            ResolvedHead::Enum(_) => {
                // enums declare no generics — the spelled head args are
                // refused exactly as on the call lane; and an enum is
                // variants only, so any member spelling is a miss
                if !head.generics.is_empty() {
                    self.build.err(
                        sp,
                        format!(
                            "generic type paths (`{}<..>::{}`) are not supported in this build",
                            self.spelling(head.name),
                            self.spelling(member.name)
                        ),
                    );
                    return Err(());
                }
                self.build.err(
                    self.name_at(member.name),
                    format!(
                        "no member `{}` on enum `{}`",
                        self.spelling(member.name),
                        self.spelling(head.name)
                    ),
                );
                Err(())
            }
            ResolvedHead::ForeignData(t) => {
                let kind = if matches!(self.types.table().kind(t), TyKind::Enum { .. }) {
                    "enum"
                } else {
                    "struct"
                };
                let hit = self
                    .pkg_scope
                    .foreign_inherents()
                    .iter()
                    .position(|x| x.target == t)
                    .and_then(|ih| {
                        self.pkg_scope.foreign_inherents()[ih]
                            .methods
                            .iter()
                            .position(|m| m.name.id == mname)
                            .map(|midx| (ih, midx))
                    });
                let Some((ih, midx)) = hit else {
                    self.build.err(
                        self.name_at(member.name),
                        format!(
                            "no member `{}` on {} `{}`",
                            self.spelling(member.name),
                            kind,
                            self.spelling(head.name)
                        ),
                    );
                    return Err(());
                };
                // the receiver IS params[0] (the one-signature law): the
                // value's fn type spells it first
                let takes_self = self.types.exported_method_takes_self(
                    self.pkg_scope.foreign_inherents()[ih].target,
                    &self.pkg_scope.foreign_inherents()[ih].methods[midx],
                );
                let args = self.struct_args(head, &[], dname, mname, takes_self, expected)?;
                self.project_foreign_member(
                    ih,
                    midx,
                    Some(dname),
                    &args,
                    t,
                    &member.generics,
                    self.name_at(member.name),
                    true,
                )
            }
            ResolvedHead::ForeignGeneric(g) => {
                let hit = self
                    .pkg_scope
                    .foreign_inherents()
                    .iter()
                    .position(|x| x.target == g.template)
                    .and_then(|ih| {
                        self.pkg_scope.foreign_inherents()[ih]
                            .methods
                            .iter()
                            .position(|m| m.name.id == mname)
                            .map(|midx| (ih, midx))
                    });
                let Some((ih, midx)) = hit else {
                    self.build.err(
                        self.name_at(member.name),
                        format!(
                            "no member `{}` on {} `{}`",
                            self.spelling(member.name),
                            "struct",
                            self.spelling(head.name)
                        ),
                    );
                    return Err(());
                };
                // the receiver IS params[0] (the one-signature law): the
                // value's fn type spells it first
                let takes_self = self.types.exported_method_takes_self(
                    self.pkg_scope.foreign_inherents()[ih].target,
                    &self.pkg_scope.foreign_inherents()[ih].methods[midx],
                );
                let args = self.struct_args(head, &g.params, dname, mname, takes_self, expected)?;
                let self_ty = self.types.instantiate(
                    self.pkg_scope,
                    self.build,
                    self.names,
                    &mut AskCtx::new(self.inputs, self.pkg_scope, self.hosts),
                    dname,
                    args.clone(),
                    sp,
                );
                self.project_foreign_member(
                    ih,
                    midx,
                    Some(dname),
                    &args,
                    self_ty,
                    &member.generics,
                    self.name_at(member.name),
                    true,
                )
            }
            ResolvedHead::Native => {
                // `str::len`, `bytes::from` — compiler-lowered, no body
                self.build.err(
                    self.name_at(member.name),
                    format!(
                        "no member `{}` on the builtin type `{}`",
                        self.spelling(member.name),
                        self.spelling(head.name)
                    ),
                );
                Err(())
            }
            // a head that binds nothing is the type tier's own miss — the
            // value lane gates on the arms it implements, so this never
            // rides a bare path.
            ResolvedHead::Nothing => Err(()),
        }
    }

    /// The member lane's head door at a scope: the current module uses
    /// the call lane's full ladder; a walked module answers its own
    /// types (`m::T::m`).
    fn resolve_member_head(&self, base: IdentId, head_mod: ModuleId) -> ResolvedHead {
        if head_mod == self.module() {
            return self.resolve_static_head(base);
        }
        if let Some(d) = self.build.data_in(self.pkg_scope, head_mod, base).cloned() {
            return ResolvedHead::Data(base, d);
        }
        if let Some(e) = self.build.enum_in(self.pkg_scope, head_mod, base).cloned() {
            return ResolvedHead::Enum(e);
        }
        ResolvedHead::Nothing
    }

    /// `Box<i32>::g` spelled the arguments; `Box::get` in a value
    /// position takes them from the expected `function` type's first
    /// parameter (the receiver slot — the only place the struct appears).
    #[allow(clippy::too_many_arguments)] // the law's face — head, member, expected, span
    fn struct_args(
        &mut self,
        head: &PathSeg,
        generics: &[rut_ir::Name],
        dname: IdentId,
        mname: IdentId,
        takes_self: bool,
        expected: Option<TypeId>,
    ) -> TcResult<Vec<TypeId>> {
        let dtext = self.type_label_text(dname);
        if !head.generics.is_empty() {
            // the spelled head args are the struct's binders, by arity —
            // the call lane's own text.
            if head.generics.len() != generics.len() {
                self.build.err(
                    self.name_at(head.name),
                    format!(
                        "`{dtext}`<..> takes {} type argument(s), {} given",
                        generics.len(),
                        head.generics.len()
                    ),
                );
                return Err(());
            }
            return Ok(head
                .generics
                .iter()
                .map(|g| self.resolve_type_now(*g))
                .collect());
        }
        if generics.is_empty() {
            return Ok(vec![]);
        }
        if takes_self {
            if let Some(e) = expected {
                if let TyKind::Fn { params, .. } = self.types.table().kind(e) {
                    let hit = params
                        .first()
                        .and_then(|p| self.types.inst_data().get(p))
                        .filter(|(ed, _)| *ed == dname)
                        .map(|(_, args)| args.clone());
                    if let Some(args) = hit {
                        return Ok(args);
                    }
                }
            }
        }
        self.build.err(
            self.name_at(head.name),
            format!(
                "cannot infer the type arguments for `{dtext}` — spell them (`{dtext}<..>::{}`)",
                self.method_label_text(dname, mname)
            ),
        );
        Err(())
    }
}
