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
    pub(crate) subst: Vec<(crate::vocab::Name, TypeId)>,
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
        dtext: &str,
        dname: IdentId,
        struct_subst: &[(crate::vocab::Name, TypeId)],
        self_ty: TypeId,
        mnode: InFile<Handle<MethodDeclNode>>,
        method_generics: &[TyRef],
        sp: ModuleFileSpan,
        member_span: ModuleFileSpan,
        as_value: bool,
    ) -> TcResult<MemberProj> {
        let md = mnode.get(self.compile.scope.files()).clone();
        let mname = md.name.ident;
        // the method's name spells against ITS file's text (the member
        // may live in another module than this call)
        let mtext = self
            .compile
            .scope
            .files()
            .text(InFile::new(mnode.file, md.name.span))
            .to_string();
        self.refuse_disposal_call(
            md.marker().is_some_and(|m| m.ident == sym::DISPOSAL_MARKER),
            &mtext,
            sp,
        )?;
        // the member dial, exactly as on a call — asked from the
        // walk's module (the caller's side of the crossing predicate)
        if let Some(msg) = self.compile.scope.member_vis_err(
            self.module(),
            dtext,
            mnode.span(self.compile.scope.files()),
            &mtext,
            md.vis(),
        ) {
            self.compile.build.err(sp, msg);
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
                    .map(|g| self.compile.scope.spelling(mnode.file, *g).to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "`{dtext}::{mtext}` is generic — a generic member has no value; call it with its type arguments (`{dtext}::{mtext}::<{binders}>(..)`)",
                )
            } else {
                format!(
                    "`{dtext}::{mtext}` is generic — spell the type arguments (`{dtext}::{mtext}::<..>`)"
                )
            };
            self.compile.build.err(member_span, msg);
            return Err(());
        }
        let mut subst = struct_subst.to_vec();
        subst.extend(
            md.generics
                .iter()
                .map(|g| self.compile.scope.ir_name(mnode.file, *g))
                .zip(site_args),
        );
        // the callee's module and instantiation own the signature —
        // the filed method node's own file, the window's module (BC5)
        let (ptys, ret) = self.in_module(mnode.file, |this| {
            let mbounds: Vec<(crate::vocab::Name, InFile<TyRef>)> = md
                .bounds
                .iter()
                .map(|(g, t)| {
                    (
                        this.compile.scope.ir_name(mnode.file, *g),
                        InFile::new(mnode.file, *t),
                    )
                })
                .collect();
            this.compile.admit_bounds(&mbounds, &subst, sp);
            let mut ptys = Vec::with_capacity(md.params.len());
            for p in &md.params {
                ptys.push(if this.compile.scope.is_self_param(*p) {
                    self_ty // `param_ty` is None for `self`
                } else {
                    this.compile
                        .scope
                        .param_ty(mnode.file, *p)
                        .map(|t| {
                            this.compile
                                .resolve_type(mnode.file, t, &subst, Some(self_ty))
                        })
                        .unwrap_or(TY_I32)
                });
            }
            let ret = md
                .ret
                .map(|r| {
                    this.compile
                        .resolve_type(mnode.file, r, &subst, Some(self_ty))
                })
                .unwrap_or(TY_NIL);
            let ret = this.future_ret(md.is_async(), ret);
            (ptys, ret)
        });
        let type_args: Vec<TypeKey> = subst
            .iter()
            .map(|(_, t)| self.compile.types.key_of(*t))
            .collect();
        let key = crate::keyed::BodyKey::Node {
            node: self.compile.scope.node_key(mnode.file, mnode.value.any()),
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
                let dtext = self.spelling(head.name).to_string();
                let methods = self.local_struct_methods(&d);
                let generics = match &d.kind {
                    crate::keyed::DeclSpec::Struct { generics, .. } => generics.clone(),
                    _ => Vec::new(),
                };
                let dty = self.compile.types.decl_ty(&d);
                let Some((_, mnode)) = methods.iter().find(|(m, _)| *m == mname).cloned() else {
                    self.compile.build.err(
                        self.name_at(member.name),
                        format!(
                            "no member `{}` on struct `{}`",
                            self.spelling(member.name),
                            dtext
                        ),
                    );
                    return Err(());
                };
                let takes_self = mnode
                    .get(self.compile.scope.files())
                    .params
                    .first()
                    .is_some_and(|p| self.compile.scope.is_self_param(*p));
                let args = self.struct_args(head, &generics, n, mname, takes_self, expected)?;
                let self_ty = if generics.is_empty() {
                    dty
                } else {
                    self.compile.instantiate(n, args.clone(), sp)
                };
                let subst: Vec<(crate::vocab::Name, TypeId)> =
                    generics.into_iter().zip(args).collect();
                self.project_member(
                    &dtext,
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
                    self.compile.build.err(
                        sp,
                        format!(
                            "generic type paths (`{}::<..>::{}`) are not supported in this build",
                            self.spelling(head.name),
                            self.spelling(member.name)
                        ),
                    );
                    return Err(());
                }
                self.compile.build.err(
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
                let kind = if matches!(self.compile.types.table().kind(t), TyKind::Enum { .. }) {
                    "enum"
                } else {
                    "struct"
                };
                let hit = self
                    .compile
                    .scope
                    .foreign_inherents()
                    .iter()
                    .position(|x| x.target == t)
                    .and_then(|ih| {
                        self.compile.scope.foreign_inherents()[ih]
                            .methods
                            .iter()
                            .position(|m| m.name.id == mname)
                            .map(|midx| (ih, midx))
                    });
                let Some((ih, midx)) = hit else {
                    self.compile.build.err(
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
                let takes_self = self.compile.types.exported_method_takes_self(
                    self.compile.scope.foreign_inherents()[ih].target,
                    &self.compile.scope.foreign_inherents()[ih].methods[midx],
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
                    .compile
                    .scope
                    .foreign_inherents()
                    .iter()
                    .position(|x| x.target == g.template)
                    .and_then(|ih| {
                        self.compile.scope.foreign_inherents()[ih]
                            .methods
                            .iter()
                            .position(|m| m.name.id == mname)
                            .map(|midx| (ih, midx))
                    });
                let Some((ih, midx)) = hit else {
                    self.compile.build.err(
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
                let takes_self = self.compile.types.exported_method_takes_self(
                    self.compile.scope.foreign_inherents()[ih].target,
                    &self.compile.scope.foreign_inherents()[ih].methods[midx],
                );
                let args = self.struct_args(head, &g.params, dname, mname, takes_self, expected)?;
                let self_ty = self.compile.instantiate(dname, args.clone(), sp);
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
                self.compile.build.err(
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
        if let Some(d) = self
            .compile
            .build
            .data_in(&self.compile.scope, head_mod, base)
            .cloned()
        {
            return ResolvedHead::Data(base, d);
        }
        if let Some(e) = self
            .compile
            .build
            .enum_in(&self.compile.scope, head_mod, base)
            .cloned()
        {
            return ResolvedHead::Enum(e);
        }
        ResolvedHead::Nothing
    }

    /// `Box::<i32>::g` spelled the arguments; `Box::get` in a value
    /// position takes them from the expected `function` type's first
    /// parameter (the receiver slot — the only place the struct appears).
    #[allow(clippy::too_many_arguments)] // the law's face — head, member, expected, span
    fn struct_args(
        &mut self,
        head: &PathSeg,
        generics: &[crate::vocab::Name],
        dname: IdentId,
        mname: IdentId,
        takes_self: bool,
        expected: Option<TypeId>,
    ) -> TcResult<Vec<TypeId>> {
        let dtext = self.spelling(head.name).to_string();
        if !head.generics.is_empty() {
            // the spelled head args are the struct's binders, by arity —
            // the call lane's own text.
            if head.generics.len() != generics.len() {
                self.compile.build.err(
                    self.name_at(head.name),
                    format!(
                        "`{dtext}::<..>` takes {} type argument(s), {} given",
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
                if let TyKind::Fn { params, .. } = self.compile.types.table().kind(e) {
                    let hit = params
                        .first()
                        .and_then(|p| self.compile.types.inst_data().get(p))
                        .filter(|(ed, _)| *ed == dname)
                        .map(|(_, args)| args.clone());
                    if let Some(args) = hit {
                        return Ok(args);
                    }
                }
            }
        }
        self.compile.build.err(
            self.name_at(head.name),
            format!(
                "cannot infer the type arguments for `{dtext}` — spell them (`{dtext}::<..>::{}`)",
                self.method_label_text(dname, mname)
            ),
        );
        Err(())
    }
}
