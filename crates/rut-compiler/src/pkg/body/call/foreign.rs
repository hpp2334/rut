//! The imported-function call lane: host rows and imported functions — the arity and type-parameter checks and the resolved call target.

use crate::pkg::body::*;
use crate::pkg::state::TcResult;

use crate::keyed::NodeKey;
impl<'a, 'b> FnCompiler<'a, 'b> {
    /// The ONE call lane for a host row or any other imported function (the
    /// compile law): resolve the row's `(params, ret)`, the v36
    /// intrinsic gate, the async splits (a host future's mint over the
    /// `__start` cell; a crossed rut-owned export is an ordinary
    /// `make_future` over the linked body), the arity and
    /// type-parameter checks, one linked type id per declared type
    /// parameter prepended to the argv, and records the thunk call.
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
            for (i, a) in args.iter().enumerate() {
                let t = self.compile_expr(*a, Some(ef.params[i]))?;
                if !self.widens_val(*a, t, ef.params[i]) {
                    self.build.err(
                        self.at_any(a.any()),
                        format!(
                            "argument {} is `{}`, `{}` expected",
                            i + 1,
                            self.ty_name(t),
                            self.ty_name(ef.params[i])
                        ),
                    );
                }
            }
            let decl = self.foreign_decl(ef.decl.clone(), &ef.name.text, sp)?;
            self.recorder.note_target(crate::keyed::CallTarget::Free {
                decl,
                type_args: Vec::new(),
            });
            self.recorder.note_async(true);
            return Ok(crate::pkg::body::asyncfn::call::make_future(self, ef.ret));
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
        let mut type_args: Vec<crate::keyed::TypeKey> = Vec::new();
        // the declared type parameters cross FIRST: one linked type
        // id per parameter, ahead of every value argument
        if ef.type_params > 0 {
            for g in &generics {
                let t = self.resolve_type_now(*g);
                type_args.push(self.types.key_of(t));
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
                        self.ty_name(t),
                        self.ty_name(ef.params[i])
                    ),
                );
            }
        }
        let decl = self.foreign_decl(ef.decl.clone(), &ef.name.text, sp)?;
        if ef.host.is_some() {
            self.recorder.note_target(crate::keyed::CallTarget::Host {
                decl,
                type_args,
                is_async: false,
            });
        } else {
            self.recorder
                .note_target(crate::keyed::CallTarget::Free { decl, type_args });
        }
        self.recorder.note_async(false);
        Ok(ef.ret)
    }

    pub(crate) fn foreign_decl(
        &mut self,
        decl: Option<NodeKey>,
        what: &str,
        sp: ModuleFileSpan,
    ) -> TcResult<NodeKey> {
        match decl {
            Some(d) => Ok(d),
            None => {
                self.build.err(
                    sp,
                    format!("foreign declaration `{what}` carries no node key"),
                );
                Err(())
            }
        }
    }
}
