//! The engine-backed futures: the sleep, select and completer mints and their shared yield pair.

use super::*;
use crate::pkg::state::TypeComposing;

/// Mint the engine-backed sleep future once: the sleep
/// frame, its two-state checkpoint enum, the `Future<nil>` impl row,
/// and the engine-thunk yield (`{host}_yield` — arm_timer on the
/// fresh arm, done on the resumed one). `host` is the CALLED row's
/// own registration name (`futures::__sleep`) — the thunk and its
/// sealing wrapper derive their names from it directly, so no package
/// name is hard-coded in the compiler. The host set's `sleep` wrapper
/// is the only intended caller; the VM's timer map does the waiting.
pub(crate) fn ensure_sleep_future(
    scope: &PkgScope,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
    host: &str,
) -> TcResult<()> {
    if types.mint_registry().sleep_is_minted() {
        return Ok(());
    }
    types.mint_mut().mark_sleep_minted();
    // the labels render ONCE, at mint: each synthesized row's text is
    // the string the mint site spells (the interner keeps the id)
    let ckpt_ty = {
        let ckpt_name = rut_ir::Name::new(rut_ir::sym::CKPT, af::SLEEP_CKPT);
        let members = vec![
            (rut_ir::Name::new(rut_ir::sym::CKPT, "#s0"), 0),
            (rut_ir::Name::new(rut_ir::sym::CKPT, "#s1"), 1),
        ];
        types.push_row(RutType {
            name: ckpt_name,
            inst: None,
            kind: TyKind::Enum { members },
        })
    };
    let frame_field = |_scope: &PkgScope, _types: &mut Types, name: &str, ty: TypeId| FieldInfo {
        name: rut_ir::Name::new(rut_ir::sym::FRAME, name),
        ty,
        vis: FieldVis::Pub,
        is_const: false,
    };
    let frame_ty = {
        let name = rut_ir::Name::new(rut_ir::sym::FRAME, af::SLEEP_FRAME);
        let fields = vec![
            frame_field(scope, types, "state", ckpt_ty),
            frame_field(scope, types, "cancelled", TY_BOOL),
            frame_field(scope, types, "awaiter", TY_OPAQUE),
            frame_field(scope, types, "pending", TY_OPAQUE),
            // the ANSWER lane — every engine frame carries one (nil
            // here; the await's resume arm reads it uniformly)
            frame_field(scope, types, "answer", TY_NIL),
            frame_field(scope, types, "ms", TY_U32),
        ];
        types.push_row(RutType {
            name,
            inst: None,
            kind: TyKind::AsyncFrame {
                fields,
                host: false,
            },
        })
    };
    // the Future<ret> designated slot (the closed struct's layout
    // binding): one global yield slot per `Future<nil>`, filled per
    // frame type below
    // the mint's own Future row: materialize (idempotent) and RECORD
    // the pair — the drain's `fut_ty` reads this directly (the same
    // record every engine mint lays; no inversion over shared rows)
    let fut_ty = types.mk_future(build, scope, names, emit, TY_NIL);
    types.mint_mut().record_frame_future(frame_ty, fut_ty);
    let fut_inst = types.mk_future_inst(sym::FUTURE, TY_NIL);
    let slot = types
        .iface_slot(fut_inst, 0)
        .expect("Future has exactly one member");
    // the yield pair derives from the CALLED row's registration name:
    // `futures::__sleep` spells `futures::__sleep_yield` +
    // `futures::__sleep_yield.wrap` — the row family one home owns.
    let thunk_label: Box<str> = format!("{host}_yield").into();
    let thunk_name = crate::pkg::state::intern(names, &thunk_label);
    let wrap_label: Box<str> = format!("{host}_yield.wrap").into();
    let wrap_name = crate::pkg::state::intern(names, &wrap_label);
    // both FuncCodes write HERE, at the mint (the `ensure_host_async`
    // pattern): the thunk is the bodyless host row the join binds,
    // the wrapper the sealing fn the vtable fill points at. A
    // declared local row's fid REUSES the unit lay's inst (the key
    // dedups), so the owning package's own thunk id stays one.
    let thunk_fid = crate::pkg::mono::ensure_inst(
        scope,
        types,
        build,
        crate::pkg::state::Inst {
            key: crate::pkg::state::FnKey::HostThunk(rut_ir::Name::new(
                thunk_name,
                thunk_label.clone(),
            )),
            subst: vec![],
            iface_origins: vec![],
        },
    );
    build.place(
        thunk_fid,
        rut_ir::program::FuncCode {
            name: thunk_label.clone(),
            // the host thunk: params spell the ROW — the crossing is an
            // `opaque` box (the wrapper sealed it); `host` routes the
            // registry to the registered body
            regs: vec![],
            params: vec![TY_OPAQUE],
            ret: TY_NIL,
            n_captures: 0,
            argv: vec![],
            labels: vec![],
            code: vec![],
            spans: vec![],
            pos: vec![],
            host: Some(thunk_label),
        },
    );
    let wfid = crate::pkg::mono::ensure_inst(
        scope,
        types,
        build,
        crate::pkg::state::Inst {
            key: crate::pkg::state::FnKey::HostThunk(rut_ir::Name::new(
                wrap_name,
                wrap_label.clone(),
            )),
            subst: vec![],
            iface_origins: vec![],
        },
    );
    // the SEALING WRAPPER (the opaque-crossings phase): the yield slot's
    // ABI is engine-wide — recv = the raw frame (every weaved async function
    // shares it) — while the host row crosses `opaque`. The vtable fill
    // points at this tiny compiler-minted fn, which seals the frame
    // into an erasure box and calls the host thunk; the row's wire is
    // then a box, the shared ABI is untouched.
    build.place(
        wfid,
        rut_ir::program::FuncCode {
            name: wrap_label,
            // the wrapper spells the mint's OWN frame row (the tracked
            // id, never a position-derived spelling)
            regs: vec![frame_ty, TY_OPAQUE],
            params: vec![frame_ty],
            ret: TY_NIL,
            n_captures: 0,
            argv: vec![1],
            labels: vec![],
            code: vec![
                Op::Box {
                    dst: 1,
                    val: 0,
                    ty: frame_ty,
                },
                Op::Call {
                    func: thunk_fid,
                    argv_off: 0,
                    argc: 1,
                    dst: NOREG,
                },
                // well-formedness: the fn ends in Ret — the
                // threaded `Call` answers Next(pc+1), so without this the
                // dispatch walks past the code
                Op::Ret { val: None },
            ],
            spans: vec![],
            pos: vec![],
            host: None,
        },
    );
    types.mint_mut().record_yield_fill(frame_ty, slot, wfid);
    // the mint's own record: the tracked frame row id — the drain's
    // AsyncRow reads it directly (no re-derivation)
    types.mint_mut().record_sleep_frame(frame_ty);
    Ok(())
}

