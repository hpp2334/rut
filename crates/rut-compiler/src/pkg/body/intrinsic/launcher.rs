//! The launcher rows: typecheck and target recording (lowering emits
//! their `CallNat` ops).

use super::*;
use crate::keyed::NativeEntry;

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

impl<'a, 'b> FnCompiler<'a, 'b> {
    pub(crate) fn run_launcher_entry(
        &mut self,
        e: &'static NativeEntry,
        generics: &[TyRef],
        args: &[ExprRef],
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        let explicit: Vec<TypeId> = generics.iter().map(|g| self.resolve_type_now(*g)).collect();
        self.recorder
            .note_target(crate::keyed::CallTarget::Intrinsic(e.id));
        self.recorder.note_type_args(
            explicit
                .iter()
                .map(|t| self.compile.types.key_of(*t))
                .collect(),
        );
        if e.name != sym::COMPLETER && !explicit.is_empty() {
            self.compile.build.err(
                sp,
                format!(
                    "`{}` takes no explicit type arguments — the futures' types are read off the arguments",
                    self.compile.scope.fn_text(&self.compile.build, e.name)
                ),
            );
            return Err(());
        }
        match e.name {
            id if id == sym::LAUNCH => {
                let _ = self.one_future_arg(args, 1, sp)?;
                Ok(TY_NIL)
            }
            id if id == sym::ABORT => {
                let _ = self.one_future_arg(args, 1, sp)?;
                Ok(TY_BOOL)
            }
            id if id == sym::SLEEP => {
                if args.len() != 1 {
                    self.compile.build.err(sp, "sleep(ms) takes one argument");
                    return Err(());
                }
                let t = self.compile_expr(args[0], Some(TY_U32))?;
                if !self.widens(t, TY_U32) && !self.compile.types.is_err(t) {
                    self.compile.build.err(
                        sp,
                        format!("sleep takes a `u32` — found `{}`", self.ty_name(t)),
                    );
                    return Err(());
                }
                Ok(TypeComposing::future(TY_NIL)
                    .intern(&mut self.compile.types, &mut self.compile.names))
            }
            id if id == sym::RACE2 => {
                let _ = self.one_future_arg(args, 2, sp)?;
                let _ = self.one_future_arg(&args[1..], 1, sp)?;
                Ok(TypeComposing::future(TY_U32)
                    .intern(&mut self.compile.types, &mut self.compile.names))
            }
            id if id == sym::RACE_ALL => {
                if args.len() != 1 {
                    self.compile
                        .build
                        .err(sp, "race_all(futs) takes one cohort");
                    return Err(());
                }
                let t = self.compile_expr(args[0], None)?;
                let elem_ok = match self.compile.types.table().kind(t) {
                    TyKind::Array { elem } => {
                        matches!(
                            self.compile.types.table().kind(*elem),
                            TyKind::Future { .. }
                        )
                    }
                    _ => false,
                };
                if !elem_ok && !self.compile.types.is_err(t) {
                    self.compile.build.err(
                        sp,
                        format!(
                            "race_all takes a `[Future<T>]` cohort — found `{}`",
                            self.ty_name(t)
                        ),
                    );
                    return Err(());
                }
                Ok(TypeComposing::future(TY_U32)
                    .intern(&mut self.compile.types, &mut self.compile.names))
            }
            id if id == sym::COMPLETER => {
                if explicit.len() != 1 {
                    self.compile.build.err(
                        sp,
                        format!(
                            "`completer<T>()` takes exactly one type argument — the minted future's element, {} given",
                            explicit.len()
                        ),
                    );
                    return Err(());
                }
                if !args.is_empty() {
                    self.compile.build.err(sp, "completer() takes no arguments");
                    return Err(());
                }
                Ok(TypeComposing::future(explicit[0])
                    .intern(&mut self.compile.types, &mut self.compile.names))
            }
            id if id == sym::RESOLVE => {
                if args.len() != 2 {
                    self.compile
                        .build
                        .err(sp, "resolve(f, v) takes the future and its answer");
                    return Err(());
                }
                let fty = self.one_future_arg(args, 2, sp)?;
                let elem = self.compile.types.future_elem(fty).unwrap_or(TY_NIL);
                let t = self.compile_expr(args[1], Some(elem))?;
                if !self.widens(t, elem) && !self.compile.types.is_err(t) {
                    self.compile.build.err(
                        sp,
                        format!(
                            "resolve's answer is `{}` — found `{}`",
                            self.ty_name(elem),
                            self.ty_name(t)
                        ),
                    );
                    return Err(());
                }
                Ok(TY_BOOL)
            }
            _ => unreachable!("run_launcher_entry on a non-launcher row"),
        }
    }

    fn one_future_arg(
        &mut self,
        args: &[ExprRef],
        n: usize,
        sp: ModuleFileSpan,
    ) -> TcResult<TypeId> {
        if args.len() != n {
            self.compile
                .build
                .err(sp, "call arity: the launcher row's signature is fixed");
            return Err(());
        }
        let t = self.compile_expr(args[0], None)?;
        if !matches!(self.compile.types.table().kind(t), TyKind::Future { .. })
            && !self.compile.types.is_err(t)
        {
            self.compile.build.err(
                sp,
                format!(
                    "the launcher takes a `Future<..>` — found `{}`",
                    self.ty_name(t)
                ),
            );
            return Err(());
        }
        Ok(t)
    }
}
