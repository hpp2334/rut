//! The generic-body check's placeholder-call lane (Law 4): a member
//! call on the body's own `#<param>` placeholder row mints a stub into
//! the check's scratch sink — for the check's own type-checking only;
//! the stub dies with the scratch. Two bounds arm the placeholder: an
//! INTERFACE bound's descriptor names the member's shape; a UNION
//! bound's members all provide it (the capability gate's provision),
//! and the union call answers the site's expected type or the first
//! member's own return.

use rut_ir::ops::Op;
use rut_ir::types::{TyKind, TypeId, TY_BOOL, TY_NIL};

use crate::pkg::body::*;
use crate::pkg::state::TcResult;

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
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
        rreg: u16,
        generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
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
            self.check_method_generics(name_text, 0, &generics)?;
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
            let mut aregs = Vec::new();
            for (i, a) in args.iter().enumerate() {
                let want = ptys[i + 1];
                let t = self.compile_expr(*a, Some(want))?;
                if !self.widens_val(*a, t, want) {
                    self.build.err(
                        self.at_any(a.any()),
                        format!(
                            "argument {} is `{}`, `{}` expected",
                            i + 1,
                            self.types.name(t),
                            self.types.name(want)
                        ),
                    );
                }
                aregs.push(self.code.last_reg());
            }
            let fid = self.build.mint_member_stub(
                self.types,
                rt,
                rut_ir::Name::new(name, name_text),
                ptys,
                ret_ty,
            );
            let dst = if ret_ty == TY_NIL {
                None
            } else {
                Some(self.new_reg(ret_ty))
            };
            let _ = expected;
            {
                let (argv_off, argc) = self.pool_recv_args(rreg, &(aregs));
                self.emit(
                    Op::Call {
                        func: fid,
                        argv_off,
                        argc,
                        dst: opt_reg(dst),
                    },
                    sp,
                );
            }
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
                self.emit,
                g,
                self.env.subst(),
            );
            for m in &members {
                let crate::pkg::resolve::BoundMember::Concrete(c) = m else {
                    continue;
                };
                if !self.types.member_has_method(self.pkg_scope, *c, name) {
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
                    let (_, d) = self.pkg_scope.datas_of().iter().find(|(_, d)| d.ty == c)?;
                    let (_, mnode) = d.methods.iter().find(|(n, _)| n.id == name)?;
                    let md = mnode.get(self.pkg_scope.files());
                    md.ret.map(|r| {
                        self.types.resolve(
                            self.build,
                            self.pkg_scope,
                            self.names,
                            self.emit,
                            mnode.file,
                            r,
                            &[],
                            None,
                        )
                    })
                }
                _ => None,
            });
            let ret_ty = expected.or(member_ret).unwrap_or(rt);
            let mut aregs = Vec::new();
            let mut arg_tys = Vec::new();
            for a in &args {
                let t = self.compile_expr(*a, None)?;
                arg_tys.push(t);
                aregs.push(self.code.last_reg());
            }
            let mut ptys = vec![rt];
            ptys.extend(arg_tys);
            let fid = self.build.mint_member_stub(
                self.types,
                rt,
                rut_ir::Name::new(name, name_text),
                ptys,
                ret_ty,
            );
            let dst = if ret_ty == TY_NIL {
                None
            } else {
                Some(self.new_reg(ret_ty))
            };
            let _ = expected;
            {
                let (argv_off, argc) = self.pool_recv_args(rreg, &(aregs));
                self.emit(
                    Op::Call {
                        func: fid,
                        argv_off,
                        argc,
                        dst: opt_reg(dst),
                    },
                    sp,
                );
            }
            return Ok(ret_ty);
        }
        // an UNBOUNDED placeholder receiver: the concrete type (and its
        // own member surface) is unknown until an instantiating compile —
        // the call defers there, answered by the site's expected type or
        // the placeholder type itself (unknown)
        let ret_ty = expected.unwrap_or(rt);
        let mut aregs = Vec::new();
        let mut arg_tys = Vec::new();
        for a in &args {
            let t = self.compile_expr(*a, None)?;
            arg_tys.push(t);
            aregs.push(self.code.last_reg());
        }
        let mut ptys = vec![rt];
        ptys.extend(arg_tys);
        let fid = self.build.mint_member_stub(
            self.types,
            rt,
            rut_ir::Name::new(name, name_text),
            ptys,
            ret_ty,
        );
        let dst = if ret_ty == TY_NIL {
            None
        } else {
            Some(self.new_reg(ret_ty))
        };
        {
            let (argv_off, argc) = self.pool_recv_args(rreg, &(aregs));
            self.emit(
                Op::Call {
                    func: fid,
                    argv_off,
                    argc,
                    dst: opt_reg(dst),
                },
                sp,
            );
        }
        Ok(ret_ty)
    }
}
