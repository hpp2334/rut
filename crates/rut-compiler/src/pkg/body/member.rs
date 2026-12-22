//! Member projection (the member-value law): `MemberProj` — the value and call lanes' one mint — the projection walkers, and the struct-argument inference.

use super::*;
use crate::module_tree::ModuleId;
use crate::pkg::body::call::ResolvedHead;

/// The member-value law's one projection: a resolved member's concrete
/// signature (receiver first) plus everything the mint needs. The value
/// lane and the call lane are the only consumers.
pub(crate) struct MemberProj {
    pub(crate) dname: IdentId,
    pub(crate) mname: IdentId,
    /// struct substitution ++ the member's own (already spelled) args
    pub(crate) subst: Vec<(rut_ir::Name, TypeId)>,
    /// [self_ty?, ...declared] — the callee body's own `params` rows
    pub(crate) ptys: Vec<TypeId>,
    pub(crate) ret: TypeId,
    /// the exporter's fn for a plain used struct; `None` = mint locally
    pub(crate) fixed: Option<u32>,
    /// a used struct's generic row: the body lives in the owner's unit,
    /// so the mint requests a mirror instead of compiling here
    pub(crate) mirror: bool,
}

impl MemberProj {
    /// The one mint: `ensure_inst` is keyed on (method, subst), so a
    /// value and a direct call of the same member share one body.
    pub(crate) fn mint(&self, ctx: &mut Ctx, iface_origins: Vec<TypeId>) -> u32 {
        if let Some(fid) = self.fixed {
            return fid;
        }
        let inst = crate::pkg::state::Inst {
            key: crate::pkg::state::FnKey::Method {
                data: ctx.any_label(self.dname),
                name: ctx
                    .method_label(self.dname, self.mname)
                    .unwrap_or_else(|| rut_ir::Name::new(self.mname, "")),
            },
            subst: self.subst.clone(),
            iface_origins,
        };
        if self.mirror {
            ctx.mirror_inst(inst)
        } else {
            ctx.ensure_inst(inst)
        }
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
        let md = mnode.get(self.ctx.files).clone();
        let mname = md.name.ident;
        let dtext = self.ctx.type_text(dname);
        // the method's name spells against ITS file's text (the member
        // may live in another module than this call)
        let mtext = self
            .ctx
            .files
            .text(InFile::new(mnode.file, md.name.span))
            .to_string();
        // the member dial, exactly as on a call
        if let Some(msg) =
            self.ctx
                .member_vis_err(&dtext, mnode.span(self.ctx.files), &mtext, md.vis())
        {
            self.ctx.err(sp, msg);
            return Err(());
        }
        // an async member has no value (the free-fn rule)
        if md.is_async() {
            self.ctx.err(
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
                    .map(|g| self.ctx.spelling(*g).to_string())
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
            self.ctx.err(member_span, msg);
            return Err(());
        }
        let mut subst = struct_subst.to_vec();
        subst.extend(
            md.generics
                .iter()
                .map(|g| self.ctx.ir_name(*g))
                .zip(site_args),
        );
        // the callee's module and instantiation own the signature —
        // the filed method node's own file. The env is handed to the
        // `Ctx` door explicitly; nothing swaps (BC5)
        let saved_mod = self.ctx.cur_mod;
        self.ctx.enter(mnode.file);
        let mbounds: Vec<(rut_ir::Name, InFile<TyRef>)> = md
            .bounds
            .iter()
            .map(|(g, t)| (self.ctx.ir_name(*g), InFile::new(mnode.file, *t)))
            .collect();
        self.ctx.admit_bounds(&mbounds, &subst, sp);
        let mut ptys = Vec::with_capacity(md.params.len());
        for p in &md.params {
            ptys.push(if self.ctx.is_self_param(*p) {
                self_ty // `param_ty` is None for `self`
            } else {
                self.ctx
                    .param_ty(*p)
                    .map(|t| self.ctx.resolve_sig_ty(t, &subst, Some(self_ty)))
                    .unwrap_or(TY_I32)
            });
        }
        let ret = md
            .ret
            .map(|r| self.ctx.resolve_sig_ty(r, &subst, Some(self_ty)))
            .unwrap_or(TY_NIL);
        self.ctx.cur_mod = saved_mod;
        Ok(MemberProj {
            dname,
            mname,
            subst,
            ptys,
            ret,
            fixed: None,
            mirror: false,
        })
    }

    /// The path face: `T::m` segments → the projection. The head comes
    /// through the one head door, scoped to `head_mod` (the current
    /// module for a bare head, the walked module for `m::T::m`); the
    /// struct arguments are the head's spelled generics, else the
    /// expected `fn` type's receiver slot.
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
                let Some((_, mnode)) = d.methods.iter().find(|(m, _)| m.id == mname).cloned()
                else {
                    self.ctx.err(
                        self.ctx.name_at(member.name),
                        format!(
                            "no member `{}` on struct `{}`",
                            self.ctx.spelling(member.name),
                            self.ctx.type_text(n)
                        ),
                    );
                    return Err(());
                };
                let takes_self = mnode
                    .get(self.ctx.files)
                    .params
                    .first()
                    .is_some_and(|p| self.ctx.is_self_param(*p));
                let args = self.struct_args(head, &d.generics, n, mname, takes_self, expected)?;
                let self_ty = if d.generics.is_empty() {
                    d.ty
                } else {
                    self.ctx.mk_data_inst(n, args.clone(), sp)
                };
                let subst: Vec<(rut_ir::Name, TypeId)> =
                    d.generics.iter().cloned().zip(args).collect();
                self.project_member(
                    n,
                    &subst,
                    self_ty,
                    mnode,
                    &member.generics,
                    sp,
                    self.ctx.name_at(member.name),
                    true,
                )
            }
            ResolvedHead::Enum(_) => {
                // enums declare no generics — the spelled head args are
                // refused exactly as on the call lane; and an enum is
                // variants only, so any member spelling is a miss
                if !head.generics.is_empty() {
                    self.ctx.err(
                        sp,
                        format!(
                            "generic type paths (`{}<..>::{}`) are not supported in this build",
                            self.ctx.spelling(head.name),
                            self.ctx.spelling(member.name)
                        ),
                    );
                    return Err(());
                }
                self.ctx.err(
                    self.ctx.name_at(member.name),
                    format!(
                        "no member `{}` on enum `{}`",
                        self.ctx.spelling(member.name),
                        self.ctx.spelling(head.name)
                    ),
                );
                Err(())
            }
            ResolvedHead::ForeignData(t) => {
                let kind = if matches!(self.ctx.types.kind(t), TyKind::Enum { .. }) {
                    "enum"
                } else {
                    "struct"
                };
                let hit = self
                    .ctx
                    .foreign_inherents
                    .iter()
                    .position(|x| x.target == t)
                    .and_then(|ih| {
                        self.ctx.foreign_inherents[ih]
                            .methods
                            .iter()
                            .position(|m| m.name.id == mname)
                            .map(|midx| (ih, midx))
                    });
                let Some((ih, midx)) = hit else {
                    self.ctx.err(
                        self.ctx.name_at(member.name),
                        format!(
                            "no member `{}` on {} `{}`",
                            self.ctx.spelling(member.name),
                            kind,
                            self.ctx.spelling(head.name)
                        ),
                    );
                    return Err(());
                };
                // the receiver IS params[0] (the one-signature law): the
                // value's fn type spells it first
                let takes_self = self.ctx.exported_method_takes_self(
                    self.ctx.foreign_inherents[ih].target,
                    &self.ctx.foreign_inherents[ih].methods[midx],
                );
                let args = self.struct_args(head, &[], dname, mname, takes_self, expected)?;
                self.project_foreign_member(
                    ih,
                    midx,
                    Some(dname),
                    &args,
                    t,
                    &member.generics,
                    self.ctx.name_at(member.name),
                    true,
                )
            }
            ResolvedHead::ForeignGeneric(g) => {
                let hit = self
                    .ctx
                    .foreign_inherents
                    .iter()
                    .position(|x| x.target == g.template)
                    .and_then(|ih| {
                        self.ctx.foreign_inherents[ih]
                            .methods
                            .iter()
                            .position(|m| m.name.id == mname)
                            .map(|midx| (ih, midx))
                    });
                let Some((ih, midx)) = hit else {
                    self.ctx.err(
                        self.ctx.name_at(member.name),
                        format!(
                            "no member `{}` on {} `{}`",
                            self.ctx.spelling(member.name),
                            "struct",
                            self.ctx.spelling(head.name)
                        ),
                    );
                    return Err(());
                };
                // the receiver IS params[0] (the one-signature law): the
                // value's fn type spells it first
                let takes_self = self.ctx.exported_method_takes_self(
                    self.ctx.foreign_inherents[ih].target,
                    &self.ctx.foreign_inherents[ih].methods[midx],
                );
                let args = self.struct_args(head, &g.params, dname, mname, takes_self, expected)?;
                let self_ty = self.ctx.mk_data_inst(dname, args.clone(), sp);
                self.project_foreign_member(
                    ih,
                    midx,
                    Some(dname),
                    &args,
                    self_ty,
                    &member.generics,
                    self.ctx.name_at(member.name),
                    true,
                )
            }
            ResolvedHead::Native => {
                // `str::len`, `bytes::from` — compiler-lowered, no body
                self.ctx.err(
                    self.ctx.name_at(member.name),
                    format!(
                        "no member `{}` on the builtin type `{}`",
                        self.ctx.spelling(member.name),
                        self.ctx.spelling(head.name)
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
        if head_mod == self.ctx.cur_mod {
            return self.resolve_static_head(base);
        }
        if let Some(d) = self.ctx.data_in(head_mod, base) {
            return ResolvedHead::Data(base, d);
        }
        if let Some(e) = self.ctx.enum_in(head_mod, base) {
            return ResolvedHead::Enum(e);
        }
        ResolvedHead::Nothing
    }

    /// `Box<i32>::g` spelled the arguments; `Box::get` in a value
    /// position takes them from the expected `fn` type's first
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
        let dtext = self.ctx.type_text(dname);
        if !head.generics.is_empty() {
            // the spelled head args are the struct's binders, by arity —
            // the call lane's own text.
            if head.generics.len() != generics.len() {
                self.ctx.err(
                    self.ctx.name_at(head.name),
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
                if let TyKind::Fn { params, .. } = self.ctx.types.kind(e) {
                    let hit = params
                        .first()
                        .and_then(|p| self.ctx.inst_data.get(p))
                        .filter(|(ed, _)| *ed == dname)
                        .map(|(_, args)| args.clone());
                    if let Some(args) = hit {
                        return Ok(args);
                    }
                }
            }
        }
        self.ctx.err(
            self.ctx.name_at(head.name),
            format!(
                "cannot infer the type arguments for `{dtext}` — spell them (`{dtext}<..>::{}`)",
                self.ctx.method_text(dname, mname)
            ),
        );
        Err(())
    }
}
