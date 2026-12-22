//! Method dispatch on a value receiver: resolution through inherent and registered trait impls, plus the missing-method diagnostic and receiver naming.

use crate::pkg::state::TcResult;

/// `find_foreign_inherent`'s hit row: `(export row, method index,
/// struct substitution args, decl name when the struct is generic)`.
type ForeignInherentHit = (usize, usize, Vec<(rut_ir::Name, TypeId)>, Option<IdentId>);

use crate::pkg::body::*;

impl<'a, 'b> FnCompiler<'a, 'b> {
    #[allow(clippy::too_many_arguments)] // call site + source spelling — plumbing, not an API to nest
    pub(crate) fn compile_method(
        &mut self,
        recv: ExprRef,
        name: IdentId,
        name_sp: rut_ast::Name,
        generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let name_text = self.ctx.spelling(name_sp).to_string();
        // `Method` is VALUE access now: `::` builds name-resolution paths
        // (`bytes::from(..)`, `Color::to_int(c)`, `Circle::new(..)`, namespace
        // heads), and those arrive as `Call { callee: Path[..] }` — the
        // callee-path lane routes them (compile_path_call). A postfix `.`'
        // receiver here is always a value expression: a local (`p.m(..)`),
        // a field chain, a `::`-path VALUE (`Dial::Low.flipped()` — the
        // enum-member value dispatches its own method). The old
        // static-receiver spellings (`Box.from(..)`) stop resolving: the
        // bare type name is not a value, and the miss diagnoses below.
        let (rt, rreg) = self.method_receiver(recv, sp)?;
        // capability resolution through a union bound (native-fastpath
        // phase 1): a method call on a value whose
        // declared type is a union-bounded `K` requires EVERY member of
        // the bound to provide the method — the union admits all of its
        // members at once, so each instantiation must typecheck. Dispatch
        // below stays per-instantiation (the concrete member's impl).
        self.check_union_capability(recv, name_sp, sp);
        // the generic-args gate for the CLOSED contracts: the builtin
        // intrinsics and the str/bytes/trace/weak members declare no
        // binders — a spelled list is surplus (the arity gate) and
        // still resolves as types (the unknown-name family at each
        // arg's span). The user-type lanes validate below against
        // their own decl.
        if !generics.is_empty()
            && matches!(
                self.ctx.types.kind(rt),
                TyKind::Prim(_) | TyKind::Str | TyKind::Bytes
            )
        {
            self.check_method_generics(&name_text, 0, &generics)?;
        }
        // core's builtin-impl numeric methods:
        // `x.wrapping_add(y)` on an integer receiver — ambient on the
        // primitive (no `use`), lowered inline off the receiver's width.
        // The receiver compiled once above; its register is reused, so a
        // side-effecting receiver still evaluates exactly once.
        if let Some(i) = self.ctx.builtin_impl(name, rt) {
            let [rhs, ..] = &args[..] else {
                self.ctx.err(
                    sp,
                    format!(
                        "`{}.{}` takes one argument — `x.{}(y)`",
                        self.ctx.type_name(rt),
                        name_text,
                        name_text
                    ),
                );
                return Err(());
            };
            return self.compile_intrinsic_method(i, rt, rreg, *rhs, sp);
        }
        // primitives have no method syntax beyond their declared
        // member contracts: the `str`/`bytes` conversions are the
        // GATED free fns (`encode_utf8`/`decode_utf8`/
        // `decode_utf8_lossy` — the ambient-vocabulary law), the
        // numeric widths' methods ride the primitive-impl table above.
        if let Some(ty) =
            self.compile_builtin_member(recv, rt, rreg, name, &name_text, &args, sp)?
        {
            return Ok(ty);
        }
        // a generic METHOD call (`store.get<T>(a)`) resolves on a user
        // struct below (the inherent-method path takes the site's type
        // arguments); every other receiver shape has no generic member
        // surface in this build
        if !generics.is_empty() && !matches!(self.ctx.types.kind(rt), TyKind::Struct { .. }) {
            self.ctx.err(sp, "generic method calls are not supported on this receiver — only struct methods take type arguments (the `store.get<T>` family)");
            return Err(());
        }
        if let Some(ty) =
            self.compile_sequence_member(rt, rreg, name, &name_text, &args, &generics, sp)?
        {
            return Ok(ty);
        }
        // builtin members: `opaque` rejects methods — its one member is
        // the engine's downcast static
        if self.ctx.types.kind(rt).clone() == TyKind::Opaque {
            self.ctx.err(
                sp,
                "`opaque` has no methods in this build — recover with `opaque::downcast<T>(o)`",
            );
            return Err(());
        }
        if let Some(ty) = self.compile_struct_member(
            rt,
            name,
            name_sp,
            &name_text,
            rreg,
            generics.clone(),
            args.clone(),
            expected,
            sp,
        )? {
            return Ok(ty);
        }
        // primitives take no member surface beyond core's `builtin
        // impl` (checked above): capability on a primitive is
        // manufactured by spelling a wrapper struct
        if matches!(self.ctx.types.kind(rt), TyKind::Prim(_)) {
            self.no_method_error(rt, &name_text, sp);
            return Err(());
        }
        if let Some(ty) = self.compile_iface_member(
            recv, rt, name, &name_text, rreg, generics, args, expected, sp,
        )? {
            return Ok(ty);
        }
        self.ctx.err(
            sp,
            format!(
                "`{}` has no method `{}` in this build",
                self.ctx.type_name(rt),
                name_text
            ),
        );
        Err(())
    }