/// The engine-backed yield pair for one row (the sleep pair's cousins):
/// ensure the bodyless host thunk (its `host` names the embedder's
/// registered body) and the sealing wrapper the vtable fill binds,
/// both derived from the CALLED row's own registration name. The
/// select/completer wrappers are SHARED — every instantiation's fill
/// points at the same fn, so their frame register is spelled `opaque`
/// (the seal is the erasure; the bodies unbox through the crossing,
/// never through a recorded type). Answers `(thunk fid, wrap fid)`.
pub(crate) fn ensure_engine_yield_pair(
    scope: &PkgScope,
    names: &mut Interner,
    types: &mut Types,
    build: &mut Build,
    host: &str,
) -> TcResult<(u32, u32)> {
    let thunk_label: Box<str> = format!("{host}_yield").into();
    let thunk_name = crate::pkg::state::intern(names, &thunk_label);
    let wrap_label: Box<str> = format!("{host}_yield.wrap").into();
    let wrap_name = crate::pkg::state::intern(names, &wrap_label);
    let thunk_fid = crate::pkg::mono::ensure_inst(
        scope,
        types,
        build,
        crate::pkg::state::Inst {
            key: crate::pkg::state::FnKey::HostThunk(rut_ir::Name::new(
                thunk_name,
                thunk_label.clone(),
            )),
            subst: vec![],
            iface_origins: vec![],
        },
    );
    // the bodyless thunk: `host` names the registered row
    build.place(
        thunk_fid,
        rut_ir::program::FuncCode {
            name: thunk_label.clone(),
            regs: vec![],
            params: vec![TY_OPAQUE],
            ret: TY_NIL,
            n_captures: 0,
            argv: vec![],
            labels: vec![],
            code: vec![],
            spans: vec![],
            pos: vec![],
            host: Some(thunk_label),
        },
    );
    let wfid = crate::pkg::mono::ensure_inst(
        scope,
        types,
        build,
        crate::pkg::state::Inst {
            key: crate::pkg::state::FnKey::HostThunk(rut_ir::Name::new(
                wrap_name,
                wrap_label.clone(),
            )),
            subst: vec![],
            iface_origins: vec![],
        },
    );
    // the sealing wrapper (shared across instantiations — the frame
    // register is `opaque`, the seal is the erasure, not a re-type)
    build.place(
        wfid,
        rut_ir::program::FuncCode {
            name: wrap_label,
            regs: vec![TY_OPAQUE, TY_OPAQUE],
            params: vec![TY_OPAQUE],
            ret: TY_NIL,
            n_captures: 0,
            argv: vec![1],
            labels: vec![],
            code: vec![
                Op::Box {
                    dst: 1,
                    val: 0,
                    ty: TY_OPAQUE,
                },
                Op::Call {
                    func: thunk_fid,
                    argv_off: 0,
                    argc: 1,
                    dst: NOREG,
                },
                // well-formedness: the fn ends in Ret — the
                // threaded `Call` answers Next(pc+1), so without this the
                // dispatch walks past the code
                Op::Ret { val: None },
            ],
            spans: vec![],
            pos: vec![],
            host: None,
        },
    );
    Ok((thunk_fid, wfid))
}

