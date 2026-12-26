//! The host future lane: the host thunks and the host future call
//! site. A `host async function`'s rows are the `__start` /
//! `__yield` / `__take` / `__cancel` family the embedder registers
//! (`rut_vm::register_async!` under the ONE registration name the decl
//! surface carries); the call site calls `__start` (the answer IS the
//! state cell) and mints the RUNNING engine future over it with ONE
//! `Op::HostFuture` — the engine polls `__yield`, marshals through
//! `__take`, aborts through `__cancel`.

use super::*;
use crate::pkg::state::TypeComposing;

/// A `HostThunk` inst's FuncCode — ONE table lookup. A DECLARED local
/// row (the unit lay's `host_sig` records) and the intrinsic table's
/// native rows (v36) share the one signature home: the lay records the
/// former and an intrinsic call site mints the latter under the same
/// door, so both land as the bodyless `FuncCode` whose `host` names
/// the registration string the embedder binds. A key in neither table
/// (a thunk the lay never saw) keeps the code its own mint already
/// wrote.
pub(crate) fn compile_host_thunk<'a>(
    build: &mut Build<'a, '_>,
    fid: u32,
    thunk_name: rut_ir::Name,
) -> TcResult<()> {
    // the registration key is a STRING (the embedder's binding name)
    let key: Box<str> = thunk_name.text;
    // the one signature home: a declared local row (recorded at the
    // lay) or the intrinsic table's native row (recorded at its first
    // lowering) — the same bodyless `FuncCode` either way
    if let Some((params, ret)) = build.host_sig(&key) {
        build.place(
            fid,
            rut_ir::program::FuncCode {
                name: key.clone(),
                regs: vec![],
                params,
                ret,
                n_captures: 0,
                argv: vec![],
                labels: vec![],
                code: vec![],
                spans: vec![],
                pos: vec![],
                host: Some(key),
            },
        );
    }
    Ok(())
}

/// The async host call site (`compile_foreign_call`'s `is_async` arm,
/// the `host.is_some()` split): compile the args against the row's
/// declared params, `Op::Call` the `__start` row (its answer IS the
/// state cell), then ONE `Op::HostFuture` mints the RUNNING future
/// over the cell and its three rows. The call's value is the future,
/// typed `Future<ef.ret>`.
pub(crate) fn compile_host_async_call(
    c: &mut FnCompiler,
    name: IdentId,
    ef: &crate::pkg::scope::ForeignFn,
    args: &[ExprRef],
    _expected: Option<TypeId>,
    sp: ModuleFileSpan,
) -> TcResult<TypeId> {
    let sp_lo = sp;
    // the registration name is the row family's ONE source of truth —
    // it rides the decl surface (`ExportedFn::host`)
    let Some(host) = ef.host.clone() else {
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
    let mut aregs = Vec::new();
    for (i, a) in args.iter().enumerate() {
        let t = c.compile_expr(*a, Some(ef.params[i]))?;
        if !c.widens(t, ef.params[i]) {
            c.build.err(
                c.at_any(a.any()),
                format!(
                    "argument {} is `{}`, `{}` expected",
                    i + 1,
                    c.types.name(t),
                    c.types.name(ef.params[i])
                ),
            );
        }
        aregs.push(c.code.last_reg());
    }
    // the four bodyless host thunks (`FnKey::HostThunk` — idempotent
    // per registration name; the minted FuncCode's NAME is the
    // registered row name, the join resolves `host` by it)
    let row = |c: &mut FnCompiler, suffix: &str, params: Vec<TypeId>, ret: TypeId| -> u32 {
        let text: Box<str> = format!("{host}{suffix}").into();
        let id = crate::pkg::state::intern(c.names, &text);
        let fid = crate::pkg::mono::ensure_inst(
            c.pkg_scope,
            c.types,
            c.build,
            Inst {
                key: FnKey::HostThunk(rut_ir::Name::new(id, text.clone())),
                subst: vec![],
                iface_origins: vec![],
            },
        );
        c.build.place(
            fid,
            rut_ir::program::FuncCode {
                name: text.clone(),
                regs: params.clone(),
                params,
                ret,
                n_captures: 0,
                argv: vec![],
                labels: vec![],
                code: vec![],
                spans: vec![],
                pos: vec![],
                host: Some(text),
            },
        );
        fid
    };
    let start_fid = row(c, "__start", ef.params.clone(), TY_OPAQUE);
    let poll = row(c, "__yield", vec![TY_OPAQUE], TY_I32);
    let take = row(c, "__take", vec![TY_OPAQUE], ef.ret);
    let cancel = row(c, "__cancel", vec![TY_OPAQUE], TY_NIL);
    let _ = name;
    // the crossing: `__start(args..)` answers the state cell (opaque)
    let cell = c.new_reg(TY_OPAQUE);
    {
        let (argv_off, argc) = c.pool_args(&aregs);
        c.emit(
            Op::Call {
                func: start_fid,
                argv_off,
                argc,
                dst: cell,
            },
            sp_lo,
        );
    }
    // the mint: ONE op — the future runs on the host rows, typed
    // `Future<ef.ret>`
    let fut_ty = TypeComposing::future(ef.ret).intern(c.types, c.names);
    let dst = c.new_reg(fut_ty);
    c.emit(
        Op::HostFuture {
            dst,
            cell,
            poll,
            take,
            cancel,
        },
        sp_lo,
    );
    c.code.set_last_reg(dst);
    Ok(fut_ty)
}
