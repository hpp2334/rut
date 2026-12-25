//! The call dispatch: the function-value call and its sealed-argument finish.

use crate::pkg::body::*;
use crate::pkg::state::TcResult;

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    pub(crate) fn compile_call(
        &mut self,
        node: ExprRef,
        callee: ExprRef,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let _ = node;
        // fn-typed local call: `f(x)` where f is a param/local of fn type
        if let ExprRef::Path(cph) = callee {
            let segs = cph.get(self.ast()).segs.clone();
            if segs.len() == 1 && self.fn_scope.lookup(segs[0].name.ident).is_some() {
                let ft = self.compile_expr(callee, None)?;
                // the callee never peels: `f(x)` on a `?fn` demands
                // the assert (`f!(x)`) — the erased-program lane
                // spells it at the call
                self.demand_assert(ft, sp)?;
                // the check's placeholder world: calling a `#<param>`
                // value defers to the instantiating compile
                if self.placeholder_head(ft) {
                    for a in &args {
                        let _ = self.compile_expr(*a, None)?;
                    }
                    let dst = self.new_reg(ft);
                    self.emit(Op::ConstRaw { dst, bits: 0 }, sp);
                    return Ok(ft);
                }
                match self.types.table().kind(ft).clone() {
                    TyKind::Fn { .. } => {
                        let freg = self.code.last_reg();
                        return self.finish_call_fn(freg, args, expected, sp);
                    }
                    _ if self.types.is_err(ft) => {
                        // the quiet-audit law: a poison-typed callee
                        // calls nothing and diagnoses nothing — the
                        // failed annotation already diagnosed
                        return Err(());
                    }
                    _ => {
                        self.build
                            .err(sp, format!("`{}` is not callable", self.types.name(ft)));
                        return Err(());
                    }
                }
            }
            return self.compile_path_call(segs, args, expected, sp);
        }
        // fn-typed value call: `f(x)` where f: fn(T) -> U — the same
        // law: a `?fn` callee demands the assert (`f!(x)`)
        let ft = self.compile_expr(callee, None)?;
        self.demand_assert(ft, sp)?;
        // the check's placeholder world: calling a `#<param>` value
        // defers to the instantiating compile
        if self.placeholder_head(ft) {
            for a in &args {
                let _ = self.compile_expr(*a, None)?;
            }
            let dst = self.new_reg(ft);
            self.emit(Op::ConstRaw { dst, bits: 0 }, sp);
            return Ok(ft);
        }
        match self.types.table().kind(ft).clone() {
            TyKind::Fn { .. } => {
                let freg = self.code.last_reg();
                self.finish_call_fn(freg, args, expected, sp)
            }
            _ if self.types.is_err(ft) => {
                // the quiet-audit law: a poison-typed callee is silent
                // (see the local arm above)
                Err(())
            }
            _ => {
                self.build
                    .err(sp, format!("`{}` is not callable", self.types.name(ft)));
                Err(())
            }
        }
    }

    pub(crate) fn finish_call_fn(
        &mut self,
        freg: u16,
        args: Vec<ExprRef>,
        _expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let (ptys, ret) = match self.types.table().kind(self.code.ty_of(freg)).clone() {
            TyKind::Fn { params, ret } => (params, ret),
            TyKind::Err => {
                // the quiet-audit law: a poison-typed function value is silent
                return Err(());
            }
            _ => {
                self.build.err(sp, "not a function value");
                return Err(());
            }
        };
        // trailing captures are not callable args
        let declared = ptys.len();
        if args.len() != declared {
            self.build.err(
                sp,
                format!("call arity: {} args for {} params", args.len(), declared),
            );
            return Err(());
        }
        let mut aregs = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let t = self.compile_expr(*a, Some(ptys[i]))?;
            if !self.widens_val(*a, t, ptys[i]) {
                self.build.err(
                    self.at_any(a.any()),
                    format!(
                        "argument {} is `{}`, `{}` expected",
                        i + 1,
                        self.types.name(t),
                        self.types.name(ptys[i])
                    ),
                );
            }
            aregs.push(self.code.last_reg());
        }
        let dst = if ret == TY_NIL {
            None
        } else {
            Some(self.new_reg(ret))
        };
        {
            let (argv_off, argc) = self.pool_args(&(aregs));
            self.emit(
                Op::CallFn {
                    fval: freg,
                    argv_off,
                    argc,
                    dst: opt_reg(dst),
                },
                sp,
            );
        }
        Ok(ret)
    }
}
