//! The used-fn call lane: host rows and used fns — the arity and type-parameter checks, and one `Op::Call` at the thunk.

use crate::pkg::body::*;
use crate::pkg::state::TcResult;
use rut_ir::sym;

impl<'a, 'b> FnCompiler<'a, 'b> {
    /// The ONE call lane for a host row or any other used fn (the
    /// compile law): resolve the row's `(params, ret)`, the v36
    /// intrinsic gate, the host future's async split, the engine-backed
    /// mints keyed on the row's own registration name, the arity and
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
        // the v36 linkage flag: a used intrinsic free fn lowers from
        // the compiler's one-home table
        if ef.is_intrinsic {
            if let Some(r) = self.lower_intrinsic_free(name, &args, sp) {
                return r;
            }
            self.build
                .err(sp, format!("`{}` has no intrinsic lowering", ef.name.text));
            return Err(());
        }
        // the host future lane (phase 4): an async host fn's call
        // mints the cold engine-woven frame over `__start`'s state
        // cell — the weave owns the call site
        if ef.is_async {
            if ef.host.is_some() {
                return crate::pkg::body::asyncfn::host::compile_host_async_call(
                    self, name, ef, &args, expected, sp,
                );
            }
            // the crossed rut-owned export (plan10 phase 3): an
            // ordinary Call into the exporter's start wrapper — the
            // wrapper IS the weave's call shape, the driven half
            // stays the exporter's woven body
            return crate::pkg::body::asyncfn::start::compile_crossed_async_call(
                self, name, ef, &args, expected, sp,
            );
        }
        // the engine-backed mints fire at the raw rows' call sites,
        // keyed on the CALLED row's own registration name (`ef.host` —
        // e.g. `futures::__sleep`): the mint derives `{host}_yield` +
        // `{host}_yield.wrap` from it directly. No package name is
        // hard-coded in the compiler — the row declares itself.
        let host = ef.host.as_deref();
        if name == sym::SLEEP_RAW {
            if let Some(host) = host {
                crate::pkg::body::asyncfn::engine::ensure_sleep_future(
                    self.pkg_scope,
                    self.names,
                    self.emit,
                    self.types,
                    self.build,
                    host,
                )?;
            }
        }
        // the structured-competition mints fire at the wrapper's
        // call, keyed on the answer types (compile-time only — the
        // decl rows stay concrete `opaque` wires). `__select2`'s
        // answers derive from the boxed arguments — the same source
        // the engine row reads at runtime (the sealed children) —
        // so the call spelling carries no type arguments;
        // `__select_all` spells its element answer at the call (a
        // cohort's uniformity is the caller's declaration, not
        // derivable past the box). The rows match by well-known id
        // — the same lane `sym::SLEEP_RAW` uses: the caller's
        // interner binds the foreign row and the call from the same
        // table, so the id compare is exact where it runs.
        if name == sym::SELECT2_RAW {
            if !generics.is_empty() {
                self.build.err(
                    sp,
                    "`__select2` takes no type arguments — the answers derive from the boxed futures",
                );
                return Err(());
            }
            let mut answers: Vec<TypeId> = Vec::new();
            for a in &args {
                match self.sealed_answer_ty(*a) {
                    Some(t) => answers.push(t),
                    None => {
                        self.build.err(
                            sp,
                            "`__select2` takes two boxed futures (`opaque(f)`) — the typed surface is futures' `select2`",
                        );
                        return Err(());
                    }
                }
            }
            if answers.len() != 2 {
                self.build.err(
                    sp,
                    "`__select2` takes two boxed futures (`opaque(f)`) — the typed surface is futures' `select2`",
                );
                return Err(());
            }
            if let Some(host) = host {
                crate::pkg::body::asyncfn::engine::ensure_select_future(
                    self.pkg_scope,
                    self.names,
                    self.emit,
                    self.types,
                    self.build,
                    host,
                    answers[0],
                    answers[1],
                    sp,
                )?;
            }
        } else if name == sym::SELECT_ALL_RAW {
            if generics.len() != 1 {
                self.build.err(
                    sp,
                    "`__select_all<T>` takes the cohort's answer type — the typed surface is futures' `select_all`",
                );
                return Err(());
            }
            let resolved: Vec<TypeId> =
                generics.iter().map(|g| self.resolve_type_now(*g)).collect();
            if let Some(host) = host {
                crate::pkg::body::asyncfn::engine::ensure_select_all_future(
                    self.pkg_scope,
                    self.names,
                    self.emit,
                    self.types,
                    self.build,
                    host,
                    resolved[0],
                    sp,
                )?;
            }
        } else if ef.type_params > 0 {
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
            let resolved: Vec<TypeId> =
                generics.iter().map(|g| self.resolve_type_now(*g)).collect();
            if name == sym::COMPLETER_RAW {
                // the completer's engine-backed frame mints at its
                // call, keyed on the answer type and the row's own
                // registration name
                if let Some(host) = host {
                    crate::pkg::body::asyncfn::engine::ensure_completer_future(
                        self.pkg_scope,
                        self.names,
                        self.emit,
                        self.types,
                        self.build,
                        host,
                        resolved[0],
                    )?;
                }
            }
        } else if !generics.is_empty() {
            self.build.err(
                sp,
                format!(
                    "`{}` is a used fn and takes no type arguments",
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
                self.emit(
                    Op::Const {
                        dst: r,
                        k: k as u32,
                    },
                    sp,
                );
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