    /// The receiver's `(type, register)` after the bypass, the demand-assert and the poison silence.
    fn method_receiver(&mut self, recv: ExprRef, sp: ModuleFileSpan) -> TcResult<(TypeId, u16)> {
        // receiver bypass: a mutating method operates
        // on the ORIGINAL binding — a single-name receiver uses its register
        // raw instead of a boundary clone; a PROMOTED binding reads
        // through the capture law's accessor instead (its register
        // holds the shared cell, the value loads from it — method
        // mutation through the read hits the same shared cell). The
        // receiver's binding is never checked: mutability is the
        // default, and the const law gates only direct reassignment.
        let recv_raw = match recv {
            ExprRef::Path(ph)
                if ph.get(self.ctx.ast()).segs.len() == 1
                    && ph.get(self.ctx.ast()).segs[0].generics.is_empty() =>
            {
                let l = self
                    .scope
                    .lookup(ph.get(self.ctx.ast()).segs[0].name.ident)
                    .cloned();
                l.map(|l| {
                    let reg = if l.cell().is_some() {
                        self.read_local(&l, sp)
                    } else {
                        l.reg()
                    };
                    (l.ty(), reg)
                })
            }
            _ => None,
        };
        // an exact nullable trait impl binds the NULLABLE ITSELF, before
        // the auto-deref (the rut-json batch phase 1, sanctioned checker
        // gap 1's dispatch side): `impl I for ?T` means a `?T` receiver
        // calls that impl — nil IS a value it inspects — so the deref
        // fallback below must never steal the call. No local match → the
        // ordinary `p.m(..)` deref law continues unchanged.
        let recv_opt_raw = match recv_raw {
            Some((ty, reg)) => match self.ctx.types.kind(ty) {
                TyKind::Opt { .. } => Some((ty, reg)),
                _ => None,
            },
            None => None,
        };
        if let Some((_ty, _reg)) = recv_opt_raw {}
        let (rt, rreg) = match recv_raw {
            Some((ty, reg)) => {
                // the law: the receiver never peels — `p.m(..)` on a
                // nullable demands the assert (`p!.m(..)`)
                self.demand_assert(ty, sp)?;
                (ty, reg)
            }
            None => {
                let rt = self.compile_expr(recv, None)?;
                let rreg = self.code.last_reg();
                self.demand_assert(rt, sp)?;
                (rt, rreg)
            }
        };
        // receiver silence (the quiet-audit law): a method call on the
        // poison row resolves NOTHING and diagnoses NOTHING — the
        // failure that minted the row already diagnosed, so every
        // downstream lane here (union capability, primitive impls, the
        // prim contracts, the no-method residue) must never speak
        if self.ctx.ty_is_err(rt) {
            return Err(());
        }
        Ok((rt, rreg))
    }

