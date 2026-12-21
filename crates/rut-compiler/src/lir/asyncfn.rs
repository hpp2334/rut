//! The async weave: an `async fn(..)` (or an `async { }` block)
//! compiles into the hidden frame's driven half — the
//! frame IS the coroutine, the body becomes its `yield`, and the
//! exports answer the closed `Future<T>` struct (v20: no trait, no
//! impl row — the struct's designated slot row is the layout binding).
//!
//! The woven FuncCode (one per async fn, existing ops only):
//!
//! ```text
//! entry:  jmp l_dispatch
//! s0:     cancelled-probe → drop path | restore locals → BODY
//!            … await expansion at each await site:
//!               getf  state←fut          ; the done probe (null = done)
//!               br    state → drive, ready
//!            drive:  calli fut.yield(frame)  ; cold-poll one step
//!               getf  state←fut
//!               br    state → park, ready
//!            park:  setf fut.awaiter←frame ; setf frame.pending←fut
//!               enumnew sK ; setf frame.state←sK
//!               ret                       ; suspension — the frame parks
//!            sK:  cancelled-probe → drop path | clear pending edges
//!               → restore locals → the continuation
//!            drop: setf state←null ; drop ref locals (reverse order) ; ret
//! done:   setf state←null                  ; completion discards the value
//!         ret
//! l_retire: ret                            ; a re-drive of a finished frame
//! l_dispatch: getf state←frame ; brtable state [s0..sK] default l_retire
//! ```
//!
//! Laws this file implements: the frame-is-the-context law (the
//! frame's state field IS the checkpoint; the yield ABI carries the
//! frame alone — no cx exists), cell-backed locals (every binding
//! mirrors into the frame cell — `bind_local`/`mirror_local` — so the
//! park's `Ret` releases only staging registers), and cancellation as
//! the frame's own flag (abort flags the frame; the resumed probe at
//! its checkpoint runs the drop path in reverse binding order).

use super::*;
use rut_ir::async_frame as af;
use rut_ir::ops::Op;
use rut_ir::program::{AsyncKind, AsyncRow};

type Layout = crate::check::AsyncLayout;

/// The mint registry: the async weave's minted machinery in ONE home —
/// the first `Ctx` capsule (the stage-capsule law). `Ctx` carries it
/// whole (`Ctx::new` builds it, nothing is poked after); every field is
/// private to this file, and an outside question gets a door, never a
/// field — `drain` (the async-row registry's pass to the program),
/// `vtable_fills` (the engine-vtable fills to apply), `frame_of_fut`
/// (the frame behind a minted Future row).
pub(crate) struct AsyncMint {
    /// The host future lane's minted machinery, one per async host fn
    /// this unit calls (phase 4): `(binding site, extern fn name)` ->
    /// layout (the hidden `#hframe@` frame type, the `__start` thunk,
    /// the Future inst). Idempotent per (site, fn) — the mint runs at
    /// the first call site of that file's binding.
    host_async:
        std::collections::HashMap<(crate::check::Site, IdentId), crate::check::HostAsyncLayout>,
    /// engine-vtable fills the minted impls contribute: (target type,
    /// trait slot, func id) — the frame's `Future::yield` row and the
    /// sleep future's engine-backed row. `build_vtables` applies them
    /// after the ordinary impl walk (the minted impls have no AST
    /// method nodes for the ordinary path to walk).
    extra_vtable_fills: Vec<(TypeId, u32, u32)>,
    /// whether the engine-backed sleep future machinery is already minted
    sleep_minted: bool,
    /// the sleep future's minted frame type (the row
    /// `ensure_sleep_future` interned) — the sealing wrapper's ABI
    /// spells it; the mint tracks the id so no lane ever re-derives
    /// the row by position (the 0-base trap this table's law deletes)
    sleep_frame_ty: Option<TypeId>,
    /// the engine-backed select/completer futures: composite answer (or
    /// element answer) → the minted frame type — idempotent per answer
    select_minted: std::collections::HashMap<(TypeId, TypeId), TypeId>,
    completer_minted: std::collections::HashMap<TypeId, TypeId>,
    select_all_minted: std::collections::HashMap<TypeId, TypeId>,
    /// frame type → the `Future<answer>` struct row the mint
    /// materialized (the registry law's record: the mint knows the
    /// pair while the rows are in hand). Keyed by the FRAME, never the
    /// answer — same-spelling composite rows (a seed-registered row vs
    /// the unit's own mint) share ONE structurally-deduped Future row,
    /// so an answer-keyed inversion over `future_elems` is
    /// order-dependent and drops rows. Recorded at every mint
    /// completion; the registry drain reads it directly.
    frame_fut_ty: std::collections::HashMap<TypeId, TypeId>,
    /// per compiled async fn: the minted frame type, checkpoint enum,
    /// Future instantiation and its yield's vtable slot — minted by the
    /// weave before the body compiles, read by every call site
    async_layout: std::collections::HashMap<u32, crate::check::AsyncLayout>,
    /// the exported async fns' start wrappers (plan10 phase 3): woven
    /// fid → the `#start@` wrapper's fid. The wrapper IS the crossing
    /// ABI — declared params in, the armed frame cell out — and the
    /// surface row's `local` names it. Idempotent per woven fid.
    async_starts: std::collections::HashMap<u32, u32>,
    /// the crossed async calls' annotation layouts (plan10 phase 3):
    /// `(binding file, extern fn name)` → the frame/ckpt rows the
    /// importing register statically spells. ANNOTATION only — the
    /// runtime cell is the exporter's (minted by its start wrapper);
    /// the await's field ops verify against these rows' fixed prefix.
    /// Idempotent per (file, fn) — the host lane's mint law.
    crossed_async: std::collections::HashMap<(crate::check::Site, IdentId), Layout>,
    /// the `async { }` blocks' mint plans (v20): block node → captures
    /// (the frame's value fields, first-reference order) + the answer
    /// type + the infer-pass flag. Recorded by the block's call site
    /// BEFORE the weave queues; the weave reads it when the block
    /// instantiation compiles. Fid-keyed: one block node may compile
    /// under several enclosing generic substitutions (the reseeded
    /// multi-seed shape) and each instantiation's plan is its own.
    async_block_sigs: std::collections::HashMap<u32, crate::check::AsyncBlockSig>,
    /// the infer passes' harvest: block fid → each `return`'s found
    /// type, in order. The call site unifies it into the answer type and
    /// re-weaves when the first guess missed.
    async_block_founds: std::collections::HashMap<u32, Vec<TypeId>>,
    /// frame type → (yield's vtable slot) — the await expansion reads
    /// this to aim its `CallI` at the awaited frame's woven yield
    frame_yield_slot: std::collections::HashMap<TypeId, u32>,
}

impl AsyncMint {
    pub(crate) fn new() -> AsyncMint {
        AsyncMint {
            host_async: std::collections::HashMap::new(),
            extra_vtable_fills: Vec::new(),
            sleep_minted: false,
            sleep_frame_ty: None,
            select_minted: std::collections::HashMap::new(),
            completer_minted: std::collections::HashMap::new(),
            select_all_minted: std::collections::HashMap::new(),
            frame_fut_ty: std::collections::HashMap::new(),
            async_layout: std::collections::HashMap::new(),
            async_starts: std::collections::HashMap::new(),
            crossed_async: std::collections::HashMap::new(),
            async_block_sigs: std::collections::HashMap::new(),
            async_block_founds: std::collections::HashMap::new(),
            frame_yield_slot: std::collections::HashMap::new(),
        }
    }

    /// The async-row registry's drain (the registry law): one
    /// [`AsyncRow`] per minted weave, recorded while the rows are still in
    /// hand — the engine side looks a family up by `(kind, key)` ids and
    /// never re-derives a name. Deterministic: the mints drain in a fixed
    /// order (sleep first, then select2 by its answer pair, then select_all,
    /// then completer — the keyed ones by the packed TypeId bits), so the
    /// same source drains the same rows. The row's `fut_ty` is the mint's
    /// own recorded `Future<answer>` row (`frame_fut_ty`), read directly —
    /// never inverted off `future_elems`: the Future struct's `h` box
    /// erases the element, so same-spelling composite rows share one
    /// structurally-deduped Future row and an answer-keyed inversion is
    /// order-dependent (it drops rows). A frame with no recorded Future
    /// row (the surface never fully compiled) drains no row — the
    /// engine-side lookup then misses with today's "was not minted"
    /// failure shape.
    #[allow(clippy::unnecessary_sort_by)] // the plan's grep gate forbids the key-sorting method spelling here
    pub(crate) fn drain(
        &self,
        types: &rut_ir::types::TypeTable,
    ) -> (Vec<AsyncRow>, Vec<Vec<Option<u32>>>) {
        // the drain reads its own tables — pulled out once, by ref (the
        // capsule's fields never leak; the drain runs inside it)
        let AsyncMint {
            sleep_frame_ty,
            select_minted,
            select_all_minted,
            completer_minted,
            frame_yield_slot,
            frame_fut_ty,
            ..
        } = self;
        // a frame row's checkpoint lane — the mechanical field read
        // `answer_ty_of` performs engine-side, ids never text
        let ckpt_of = |frame_ty: TypeId| -> Option<TypeId> {
            match types.kind(frame_ty) {
                TyKind::AsyncFrame { fields, .. } => {
                    fields.get(af::STATE_FIELD as usize).map(|f| f.ty)
                }
                _ => None,
            }
        };
        let row_of = |kind, key: Vec<TypeId>, frame_ty| -> Option<AsyncRow> {
            let ckpt_ty = ckpt_of(frame_ty)?;
            let fut_ty = frame_fut_ty.get(&frame_ty).copied()?;
            Some(AsyncRow {
                kind,
                key,
                frame_ty,
                ckpt_ty,
                fut_ty,
            })
        };
        let mut rows = Vec::new();
        if let Some(frame_ty) = sleep_frame_ty {
            rows.extend(row_of(AsyncKind::Sleep, Vec::new(), *frame_ty));
        }
        let mut select2: Vec<_> = select_minted.iter().collect();
        select2.sort_unstable_by(|x, y| (x.0 .0, x.0 .1).cmp(&(y.0 .0, y.0 .1)));
        rows.extend(
            select2.into_iter().filter_map(|(&(a, b), &frame_ty)| {
                row_of(AsyncKind::Select2, vec![a, b], frame_ty)
            }),
        );
        let mut select_all: Vec<_> = select_all_minted.iter().collect();
        select_all.sort_unstable_by(|x, y| x.0.cmp(y.0));
        rows.extend(
            select_all
                .into_iter()
                .filter_map(|(&t, &frame_ty)| row_of(AsyncKind::SelectAll, vec![t], frame_ty)),
        );
        let mut completer: Vec<_> = completer_minted.iter().collect();
        completer.sort_unstable_by(|x, y| x.0.cmp(y.0));
        rows.extend(
            completer
                .into_iter()
                .filter_map(|(&t, &frame_ty)| row_of(AsyncKind::Completer, vec![t], frame_ty)),
        );
        // the yield-slot table: one `None` per mounted type row (the
        // shape `disposal_impls` takes), then each frame row aimed at
        // its woven yield slot — array indexing is the dedup, and the
        // link merge re-applies it first-writer-wins
        let mut yield_slot: Vec<Vec<Option<u32>>> = types
            .blocks
            .iter()
            .map(|b| {
                b.as_ref()
                    .map(|block| vec![None; block.rows.len()])
                    .unwrap_or_default()
            })
            .collect();
        for (&t, &s) in frame_yield_slot {
            yield_slot[t.scope_id() as usize][t.local_id() as usize] = Some(s);
        }
        (rows, yield_slot)
    }

