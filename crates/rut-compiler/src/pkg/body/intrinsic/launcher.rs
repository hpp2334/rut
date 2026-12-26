//! The launcher rows' lowering — the engine's own async vocabulary,
//! capability-gated in `builtin::launcher` (the parked-stack law): each
//! of the seven rows lowers to ONE `Op::CallNat`. The declared
//! signatures live in `builtin`'s `launcher` module — the checks here
//! are the lowerings' own (arity, the Future kinds, `completer`'s one
//! explicit type argument).

use super::api::Entry;
use super::*;

/// Is `name` a launcher row (the parked-stack law's `Op::CallNat`
/// family)? `Some(nat)` for the seven; `None` for every other entry.
pub(super) fn launcher_native(name: IdentId) -> Option<rut_ir::ops::Nat> {
    let nat = if name == sym::LAUNCH {
        rut_ir::ops::Nat::FutureLaunch
    } else if name == sym::ABORT {
        rut_ir::ops::Nat::FutureAbort
    } else if name == sym::SLEEP {
        rut_ir::ops::Nat::Sleep
    } else if name == sym::RACE2 {
        rut_ir::ops::Nat::Race2
    } else if name == sym::RACE_ALL {
        rut_ir::ops::Nat::RaceAll
    } else if name == sym::COMPLETER {
        rut_ir::ops::Nat::CompleterNew
    } else if name == sym::RESOLVE {
        rut_ir::ops::Nat::CompleterResolve
    } else {
        return None;
    };
    Some(nat)
}