    /// The struct receiver's members: the inherent method, then the registered trait impls.
    #[allow(clippy::too_many_arguments)] // the lane's baseline locals — plumbing, not an API to nest
    fn compile_struct_member(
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
    ) -> TcResult<Option<TypeId>> {
        // user types: inherent methods first (direct), then trait impls
        // — statically bound for this concrete receiver (nominal, RFC
        // 0012 §5: an impl is registered for exactly this (trait, type))
        if let TyKind::Struct { .. } = self.ctx.types.kind(rt).clone() {
            // the receiver is either an instantiated generic (decl + args in
            // `inst_data`) or a local non-generic record. An
            // owner-anchored body's first touch may race the seed-row
            // dedup (the instantiation arrived as a carried row) — force
            // the inst row so the unit's own struct answers.
            self.ctx.ensure_local_inst_row(rt);
            let target = match self.ctx.inst_data.get(&rt).cloned() {
                Some((dname, cargs)) => Some((dname, cargs)),
                None => self
                    .ctx
                    .datas
                    .iter()
                    .find(|(_, d)| d.ty == rt)
                    .map(|(n, _)| (*n, vec![])),
            };
            let found = target.and_then(|(dname, cargs)| {
                self.ctx
                    .find_data(dname)
                    .and_then(|d| {
                        d.methods
                            .iter()
                            .find(|(mn, _)| mn.id == name)
                            .map(|(_, mnode)| (*mnode, cargs.clone()))
                    })
                    .map(|(mnode, cargs)| (dname, cargs, mnode))
            });
            if let Some((dname, struct_args, mnode)) = found {
                // the member-visibility law: a plain method is
                // module-private — the call site's module must see the
                // declaring module through the dial
                let mvis = mnode.get(self.ctx.files).vis();
                if let Some(msg) = self.ctx.member_vis_err(
                    &self.ctx.type_text(dname),
                    mnode.span(self.ctx.files),
                    name_text,
                    mvis,
                ) {
                    self.ctx.err(sp, msg);
                    return Err(());
                }
                return self
                    .compile_inherent_call(
                        dname,
                        struct_args,
                        rt,
                        mnode,
                        rreg,
                        generics,
                        args,
                        expected,
                        sp,
                    )
                    .map(Some);
            }
            // a used struct (the linkable-structs phase): the exports'
            // inherent rows answer — a plain struct binds the exporter's
            // fn, a generic struct mints the mirror instantiation the
            // owner's unit compiles
            if let Some((ih, midx, subst, dname)) = self.find_foreign_inherent(rt, name) {
                return self
                    .compile_foreign_method_call(
                        ih, midx, &subst, dname, rt, rreg, generics, args, expected, sp,
                    )
                    .map(Some);
            }
            // the carried-member law: a REQUESTER-CARRIED instantiation
            // (an owner-anchored mirror body over a consumer's type)
            // binds through the bound's descriptor — the mirror's
            // ledger row names the type's HOME unit, link unifies it
            // with the real body
            if self.ctx.type_is_carried(rt) && !self.ctx.is_template_param(rt) {
                if let Some(ifaces) = self.env.subst().iter().find_map(|(n, t)| {
                    if *t == rt {
                        self.env.ifaces_of(n.id).map(<[u32]>::to_vec)
                    } else {
                        None
                    }
                }) {
                    let (ptys, ret_ty, decl_iface) =
                        self.iface_member_shape(rt, &ifaces, name, name_sp, sp)?;
                    // the bound's member declares no binders — the gate
                    self.check_method_generics(name_text, 0, &generics)?;
                    // the receiver IS params[0] (the one-signature law):
                    // the site's args exclude it, the pool span does not
                    if args.len() + 1 != ptys.len() {
                        self.ctx.err(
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
                            self.ctx.err(
                                self.ctx.at_any(a.any()),
                                format!(
                                    "argument {} is `{}`, `{}` expected",
                                    i + 1,
                                    self.ctx.type_name(t),
                                    self.ctx.type_name(want)
                                ),
                            );
                        }
                        aregs.push(self.code.last_reg());
                    }
                    let fid = self.mirror_carried(rt, decl_iface, name);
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
                    return Ok(Some(ret_ty));
                }
            }
            // the template window (v22): the receiver is a `#<param>`
            // placeholder row — the bound's descriptor names the member
            // and the resolution MINTS A STUB (the wire's TemplateRow
            // records it; the link-side materialization resolves it
            // against the concrete argument's own surface)
            if self.ctx.is_template_param(rt) {
                let ifaces = self.env.subst().iter().find_map(|(n, t)| {
                    if *t == rt {
                        self.env.ifaces_of(n.id).map(<[u32]>::to_vec)
                    } else {
                        None
                    }
                });
                let Some(ifaces) = ifaces else {
                    self.ctx.err(sp, format!(
                        "`{}` names no interface bound here — a template's bound-member call needs one",
                        self.ctx.type_name(rt)
                    ));
                    return Err(());
                };
                let (ptys, ret_ty, _) = self.iface_member_shape(rt, &ifaces, name, name_sp, sp)?;
                // the bound's member declares no binders — the gate
                self.check_method_generics(name_text, 0, &generics)?;
                // the receiver IS params[0]: the site's args exclude it,
                // the pool span does not
                if args.len() + 1 != ptys.len() {
                    self.ctx.err(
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
                        self.ctx.err(
                            self.ctx.at_any(a.any()),
                            format!(
                                "argument {} is `{}`, `{}` expected",
                                i + 1,
                                self.ctx.type_name(t),
                                self.ctx.type_name(want)
                            ),
                        );
                    }
                    aregs.push(self.code.last_reg());
                }
                let fid =
                    self.ctx
                        .mint_member_stub(rt, rut_ir::Name::new(name, name_text), ptys, ret_ty);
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
                return Ok(Some(ret_ty));
            }
            self.no_method_error(rt, name_text, sp);
            return Err(());
        }
        Ok(None)
    }