/// Mint the engine-backed select2 future for one composite answer
/// (idempotent per pair): the select frame `#frame@select2<Either2<A, B>>`
/// — the standard engine layout plus the two child slots — the shared
/// two-state checkpoint enum, the `Future<Either2<A, B>>` impl row, and
/// the engine-thunk yield (`{host}_yield`: launch the cohort on the
/// fresh arm, arbitrate and cancel the loser on the resumed one).
/// `host` is the CALLED row's own registration name — the yield pair
/// derives from it. The host set's `select2` wrapper is the only
/// intended caller; the names are what the engine bodies re-derive
/// from the children at runtime.
#[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
pub(crate) fn ensure_select_future(
    scope: &PkgScope,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
    host: &str,
    a_ans: TypeId,
    b_ans: TypeId,
    sp: ModuleFileSpan,
) -> TcResult<()> {
    if types.mint_registry().select2_is_minted(a_ans, b_ans) {
        return Ok(());
    }
    let either2_name = crate::pkg::state::intern(names, "Either2");
    if scope.find_data(either2_name).is_none() {
        build.err(
            sp,
            "`__select2` is engine-internal — the typed surface is futures' `select2`",
        );
        return Err(());
    }
    let composite = types.instantiate(
        scope,
        build,
        names,
        emit,
        either2_name,
        vec![a_ans, b_ans],
        sp,
    );
    let composite_name = types.name(composite).to_string();
    let extras = vec![
        FieldInfo {
            name: rut_ir::Name::new(rut_ir::sym::FRAME, "a"),
            ty: TY_OPAQUE,
            vis: FieldVis::Pub,
            is_const: false,
        },
        FieldInfo {
            name: rut_ir::Name::new(rut_ir::sym::FRAME, "b"),
            ty: TY_OPAQUE,
            vis: FieldVis::Pub,
            is_const: false,
        },
    ];
    let frame_ty = mint_engine_future(
        scope,
        types,
        &format!("{}{}>", af::SELECT2_FRAME_PREFIX, composite_name),
        af::SELECT_CKPT,
        &[("#s0", 0), ("#s1", 1)],
        composite,
        extras,
    )?;
    let (thunk_fid, wfid) = ensure_engine_yield_pair(scope, names, types, build, host)?;
    finish_engine_future(
        scope, names, emit, types, build, frame_ty, composite, thunk_fid, wfid,
    );
    types.mint_mut().record_select2(a_ans, b_ans, frame_ty);
    Ok(())
}

/// Mint the engine-backed select-all future for one element answer
/// (idempotent per element): the cohort frame
/// `#frame@select_all<T>` — the standard engine layout plus the sealed
/// `[Future<T>]` slot — and the `(u32, T)` tuple as the answer lane's
/// composite. The yield (`{host}_yield`) launches every cohort
/// member on the fresh arm and arbitrates the first retirement;
/// `host` is the CALLED row's own registration name.
#[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
pub(crate) fn ensure_select_all_future(
    scope: &PkgScope,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
    host: &str,
    t_ans: TypeId,
    _sp: ModuleFileSpan,
) -> TcResult<()> {
    if types.mint_registry().select_all_is_minted(t_ans) {
        return Ok(());
    }
    let composite = TypeComposing::tuple(vec![TY_U32, t_ans]).intern(types, names);
    let t_name = types.name(t_ans).to_string();
    let extras = vec![FieldInfo {
        name: rut_ir::Name::new(rut_ir::sym::FRAME, "cohort"),
        ty: TY_OPAQUE,
        vis: FieldVis::Pub,
        is_const: false,
    }];
    let frame_ty = mint_engine_future(
        scope,
        types,
        &format!("{}{}>", af::SELECT_ALL_FRAME_PREFIX, t_name),
        af::SELECT_ALL_CKPT,
        &[("#s0", 0), ("#s1", 1)],
        composite,
        extras,
    )?;
    let (thunk_fid, wfid) = ensure_engine_yield_pair(scope, names, types, build, host)?;
    finish_engine_future(
        scope, names, emit, types, build, frame_ty, composite, thunk_fid, wfid,
    );
    types.mint_mut().record_select_all(t_ans, frame_ty);
    Ok(())
}

