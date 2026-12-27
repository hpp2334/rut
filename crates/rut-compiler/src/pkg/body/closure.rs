//! The lambda expression: parameter and return resolution, and the child
//! body typechecked under a frame pushed on the same compiler.

use super::*;
use crate::pkg::state::TypeComposing;

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn compile_lambda(
        &mut self,
        lambda_node: InFile<Handle<LambdaNode>>,
        params: Vec<ParamRef>,
        ret: Option<TyRef>,
        body: ExprRef,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let m = self.recorder.mark();
        let ty = match self.compile_lambda_inner(lambda_node, params, ret, body, expected, sp) {
            Ok(t) => t,
            Err(e) => {
                self.recorder.abort(m);
                return Err(e);
            }
        };
        let child = self
            .recorder
            .take_lambda_child()
            .expect("lambda child noted");
        let kind = crate::typed::Kind::Lambda { child };
        self.recorder.node(kind, self.types.key_of(ty), m, sp);
        Ok(ty)
    }

    fn compile_lambda_inner(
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
        let lambda_sp = lambda_node.span(self.pkg_scope.files());
        let child_env = TyEnv::new(
            self.pkg_scope,
            self.names,
            self.inputs,
            self.hosts,
            self.types,
            self.build,
            TyEnvIn {
                subst: self.env.subst().to_vec(),
                self_ty: None,
                current_struct: None,
                bounds: Vec::new(),
                is_async: false,
                block_infer: false,
            },
        );
        let save = self.enter_child(child_env, lambda_sp.range(0, 0), lambda_node.file);
        let outcome: TcResult<()> = (|| {
            for (i, p) in params.iter().enumerate() {
                if let ParamRef::Param(ph) = *p {
                    let name = self.ir_name(ph.get(self.ast()).name);
                    let ty = ptys[i];
                    let b = self.fn_scope.bind(name.clone(), ty, false, Vec::new());
                    self.recorder.bind(b, name, self.types.key_of(ty));
                    self.recorder.note_param(b, self.types.key_of(ty));
                }
            }
            self.env.set_ret(ret_ty);
            if let Some(block) = body.as_block() {
                let tail_ty = self.compile_block_value(block, Some(ret_ty))?;
                if let Some(t) = tail_ty {
                    self.check_body_tail(block, t, ret_ty);
                }
                if !self.recorder.terminated() && ret_ty != TY_NIL && !self.types.is_err(ret_ty) {
                    self.build.err(
                        self.at(block),
                        format!(
                            "missing return: `lambda` is `-> {}` but a path reaches the end of the body",
                            self.ty_name(ret_ty)
                        ),
                    );
                }
            } else {
                let t = self.compile_expr(body, Some(ret_ty))?;
                if t != ret_ty
                    && !self.types.is_err(t)
                    && !self.types.is_err(ret_ty)
                    && !self.placeholder_mentions(t)
                    && !self.placeholder_mentions(ret_ty)
                {
                    self.build.err(
                        self.at_any(body.any()),
                        format!(
                            "lambda returns `{}` but is typed `{}`",
                            self.ty_name(t),
                            self.ty_name(ret_ty)
                        ),
                    );
                }
            }
            Ok(())
        })();
        let recorder = self.leave_child(save);
        outcome?;
        let ir = self.finish_child_ir(recorder, ret_ty).ok_or(())?;
        let node = self
            .pkg_scope
            .node_key(lambda_node.file, lambda_node.value.any());
        let child = crate::typed::ChildIr {
            node,
            ir: Box::new(ir),
        };
        self.recorder.note_lambda_child(child);
        // the exported fn type spells the DECLARED params only — the
        // capture tail is ABI, never type-checked against
        let fty = TypeComposing::fn_(ptys, ret_ty).intern(self.types, self.names);
        let _ = sp;
        Ok(fty)
    }
}