    /// The engine-vtable fills the minted impls contributed, in mint
    /// order — `build_vtables` applies them after the ordinary impl
    /// walk. A borrow, never a drain: the rows are idempotent (the
    /// same fid rewrites the same slot), and a later pass — the driver
    /// builds vtables twice around the fill-body drain — must see
    /// them again.
    pub(crate) fn vtable_fills(&self) -> &[(TypeId, u32, u32)] {
        let AsyncMint {
            extra_vtable_fills, ..
        } = self;
        extra_vtable_fills
    }

    /// The minting frame behind a minted `Future<answer>` row — the
    /// reverse of the `frame_fut_ty` record. `None` when `fut_ty` is
    /// no mint's Future row.
    pub(crate) fn frame_of_fut(&self, fut_ty: TypeId) -> Option<TypeId> {
        self.frame_fut_ty
            .iter()
            .find(|(_, f)| **f == fut_ty)
            .map(|(frame, _)| *frame)
    }
}

/// Mint the async machinery of one async producer (idempotent per
/// fid): the hidden frame type, the checkpoint enum, the `Future<ret>`
/// designated slot row, and the yield slot. v20: the `Future<ret>` row
/// is the CLOSED struct's layout binding — an internal descriptor (one
/// designated yield slot per `Future<elem>`), not a trait: no impl
/// registers, nothing in source can name it.
pub(crate) fn ensure_layout(
    ctx: &mut Ctx,
    fid: u32,
    fname: rut_ir::Name,
    ret_ty: TypeId,
    param_fields: Vec<(rut_ir::Name, TypeId)>,
) -> Layout {
    if let Some(l) = ctx.mint.async_layout.get(&fid) {
        return *l;
    }
    // the labels render ONCE, at mint: the synthesized row's text is
    // the string this site already builds (the interner keeps the id)
    let ckpt_label: Box<str> = format!("{}{}", af::CKPT_PREFIX, fname.text).into();
    let s0 = rut_ir::Name::new(rut_ir::sym::CKPT, "#s0");
    let ckpt_ty = {
        let name = rut_ir::Name::new(rut_ir::sym::CKPT, ckpt_label);
        ctx.types.push(RutType {
            name,
            inst: None,
            kind: TyKind::Enum {
                members: vec![(s0, 0)],
            },
        })
    };
    let frame_label: Box<str> = format!("{}{}", af::FRAME_PREFIX, fname.text).into();
    let field = |_ctx: &mut Ctx, name: &str, ty: TypeId| FieldInfo {
        name: rut_ir::Name::new(rut_ir::sym::FRAME, name),
        ty,
        vis: FieldVis::Pub,
        is_const: false,
    };
    let mut fields = vec![
        field(ctx, "state", ckpt_ty),
        field(ctx, "cancelled", TY_BOOL),
        field(ctx, "awaiter", TY_OPAQUE),
        field(ctx, "pending", TY_OPAQUE),
        // the ANSWER lane (rut-ir/async_frame::ANSWER_FIELD): a
        // completing frame stores its value here before retiring the
        // state field; the awaiting frame's resume arm reads it
        field(ctx, "answer", ret_ty),
    ];
    for (n, t) in &param_fields {
        fields.push(FieldInfo {
            name: n.clone(),
            ty: *t,
            vis: FieldVis::Pub,
            is_const: false,
        });
    }
    let frame_ty = {
        let name = rut_ir::Name::new(rut_ir::sym::FRAME, frame_label);
        ctx.types.push(RutType {
            name,
            inst: None,
            kind: TyKind::AsyncFrame {
                fields,
                host: false,
            },
        })
    };
    // the closed struct's designated slot: one global yield slot per
    // `Future<ret>` instantiation, filled per frame type below (the
    // await's `CallI` and the driving loop's `drive` both aim at it)
    let fut_inst = ctx.mk_future_inst(sym::FUTURE, ret_ty);
    let slot = ctx
        .iface_slot(fut_inst, 0)
        .expect("Future has exactly one member");
    ctx.mint.extra_vtable_fills.push((frame_ty, slot, fid));
    ctx.mint.frame_yield_slot.insert(frame_ty, slot);
    let l = Layout { frame_ty, ckpt_ty };
    ctx.mint.async_layout.insert(fid, l);
    l
}

/// Patch the checkpoint enum after the body compiles: one member per
/// state (`s0` + one per await). In place through [`TypeTable::row_mut`]
/// — the type id is stable, and `NewCell` reads the frame's final field
/// list at runtime.
pub(crate) fn patch_members(ctx: &mut Ctx, ckpt_ty: TypeId, states: u32) {
    let mut members = Vec::new();
    for i in 0..states {
        let label: Box<str> = format!("#s{i}").into();
        members.push((rut_ir::Name::new(rut_ir::sym::CKPT, label), i as i64));
    }
    ctx.types.row_mut(ckpt_ty).kind = TyKind::Enum { members };
}

/// Append a binding's field to the frame type (the `mk_data_inst`
/// in-place patch law) — the runtime allocation grows with the body.
pub(crate) fn append_frame_field(ctx: &mut Ctx, frame_ty: TypeId, name: rut_ir::Name, ty: TypeId) {
    if let TyKind::AsyncFrame { fields, .. } = &mut ctx.types.row_mut(frame_ty).kind {
        fields.push(FieldInfo {
            name,
            ty,
            vis: FieldVis::Pub,
            is_const: false,
        });
    }
}

/// Compile one async fn instantiation into `ctx.funcs[fid]`: the weave
/// sketched in the module docs. Dispatched from `FnCompiler::compile`
/// when the fn node is `is_async`.
///
/// v20 — the sugar law: `async fn work(params) -> T { BODY }` is sugar
/// over `fn work(params) -> Future<T> { return async { BODY }; }`. No
/// context is injected — the frame record IS the context; an async
/// fn's parameters are ordinary values.
pub(crate) fn compile_async_fn(ctx: &mut Ctx, inst: &Inst, fid: u32) -> TcResult<()> {
    let FnKey::Free(ref name) = inst.key else {
        unreachable!("async dispatch only queues free fns")
    };
    let Some((fname, node)) = ctx.fn_nodes.iter().find(|(n, _)| n.id == name.id).cloned() else {
        return Ok(()); // unknown fn — already diagnosed
    };
    let f = node.get(ctx.files).clone();
    let ret_ty = f.ret.map(|r| ctx.resolve_type(r, &[])).unwrap_or(TY_NIL);
    // the fn's parameters become the frame's first cell fields; the
    // yield's argv carries only the frame — the call site writes the
    // params into the frame before it is ever driven. The trait-typed
    // parameters carry the Inst's origins positionally (the same law
    // the ordinary body compiler follows): the call site pinned the
    // concrete arguments, and the body's boxed passes re-bind through
    // them.
    let mut param_fields: Vec<(rut_ir::Name, TypeId)> = Vec::new();
    let mut param_origins: Vec<Vec<TypeId>> = Vec::new();
    let mut origin_iter = inst.iface_origins.iter();
    for p in &f.params {
        let ParamRef::Param(ph) = *p else {
            ctx.err(ctx.at_any(p.any()), "parameter needs a type annotation");
            return Err(());
        };
        let (name, t) = {
            let n = ph.get(ctx.ast());
            (ctx.ir_name(n.name), n.ty)
        };
        match t {
            Some(t) => {
                let ty = ctx.resolve_type(t, &[]);
                let origins = if matches!(ctx.types.kind(ty), TyKind::IfaceObj { .. }) {
                    origin_iter.next().cloned().into_iter().collect()
                } else {
                    Vec::new()
                };
                param_origins.push(origins);
                param_fields.push((name, ty));
            }
            None => {
                ctx.err(ctx.at_any(p.any()), "parameter needs a type annotation");
                return Err(());
            }
        }
    }
    let Some(body) = f.body else {
        return Err(()); // a bodiless signature never weaves — nothing to compile
    };
    let layout = ensure_layout(ctx, fid, fname.clone(), ret_ty, param_fields.clone());
    weave_async_body_infer(
        ctx,
        fid,
        fname,
        layout,
        InFile::new(node.file, body),
        param_fields,
        param_origins,
        false,
    )
}

