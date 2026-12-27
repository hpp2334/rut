//! The call dispatch: the function-value call and its sealed-argument finish.

use crate::pkg::body::*;
use crate::pkg::state::TcResult;

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn compile_call(
        &mut self,
        node: ExprRef,
        callee: ExprRef,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let m = self.recorder.mark();
        let ty = match self.compile_call_inner(node, callee, args, expected, sp) {
            Ok(t) => t,
            Err(e) => {
                self.recorder.abort(m);
                return Err(e);
            }
        };
        let ch = self.recorder.peek_children(m);
        let target = self
            .recorder
            .take_target()
            .expect("every resolved call records its keyed target");
        let facts = self.recorder.take_facts();
        let args_nodes = if matches!(target, crate::keyed::CallTarget::FnValue { .. }) {
            ch.get(1..).unwrap_or(&[]).to_vec()
        } else {
            ch.clone()
        };
        let call = crate::typed::CallIr {
            target,
            facts,
            recv: None,
            pre_args: Vec::new(),
            args: args_nodes,
        };
        let kind = crate::typed::Kind::Call { call };
        self.recorder
            .node(kind, self.compile.types.key_of(ty), m, sp);
        Ok(ty)
    }

    fn compile_call_inner(
        &mut self,
        node: ExprRef,
        callee: ExprRef,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let _ = node;
        if let ExprRef::Path(cph) = callee {
            let segs = cph.get(self.ast()).segs.clone();
            if segs.len() == 1 && self.fn_scope.lookup(segs[0].name.ident).is_some() {
                let ft = self.compile_expr(callee, None)?;
                self.demand_assert(ft, sp)?;
                if self.placeholder_head(ft) {
                    if let Some(callee_node) = self.recorder.first_child() {
                        let fn_ty = self.recorder.node_ty(callee_node);
                        self.recorder
                            .note_target(crate::keyed::CallTarget::FnValue {
                                callee: callee_node,
                                fn_ty,
                            });
                    }
                    for a in &args {
                        let _ = self.compile_expr(*a, None)?;
                    }
                    return Ok(ft);
                }
                match self.compile.types.table().kind(ft).clone() {
                    TyKind::Fn { .. } => return self.finish_call_fn(ft, args, expected, sp),
                    _ if self.compile.types.is_err(ft) => return Err(()),
                    _ => {
                        self.compile
                            .build
                            .err(sp, format!("`{}` is not callable", self.ty_name(ft)));
                        return Err(());
                    }
                }
            }
            return self.compile_path_call(segs, args, expected, sp);
        }
        let ft = self.compile_expr(callee, None)?;
        self.demand_assert(ft, sp)?;
        if self.placeholder_head(ft) {
            if let Some(callee_node) = self.recorder.first_child() {
                let fn_ty = self.recorder.node_ty(callee_node);
                self.recorder
                    .note_target(crate::keyed::CallTarget::FnValue {
                        callee: callee_node,
                        fn_ty,
                    });
            }
            for a in &args {
                let _ = self.compile_expr(*a, None)?;
            }
            return Ok(ft);
        }
        match self.compile.types.table().kind(ft).clone() {
            TyKind::Fn { .. } => self.finish_call_fn(ft, args, expected, sp),
            _ if self.compile.types.is_err(ft) => Err(()),
            _ => {
                self.compile
                    .build
                    .err(sp, format!("`{}` is not callable", self.ty_name(ft)));
                Err(())
            }
        }
    }

    pub(crate) fn finish_call_fn(
        &mut self,
        fn_ty: TypeId,
        args: Vec<ExprRef>,
        _expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let (ptys, ret) = match self.compile.types.table().kind(fn_ty).clone() {
            TyKind::Fn { params, ret } => (params, ret),
            TyKind::Err => return Err(()),
            _ => {
                self.compile.build.err(sp, "not a function value");
                return Err(());
            }
        };
        let declared = ptys.len();
        if args.len() != declared {
            self.compile.build.err(
                sp,
                format!("call arity: {} args for {} params", args.len(), declared),
            );
            return Err(());
        }
        for (i, a) in args.iter().enumerate() {
            let t = self.compile_expr(*a, Some(ptys[i]))?;
            if !self.widens_val(*a, t, ptys[i]) {
                self.compile.build.err(
                    self.at_any(a.any()),
                    format!(
                        "argument {} is `{}`, `{}` expected",
                        i + 1,
                        self.ty_name(t),
                        self.ty_name(ptys[i])
                    ),
                );
            }
        }
        if let Some(callee_node) = self.recorder.first_child() {
            let fn_ty = self.recorder.node_ty(callee_node);
            self.recorder
                .note_target(crate::keyed::CallTarget::FnValue {
                    callee: callee_node,
                    fn_ty,
                });
        }
        Ok(ret)
    }
}
