//! The generic-body check's placeholder-call lane (Law 4): a member
//! call on the body's own `#<param>` placeholder row resolves against
//! the bound's descriptor for the check's own type-checking only; the
//! call is recorded in the typed IR and no call target is minted in
//! typecheck-only mode. Two bounds arm the placeholder: an INTERFACE
//! bound's descriptor names the member's shape; a UNION bound's members
//! all provide it (the capability gate's provision), and the union call
//! answers the site's expected type or the first member's own return.

use rut_ir::types::{TyKind, TypeId, TY_BOOL};

use crate::pkg::body::*;
use crate::pkg::state::TcResult;

use crate::keyed::{BoundTarget, CallTarget, TypeKey};
impl<'a, 'b> FnCompiler<'a, 'b> {
    /// A member call whose receiver is the body's own placeholder row.
    /// A hint window's placeholder row is in no body's substitution, so
    /// it never passes the gate — the caller checked
    /// [`Types::is_own_placeholder`](crate::pkg::state::Types) and
    /// [`TyEnv::binds`].
    #[allow(clippy::too_many_arguments)] // the lane's baseline locals — plumbing, not an API to nest
    pub(crate) fn compile_placeholder_member_call(
        &mut self,
        rt: TypeId,
        name: IdentId,
        name_sp: rut_ast::Name,
        name_text: &str,
        _rreg: u16,
        generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let method_name = self.ir_name(name_sp);
        let param_id = self
            .env
            .subst()
            .iter()
            .find(|(_, t)| *t == rt)
            .map(|(n, _)| n.id);
        let ifaces = param_id.and_then(|g| self.env.ifaces_of(g).map(<[u32]>::to_vec));
        if let Some(ifaces) = ifaces {
            let (ptys, ret_ty, _) = self.iface_member_shape(rt, &ifaces, name, name_sp, sp)?;
            // the bound's member declares no binders — the gate
            let site_args = self.check_method_generics(name_text, 0, &generics)?;
            let method_type_args: Vec<crate::keyed::TypeKey> =
                site_args.iter().map(|t| self.types.key_of(*t)).collect();
            let bound = if ifaces.len() == 1 {
                self.types
                    .iface_key(ifaces[0])
                    .cloned()
                    .map(crate::keyed::BoundTarget::Iface)
            } else {
                Some(crate::keyed::BoundTarget::Union(
                    ifaces
                        .iter()
                        .filter_map(|id| {
                            self.types
                                .iface_key(*id)
                                .map(|k| crate::keyed::TypeKey::IfaceObj(k.clone()))
                        })
                        .collect(),
                ))
            };
            self.record_open_target(
                bound,
                method_name.clone(),
                self.types.key_of(rt),
                method_type_args,
            );
            // the receiver IS params[0]: the site's args exclude it,
            // the pool span does not
            if args.len() + 1 != ptys.len() {
                self.build.err(
                    sp,
                    format!(
                        "call arity: {} args for {} params",
                        args.len(),
                        ptys.len() - 1
                    ),
                );
                return Err(());
            }
            for (i, a) in args.iter().enumerate() {
                let want = ptys[i + 1];
                let t = self.compile_expr(*a, Some(want))?;
                if !self.widens_val(*a, t, want) {
                    self.build.err(
                        self.at_any(a.any()),
                        format!(
                            "argument {} is `{}`, `{}` expected",
                            i + 1,
                            self.ty_name(t),
                            self.ty_name(want)
                        ),
                    );
                }
            }
            let _ = expected;
            return Ok(ret_ty);
        }
        if let Some(g) = param_id.and_then(|g| self.env.union_bound(g)) {
            // the provision verdict, re-asked here so it rides the
            // check even when the gate above answered off a different
            // provenance
            let members = self.types.resolve_bound_members(
                self.pkg_scope,
                self.build,
                self.names,
                &mut AskCtx::new(self.inputs, self.pkg_scope, self.hosts),
                g,
                self.env.subst(),
            );
            for m in &members {
                let crate::pkg::resolve::BoundMember::Concrete(c) = m else {
                    continue;
                };
                if !self
                    .types
                    .member_has_method(self.pkg_scope, self.build, *c, name)
                {
                    self.no_method_error(rt, name_text, sp);
                    return Err(());
                }
            }
            // the call's answer: the site's expected type when it names
            // one, else the FIRST member's own return (the int-method
            // family answers its receiver; a struct member its declared
            // return). The per-member shapes live with the concrete
            // instantiations — each member's own compile re-checks the
            // call against its own signature — so the site's arguments
            // compile unchecked here (the capability gate's provision
            // is the union law's verdict).
            let bound = if let [crate::pkg::resolve::BoundMember::Concrete(c)] = members.as_slice()
            {
                Some(crate::keyed::BoundTarget::Type(self.types.key_of(*c)))
            } else {
                Some(crate::keyed::BoundTarget::Union(
                    members
                        .iter()
                        .map(|m| match m {
                            crate::pkg::resolve::BoundMember::Concrete(c) => self.types.key_of(*c),
                            crate::pkg::resolve::BoundMember::Trait(t) => self
                                .types
                                .iface_key(*t)
                                .map(|k| crate::keyed::TypeKey::IfaceObj(k.clone()))
                                .unwrap_or_else(|| self.types.key_of(rt)),
                        })
                        .collect(),
                ))
            };
            self.record_open_target(
                bound,
                method_name.clone(),
                self.types.key_of(rt),
                Vec::new(),
            );
            let first_member = members.iter().find_map(|m| match m {
                crate::pkg::resolve::BoundMember::Concrete(c) => Some(*c),
                _ => None,
            });
            let member_ret = first_member.and_then(|c| match self.types.table().kind(c) {
                TyKind::Prim(_) => {
                    let i = self.pkg_scope.builtin_impl(name, c)?;
                    Some(match i {
                        rut_ir::ops::Intrinsic::CheckedAdd
                        | rut_ir::ops::Intrinsic::CheckedSub
                        | rut_ir::ops::Intrinsic::CheckedMul => {
                            crate::pkg::state::TypeComposing::tuple(vec![c, TY_BOOL])
                                .intern(self.types, self.names)
                        }
                        _ => c,
                    })
                }
                TyKind::Struct { .. } => {
                    let entry = self
                        .build
                        .decls()
                        .iter()
                        .find(|d| {
                            matches!(&d.kind, crate::keyed::DeclSpec::Struct { .. })
                                && self.types.decl_ty(d) == c
                        })?
                        .clone();
                    let methods = self.local_struct_methods(&entry);
                    let (_, mnode) = methods.into_iter().find(|(n, _)| *n == name)?;
                    let md = mnode.get(self.pkg_scope.files());
                    let is_async = md.is_async();
                    let ret = md.ret.map(|r| {
                        self.types.resolve(
                            self.build,
                            self.pkg_scope,
                            self.names,
                            &mut AskCtx::new(self.inputs, self.pkg_scope, self.hosts),
                            mnode.file,
                            r,
                            &[],
                            None,
                        )
                    });
                    ret.map(|t| self.future_ret(is_async, t))
                }
                _ => None,
            });
            let ret_ty = expected.or(member_ret).unwrap_or(rt);
            let mut arg_tys: Vec<TypeId> = Vec::new();
            for a in &args {
                let t = self.compile_expr(*a, None)?;
                arg_tys.push(t);
            }
            let _ = expected;
            return Ok(ret_ty);
        }
        // an UNBOUNDED placeholder receiver: the concrete type (and its
        // own member surface) is unknown until an instantiating compile —
        // the call defers there, answered by the site's expected type or
        // the placeholder type itself (unknown)
        let ret_ty = expected.unwrap_or(rt);
        self.record_open_target(None, method_name, self.types.key_of(rt), Vec::new());
        let mut arg_tys: Vec<TypeId> = Vec::new();
        for a in &args {
            let t = self.compile_expr(*a, None)?;
            arg_tys.push(t);
        }
        Ok(ret_ty)
    }

    pub(crate) fn record_open_target(
        &mut self,
        bound: Option<BoundTarget>,
        method: rut_ir::Name,
        receiver: TypeKey,
        method_type_args: Vec<TypeKey>,
    ) {
        self.recorder.note_target(CallTarget::Open {
            bound,
            method,
            receiver,
            method_type_args,
        });
    }
}