/// The shared weave: dispatch + arms + the body, one FuncCode per
/// async producer (an `async fn`'s body or an `async { }` block's).
/// `name` is the weaved fn's spelling (the fn's name, or the block's
/// reserved `#async@<node>`); the frame alone is the yield ABI.
#[allow(clippy::too_many_arguments)] // the arity IS the pass's shape — plumbing, not an API to nest
fn weave_async_body_infer(
    ctx: &mut Ctx,
    fid: u32,
    name: rut_ir::Name,
    layout: Layout,
    body: InFile<Handle<BlockNode>>,
    param_fields: Vec<(rut_ir::Name, TypeId)>,
    param_origins: Vec<Vec<TypeId>>,
    infer: bool,
) -> TcResult<()> {
    let frame_local = rut_ir::Name::new(ctx.intern("#frame"), "#frame");
    let body_lo = body.span(ctx.files);
    let ret_ty = match ctx.types.kind(layout.frame_ty) {
        // the frame is a record cell — Struct | AsyncFrame share the
        // read (the mint above guarantees the row is an AsyncFrame)
        TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => fields
            .get(af::ANSWER_FIELD as usize)
            .map(|f| f.ty)
            .unwrap_or(TY_NIL),
        _ => TY_NIL,
    };

    let mut c = FnCompiler {
        ctx,
        regs: Vec::new(),
        code: Vec::new(),
        pools: Pools::new(),
        spans: Vec::new(),
        locals: Vec::new(),
        // the USER's return type — `return expr` in the body type-checks
        // against it and its value lands in the frame's answer field
        // (the FuncCode's own ret stays TY_NIL: the weaved fn is the
        // Future::yield thunk, its answer rides the frame, not the ABI)
        ret_ty,
        self_ty: None,
        subst: vec![],
        current_struct: None,
        depth: 0,
        loops: Vec::new(),
        labels: Vec::new(),
        fixups: Vec::new(),
        span: body_lo.range(0, 0),
        last_reg: 0,
        inline_self: None,
        inline_ret: None,
        inline_stack: Vec::new(),
        union_bounds: std::collections::HashMap::new(),
        iface_bounds: std::collections::HashMap::new(),
        union_syms: std::collections::HashMap::new(),
        async_frame: None,
        assigned: std::collections::HashSet::new(),
        captured: std::collections::HashSet::new(),
        cell_counter: 0,
        async_infer: infer,
        async_founds: Vec::new(),
        terminated: false,
        typeid_tail: None,
        cond_fold_tail: None,
    };
    // argv: reg 0 the frame (the FuncCode's only param — the driving
    // loop supplies it per drive)
    let frame_reg = c.new_reg(layout.frame_ty);
    let state_reg = c.new_reg(layout.ckpt_ty);
    c.locals.push(Local {
        name: frame_local,
        reg: frame_reg,
        ty: layout.frame_ty,
        is_const: false,
        origins: Vec::new(),
        field: NO_FIELD,
        cell: None,
    });
    // the producer's values (an async fn's params; an async block's
    // captures): fields LOCALS_BASE.. — restore at every arm
    for (i, (pname, pty)) in param_fields.iter().enumerate() {
        let reg = c.new_reg(*pty);
        let field = af::LOCALS_BASE + i as u32;
        let origins = param_origins.get(i).cloned().unwrap_or_default();
        c.locals.push(Local {
            name: pname.clone(),
            reg,
            ty: *pty,
            // params are mutable by default — no const params
            is_const: false,
            origins,
            field,
            cell: None,
        });
    }
    c.async_frame = Some(AsyncFrame {
        frame_reg,
        frame_ty: layout.frame_ty,
        ckpt_ty: layout.ckpt_ty,
        next_state: 1,
        next_field: af::LOCALS_BASE + param_fields.len() as u32,
        arm_labels: Vec::new(),
    });

    // entry: the dispatch lives at the END (the arm labels exist by
    // then); pc0 jumps to it
    let l_dispatch = c.new_label();
    let l_retire = c.new_label();
    let l_s0 = c.new_label();
    c.jmp(l_dispatch);

    // s0 — the fresh start: the probe fires here too, so an abort that
    // lands before the first drive never runs the body
    c.bind(l_s0);
    let l_drop0 = c.new_label();
    let l_live0 = c.new_label();
    emit_cancelled_probe(&mut c, body_lo, l_drop0, l_live0);
    c.bind(l_live0);
    emit_restore(&mut c, body_lo);
    // the capture law's pre-pass: an async body's locals promote like
    // any frame's (the hidden cell rides the frame field)
    c.capture_pre_pass(ExprRef::Block(body.value));
    if c.compile_block(body.value).is_err() {
        return Err(());
    }
    // completion — the value is discarded (no handle can receive it in v1)
    emit_completion(&mut c, body_lo);
    // the s0 drop path — an abort that lands before the first drive (or
    // while parked at state s0) never runs the body
    c.bind(l_drop0);
    emit_drop_path(&mut c, body_lo);
    c.bind(l_retire);
    c.emit(Op::Ret { val: None }, body_lo.range(0, 0));

    // dispatch — the resume law: the state field names the arm
    c.bind(l_dispatch);
    c.emit(
        Op::GetF {
            dst: state_reg,
            obj: frame_reg,
            field: af::STATE_FIELD,
            repr: c.ctx.types.repr_of(layout.ckpt_ty),
        },
        body_lo.range(0, 0),
    );
    let mut table_labels = vec![l_s0];
    let arm_labels = c
        .async_frame
        .as_ref()
        .map(|f| f.arm_labels.clone())
        .unwrap_or_default();
    table_labels.extend(arm_labels.iter().copied());
    let (table_off, count) = c.pools.table(&table_labels);
    {
        let brt = c.code.len();
        c.fixups.push((brt, l_retire, true));
        c.emit(
            Op::BrTable {
                idx: state_reg,
                table_off,
                count,
                default: 0,
            },
            body_lo.range(0, 0),
        );
    }
    // well-formedness: the fn ends in Ret — the dispatch
    // always jumps, this is the unreachable tail
    c.emit(Op::Ret { val: None }, body_lo.range(0, 0));

    c.resolve_labels();
    // the brtable's arms: fill the table pool directly (the fixup
    // contract fills one entry per fixup — the weave owns its table)
    for (i, l) in table_labels.iter().enumerate() {
        let target = c.labels[*l as usize].unwrap_or(0);
        c.pools.labels[table_off as usize + i] = target;
    }
    patch_members(c.ctx, layout.ckpt_ty, table_labels.len() as u32);

    let founds = std::mem::take(&mut c.async_founds);
    if c.async_infer {
        c.ctx.mint.async_block_founds.insert(fid, founds);
    }
    let (code, spans) = sroa::run(c.code, c.spans, &mut c.pools, &c.ctx.disposal_set());
    let (code, spans, pools) = peephole::run(code, spans, c.pools, &c.ctx.types, &c.regs);
    let Pools { argv, labels, .. } = pools;
    let regs = c.regs;
    let fc = rut_ir::program::FuncCode {
        name: name.text.to_string().into_boxed_str(),
        params: vec![layout.frame_ty],
        ret: TY_NIL,
        n_captures: 0,
        regs,
        argv,
        labels,
        code,
        spans,
        pos: vec![],
        host: None,
    };
    let f2 = &mut c.ctx.funcs[fid as usize];
    *f2 = fc;
    Ok(())
}

/// The frame's answer-lane type (the producer's `T`).
fn answer_ty_of_layout(ctx: &Ctx, layout: &Layout) -> TypeId {
    match ctx.types.kind(layout.frame_ty) {
        TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => fields
            .get(af::ANSWER_FIELD as usize)
            .map(|f| f.ty)
            .unwrap_or(TY_NIL),
        _ => TY_NIL,
    }
}

/// The cancelled probe at an arm: the frame's flag (read directly off
/// the frame record — the only reader) branches to the drop path or
/// the live continuation.
fn emit_cancelled_probe(c: &mut FnCompiler, sp_lo: ModuleFileSpan, l_drop: u32, l_live: u32) {
    let frame_reg = c.async_frame.as_ref().map(|f| f.frame_reg).unwrap_or(0);
    let flag = c.new_reg(TY_BOOL);
    c.emit(
        Op::GetF {
            dst: flag,
            obj: frame_reg,
            field: af::CANCELLED_FIELD,
            repr: c.ctx.types.repr_of(TY_BOOL),
        },
        sp_lo,
    );
    c.br(flag, l_drop, l_live);
}

/// Restore every cell-backed local in scope from the frame cell — the
/// uniform law: no liveness analysis, the fields ARE the storage.
fn emit_restore(c: &mut FnCompiler, sp_lo: ModuleFileSpan) {
    let frame_reg = c.async_frame.as_ref().map(|f| f.frame_reg).unwrap_or(0);
    let backs: Vec<(u16, u32, TypeId)> = c
        .locals
        .iter()
        .filter(|l| l.field != NO_FIELD)
        .map(|l| (l.reg, l.field, l.ty))
        .collect();
    for (reg, field, ty) in backs {
        let repr = c.ctx.types.repr_of(ty);
        c.emit(
            Op::GetF {
                dst: reg,
                obj: frame_reg,
                field,
                repr,
            },
            sp_lo,
        );
    }
}