impl<'a, 'b, 'r> FnCompiler<'a, 'b, 'r> {
    pub(crate) fn run_launcher_entry(
        &mut self,
        e: &'static Entry,
        generics: &[TyRef],
        args: &[ExprRef],
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        // the type arguments: every row reads the futures' types off
        // the arguments — only `completer` spells one explicitly
        // (its future has no argument to read).
        let explicit: Vec<TypeId> = generics.iter().map(|g| self.resolve_type_now(*g)).collect();
        if e.name != sym::COMPLETER && !explicit.is_empty() {
            self.build.err(
                sp,
                format!(
                    "`{}` takes no explicit type arguments — the futures' types are read off the arguments",
                    self.pkg_scope.fn_text(e.name)
                ),
            );
            return Err(());
        }
        let emit_nat = |c: &mut Self,
                        nat: rut_ir::ops::Nat,
                        recv: u16,
                        extra: &[u16],
                        dst_ty: TypeId,
                        dst: bool,
                        sp: ModuleFileSpan| {
            if dst {
                let d = c.new_reg(dst_ty);
                let (argv_off, argc) = c.pool_args(extra);
                c.emit(
                    Op::CallNat {
                        nat,
                        recv,
                        argv_off,
                        argc,
                        dst: d,
                    },
                    sp,
                );
                c.code.set_last_reg(d);
            } else {
                let (argv_off, argc) = c.pool_args(extra);
                c.emit(
                    Op::CallNat {
                        nat,
                        recv,
                        argv_off,
                        argc,
                        dst: NOREG,
                    },
                    sp,
                );
            }
        };
        match e.name {
            id if id == sym::LAUNCH => {
                // `launch<T>(f: Future<T>) -> nil` — one arg, a Future
                let (f, _) = self.one_future_arg(args, 1, sp)?;
                emit_nat(
                    self,
                    rut_ir::ops::Nat::FutureLaunch,
                    f,
                    &[],
                    TY_NIL,
                    false,
                    sp,
                );
                Ok(TY_NIL)
            }
            id if id == sym::ABORT => {
                // `abort<T>(f: Future<T>) -> bool` — one arg, a Future
                let (f, _) = self.one_future_arg(args, 1, sp)?;
                emit_nat(
                    self,
                    rut_ir::ops::Nat::FutureAbort,
                    f,
                    &[],
                    TY_BOOL,
                    true,
                    sp,
                );
                Ok(TY_BOOL)
            }
            id if id == sym::SLEEP => {
                // `sleep(ms: u32) -> Future<nil>` — one arg widening to u32
                if args.len() != 1 {
                    self.build.err(sp, "sleep(ms) takes one argument");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_U32))?;
                if !self.widens(t, TY_U32) && !self.types.is_err(t) {
                    self.build.err(
                        sp,
                        format!("sleep takes a `u32` — found `{}`", self.types.name(t)),
                    );
                    return Err(());
                }
                let ms = self.code.last_reg();
                let fut = TypeComposing::future(TY_NIL).intern(self.types, self.names);
                emit_nat(self, rut_ir::ops::Nat::Sleep, ms, &[], fut, true, sp);
                Ok(fut)
            }
            id if id == sym::RACE2 => {
                // `race2<T, U>(a: Future<T>, b: Future<U>) -> Future<u32>`
                let (a, _) = self.one_future_arg(args, 2, sp)?;
                let (b, _) = self.one_future_arg(&args[1..], 1, sp)?;
                let fut = TypeComposing::future(TY_U32).intern(self.types, self.names);
                emit_nat(self, rut_ir::ops::Nat::Race2, a, &[b], fut, true, sp);
                Ok(fut)
            }
            id if id == sym::RACE_ALL => {
                // `race_all<T>(futs: [Future<T>]) -> Future<u32>` — one
                // arg of kind Array whose element is a Future
                if args.len() != 1 {
                    self.build.err(sp, "race_all(futs) takes one cohort");
                    return Err(());
                }
                let t = self.compile_expr(args[0], None)?;
                let elem_ok = match self.types.table().kind(t) {
                    TyKind::Array { elem } => {
                        matches!(self.types.table().kind(*elem), TyKind::Future { .. })
                    }
                    _ => false,
                };
                if !elem_ok && !self.types.is_err(t) {
                    self.build.err(
                        sp,
                        format!(
                            "race_all takes a `[Future<T>]` cohort — found `{}`",
                            self.types.name(t)
                        ),
                    );
                    return Err(());
                }
                let cohort = self.code.last_reg();
                let fut = TypeComposing::future(TY_U32).intern(self.types, self.names);
                emit_nat(self, rut_ir::ops::Nat::RaceAll, cohort, &[], fut, true, sp);
                Ok(fut)
            }
            id if id == sym::COMPLETER => {
                // `completer<T>() -> Future<T>` — no args; exactly ONE
                // explicit type argument (the future has no argument
                // to read its element off)
                if explicit.len() != 1 {
                    self.build.err(
                        sp,
                        format!(
                            "`completer<T>()` takes exactly one type argument — the minted future's element, {} given",
                            explicit.len()
                        ),
                    );
                    return Err(());
                }
                if !args.is_empty() {
                    self.build.err(sp, "completer() takes no arguments");
                    return Err(());
                }
                let fut = TypeComposing::future(explicit[0]).intern(self.types, self.names);
                emit_nat(
                    self,
                    rut_ir::ops::Nat::CompleterNew,
                    NOREG,
                    &[],
                    fut,
                    true,
                    sp,
                );
                Ok(fut)
            }
            id if id == sym::RESOLVE => {
                // `resolve<T>(f: Future<T>, v: T) -> bool` — `f` a
                // Future; `v` compiles under the element and widens to it
                if args.len() != 2 {
                    self.build
                        .err(sp, "resolve(f, v) takes the future and its answer");
                    return Err(());
                }
                let (f, fty) = self.one_future_arg(args, 2, sp)?;
                let elem = self.types.future_elem(fty).unwrap_or(TY_NIL);
                let t = self.compile_expr(args[1], Some(elem))?;
                if !self.widens(t, elem) && !self.types.is_err(t) {
                    self.build.err(
                        sp,
                        format!(
                            "resolve's answer is `{}` — found `{}`",
                            self.types.name(elem),
                            self.types.name(t)
                        ),
                    );
                    return Err(());
                }
                let v = self.code.last_reg();
                emit_nat(
                    self,
                    rut_ir::ops::Nat::CompleterResolve,
                    f,
                    &[v],
                    TY_BOOL,
                    true,
                    sp,
                );
                Ok(TY_BOOL)
            }
            _ => unreachable!("run_launcher_entry on a non-launcher row"),
        }
    }

    /// Compile one argument and require it to be a `Future<..>`;
    /// answers the register and the future's own type.
    fn one_future_arg(
        &mut self,
        args: &[ExprRef],
        n: usize,
        sp: ModuleFileSpan,
    ) -> TcResult<(u16, TypeId)> {
        if args.len() != n {
            self.build
                .err(sp, "call arity: the launcher row's signature is fixed");
            return Err(());
        }
        let t = self.compile_expr(args[0], None)?;
        if !matches!(self.types.table().kind(t), TyKind::Future { .. }) && !self.types.is_err(t) {
            self.build.err(
                sp,
                format!(
                    "the launcher takes a `Future<..>` — found `{}`",
                    self.types.name(t)
                ),
            );
            return Err(());
        }
        Ok((self.code.last_reg(), t))
    }
}