/// Mint the engine-backed completer future for one answer type
/// (idempotent per answer): the manual frame `#frame@completer<T>` —
/// the standard engine layout, no body. `completer()` mints it cold;
/// `resolve` stores the answer and retires the frame engine-side, and
/// the yield (`{host}_yield`, derived from the CALLED row's
/// registration name) is a no-op except for the cancelled
/// retire — the future progresses when the resolution RIGHT fires.
pub(crate) fn ensure_completer_future(
    scope: &PkgScope,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
    host: &str,
    t_ans: TypeId,
) -> TcResult<()> {
    if types.mint_registry().completer_is_minted(t_ans) {
        return Ok(());
    }
    let frame_name = format!("{}{}>", af::COMPLETER_FRAME_PREFIX, types.name(t_ans));
    let frame_ty = mint_engine_future(
        scope,
        types,
        &frame_name,
        af::COMPLETER_CKPT,
        &[("#s0", 0)],
        t_ans,
        vec![],
    )?;
    let (thunk_fid, wfid) = ensure_engine_yield_pair(scope, names, types, build, host)?;
    finish_engine_future(
        scope, names, emit, types, build, frame_ty, t_ans, thunk_fid, wfid,
    );
    types.mint_mut().record_completer(t_ans, frame_ty);
    Ok(())
}

/// The shared frame mint: a `TyKind::AsyncFrame` frame over the
/// standard engine layout (state, cancelled, awaiter, pending, answer)
/// plus `extra` trailing slots, and its checkpoint enum. The answer lane
/// is `answer_ty` — for the competition rows that is the COMPOSITE
/// (`Either2<A, B>` / `(u32, T)`), so a chained composition reads the
/// child's answer spelling straight off the field.
fn mint_engine_future(
    scope: &PkgScope,
    types: &mut Types,
    frame_name: &str,
    ckpt_name: &str,
    ckpt_members: &[(&str, i64)],
    answer_ty: TypeId,
    extra: Vec<FieldInfo>,
) -> TcResult<TypeId> {
    let field = |_scope: &PkgScope, _types: &mut Types, name: &str, ty: TypeId| FieldInfo {
        name: rut_ir::Name::new(rut_ir::sym::FRAME, name),
        ty,
        vis: FieldVis::Pub,
        is_const: false,
    };
    let members: Vec<(rut_ir::Name, i64)> = ckpt_members
        .iter()
        .map(|&(n, v)| (rut_ir::Name::new(rut_ir::sym::CKPT, n), v))
        .collect();
    let ckpt_ty = {
        let name = rut_ir::Name::new(rut_ir::sym::CKPT, ckpt_name);
        types.push_row(RutType {
            name,
            inst: None,
            kind: TyKind::Enum { members },
        })
    };
    let mut fields = vec![
        field(scope, types, "state", ckpt_ty),
        field(scope, types, "cancelled", TY_BOOL),
        field(scope, types, "awaiter", TY_OPAQUE),
        field(scope, types, "pending", TY_OPAQUE),
        field(scope, types, "answer", answer_ty),
    ];
    fields.extend(extra);
    let name = rut_ir::Name::new(rut_ir::sym::FRAME, frame_name);
    Ok(types.push_row(RutType {
        name,
        inst: None,
        kind: TyKind::AsyncFrame {
            fields,
            host: false,
        },
    }))
}

/// The shared fill: the `Future<answer>` designated slot's vtable fill
/// over the minted frame (the closed struct's layout binding — no impl
/// row exists or is needed; dispatch reads the frame type's fill).
#[allow(clippy::too_many_arguments)] // the interner and emitter doors are plumbing, not an API to nest
fn finish_engine_future(
    scope: &PkgScope,
    names: &mut Interner,
    emit: &mut Emitter<'_>,
    types: &mut Types,
    build: &mut Build,
    frame_ty: TypeId,
    answer_ty: TypeId,
    _thunk_fid: u32,
    wfid: u32,
) {
    // the mint's own Future row: materialize (idempotent) and RECORD
    // the pair — the drain's `fut_ty` reads this directly, never an
    // inversion over the shared structurally-deduped Future rows
    let fut_ty = types.mk_future(build, scope, names, emit, answer_ty);
    types.mint_mut().record_frame_future(frame_ty, fut_ty);
    let fut_inst = types.mk_future_inst(sym::FUTURE, answer_ty);
    let slot = types
        .iface_slot(fut_inst, 0)
        .expect("Future has exactly one member");
    types.mint_mut().record_yield_fill(frame_ty, slot, wfid);
}
