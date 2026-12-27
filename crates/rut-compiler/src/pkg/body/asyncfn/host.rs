//! The host future lane: the host thunks and the host future call
//! site. A `host async function`'s rows are the `__start` /
//! `__yield` / `__take` / `__cancel` family the embedder registers
//! (`rut_vm::register_async!` under the ONE registration name the decl
//! surface carries); the call site resolves the host target and
//! records the call facts for lowering, which calls `__start` (the
//! answer IS the state cell) and mints the RUNNING engine future over
//! it with ONE `HostFuture` — the engine polls `__yield`, marshals
//! through `__take`, aborts through `__cancel`.

use super::*;
use crate::pkg::state::TypeComposing;

/// The async host call site (`compile_foreign_call`'s `is_async` arm,
/// the `host.is_some()` split): typecheck the arguments against the
/// row's declared params and record the host target; lowering emits
/// `Call __start` plus `HostFuture`.
pub(crate) fn compile_host_async_call(
    c: &mut FnCompiler,
    name: IdentId,
    ef: &crate::pkg::scope::ForeignFn,
    args: &[ExprRef],
    _expected: Option<TypeId>,
    sp: ModuleFileSpan,
) -> TcResult<TypeId> {
    let _ = name;
    let Some(_host) = ef.host.clone() else {
        c.build.err(
            sp,
            format!(
                "`{}` is an async host function, but its export row carries no registration name — only declared host rows can cross async",
                ef.name.text
            ),
        );
        return Err(());
    };
    if args.len() != ef.params.len() {
        c.build.err(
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
        let t = c.compile_expr(*a, Some(ef.params[i]))?;
        if !c.widens(t, ef.params[i]) {
            c.build.err(
                c.at_any(a.any()),
                format!(
                    "argument {} is `{}`, `{}` expected",
                    i + 1,
                    c.ty_name(t),
                    c.ty_name(ef.params[i])
                ),
            );
        }
    }
    let decl = c.foreign_decl(ef.decl.clone(), &ef.name.text, sp)?;
    c.recorder.note_target(crate::keyed::CallTarget::Host {
        decl,
        type_args: Vec::new(),
        is_async: true,
    });
    c.recorder.note_async(true);
    let params: Vec<crate::keyed::TypeKey> = ef.params.iter().map(|t| c.types.key_of(*t)).collect();
    c.recorder.note_host_family(params, c.types.key_of(ef.ret));
    let fut_ty = TypeComposing::future(ef.ret).intern(c.types, c.names);
    Ok(fut_ty)
}
