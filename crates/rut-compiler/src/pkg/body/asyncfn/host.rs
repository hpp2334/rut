//! The host future lane: the host thunks, the `__start` machinery mint, the host call site, and the `Future` wrapper.

use super::mint::HostAsyncLayout;
use super::*;

/// A `HostThunk` inst's FuncCode — ONE table lookup. A DECLARED local
/// row (the unit lay's `host_sig` records) and the intrinsic table's
/// native rows (v36) share the one signature home: the lay records the
/// former and an intrinsic call site mints the latter under the same
/// door, so both land as the bodyless `FuncCode` whose `host` names
/// the registration string the embedder binds. The engine-backed
/// yield pairs (`{host}_yield` + `.wrap`) write their FuncCodes at the
/// MINT (`ensure_sleep_future` / `ensure_engine_yield_pair` — the
/// `ensure_host_async` pattern), so nothing re-derives them here, and
/// a key in neither table (a minted WRAPPER, mostly) keeps the code
/// its mint already wrote.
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

// ---- the host future lane (phase 4): `pub host async function` ----
//
// Calling a host async function mints a COLD engine-woven Future frame whose
// state field holds a HOST cell — the opaque box the `__start` row
// answers (the embedder's `Completer`; the law: `await`
// targets engine-woven futures via the engine-reserved state field).
// There is no compiled body — the frame's `Future::yield` vtable fill
// is the WRAPPER compiled below, which:
//
//   - retires immediately on a re-drive (state already null),
//   - reads the frame's cancelled flag (the weave's cancelled probe
//     data path) and maps it to the `__cancel` arm — the embedder's
//     best-effort abort hook — then retires (the awaiting frame wakes
//     at the re-probe and its cancelled probe runs its drop path),
//   - otherwise calls the `__yield` resumption probe (0 pending /
//     1 ready / 2 failed); nonzero retires the frame and calls
//     `__take` — the answer marshaled onto the heap through a
//     phase-1 return lane, stored in the frame's answer field. A
//     failed answer traps AT THE AWAIT through `__take` (the
//     Completer's fail message rides the trap).
//
// The rows are registered by the embedder with `rut_vm::register_async!`
// under the ONE registration name the decl surface carries (`host` on
// the ForeignFn). No new ops — the wrapper compiles from existing
// vocabulary (GetF/Br/Call/Box/SetF/Ret), so no version bump rode
// this change.