    /// The method-call generic-args gate: the site's explicit list
    /// validates against the RESOLVED method's declared binders — more
    /// args than binders errs with the house text at the list's own
    /// span (first spelled arg through last), and every spelled arg
    /// resolves as a TYPE through the same lanes an `x: T` slot rides
    /// (the unknown-name family reports at the arg's own span). Fewer
    /// args than binders rides inference — the unification lanes bind
    /// the rest, and their `cannot infer` diagnostics stay the honesty
    /// gate. The resolved types come back positionally for the
    /// caller's binder zip (one resolution per site: no double
    /// diagnosis).
    pub(crate) fn check_method_generics(
        &mut self,
        name: &str,
        declared: usize,
        generics: &[TyRef],
    ) -> TcResult<Vec<TypeId>> {
        if generics.len() > declared {
            let last_sp = self.ctx.at_any(generics[generics.len() - 1].any());
            let lo = self.ctx.at_any(generics[0].any()).span().lo;
            let hi = last_sp.span().hi;
            self.ctx.err(
                last_sp.range(lo, hi),
                format!(
                    "`{name}` takes {} type argument(s), {} given",
                    declared,
                    generics.len()
                ),
            );
            return Err(());
        }
        Ok(generics.iter().map(|g| self.resolve_type_now(*g)).collect())
    }

    /// The diagnostic for a missing method on a user type. With
    /// conformance declared (the head's impl list), satisfaction
    /// failures speak at their boundary (the instantiation's
    /// `admit_bounds`, the widening site's check) — this is the residue.
    pub(crate) fn no_method_error(&mut self, rt: TypeId, name: &str, sp: ModuleFileSpan) {
        // the quiet-audit law (receiver silence): the poison row never
        // reaches the residue — every caller lane is guarded upstream;
        // this is the belt to the suspenders
        if self.ctx.ty_is_err(rt) {
            return;
        }
        self.ctx.err(
            sp,
            format!("`{}` has no method `{name}`", self.ctx.type_name(rt)),
        );
    }

    /// The used struct whose inherent surface answers `name` on `rt`:
    /// `(row, method index, struct substitution, decl name when
    /// generic)`. The mirror machinery needs the decl name + argument
    /// types for the owner request; a plain struct returns `None` for
    /// both (its fn id rides the export row).
    pub(crate) fn find_foreign_inherent(
        &self,
        rt: TypeId,
        name: IdentId,
    ) -> Option<ForeignInherentHit> {
        let (dname, cargs) = match self.ctx.inst_data.get(&rt) {
            Some((d, args)) => (Some(*d), args.clone()),
            None => (None, vec![]),
        };
        for (i, ih) in self.ctx.foreign_inherents.iter().enumerate() {
            let generic = dname.and_then(|d| self.ctx.foreign_generics.get(&d));
            let hit = ih.target == rt || generic.is_some_and(|g| g.template == ih.target);
            if !hit {
                continue;
            }
            let Some(midx) = ih.methods.iter().position(|m| m.name.id == name) else {
                continue;
            };
            let subst = generic
                .map(|g| {
                    g.params
                        .iter()
                        .cloned()
                        .zip(cargs.iter().cloned())
                        .collect()
                })
                .unwrap_or_default();
            return Some((
                i,
                midx,
                subst,
                generic.map(|_g| dname.expect("generic implies decl name")),
            ));
        }
        None
    }
}

/// The receiver's source name for a diagnostic (`x` for `x.f()`, else
/// `expr`) — used when a primitive method call is rejected.
pub(super) fn recv_name(ctx: &crate::pkg::state::Ctx, recv: ExprRef) -> String {
    match recv {
        ExprRef::Path(ph) => ph
            .get(ctx.ast())
            .segs
            .iter()
            .map(|s| ctx.spelling(s.name).to_string())
            .collect::<Vec<_>>()
            .join("::"),
        _ => "expr".to_string(),
    }
}

/// The call shape a float-member diagnostic spells — `x.sqrt()`,
/// `x.pow(y)`, `x.fma(y, z)` — the arity carried by the shape (the
/// receiver is always spelled `x`; `recv_name` names the real one).
pub(super) fn member_call_shape(_ctx: &crate::pkg::state::Ctx, name: &str, want: usize) -> String {
    let n = name;
    match want {
        0 => format!("x.{n}()"),
        1 => format!("x.{n}(y)"),
        _ => format!("x.{n}(y, z)"),
    }
}