/// Completion: the ANSWER lane first (nil — a valueless completion; a
/// `return expr` stores the real value on its own path and retires the
/// same way), then the DONE sentinel (null) into the state field, then
/// a plain Ret — a well-formed exit the driving loop reads off the
/// state. The order is the awaiter contract: the answer must be in
/// place BEFORE the state retires, or the woken awaiter reads a null.
fn emit_completion(c: &mut FnCompiler, sp_lo: ModuleFileSpan) {
    let frame_reg = c.async_frame.as_ref().map(|f| f.frame_reg).unwrap_or(0);
    let frame_ty = c.async_frame.as_ref().map(|f| f.frame_ty);
    let ans_ty = frame_ty.and_then(|ty| match c.ctx.types.kind(ty) {
        TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => {
            fields.get(af::ANSWER_FIELD as usize).map(|f| f.ty)
        }
        _ => None,
    });
    if let Some(ans_ty) = ans_ty {
        if c.ctx.types.is_ref(ans_ty) {
            // ref answers are nulled explicitly; prim answers are born
            // zeroed by the NewCell (the zero word IS nil/0)
            let null = c.emit_null(sp_lo);
            c.emit(
                Op::SetF {
                    obj: frame_reg,
                    field: af::ANSWER_FIELD,
                    val: null,
                    repr: c.ctx.types.repr_of(ans_ty),
                },
                sp_lo,
            );
        }
    }
    let null = c.emit_null(sp_lo);
    c.emit(
        Op::SetF {
            obj: frame_reg,
            field: af::STATE_FIELD,
            val: null,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    c.emit(Op::Ret { val: None }, sp_lo);
}

/// The drop path: retire the state first (a second abort answers
/// `false`), clear this frame's pending edge (the awaited frame's
/// awaiter slot must not keep a retired frame alive), then release
/// every ref-typed cell-backed local — `SetF null` drops the refcount;
/// the interpreter's disposal drain then runs `dispose` on the released
/// cells LIFO, in reverse declaration order — and a plain Ret.
fn emit_drop_path(c: &mut FnCompiler, sp_lo: ModuleFileSpan) {
    let frame_reg = c.async_frame.as_ref().map(|f| f.frame_reg).unwrap_or(0);
    let null = c.emit_null(sp_lo);
    c.emit(
        Op::SetF {
            obj: frame_reg,
            field: af::STATE_FIELD,
            val: null,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    // clear the pending edge, if one is set (the s0 drop path never parked)
    let pend = c.new_reg(
        c.async_frame
            .as_ref()
            .map(|f| f.frame_ty)
            .unwrap_or(TY_OPAQUE),
    );
    c.emit(
        Op::GetF {
            dst: pend,
            obj: frame_reg,
            field: af::PENDING_FIELD,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    let l_clr = c.new_label();
    let l_done = c.new_label();
    c.br(pend, l_clr, l_done);
    c.bind(l_clr);
    let null = c.emit_null(sp_lo);
    c.emit(
        Op::SetF {
            obj: pend,
            field: af::AWAITER_FIELD,
            val: null,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    c.emit(
        Op::SetF {
            obj: frame_reg,
            field: af::PENDING_FIELD,
            val: null,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    c.bind(l_done);
    // Release every ref-typed cell-backed local, in BINDING order: the
    // pending-drop drain runs LIFO, so the callbacks fire in reverse
    // declaration order (the later local's cleanup runs
    // first). `SetF null` drops the refcount; the frame cell's own
    // release later finds nulls.
    let backs: Vec<(u32, TypeId)> = c
        .locals
        .iter()
        .filter(|l| l.field != NO_FIELD)
        .map(|l| (l.field, l.ty))
        .collect();
    for (field, ty) in backs {
        if !c.ctx.types.is_ref(ty) {
            continue;
        }
        let null = c.emit_null(sp_lo);
        c.emit(
            Op::SetF {
                obj: frame_reg,
                field,
                val: null,
                repr: c.ctx.types.repr_of(ty),
            },
            sp_lo,
        );
    }
    c.emit(Op::Ret { val: None }, sp_lo);
}

/// The await expansion (`ExprKind::Await` inside an async body). The
/// operand must be an ENGINE-WOVEN future — the probe reads the
/// engine-reserved state field, so a user impl has nothing to read.
pub(crate) fn compile_await(
    c: &mut FnCompiler,
    expr: ExprRef,
    sp: ModuleFileSpan,
) -> TcResult<TypeId> {
    let Some(frame) = c.async_frame.as_ref().map(|f| AsyncFrameView {
        frame_reg: f.frame_reg,
    }) else {
        c.ctx.err(sp, "`await` outside an async fn — async/await is the Future-only vocabulary; drive futures from an async body or through a launcher");
        return Err(());
    };
    let t = c.compile_expr(expr, None)?;
    // v20 await-legality: the operand's type is `Future<T>` — the ONE
    // surface spelling (an async fn call, an `async { }` block, `sleep`,
    // a select/completer mint). Plain type identity: every producer
    // mints the closed struct, so `await` never asks "which kind" — and
    // nothing else is awaitable (the walls: a user type cannot BE a
    // Future).
    let elem = match c.ctx.future_elem(t) {
        Some(elem) => elem,
        // the quiet-audit law: a poison operand already diagnosed at
        // its own failure — the awaitable verdict on `<err>` stays
        // silent
        None if c.ctx.ty_is_err(t) => return Err(()),
        None => {
            if c.ctx.types.type_at(t).name.id == sym::LAUNCHED_FUTURE_HANDLE {
                c.ctx.err(sp, "cannot `await` a LaunchedFutureHandle — the receipt is not a Future and cannot be re-launched");
            } else if matches!(c.ctx.types.kind(t), TyKind::AsyncFrame { .. }) {
                c.ctx.err(sp, format!(
                    "`await` needs a `Future<..>` — `{}` is a raw frame type and cannot surface anymore; the call's `Future<T>` is the awaitable",
                    c.ctx.type_name(t)
                ));
            } else {
                c.ctx.err(
                    sp,
                    format!(
                        "`await` needs a Future — `{}` is not one",
                        c.ctx.type_name(t)
                    ),
                );
            }
            return Err(());
        }
    };
    let fut = c.last_reg;
    // the core `Future<T>` struct is a Data cell; its private field `h`
    // is the erasure box over the engine frame. Generated code is core's
    // implementer: unwrap `h` (field 0 is the box's payload slot) and
    // type the result with the canonical frame view the await's field
    // ops and the yield dispatch read.
    let shell_ty = c.ctx.mk_future_frame(elem);
    let hbox = c.new_reg(TY_OPT_OPAQUE);
    c.emit(
        Op::GetF {
            dst: hbox,
            obj: fut,
            field: af::FUTURE_H_FIELD,
            repr: Repr::Ref,
        },
        sp,
    );
    let fr = c.new_reg(shell_ty);
    c.emit(
        Op::GetF {
            dst: fr,
            obj: hbox,
            field: 0,
            repr: Repr::Ref,
        },
        sp,
    );
    // the CallI aims at the `Future<elem>` struct's designated yield slot
    // (the struct layout binding — every engine frame over this elem
    // fills it; the vtable dispatches by the cell's own frame type)
    let fut_inst = c.ctx.mk_future_inst(sym::FUTURE, elem);
    let yield_slot = c
        .ctx
        .iface_slot(fut_inst, 0)
        .expect("a Future instantiation has exactly one member");
    let k = c.async_frame.as_ref().expect("checked above").next_state;
    let ckpt_ty = c.async_frame.as_ref().expect("checked above").ckpt_ty;
    let l_sresume = c.new_label();
    {
        let f = c.async_frame.as_mut().expect("checked above");
        f.next_state = k + 1;
        f.arm_labels.push(l_sresume);
    }
    let sp_lo = sp;
    // THE ANSWER: the awaited frame's element — the `Future<T>` struct's
    // T (the await expression's value, the rut-http
    // face's whole point: `let r = await http_send(..)`).
    let ans_ty = elem;
    let ans = c.new_reg(ans_ty);
    // spill the future into MY pending edge FIRST — the probe may fall
    // straight through (already-done future) or park, and the resume
    // arm recovers the edge (and reads the answer) through this field
    // either way
    c.emit(
        Op::SetF {
            obj: frame.frame_reg,
            field: af::PENDING_FIELD,
            val: fr,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    // probe: null state = already done → straight to the resume arm;
    // anything else (fresh or parked) → drive it one step
    let st = c.new_reg(TY_OPAQUE);
    c.emit(
        Op::GetF {
            dst: st,
            obj: fr,
            field: af::STATE_FIELD,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    let l_drive = c.new_label();
    c.br(st, l_drive, l_sresume);
    c.bind(l_drive);
    {
        let (argv_off, argc) = c.pool_args(&[fr]);
        c.emit(
            Op::CallI {
                slot: yield_slot,
                argv_off,
                argc,
                dst: NOREG,
            },
            sp_lo,
        );
    }
    let st2 = c.new_reg(TY_OPAQUE);
    c.emit(
        Op::GetF {
            dst: st2,
            obj: fr,
            field: af::STATE_FIELD,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    let l_park = c.new_label();
    c.br(st2, l_park, l_sresume);
    // park: register the awaiter edge (pending is already spilled),
    // record MY resume state, ret — the frame suspends; the driving
    // loop re-enqueues it when the awaited frame completes (or the
    // timer fires)
    c.bind(l_park);
    {
        let frame_reg = frame.frame_reg;
        c.emit(
            Op::SetF {
                obj: fr,
                field: af::AWAITER_FIELD,
                val: frame_reg,
                repr: Repr::Ref,
            },
            sp_lo,
        );
        let e = c.new_reg(ckpt_ty);
        c.emit(
            Op::EnumNew {
                dst: e,
                ty: ckpt_ty,
                member: k,
            },
            sp_lo,
        );
        c.emit(
            Op::SetF {
                obj: frame_reg,
                field: af::STATE_FIELD,
                val: e,
                repr: Repr::Ref,
            },
            sp_lo,
        );
        c.emit(Op::Ret { val: None }, sp_lo);
    }
    // the resume arm — the brtable lands here after the park, and the
    // ready paths fall in: the cancelled probe first, then the pending
    // edges clear, then the locals restore, then the ANSWER read, then
    // the continuation
    c.bind(l_sresume);
    let l_drop = c.new_label();
    let l_live = c.new_label();
    emit_cancelled_probe(c, sp_lo, l_drop, l_live);
    c.bind(l_live);
    let frame_reg = frame.frame_reg;
    // the spilled edge IS the awaited future (set before the probe);
    // clear both halves of the pair through it, and keep the register —
    // the answer read below goes through the same edge
    let fut2 = c.new_reg(shell_ty);
    c.emit(
        Op::GetF {
            dst: fut2,
            obj: frame_reg,
            field: af::PENDING_FIELD,
            repr: Repr::Ref,
        },
        sp_lo,
    );
    {
        let null = c.emit_null(sp_lo);
        c.emit(
            Op::SetF {
                obj: fut2,
                field: af::AWAITER_FIELD,
                val: null,
                repr: Repr::Ref,
            },
            sp_lo,
        );
        c.emit(
            Op::SetF {
                obj: frame_reg,
                field: af::PENDING_FIELD,
                val: null,
                repr: Repr::Ref,
            },
            sp_lo,
        );
    }
    emit_restore(c, sp_lo);
    // THE ANSWER READ: the completed frame stored its value in its
    // answer lane before retiring the state field — the resume arm
    // lifts it as the await expression's value
    c.emit(
        Op::GetF {
            dst: ans,
            obj: fut2,
            field: af::ANSWER_FIELD,
            repr: c.ctx.types.repr_of(ans_ty),
        },
        sp_lo,
    );
    // the continuation label: the arm jumps to the code right after the
    // await (which may sit inside a loop — the state machine re-enters
    // the loop body at its continuation)
    let l_cont = c.new_label();
    c.jmp(l_cont);
    c.bind(l_drop);
    emit_drop_path(c, sp_lo);
    c.bind(l_cont);
    // the await's value — set AFTER the drop path's spill (new_reg
    // drives last_reg, and the drop path's null constants must not
    // win); the consumer (a let, an arg, a return) reads it from here
    c.last_reg = ans;
    Ok(ans_ty)
}

struct AsyncFrameView {
    frame_reg: u16,
}

/// The async call site (`compile_free_fn_call`'s is_async arm): mint
/// the frame cell, store the argument values, arm the entry state —
/// the call's value IS the frame, typed as the closed `Future<ret>`
/// struct (the call's answer is the frame's answer lane; the register
/// keeps the frame's own type for the field ops the await emits).
pub(crate) fn compile_async_call(
    c: &mut FnCompiler,
    name: rut_ast::Name,
    fnode: InFile<Handle<FnNode>>,
    args: &[ExprRef],
    _expected: Option<TypeId>,
    sp: ModuleFileSpan,
) -> TcResult<TypeId> {
    let fd = fnode.get(c.ctx.files).clone();
    let sp_lo = sp;
    if !fd.generics.is_empty() {
        c.ctx
            .err(sp, "generic async fns are not woven in this build");
        return Err(());
    }
    if args.len() != fd.params.len() {
        c.ctx.err(
            sp,
            format!(
                "call arity: {} args for {} params",
                args.len(),
                fd.params.len()
            ),
        );
        return Err(());
    }
    // compile the args against the declared parameter types. The
    // trait-typed parameters' origins ride the Inst — the woven body's
    // param bindings read them (origin counting), so a boxed argument
    // with a single tracked origin re-binds statically inside the body;
    // untracked boxes stay vtable-dispatched (their fills were proved
    // at their boxing sites). The CALLEE's annotations resolve under
    // ITS file's scope (this runs before the callee's window opens;
    // the args themselves are the caller's nodes and compile in its
    // scope).
    let saved_mod = c.ctx.cur_mod;
    c.ctx.enter(fnode.file);
    let param_tys: Vec<TypeId> = fd
        .params
        .iter()
        .map(|&p| c.ctx.param_ty(p).map_or(TY_I32, |t| c.resolve_type_now(t)))
        .collect();
    c.ctx.cur_mod = saved_mod;
    let mut aregs = Vec::new();
    let mut atys = Vec::new();
    let mut origins = Vec::new();
    for (i, a) in args.iter().enumerate() {
        let pt = param_tys[i];
        let t = c.compile_expr(*a, Some(pt))?;
        if !c.widens_val(*a, t, pt) {
            c.ctx.err(
                c.ctx.at_any(a.any()),
                format!(
                    "argument {} is `{}`, `{}` expected",
                    i + 1,
                    c.ctx.type_name(t),
                    c.ctx.type_name(pt)
                ),
            );
        }
        c.widen_to_slot(t, pt, sp_lo);
        aregs.push(c.last_reg);
        atys.push(pt);
        if matches!(c.ctx.types.kind(pt), TyKind::IfaceObj { .. }) {
            if !matches!(c.ctx.types.kind(t), TyKind::IfaceObj { .. }) {
                origins.push(t);
            } else {
                let tracked = match a {
                    ExprRef::Path(ph) if ph.get(c.ctx.ast()).segs.len() == 1 => {
                        c.origins_of(ph.get(c.ctx.ast()).segs[0].name.ident)
                    }
                    _ => Vec::new(),
                };
                if tracked.len() == 1 {
                    origins.push(tracked[0]);
                }
            }
        }
    }
    let inst = crate::check::Inst {
        key: crate::check::FnKey::Free(c.ctx.ir_name(name)),
        subst: vec![],
        iface_origins: origins,
    };
    let fid = c.ctx.ensure_inst(inst.clone());
    if !c.ctx.mint.async_layout.contains_key(&fid) {
        c.ctx.compile_queue(inst)?;
    }
    // the weave's own legality ran above (the declaration-level law,
    // generics) — its diagnostics precede the call-shape checks
    let layout = *c.ctx.mint.async_layout.get(&fid).ok_or(())?; // the weave failed (diagnostics recorded)
    let ret_ty = answer_ty_of_layout(c.ctx, &layout);
    mint_frame(c, layout, &aregs, &atys, sp_lo);
    // the call's type IS the closed `Future<ret>` struct — generic
    // inference (`launch_future(work())` binding `T := nil`) unifies
    // through the element, structurally
    Ok(c.ctx.mk_future(ret_ty))
}

/// The `async { }` block call site (the async primitive, v20):
/// captures by value per the capture law, weaves the block body into
/// its own frame fn (the same machinery an `async fn` body uses), and
/// mints the frame — the expression's value, typed `Future<T>`.
///
/// The answer type: the expected type's element in an annotated
/// position (`let f: Future<str> = async { .. }`, a `select2` arm),
/// else the unified `return` types of an inference weave. `return` in
/// the block is the FUTURE's answer, not any enclosing fn's.
pub(crate) fn compile_async_block(
    c: &mut FnCompiler,
    node: InFile<Handle<AsyncBlockNode>>,
    expected: Option<TypeId>,
    sp: ModuleFileSpan,
) -> TcResult<TypeId> {
    let body = node.get(c.ctx.files).body;
    // expected flow-in: a `Future<elem>` context names the answer
    let expected_elem = expected.and_then(|e| c.ctx.future_elem(e));
    // capture analysis: names in the block that resolve to ENCLOSING
    // locals (the block's own bindings never reach this table) — the
    // for-of emit closure's law. Cell-backed captures pool the SHARED
    // cell; the rest copy their current value (the capture law).
    let mut referenced = Vec::new();
    c.scan_names_expr(ExprRef::Block(body), &mut referenced);
    let mut caps: Vec<(rut_ir::Name, TypeId)> = Vec::new();
    let mut cap_regs: Vec<u16> = Vec::new();
    for n in referenced {
        if caps.iter().any(|(cn, _)| cn.id == n) {
            continue;
        }
        if let Some(l) = c.lookup(n).cloned() {
            caps.push((l.name.clone(), l.ty));
            cap_regs.push(c.read_local(&l, sp));
        }
    }
    // the two-pass weave: pass 1 records the returns' found types
    // (infer), the call site unifies them into the answer type, pass 2
    // re-weaves against it — unless the expected type already named it.
    // The Inst carries the creation site's substitution (one async
    // block node compiles once per enclosing generic substitution —
    // the reseeded multi-seed shape) and the sig keys by the
    // instantiation's fid.
    let inst = crate::check::Inst {
        key: crate::check::FnKey::AsyncBlock(node),
        subst: c.subst.clone(),
        iface_origins: vec![],
    };
    let fid = c.ctx.ensure_inst(inst.clone());
    let diags_before = c.ctx.diags.len();
    let guess = expected_elem.unwrap_or(TY_NIL);
    let body = InFile::new(node.file, body);
    let plan = |ret: TypeId, infer: bool| crate::check::AsyncBlockSig {
        body,
        caps: caps.clone(),
        ret,
        infer,
    };
    c.ctx
        .mint
        .async_block_sigs
        .insert(fid, plan(guess, expected_elem.is_none()));
    if !c.ctx.mint.async_layout.contains_key(&fid) {
        c.ctx.compile_queue(inst.clone())?;
    }
    if c.ctx.diags.len() > diags_before {
        return Err(()); // the weave's diagnostics surfaced once
    }
    let elem = match expected_elem {
        Some(e) => e,
        None => {
            let founds = c
                .ctx
                .mint
                .async_block_founds
                .remove(&fid)
                .unwrap_or_default();
            let mut first: Option<TypeId> = None;
            let mut bad: Option<(TypeId, TypeId)> = None;
            for f in founds {
                match first {
                    None => first = Some(f),
                    Some(t) if t != f => {
                        bad = Some((t, f));
                        break;
                    }
                    _ => {}
                }
            }
            if let Some((a, b)) = bad {
                // the quiet-audit law: a poison return already
                // diagnosed at its own failure — the disagreement
                // against `<err>` stays silent
                if !c.ctx.ty_is_err(a) && !c.ctx.ty_is_err(b) {
                    c.ctx.err(sp, format!(
                        "an async block's returns disagree — `{}` and `{}` (the answer is ONE type; annotate the binding to pin it)",
                        c.ctx.type_name(a),
                        c.ctx.type_name(b)
                    ));
                    return Err(());
                }
            }
            first.unwrap_or(TY_NIL)
        }
    };
    // pass 2: the found answer re-weaves (checks now armed). The
    // expected-typed path weaves once, checked from the start.
    if expected_elem.is_none() {
        c.ctx.mint.async_block_sigs.insert(fid, plan(elem, false));
        c.ctx.compile_queue(inst.clone())?;
        if c.ctx.diags.len() > diags_before {
            return Err(());
        }
    }
    let Some(layout) = c.ctx.mint.async_layout.get(&fid).copied() else {
        return Err(()); // unreachable — the weave minted it
    };
    mint_frame(
        c,
        layout,
        &cap_regs,
        &caps.iter().map(|(_, t)| *t).collect::<Vec<_>>(),
        sp,
    );
    Ok(c.ctx.mk_future(elem))
}

/// The weaved body of one `async { }` block instantiation: the mint
/// plan supplies captures + answer; the shared weave does the rest.
pub(crate) fn compile_async_block_fn(
    ctx: &mut Ctx,
    fid: u32,
    node: InFile<Handle<AsyncBlockNode>>,
) -> TcResult<()> {
    let Some(sig) = ctx.mint.async_block_sigs.get(&fid).cloned() else {
        return Ok(()); // no plan — the block was never a call site
    };
    let label = format!("#async@{}", node.value.index());
    let id = ctx.intern(&label);
    let name = rut_ir::Name::new(id, label);
    let layout = ensure_layout(ctx, fid, name.clone(), sig.ret, sig.caps.clone());
    weave_async_body_infer(
        ctx,
        fid,
        name,
        layout,
        sig.body,
        sig.caps,
        Vec::new(),
        sig.infer,
    )
}

/// The shared mint: a zeroed frame cell, the producer's values into the
/// LOCALS_BASE fields, the s0 state armed — the call's value IS the
/// frame (the register keeps the frame's own type; the expression's
/// type is the `Future<T>` the caller sees).
fn mint_frame(
    c: &mut FnCompiler,
    layout: Layout,
    vals: &[u16],
    tys: &[TypeId],
    sp_lo: ModuleFileSpan,
) {
    let frame = c.new_reg(layout.frame_ty);
    c.emit(
        Op::NewCell {
            dst: frame,
            ty: layout.frame_ty,
        },
        sp_lo,
    );
    for (i, &r) in vals.iter().enumerate() {
        let field = af::LOCALS_BASE + i as u32;
        let repr = c.ctx.types.repr_of(tys[i]);
        c.emit(
            Op::SetF {
                obj: frame,
                field,
                val: r,
                repr,
            },
            sp_lo,
        );
    }
    let e = c.new_reg(layout.ckpt_ty);
    c.emit(
        Op::EnumNew {
            dst: e,
            ty: layout.ckpt_ty,
            member: 0,
        },
        sp_lo,
    );
    c.emit(
        Op::SetF {
            obj: frame,
            field: af::STATE_FIELD,
            val: e,
            repr: c.ctx.types.repr_of(layout.ckpt_ty),
        },
        sp_lo,
    );
    // the call's value is core's `Future<T>` struct over the frame (the
    // engine's representation behind the surface spelling)
    let elem = answer_ty_of_layout(c.ctx, &layout);
    wrap_frame(c, frame, layout.frame_ty, elem, sp_lo);
}

/// Mint the engine-backed sleep future once: the sleep
/// frame, its two-state checkpoint enum, the `Future<nil>` impl row,
/// and the engine-thunk yield (`{host}_yield` — arm_timer on the
/// fresh arm, done on the resumed one). `host` is the CALLED row's
/// own registration name (`futures::__sleep`) — the thunk and its
/// sealing wrapper derive their names from it directly, so no package
/// name is hard-coded in the compiler. The host set's `sleep` wrapper
/// is the only intended caller; the VM's timer map does the waiting.
pub(crate) fn ensure_sleep_future(ctx: &mut Ctx, host: &str) -> TcResult<()> {
    if ctx.mint.sleep_minted {
        return Ok(());
    }
    ctx.mint.sleep_minted = true;
    // the labels render ONCE, at mint: each synthesized row's text is
    // the string the mint site spells (the interner keeps the id)
    let ckpt_ty = {
        let ckpt_name = rut_ir::Name::new(rut_ir::sym::CKPT, af::SLEEP_CKPT);
        let members = vec![
            (rut_ir::Name::new(rut_ir::sym::CKPT, "#s0"), 0),
            (rut_ir::Name::new(rut_ir::sym::CKPT, "#s1"), 1),
        ];
        ctx.types.push(RutType {
            name: ckpt_name,
            inst: None,
            kind: TyKind::Enum { members },
        })
    };
    let frame_field = |_ctx: &mut Ctx, name: &str, ty: TypeId| FieldInfo {
        name: rut_ir::Name::new(rut_ir::sym::FRAME, name),
        ty,
        vis: FieldVis::Pub,
        is_const: false,
    };
    let frame_ty = {
        let name = rut_ir::Name::new(rut_ir::sym::FRAME, af::SLEEP_FRAME);
        let fields = vec![
            frame_field(ctx, "state", ckpt_ty),
            frame_field(ctx, "cancelled", TY_BOOL),
            frame_field(ctx, "awaiter", TY_OPAQUE),
            frame_field(ctx, "pending", TY_OPAQUE),
            // the ANSWER lane — every engine frame carries one (nil
            // here; the await's resume arm reads it uniformly)
            frame_field(ctx, "answer", TY_NIL),
            frame_field(ctx, "ms", TY_U32),
        ];
        ctx.types.push(RutType {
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
    let fut_ty = ctx.mk_future(TY_NIL);
    ctx.mint.frame_fut_ty.insert(frame_ty, fut_ty);
    let fut_inst = ctx.mk_future_inst(sym::FUTURE, TY_NIL);
    let slot = ctx
        .iface_slot(fut_inst, 0)
        .expect("Future has exactly one member");
    // the yield pair derives from the CALLED row's registration name:
    // `futures::__sleep` spells `futures::__sleep_yield` +
    // `futures::__sleep_yield.wrap` — the row family one home owns.
    let thunk_label: Box<str> = format!("{host}_yield").into();
    let thunk_name = ctx.intern(&thunk_label);
    let wrap_label: Box<str> = format!("{host}_yield.wrap").into();
    let wrap_name = ctx.intern(&wrap_label);
    // both FuncCodes write HERE, at the mint (the `ensure_host_async`
    // pattern): the thunk is the bodyless host row the join binds,
    // the wrapper the sealing fn the vtable fill points at. A
    // declared local row's fid REUSES the unit lay's inst (the key
    // dedups), so the owning package's own thunk id stays one.
    let thunk_fid = ctx.ensure_inst(crate::check::Inst {
        key: crate::check::FnKey::HostThunk(rut_ir::Name::new(thunk_name, thunk_label.clone())),
        subst: vec![],
        iface_origins: vec![],
    });
    ctx.funcs[thunk_fid as usize] = rut_ir::program::FuncCode {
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
    };
    let wfid = ctx.ensure_inst(crate::check::Inst {
        key: crate::check::FnKey::HostThunk(rut_ir::Name::new(wrap_name, wrap_label.clone())),
        subst: vec![],
        iface_origins: vec![],
    });
    // the SEALING WRAPPER (the opaque-crossings phase): the yield slot's
    // ABI is engine-wide — recv = the raw frame (every weaved async fn
    // shares it) — while the host row crosses `opaque`. The vtable fill
    // points at this tiny compiler-minted fn, which seals the frame
    // into an erasure box and calls the host thunk; the row's wire is
    // then a box, the shared ABI is untouched.
    ctx.funcs[wfid as usize] = rut_ir::program::FuncCode {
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
    };
    ctx.mint.extra_vtable_fills.push((frame_ty, slot, wfid));
    ctx.mint.frame_yield_slot.insert(frame_ty, slot);
    // the mint's own record: the tracked frame row id — the drain's
    // AsyncRow reads it directly (no re-derivation)
    ctx.mint.sleep_frame_ty = Some(frame_ty);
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
pub(crate) fn ensure_engine_yield_pair(ctx: &mut Ctx, host: &str) -> TcResult<(u32, u32)> {
    let thunk_label: Box<str> = format!("{host}_yield").into();
    let thunk_name = ctx.intern(&thunk_label);
    let wrap_label: Box<str> = format!("{host}_yield.wrap").into();
    let wrap_name = ctx.intern(&wrap_label);
    let thunk_fid = ctx.ensure_inst(crate::check::Inst {
        key: crate::check::FnKey::HostThunk(rut_ir::Name::new(thunk_name, thunk_label.clone())),
        subst: vec![],
        iface_origins: vec![],
    });
    // the bodyless thunk: `host` names the registered row
    ctx.funcs[thunk_fid as usize] = rut_ir::program::FuncCode {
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
    };
    let wfid = ctx.ensure_inst(crate::check::Inst {
        key: crate::check::FnKey::HostThunk(rut_ir::Name::new(wrap_name, wrap_label.clone())),
        subst: vec![],
        iface_origins: vec![],
    });
    // the sealing wrapper (shared across instantiations — the frame
    // register is `opaque`, the seal is the erasure, not a re-type)
    ctx.funcs[wfid as usize] = rut_ir::program::FuncCode {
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
    };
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
pub(crate) fn ensure_select_future(
    ctx: &mut Ctx,
    host: &str,
    a_ans: TypeId,
    b_ans: TypeId,
    sp: ModuleFileSpan,
) -> TcResult<()> {
    if ctx.mint.select_minted.contains_key(&(a_ans, b_ans)) {
        return Ok(());
    }
    let either2_name = ctx.intern("Either2");
    if ctx.find_data(either2_name).is_none() {
        ctx.err(
            sp,
            "`__select2` is engine-internal — the typed surface is futures' `select2`",
        );
        return Err(());
    }
    let composite = ctx.mk_data_inst(either2_name, vec![a_ans, b_ans], sp);
    let composite_name = ctx.type_name(composite).to_string();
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
        ctx,
        &format!("{}{}>", af::SELECT2_FRAME_PREFIX, composite_name),
        af::SELECT_CKPT,
        &[("#s0", 0), ("#s1", 1)],
        composite,
        extras,
    )?;
    let (thunk_fid, wfid) = ensure_engine_yield_pair(ctx, host)?;
    finish_engine_future(ctx, frame_ty, composite, thunk_fid, wfid);
    ctx.mint.select_minted.insert((a_ans, b_ans), frame_ty);
    Ok(())
}

/// Mint the engine-backed select-all future for one element answer
/// (idempotent per element): the cohort frame
/// `#frame@select_all<T>` — the standard engine layout plus the sealed
/// `[Future<T>]` slot — and the `(u32, T)` tuple as the answer lane's
/// composite. The yield (`{host}_yield`) launches every cohort
/// member on the fresh arm and arbitrates the first retirement;
/// `host` is the CALLED row's own registration name.
pub(crate) fn ensure_select_all_future(
    ctx: &mut Ctx,
    host: &str,
    t_ans: TypeId,
    _sp: ModuleFileSpan,
) -> TcResult<()> {
    if ctx.mint.select_all_minted.contains_key(&t_ans) {
        return Ok(());
    }
    let composite = ctx.mk_tuple(vec![TY_U32, t_ans]);
    let t_name = ctx.type_name(t_ans).to_string();
    let extras = vec![FieldInfo {
        name: rut_ir::Name::new(rut_ir::sym::FRAME, "cohort"),
        ty: TY_OPAQUE,
        vis: FieldVis::Pub,
        is_const: false,
    }];
    let frame_ty = mint_engine_future(
        ctx,
        &format!("{}{}>", af::SELECT_ALL_FRAME_PREFIX, t_name),
        af::SELECT_ALL_CKPT,
        &[("#s0", 0), ("#s1", 1)],
        composite,
        extras,
    )?;
    let (thunk_fid, wfid) = ensure_engine_yield_pair(ctx, host)?;
    finish_engine_future(ctx, frame_ty, composite, thunk_fid, wfid);
    ctx.mint.select_all_minted.insert(t_ans, frame_ty);
    Ok(())
}

/// Mint the engine-backed completer future for one answer type
/// (idempotent per answer): the manual frame `#frame@completer<T>` —
/// the standard engine layout, no body. `completer()` mints it cold;
/// `resolve` stores the answer and retires the frame engine-side, and
/// the yield (`{host}_yield`, derived from the CALLED row's
/// registration name) is a no-op except for the cancelled
/// retire — the future progresses when the resolution RIGHT fires.
pub(crate) fn ensure_completer_future(ctx: &mut Ctx, host: &str, t_ans: TypeId) -> TcResult<()> {
    if ctx.mint.completer_minted.contains_key(&t_ans) {
        return Ok(());
    }
    let frame_name = format!("{}{}>", af::COMPLETER_FRAME_PREFIX, ctx.type_name(t_ans));
    let frame_ty = mint_engine_future(
        ctx,
        &frame_name,
        af::COMPLETER_CKPT,
        &[("#s0", 0)],
        t_ans,
        vec![],
    )?;
    let (thunk_fid, wfid) = ensure_engine_yield_pair(ctx, host)?;
    finish_engine_future(ctx, frame_ty, t_ans, thunk_fid, wfid);
    ctx.mint.completer_minted.insert(t_ans, frame_ty);
    Ok(())
}

/// The shared frame mint: a `TyKind::AsyncFrame` frame over the
/// standard engine layout (state, cancelled, awaiter, pending, answer)
/// plus `extra` trailing slots, and its checkpoint enum. The answer lane
/// is `answer_ty` — for the competition rows that is the COMPOSITE
/// (`Either2<A, B>` / `(u32, T)`), so a chained composition reads the
/// child's answer spelling straight off the field.
fn mint_engine_future(
    ctx: &mut Ctx,
    frame_name: &str,
    ckpt_name: &str,
    ckpt_members: &[(&str, i64)],
    answer_ty: TypeId,
    extra: Vec<FieldInfo>,
) -> TcResult<TypeId> {
    let field = |_ctx: &mut Ctx, name: &str, ty: TypeId| FieldInfo {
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
        ctx.types.push(RutType {
            name,
            inst: None,
            kind: TyKind::Enum { members },
        })
    };
    let mut fields = vec![
        field(ctx, "state", ckpt_ty),
        field(ctx, "cancelled", TY_BOOL),
        field(ctx, "awaiter", TY_OPAQUE),
        field(ctx, "pending", TY_OPAQUE),
        field(ctx, "answer", answer_ty),
    ];
    fields.extend(extra);
    let name = rut_ir::Name::new(rut_ir::sym::FRAME, frame_name);
    Ok(ctx.types.push(RutType {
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
fn finish_engine_future(
    ctx: &mut Ctx,
    frame_ty: TypeId,
    answer_ty: TypeId,
    _thunk_fid: u32,
    wfid: u32,
) {
    // the mint's own Future row: materialize (idempotent) and RECORD
    // the pair — the drain's `fut_ty` reads this directly, never an
    // inversion over the shared structurally-deduped Future rows
    let fut_ty = ctx.mk_future(answer_ty);
    ctx.mint.frame_fut_ty.insert(frame_ty, fut_ty);
    let fut_inst = ctx.mk_future_inst(sym::FUTURE, answer_ty);
    let slot = ctx
        .iface_slot(fut_inst, 0)
        .expect("Future has exactly one member");
    ctx.mint.extra_vtable_fills.push((frame_ty, slot, wfid));
    ctx.mint.frame_yield_slot.insert(frame_ty, slot);
}

/// A `HostThunk` inst's FuncCode — TWO table lookups, one shape. A
/// DECLARED local row (the unit lay's `host_row_sigs`) is the
/// bodyless `FuncCode` whose `host` names the registration string
/// the embedder binds; the intrinsic table's native rows (v36) mint
/// the same shape over the engine's pre-bound names. The engine-backed
/// yield pairs (`{host}_yield` + `.wrap`) write their FuncCodes at the
/// MINT (`ensure_sleep_future` / `ensure_engine_yield_pair` — the
/// `ensure_host_async` pattern), so nothing re-derives them here, and
/// a key in neither table (a minted WRAPPER, mostly) keeps the code
/// its mint already wrote.
pub(crate) fn compile_host_thunk(
    ctx: &mut Ctx,
    fid: u32,
    thunk_name: rut_ir::Name,
) -> TcResult<()> {
    // the registration key is a STRING (the embedder's binding name)
    let key: Box<str> = thunk_name.text;
    // the unit's own declared rows: the bodyless `FuncCode` whose
    // `host` routes the registry to the embedder's registered body
    if let Some((params, ret)) = ctx.host_row_sigs.get(&key).cloned() {
        ctx.funcs[fid as usize] = rut_ir::program::FuncCode {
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
        };
        return Ok(());
    }
    // the intrinsic table's native rows (v36): a bodyless
    // `FuncCode` whose `host` names the engine's pre-bound row.
    if let Some((params, ret)) = ctx.native_thunks.get(&key).cloned() {
        ctx.funcs[fid as usize] = rut_ir::program::FuncCode {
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
        };
    }
    Ok(())
}

// ---- the host future lane (phase 4): `pub host async fn` ----
//
// Calling a host async fn mints a COLD engine-woven Future frame whose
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
// the ExternFn). No new ops — the wrapper compiles from existing
// vocabulary (GetF/Br/Call/Box/SetF/Ret), so no version bump rode
// this change.

/// Mint the host future machinery of one async host fn (idempotent per
/// extern fn): the hidden frame type, the `Future<ret>` impl row, the
/// wrapper vtable fill, and the four bodyless host thunks (`__start`/
/// `__yield`/`__take`/`__cancel`) the wrapper and call site dispatch.
pub(crate) fn ensure_host_async(
    ctx: &mut Ctx,
    name: IdentId,
    ef: &crate::check::ExternFn,
) -> TcResult<crate::check::HostAsyncLayout> {
    // the mint is per (file, fn): two files' same-named bindings are
    // two rows (the per-file law) — each mints its own machinery
    let key = (crate::check::Site::Module(ctx.cur_mod), name);
    if let Some(l) = ctx.mint.host_async.get(&key) {
        return Ok(*l);
    }
    let sp = ctx.files.module_file_span(ModuleFileId(0));
    let ret_ty = ef.ret;
    // the registration name is the row family's ONE source of truth —
    // it rides the decl surface (`ExportedFn::host`)
    let Some(host) = ef.host.clone() else {
        ctx.err(
            sp,
            format!(
                "`{}` is an async host fn, but its export row carries no registration name — only declared host rows can cross async",
                ef.name.text
            ),
        );
        return Err(());
    };
    // the hidden frame type: the engine-reserved layout, the HOST cell
    // in the state field, the answer lane at LOCALS_BASE (host frames
    // carry no body locals)
    let field = |_ctx: &mut Ctx, name: &str, ty: TypeId| FieldInfo {
        name: rut_ir::Name::new(rut_ir::sym::FRAME, name),
        ty,
        vis: FieldVis::Pub,
        is_const: false,
    };
    let frame_name = format!("{}{}", af::HOST_FRAME_PREFIX, ef.name.text);
    let frame_ty = {
        let name = rut_ir::Name::new(rut_ir::sym::FRAME, frame_name);
        let fields = vec![
            field(ctx, "state", TY_OPAQUE),
            field(ctx, "cancelled", TY_BOOL),
            field(ctx, "awaiter", TY_OPAQUE),
            field(ctx, "pending", TY_OPAQUE),
            field(ctx, "answer", ret_ty),
        ];
        ctx.types.push(RutType {
            name,
            inst: None,
            kind: TyKind::AsyncFrame { host: true, fields },
        })
    };
    // the Future<ret> designated slot (the closed struct's layout
    // binding) — the wrapper's vtable fill carries the yield
    let fut_inst = ctx.mk_future_inst(sym::FUTURE, ret_ty);
    let slot = ctx
        .iface_slot(fut_inst, 0)
        .expect("Future has exactly one member");
    // the four bodyless host thunks; the minted FuncCode's NAME is the
    // registered row name (the join resolves `host` by it)
    let row = |ctx: &mut Ctx, suffix: &str, params: Vec<TypeId>, ret: TypeId| -> u32 {
        let text: Box<str> = format!("{host}{suffix}").into();
        let id = ctx.intern(&text);
        let fid = ctx.ensure_inst(crate::check::Inst {
            key: crate::check::FnKey::HostThunk(rut_ir::Name::new(id, text.clone())),
            subst: vec![],
            iface_origins: vec![],
        });
        ctx.funcs[fid as usize] = rut_ir::program::FuncCode {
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
        };
        fid
    };
    let start_fid = row(ctx, "__start", ef.params.clone(), TY_OPAQUE);
    let yield_fid = row(ctx, "__yield", vec![TY_OPAQUE], TY_I32);
    let take_fid = row(ctx, "__take", vec![TY_OPAQUE], ret_ty);
    let cancel_fid = row(ctx, "__cancel", vec![TY_OPAQUE], TY_NIL);
    // the sealing wrapper (the `__sleep_yield.wrap` precedent's cousin):
    // the yield slot's ABI is engine-wide — recv = the raw frame, the
    // only argument — and the ROWS cross `opaque`. The state cell IS
    // already an opaque box (the start row's answer), so one `Box` per
    // row call seals; the hand-assembled ops carry the cancel probe and
    // the take marshal. One argv span `[r1]` serves all three row
    // calls — every `argv_off` is 0.
    let wrap_id = ctx.intern(&format!("{host}__yield.wrap"));
    let wfid = ctx.ensure_inst(crate::check::Inst {
        key: crate::check::FnKey::HostThunk(rut_ir::Name::new(
            wrap_id,
            format!("{host}__yield.wrap"),
        )),
        subst: vec![],
        iface_origins: vec![],
    });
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
            repr: ctx.types.repr_of(TY_BOOL),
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
            repr: ctx.types.repr_of(ret_ty),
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
    ctx.funcs[wfid as usize] = rut_ir::program::FuncCode {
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
    };
    ctx.mint.extra_vtable_fills.push((frame_ty, slot, wfid));
    ctx.mint.frame_yield_slot.insert(frame_ty, slot);
    let l = crate::check::HostAsyncLayout {
        frame_ty,
        start_fid,
    };
    ctx.mint.host_async.insert(key, l);
    Ok(l)
}

/// The async host call site (`compile_free_fn_call`'s extern arm, the
/// `is_async` split): call `__start` with the declared params (the
/// answer IS the state cell), mint the cold frame over it, and hand
/// the frame back — the call's value IS the frame, typed as its hidden
/// type (which widens to `Future<T>` through the minted impl).
pub(crate) fn compile_host_async_call(
    c: &mut FnCompiler,
    name: IdentId,
    ef: &crate::check::ExternFn,
    args: &[ExprRef],
    _expected: Option<TypeId>,
    sp: ModuleFileSpan,
) -> TcResult<TypeId> {
    let sp_lo = sp;
    let layout = ensure_host_async(c.ctx, name, ef)?;
    if args.len() != ef.params.len() {
        c.ctx.err(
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
            c.ctx.err(
                c.ctx.at_any(a.any()),
                format!(
                    "argument {} is `{}`, `{}` expected",
                    i + 1,
                    c.ctx.type_name(t),
                    c.ctx.type_name(ef.params[i])
                ),
            );
        }
        c.widen_to_slot(t, ef.params[i], sp_lo);
        aregs.push(c.last_reg);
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
fn wrap_frame(
    c: &mut FnCompiler,
    frame: u16,
    frame_ty: TypeId,
    elem: TypeId,
    sp_lo: ModuleFileSpan,
) -> TypeId {
    let future_ty = c.ctx.mk_future(elem);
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
    c.last_reg = fut;
    future_ty
}

// ---- the crossed-export lane (plan10 phase 3): `pub async fn` ----
//
// An exported async fn crosses through its START WRAPPER — the
// owner-side materialization of the sugar law's call shape
// (`async fn f(p) -> T` ≡ `fn f(p) -> Future<T> { mint the frame;
// return it }`): declared params into a fresh frame's LOCALS_BASE
// fields, the s0 checkpoint armed, the frame cell the answer. The
// export row spells the REAL `is_async` and the ANSWER type (the
// host-row convention) with `local` naming the wrapper, so the
// importer's call is the ordinary cross-package Call; the driven half
// stays the exporter's woven body, reached through the frame's yield
// slot exactly as for a local call. The spike's verdict (recorded in
// the phase commit): the WEAVE cannot cross to the importer — the
// cell-backed-locals law grows the frame type while the OWNER's body
// compiles, so an importer-minted frame under-sizes the driven half's
// field ops; the wrapper keeps every mint in the unit that knows the
// layout.

impl<'a> Ctx<'a> {
    /// Materialize the start wrapper of one exported async fn: the
    /// plain fn the export row's `local` names. `params`/`ret` are the
    /// DECLARED signature the caller resolved for the row (one
    /// resolution, one spelling). Idempotent per woven fid — the
    /// wrapper is one body per export, whatever the local call traffic
    /// wove first.
    pub(crate) fn ensure_async_start(
        &mut self,
        name: IdentId,
        fid: u32,
        params: Vec<TypeId>,
        ret: TypeId,
    ) -> u32 {
        if let Some(&s) = self.mint.async_starts.get(&fid) {
            return s;
        }
        let layout = *self
            .mint
            .async_layout
            .get(&fid)
            .expect("the export's woven layout (the eager root wove it)");
        let fut_ty = self.mk_future(ret);
        // regs: r0.. the argument values (the CALL ABI — args land at
        // 0..n), then the frame, then the s0 staging register
        let n = params.len();
        let mut regs = params.clone();
        regs.push(layout.frame_ty);
        regs.push(layout.ckpt_ty);
        regs.push(fut_ty);
        let frame = n as u16;
        let ckpt = (n + 1) as u16;
        let fut = (n + 2) as u16;
        let mut code = Vec::with_capacity(2 * n + 5);
        code.push(Op::NewCell {
            dst: frame,
            ty: layout.frame_ty,
        });
        for (i, p) in params.iter().enumerate() {
            code.push(Op::SetF {
                obj: frame,
                field: af::LOCALS_BASE + i as u32,
                val: i as u16,
                repr: self.types.repr_of(*p),
            });
        }
        code.push(Op::EnumNew {
            dst: ckpt,
            ty: layout.ckpt_ty,
            member: 0,
        });
        code.push(Op::SetF {
            obj: frame,
            field: af::STATE_FIELD,
            val: ckpt,
            repr: self.types.repr_of(layout.ckpt_ty),
        });
        // the crossing's value is the core `Future<T>` struct over the
        // armed frame — the hidden slot box is the engine's handle
        code.push(Op::Box {
            dst: frame,
            val: frame,
            ty: layout.frame_ty,
        });
        code.push(Op::NewCell {
            dst: fut,
            ty: fut_ty,
        });
        code.push(Op::SetF {
            obj: fut,
            field: af::FUTURE_H_FIELD,
            val: frame,
            repr: Repr::Ref,
        });
        code.push(Op::Ret { val: Some(fut) });
        let sname: Box<str> = format!("{}{}", af::START_PREFIX, self.fn_text(name)).into();
        let sfid = self.funcs.len() as u32;
        self.funcs.push(rut_ir::program::FuncCode {
            name: sname,
            regs,
            params,
            ret: fut_ty,
            n_captures: 0,
            argv: vec![],
            labels: vec![],
            code,
            spans: vec![],
            pos: vec![],
            host: None,
        });
        self.mint.async_starts.insert(fid, sfid);
        sfid
    }
}

/// The crossed call's ANNOTATION layout (plan10 phase 3): the frame and
/// checkpoint rows the importing register statically spells. The
/// runtime cell is the EXPORTER's (its start wrapper minted it — full
/// layout, body locals included); these rows carry the fixed engine
/// prefix plus the declared params, exactly what the await's field ops
/// verify against. No vtable fill: the yield slot's fill belongs to the
/// exporter's own frame row (its unit laid it), and the driving loop
/// dispatches by the cell's dynamic type. Idempotent per (file, fn) —
/// the host lane's mint law.
fn ensure_crossed_async(ctx: &mut Ctx, name: IdentId, ef: &crate::check::ExternFn) -> Layout {
    let key = (crate::check::Site::Module(ctx.cur_mod), name);
    if let Some(&l) = ctx.mint.crossed_async.get(&key) {
        return l;
    }
    let field = |_ctx: &mut Ctx, name: String, ty: TypeId| FieldInfo {
        name: rut_ir::Name::new(rut_ir::sym::FRAME, name),
        ty,
        vis: FieldVis::Pub,
        is_const: false,
    };
    let ckpt_label: Box<str> = format!("{}{}", af::CKPT_PREFIX, ef.name.text).into();
    let s0 = rut_ir::Name::new(rut_ir::sym::CKPT, "#s0");
    let ckpt_name = rut_ir::Name::new(rut_ir::sym::CKPT, ckpt_label);
    let ckpt_ty = ctx.types.push(RutType {
        name: ckpt_name,
        inst: None,
        kind: TyKind::Enum {
            members: vec![(s0, 0)],
        },
    });
    // the fixed engine prefix, then the declared params — the field
    // INDICES the await's ops spell; the names stay engine-reserved
    // (the consumer has no param names — the exports carry types)
    let mut fields = vec![
        field(ctx, "state".into(), ckpt_ty),
        field(ctx, "cancelled".into(), TY_BOOL),
        field(ctx, "awaiter".into(), TY_OPAQUE),
        field(ctx, "pending".into(), TY_OPAQUE),
        field(ctx, "answer".into(), ef.ret),
    ];
    for (i, p) in ef.params.iter().enumerate() {
        fields.push(field(ctx, format!("#arg{i}"), *p));
    }
    let frame_label: Box<str> = format!("{}{}", af::FRAME_PREFIX, ef.name.text).into();
    let frame_name = rut_ir::Name::new(rut_ir::sym::FRAME, frame_label);
    let frame_ty = ctx.types.push(RutType {
        name: frame_name,
        inst: None,
        kind: TyKind::AsyncFrame {
            fields,
            host: false,
        },
    });
    ctx.mk_future_inst(sym::FUTURE, ef.ret);
    let l = Layout { frame_ty, ckpt_ty };
    ctx.mint.crossed_async.insert(key, l);
    l
}

/// The crossed async call site (`compile_free_fn_call`'s extern arm,
/// the non-host `is_async` split): an ordinary cross-package Call into
/// the exporter's start wrapper — declared params in, the armed frame
/// cell out — typed as the closed `Future<ret>` struct. The register
/// keeps the annotation frame's type (the await's field ops verify
/// against it); the expression's type is the Future the caller sees.
pub(crate) fn compile_crossed_async_call(
    c: &mut FnCompiler,
    name: IdentId,
    ef: &crate::check::ExternFn,
    args: &[ExprRef],
    _expected: Option<TypeId>,
    sp: ModuleFileSpan,
) -> TcResult<TypeId> {
    let sp_lo = sp;
    if args.len() != ef.params.len() {
        c.ctx.err(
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
            c.ctx.err(
                c.ctx.at_any(a.any()),
                format!(
                    "argument {} is `{}`, `{}` expected",
                    i + 1,
                    c.ctx.type_name(t),
                    c.ctx.type_name(ef.params[i])
                ),
            );
        }
        c.widen_to_slot(t, ef.params[i], sp_lo);
        aregs.push(c.last_reg);
    }
    // the annotation layout keeps the frame/ckpt rows in the unit (the
    // await unwraps the struct's `h` box; the rows are unused here)
    let _layout = ensure_crossed_async(c.ctx, name, ef);
    // the crossing: the exporter's start wrapper answers the armed
    // core `Future<ret>` struct cell
    let future_ty = c.ctx.mk_future(ef.ret);
    let frame = c.new_reg(future_ty);
    {
        let (argv_off, argc) = c.pool_args(&aregs);
        c.emit(
            Op::Call {
                func: ef.func,
                argv_off,
                argc,
                dst: frame,
            },
            sp_lo,
        );
    }
    c.last_reg = frame;
    Ok(future_ty)
}