/// Mint the host future machinery of one async host fn (idempotent per
/// foreign fn): the hidden frame type, the `Future<ret>` impl row, the
/// wrapper vtable fill, and the four bodyless host thunks (`__start`/
/// `__yield`/`__take`/`__cancel`) the wrapper and call site dispatch.
pub(crate) fn ensure_host_async(
    scope: &PkgScope,
    names: &mut Interner,
    m: ModuleId,
    types: &mut Types,
    build: &mut Build,
    name: IdentId,
    ef: &crate::pkg::scope::ForeignFn,
) -> TcResult<HostAsyncLayout> {
    // the mint is per (file, fn): two files' same-named bindings are
    // two rows (the per-file law) — each mints its own machinery
    let key = (crate::pkg::scope::Site::Module(m), name);
    if let Some(l) = types.mint_registry().host_layout_of(key) {
        return Ok(l);
    }
    let sp = scope.files().module_file_span(ModuleId::ROOT);
    let ret_ty = ef.ret;
    // the registration name is the row family's ONE source of truth —
    // it rides the decl surface (`ExportedFn::host`)
    let Some(host) = ef.host.clone() else {
        build.err(
            sp,
            format!(
                "`{}` is an async host function, but its export row carries no registration name — only declared host rows can cross async",
                ef.name.text
            ),
        );
        return Err(());
    };
    // the hidden frame type: the engine-reserved layout, the HOST cell
    // in the state field, the answer lane at LOCALS_BASE (host frames
    // carry no body locals)
    let field = |_scope: &PkgScope, _types: &mut Types, name: &str, ty: TypeId| FieldInfo {
        name: rut_ir::Name::new(rut_ir::sym::FRAME, name),
        ty,
        vis: FieldVis::Pub,
        is_const: false,
    };
    let frame_name = format!("{}{}", af::HOST_FRAME_PREFIX, ef.name.text);
    let frame_ty = {
        let name = rut_ir::Name::new(rut_ir::sym::FRAME, frame_name);
        let fields = vec![
            field(scope, types, "state", TY_OPAQUE),
            field(scope, types, "cancelled", TY_BOOL),
            field(scope, types, "awaiter", TY_OPAQUE),
            field(scope, types, "pending", TY_OPAQUE),
            field(scope, types, "answer", ret_ty),
        ];
        types.push_row(RutType {
            name,
            inst: None,
            kind: TyKind::AsyncFrame { host: true, fields },
        })
    };
    // the Future<ret> designated slot (the closed struct's layout
    // binding) — the wrapper's vtable fill carries the yield
    let fut_inst = types.mk_future_inst(sym::FUTURE, ret_ty);
    let slot = types
        .iface_slot(fut_inst, 0)
        .expect("Future has exactly one member");
    // the four bodyless host thunks; the minted FuncCode's NAME is the
    // registered row name (the join resolves `host` by it)
    let row = |scope: &PkgScope,
               names: &mut Interner,
               types: &mut Types,
               build: &mut Build,
               suffix: &str,
               params: Vec<TypeId>,
               ret: TypeId|
     -> u32 {
        let text: Box<str> = format!("{host}{suffix}").into();
        let id = crate::pkg::state::intern(names, &text);
        let fid = crate::pkg::mono::ensure_inst(
            scope,
            types,
            build,
            crate::pkg::state::Inst {
                key: crate::pkg::state::FnKey::HostThunk(rut_ir::Name::new(id, text.clone())),
                subst: vec![],
                iface_origins: vec![],
            },
        );
        build.place(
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
    let start_fid = row(
        scope,
        names,
        types,
        build,
        "__start",
        ef.params.clone(),
        TY_OPAQUE,
    );
    let yield_fid = row(
        scope,
        names,
        types,
        build,
        "__yield",
        vec![TY_OPAQUE],
        TY_I32,
    );
    let take_fid = row(
        scope,
        names,
        types,
        build,
        "__take",
        vec![TY_OPAQUE],
        ret_ty,
    );
    let cancel_fid = row(
        scope,
        names,
        types,
        build,
        "__cancel",
        vec![TY_OPAQUE],
        TY_NIL,
    );
    // the sealing wrapper (the `__sleep_yield.wrap` precedent's cousin):
    // the yield slot's ABI is engine-wide — recv = the raw frame, the
    // only argument — and the ROWS cross `opaque`. The state cell IS
    // already an opaque box (the start row's answer), so one `Box` per
    // row call seals; the hand-assembled ops carry the cancel probe and
    // the take marshal. One argv span `[r1]` serves all three row
    // calls — every `argv_off` is 0.
    let wrap_id = crate::pkg::state::intern(names, &format!("{host}__yield.wrap"));
    let wfid = crate::pkg::mono::ensure_inst(
        scope,
        types,
        build,
        crate::pkg::state::Inst {
            key: crate::pkg::state::FnKey::HostThunk(rut_ir::Name::new(
                wrap_id,
                format!("{host}__yield.wrap"),
            )),
            subst: vec![],
            iface_origins: vec![],
        },
    );
    // regs: r0 frame, r1 state cell, r2 probe answer (i32), r3 the
    // null sentinel, r4 the take answer, r5 the cancelled flag.
    let wrap_code = vec![
        // a re-drive of a retired frame answers here
        Op::GetF {
            dst: 1,
            obj: 0,
            field: af::STATE_FIELD,
            repr: Repr::Ref,
        },
        Op::Br {
            cond: 1,
            then_t: 3,
            else_t: 2,
        },
        Op::Ret { val: None },
        // the cancelled probe (the weave's cancelled probe data path)
        Op::GetF {
            dst: 5,
            obj: 0,
            field: af::CANCELLED_FIELD,
            repr: types.table().repr_of(TY_BOOL),
        },
        Op::Br {
            cond: 5,
            then_t: 5,
            else_t: 9,
        },
        // cancel arm: the embedder's abort hook, then retire — the
        // awaiting frame wakes and its own probe runs the drop path
        Op::Call {
            func: cancel_fid,
            argv_off: 0,
            argc: 1,
            dst: NOREG,
        },
        Op::ConstRaw { dst: 3, bits: 0 },
        Op::SetF {
            obj: 0,
            field: af::STATE_FIELD,
            val: 3,
            repr: Repr::Ref,
        },
        Op::Ret { val: None },
        // the resumption probe: call `__yield` with the frame alone
        Op::Call {
            func: yield_fid,
            argv_off: 0,
            argc: 1,
            dst: 2,
        },
        Op::Br {
            cond: 2,
            then_t: 11,
            else_t: 15,
        },
        // settle (ready 1 / failed 2): marshal the answer FIRST — the
        // state field's retirement below is the wake the awaiter's
        // probe reads, and the answer must be in place before it (a
        // failed completer traps HERE, through `__take`; the state
        // stays armed behind the propagated trap)
        Op::Call {
            func: take_fid,
            argv_off: 0,
            argc: 1,
            dst: 4,
        },
        Op::SetF {
            obj: 0,
            field: af::ANSWER_FIELD,
            val: 4,
            repr: types.table().repr_of(ret_ty),
        },
        Op::ConstRaw { dst: 3, bits: 0 },
        Op::SetF {
            obj: 0,
            field: af::STATE_FIELD,
            val: 3,
            repr: Repr::Ref,
        },
        Op::Ret { val: None },
    ];
    build.place(
        wfid,
        rut_ir::program::FuncCode {
            name: format!("{host}__yield.wrap").into(),
            regs: vec![frame_ty, TY_OPAQUE, TY_I32, TY_OPAQUE, ret_ty, TY_BOOL],
            params: vec![frame_ty],
            ret: TY_NIL,
            n_captures: 0,
            argv: vec![1],
            labels: vec![],
            code: wrap_code,
            spans: vec![],
            pos: vec![],
            host: None,
        },
    );
    types.mint_mut().record_yield_fill(frame_ty, slot, wfid);
    let l = HostAsyncLayout {
        frame_ty,
        start_fid,
    };
    types.mint_mut().record_host_layout(key, l);
    Ok(l)
}

/// The async host call site (`compile_free_fn_call`'s foreign arm, the
/// `is_async` split): call `__start` with the declared params (the
/// answer IS the state cell), mint the cold frame over it, and hand
/// the frame back — the call's value IS the frame, typed as its hidden
/// type (which widens to `Future<T>` through the minted impl).
pub(crate) fn compile_host_async_call(
    c: &mut FnCompiler,
    name: IdentId,
    ef: &crate::pkg::scope::ForeignFn,
    args: &[ExprRef],
    _expected: Option<TypeId>,
    sp: ModuleFileSpan,
) -> TcResult<TypeId> {
    let sp_lo = sp;
    let layout = ensure_host_async(c.pkg_scope, c.names, c.module(), c.types, c.build, name, ef)?;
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
    // the crossing: `__start(args..)` answers the state cell (opaque)
    let cell = c.new_reg(TY_OPAQUE);
    {
        let (argv_off, argc) = c.pool_args(&aregs);
        c.emit(
            Op::Call {
                func: layout.start_fid,
                argv_off,
                argc,
                dst: cell,
            },
            sp_lo,
        );
    }
    // the cold frame: zeroed, the host cell arms the state field — the
    // await probe reads non-null and drives through the wrapper
    let frame = c.new_reg(layout.frame_ty);
    c.emit(
        Op::NewCell {
            dst: frame,
            ty: layout.frame_ty,
        },
        sp_lo,
    );
    c.emit(
        Op::SetF {
            obj: frame,
            field: af::STATE_FIELD,
            val: cell,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    // the call's value is core's `Future<ret>` struct over the frame
    let future_ty = wrap_frame(c, frame, layout.frame_ty, ef.ret, sp_lo);
    Ok(future_ty)
}

/// Wrap a freshly minted frame in core's `Future<T>` struct cell: the
/// hidden slot 0 takes the erasure box over the frame, and the struct
/// cell is the expression's value. `frame` is the register holding the
/// frame's mint reference; the box consumes it (`Box` onto itself), so
/// the register ends up holding the box (released with the frame's
/// ref-register teardown).
pub(super) fn wrap_frame(
    c: &mut FnCompiler,
    frame: u16,
    frame_ty: TypeId,
    elem: TypeId,
    sp_lo: ModuleFileSpan,
) -> TypeId {
    let future_ty = c
        .types
        .mk_future(c.build, c.pkg_scope, c.names, c.emit, elem);
    c.emit(
        Op::Box {
            dst: frame,
            val: frame,
            ty: frame_ty,
        },
        sp_lo,
    );
    let fut = c.new_reg(future_ty);
    c.emit(
        Op::NewCell {
            dst: fut,
            ty: future_ty,
        },
        sp_lo,
    );
    c.emit(
        Op::SetF {
            obj: fut,
            field: af::FUTURE_H_FIELD,
            val: frame,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    c.code.set_last_reg(fut);
    future_ty
}
