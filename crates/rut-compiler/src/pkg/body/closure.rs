//! The lambda expression: parameter and return resolution, the creation-site capture scan, and the `MakeClosure` mint (the body compiles later, in its instantiation).

use super::*;
use crate::pkg::state::TypeComposing;

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    pub(crate) fn compile_lambda(
        &mut self,
        lambda_node: InFile<Handle<LambdaNode>>,
        params: Vec<ParamRef>,
        ret: Option<TyRef>,
        body: ExprRef,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let (eptys, eret) = match expected.map(|e| self.types.table().kind(e).clone()) {
            Some(TyKind::Fn { params, ret }) => (params, ret),
            _ => (Vec::new(), TY_NIL),
        };
        // param types: annotations first, then the expected function type
        let mut param_tys = Vec::new();
        for (i, p) in params.iter().enumerate() {
            let ty = match *p {
                ParamRef::Param(ph) => match ph.get(self.ast()).ty {
                    Some(t) => self.resolve_type_now(t),
                    None => {
                        if let Some(&t) = eptys.get(i) {
                            t
                        } else {
                            self.build.err(
                                self.at_any(p.any()),
                                "lambda parameter needs a type annotation (or an expected function type)",
                            );
                            TY_I32
                        }
                    }
                },
                _ => {
                    self.build
                        .err(self.at_any(p.any()), "lambdas take no `self`");
                    TY_I32
                }
            };
            param_tys.push(ty);
        }
        let ptys = param_tys;
        let ret_ty = ret.map(|r| self.resolve_type_now(r)).unwrap_or(eret);
        // capture scan: free names that resolve to enclosing locals
        let mut referenced = Vec::new();
        referenced.extend(capture::referenced_names(
            self.pkg_scope,
            self.module(),
            self.names,
            self.emit,
            self.types,
            self.build,
            self.env.subst(),
            body,
        ));
        let lambda_param_names: Vec<IdentId> = params
            .iter()
            .filter_map(|p| match p {
                ParamRef::Param(ph) => Some(ph.get(self.ast()).name.ident),
                _ => None,
            })
            .collect();
        let mut caps: Vec<Capture> = Vec::new();
        let mut cap_regs: Vec<u16> = Vec::new();
        for n in referenced {
            if lambda_param_names.contains(&n) {
                continue;
            }
            if let Some(l) = self.fn_scope.lookup(n).cloned() {
                if l.cell().is_some() {
                    // promoted: pool the SHARED CELL — the closure's
                    // parameter carries the cell handle, reads and
                    // writes route through it, both frames stay linked
                    // for the binding's whole scope
                    caps.push(Capture {
                        name: l.name().clone(),
                        ty: l.ty(),
                        is_const: l.is_const(),
                        cell: l.cell(),
                        origins: l.origins().to_vec(),
                    });
                    cap_regs.push(l.reg());
                } else {
                    // the immediate-slot copy: primitives/nil/fn copy
                    // their slot, ref-headed values cross as handles
                    // (the capture inherits the binding's mutability so
                    // writes through a captured `let mut` stay legal)
                    let cap_reg = self.read_local(&l, sp);
                    caps.push(Capture {
                        name: l.name().clone(),
                        ty: l.ty(),
                        is_const: l.is_const(),
                        cell: None,
                        origins: l.origins().to_vec(),
                    });
                    cap_regs.push(cap_reg);
                }
            }
        }
        // register the synthetic fn: params = declared ++ captures
        let node_id = self.at_any(body.any()).span().lo; // not unique per node —use the node handle instead
        let _ = node_id;
        // the Lambda node id: find it by body —the caller passes parts; the
        // lambda node is the PARENT of body. Store captures keyed by the
        // body node; FnKey::Lambda uses the body node id (unique).
        // record the resolved signature for the body compilation —
        // param/ret types AND the creation site's substitution (the
        // body compiler re-arms its type env from it, so a lambda
        // inside a generic function/method — and any lambda IT creates —
        // resolves annotations against the enclosing generics).
        // Keyed by the INSTANTIATION's fid: one lambda node compiles
        // once per enclosing generic substitution (one body per
        // instantiation), and the
        // node alone would collapse them onto one body — the LAST
        // writer's substitution silently mistyping every other
        // instantiation's closure.
        let inst = crate::pkg::state::Inst {
            key: crate::pkg::state::FnKey::Lambda(self.pkg_scope.in_pkg(lambda_node)),
            subst: self.env.subst().to_vec(),
            iface_origins: vec![],
        };
        let fid = crate::pkg::mono::ensure_inst(self.pkg_scope, self.types, self.build, inst);
        self.build
            .record_lambda_sig(fid, (ptys.clone(), ret_ty, self.env.subst().to_vec()));
        self.build.record_lambda(fid, caps.clone());
        // the exported fn type spells the DECLARED params only — the
        // capture tail is ABI, never type-checked against
        let fty = TypeComposing::fn_(ptys.clone(), ret_ty).intern(self.types, self.names);
        let dst = self.new_reg(fty);
        {
            let (argv_off, argc) = self.pool_args(&cap_regs);
            self.emit(
                Op::MakeClosure {
                    dst,
                    func: fid,
                    argv_off,
                    argc,
                },
                sp,
            );
        }
        Ok(fty)
    }
}
