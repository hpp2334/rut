//! The imported-function call lane: host rows and imported functions — the arity and type-parameter checks, and one `Op::Call` at the thunk.

use crate::pkg::body::*;
use crate::pkg::state::TcResult;

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    /// The ONE call lane for a host row or any other imported function (the
    /// compile law): resolve the row's `(params, ret)`, the v36
    /// intrinsic gate, the async splits (a host future's mint over the
    /// `__start` cell; a crossed rut-owned export is an ordinary
    /// `make_future` over the linked body), the arity and
    /// type-parameter checks, one linked type id per declared type
    /// parameter prepended to the argv, and `Op::Call` at the thunk.
    /// A local call passes the unit-local fid; a consumer call the
    /// packed `(row_scope, local)` — the boot join binds both through
    /// the thunk's `host`.
    pub(crate) fn compile_foreign_call(
        &mut self,
        name: IdentId,
        ef: &crate::pkg::scope::ForeignFn,
        generics: Vec<TyRef>,
        args: Vec<ExprRef>,
        expected: Option<TypeId>,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // the v36 linkage flag: a used intrinsic free function lowers from
        // the compiler's one-home table
        if ef.is_intrinsic {
            if let Some(r) = self.lower_intrinsic_free(name, &generics, &args, sp) {
                return r;
            }
            self.build
                .err(sp, format!("`{}` has no intrinsic lowering", ef.name.text));
            return Err(());
        }
        // the async splits: a host async function's call mints the
        // engine future over `__start`'s state cell; a crossed
        // rut-owned export is an ordinary `make_future` over the
        // linked body — the row IS the body's own export now (the
        // parked-stack law: no start wrapper, no crossed layout)
        if ef.is_async {
            if ef.host.is_some() {
                return crate::pkg::body::asyncfn::host::compile_host_async_call(
                    self, name, ef, &args, expected, sp,
                );
            }
            if args.len() != ef.params.len() {
                self.build.err(
                    sp,
                    format!(
                        "call arity: {} args for {} params",
                        args.len(),
                        ef.params.len()
                    ),
                );
                return Err(());
            }
            let mut aregs = Vec::new();
            for (i, a) in args.iter().enumerate() {
                let t = self.compile_expr(*a, Some(ef.params[i]))?;
                if !self.widens_val(*a, t, ef.params[i]) {
                    self.build.err(
                        self.at_any(a.any()),
                        format!(
                            "argument {} is `{}`, `{}` expected",
                            i + 1,
                            self.types.name(t),
                            self.types.name(ef.params[i])
                        ),
                    );
                }
                aregs.push(self.code.last_reg());
            }
            return Ok(crate::pkg::body::asyncfn::call::make_future(
                self, ef.func, &aregs, ef.ret, sp,
            ));
        }
        if ef.type_params > 0 {
            // the declared type parameters (the host-row type-param
            // law): the call spelling validates their count, the
            // mint rides the call, and the argv LEADS with one
            // linked type id per parameter — the wire row's
            // signature is unchanged (each id crosses as one u32).
            if generics.len() != ef.type_params as usize {
                self.build.err(
                    sp,
                    format!(
                        "`{}` takes {} type argument{}, {} given",
                        ef.name.text,
                        ef.type_params,
                        if ef.type_params == 1 { "" } else { "s" },
                        generics.len()
                    ),
                );
                return Err(());
            }
        } else if !generics.is_empty() {
            self.build.err(
                sp,
                format!(
                    "`{}` is an imported function and takes no type arguments",
                    ef.name.text
                ),
            );
            return Err(());
        }
        if args.len() != ef.params.len() {
            self.build.err(
                sp,
                format!(
                    "call arity: {} args for {} params",
                    args.len(),
                    ef.params.len()
                ),
            );
            return Err(());
        }
        let mut aregs = Vec::new();
        // the declared type parameters cross FIRST: one linked type
        // id per parameter, ahead of every value argument
        if ef.type_params > 0 {
            for g in &generics {
                let t = self.resolve_type_now(*g);
                let k = self.konst(ConstVal::TypeId(t));
                let r = self.new_reg(TY_U32);
                self.emit(Op::Const { dst: r, k }, sp);
                aregs.push(r);
            }
        }
        for (i, a) in args.iter().enumerate() {
            let t = self.compile_expr(*a, Some(ef.params[i]))?;
            if !self.widens_val(*a, t, ef.params[i]) {
                self.build.err(
                    self.at_any(a.any()),
                    format!(
                        "argument {} is `{}`, `{}` expected",
                        i + 1,
                        self.types.name(t),
                        self.types.name(ef.params[i])
                    ),
                );
            }
            aregs.push(self.code.last_reg());
        }
        let dst = if ef.ret == TY_NIL {
            None
        } else {
            Some(self.new_reg(ef.ret))
        };
        {
            let (argv_off, argc) = self.pool_args(&(aregs));
            self.emit(
                Op::Call {
                    func: ef.func,
                    argv_off,
                    argc,
                    dst: opt_reg(dst),
                },
                sp,
            );
        }
        Ok(ef.ret)
    }
}
