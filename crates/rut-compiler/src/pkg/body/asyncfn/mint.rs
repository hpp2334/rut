//! The mint: the frame and `Future` layouts and `AsyncMint` — the registry of the async weaves minted machinery.

use super::*;

/// The engine-minted async machinery of one compiled async fn.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AsyncLayout {
    /// the hidden frame type (locals are its cell-backed fields)
    pub(crate) frame_ty: TypeId,
    /// the checkpoint enum (`s0` + one member per await)
    pub(crate) ckpt_ty: TypeId,
}

/// An `async { }` block's mint plan (v20): the captures (the block
/// frame's value fields, in first-reference order — read by value at
/// the mint, per the capture law), the answer type `T` (the future's
/// `Future<T>`), and the body handle the weave reads. `infer` marks the
/// first weave's inference pass.
#[derive(Clone, Debug)]
pub(crate) struct AsyncBlockSig {
    /// the block's body, FILED — the weave reads it through its own
    /// file's tree
    pub(crate) body: InFile<Handle<BlockNode>>,
    pub(crate) caps: Vec<(rut_ir::Name, TypeId)>,
    pub(crate) ret: TypeId,
    pub(crate) infer: bool,
}

/// The minted machinery of one async host fn (the host future lane,
/// phase 4): the hidden `#hframe@` frame type the call site
/// instantiates and the `__start` thunk's fid the call dispatches to.
#[derive(Clone, Copy)]
pub(crate) struct HostAsyncLayout {
    pub(crate) frame_ty: TypeId,
    pub(crate) start_fid: u32,
}

pub(super) type Layout = AsyncLayout;

/// The mint registry: the async weave's minted machinery in ONE home —
/// the first capsule (the stage-capsule law). `Types` carries it whole
/// (`AsyncMint::new` builds it, nothing is poked after); every field is
/// private to this file, and an outside question gets a door, never a
/// field — `drain` (the async-row registry's pass to the program),
/// `vtable_fills` (the engine-vtable fills to apply), `frame_of_fut`
/// (the frame behind a minted Future row).
#[derive(Clone)]
pub(crate) struct AsyncMint {
    /// The host future lane's minted machinery, one per async host fn
    /// this unit calls (phase 4): `(binding site, foreign fn name)` ->
    /// layout (the hidden `#hframe@` frame type, the `__start` thunk,
    /// the Future inst). Idempotent per (site, fn) — the mint runs at
    /// the first call site of that file's binding.
    host_async: std::collections::HashMap<(crate::pkg::scope::Site, IdentId), HostAsyncLayout>,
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
    /// answer — same-spelling composite rows (a carried row vs the
    /// unit's own mint) share ONE structurally-deduped Future row,
    /// so an answer-keyed inversion over `future_elems` is
    /// order-dependent and drops rows. Recorded at every mint
    /// completion; the registry drain reads it directly.
    frame_fut_ty: std::collections::HashMap<TypeId, TypeId>,
    /// per compiled async fn: the minted frame type, checkpoint enum,
    /// Future instantiation and its yield's vtable slot — minted by the
    /// weave before the body compiles, read by every call site
    async_layout: std::collections::HashMap<u32, AsyncLayout>,
    /// the exported async fns' start wrappers (plan10 phase 3): woven
    /// fid → the `#start@` wrapper's fid. The wrapper IS the crossing
    /// ABI — declared params in, the armed frame cell out — and the
    /// surface row's `local` names it. Idempotent per woven fid.
    async_starts: std::collections::HashMap<u32, u32>,
    /// the crossed async calls' annotation layouts (plan10 phase 3):
    /// `(binding file, foreign fn name)` → the frame/ckpt rows the
    /// importing register statically spells. ANNOTATION only — the
    /// runtime cell is the exporter's (minted by its start wrapper);
    /// the await's field ops verify against these rows' fixed prefix.
    /// Idempotent per (file, fn) — the host lane's mint law.
    crossed_async: std::collections::HashMap<(crate::pkg::scope::Site, IdentId), Layout>,
    /// the `async { }` blocks' mint plans (v20): block node → captures
    /// (the frame's value fields, first-reference order) + the answer
    /// type + the infer-pass flag. Recorded by the block's call site
    /// BEFORE the weave queues; the weave reads it when the block
    /// instantiation compiles. Fid-keyed: one block node may compile
    /// under several enclosing generic substitutions and each
    /// instantiation's plan is its own.
    async_block_sigs: std::collections::HashMap<u32, AsyncBlockSig>,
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
        // the yield-slot table: one `None` per loaded type row (the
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

    // The mint's questions and records, answered to the asyncfn lanes
    // through doors (the stage-capsule law: a question gets a door,
    // never a field).

    /// The woven layout of one async fn instantiation, if minted.
    pub(super) fn async_layout_of(&self, fid: u32) -> Option<AsyncLayout> {
        self.async_layout.get(&fid).copied()
    }

    /// Record an `async { }` block's mint plan for its instantiation.
    pub(super) fn record_block_sig(&mut self, fid: u32, sig: AsyncBlockSig) {
        self.async_block_sigs.insert(fid, sig);
    }

    /// The mint plan of one `async { }` block instantiation, if recorded.
    pub(super) fn block_sig_of(&self, fid: u32) -> Option<AsyncBlockSig> {
        self.async_block_sigs.get(&fid).cloned()
    }

    /// Record the infer pass's harvested `return` types of one block body.
    pub(super) fn record_block_founds(&mut self, fid: u32, founds: Vec<TypeId>) {
        self.async_block_founds.insert(fid, founds);
    }

    /// Take the infer pass's harvested `return` types (one reader — the call site's unification).
    pub(super) fn take_block_founds(&mut self, fid: u32) -> Option<Vec<TypeId>> {
        self.async_block_founds.remove(&fid)
    }

    /// Whether the engine-backed sleep future is already minted.
    pub(super) fn sleep_is_minted(&self) -> bool {
        self.sleep_minted
    }

    /// Mark the engine-backed sleep future minted (the mint runs once).
    pub(super) fn mark_sleep_minted(&mut self) {
        self.sleep_minted = true;
    }

    /// Record the sleep future's minted frame type (the sealing wrapper's ABI).
    pub(super) fn record_sleep_frame(&mut self, frame_ty: TypeId) {
        self.sleep_frame_ty = Some(frame_ty);
    }

    /// Whether the select2 future for this answer pair is already minted.
    pub(super) fn select2_is_minted(&self, a_ans: TypeId, b_ans: TypeId) -> bool {
        self.select_minted.contains_key(&(a_ans, b_ans))
    }

    /// Record the select2 future's minted frame for its answer pair.
    pub(super) fn record_select2(&mut self, a_ans: TypeId, b_ans: TypeId, frame_ty: TypeId) {
        self.select_minted.insert((a_ans, b_ans), frame_ty);
    }

    /// Whether the select-all future for this element answer is already minted.
    pub(super) fn select_all_is_minted(&self, t_ans: TypeId) -> bool {
        self.select_all_minted.contains_key(&t_ans)
    }

    /// Record the select-all future's minted frame for its element answer.
    pub(super) fn record_select_all(&mut self, t_ans: TypeId, frame_ty: TypeId) {
        self.select_all_minted.insert(t_ans, frame_ty);
    }

    /// Whether the completer future for this answer type is already minted.
    pub(super) fn completer_is_minted(&self, t_ans: TypeId) -> bool {
        self.completer_minted.contains_key(&t_ans)
    }

    /// Record the completer future's minted frame for its answer type.
    pub(super) fn record_completer(&mut self, t_ans: TypeId, frame_ty: TypeId) {
        self.completer_minted.insert(t_ans, frame_ty);
    }

    /// Record the frame → minted `Future<answer>` row pair (the drain reads it directly).
    pub(super) fn record_frame_future(&mut self, frame_ty: TypeId, fut_ty: TypeId) {
        self.frame_fut_ty.insert(frame_ty, fut_ty);
    }

    /// Record the frame's `Future::yield` vtable fill, then its yield slot.
    pub(super) fn record_yield_fill(&mut self, frame_ty: TypeId, slot: u32, fid: u32) {
        self.extra_vtable_fills.push((frame_ty, slot, fid));
        self.frame_yield_slot.insert(frame_ty, slot);
    }

    /// The minted machinery of one async host fn, if minted.
    pub(super) fn host_layout_of(
        &self,
        key: (crate::pkg::scope::Site, IdentId),
    ) -> Option<HostAsyncLayout> {
        self.host_async.get(&key).copied()
    }

    /// Record the minted machinery of one async host fn.
    pub(super) fn record_host_layout(
        &mut self,
        key: (crate::pkg::scope::Site, IdentId),
        l: HostAsyncLayout,
    ) {
        self.host_async.insert(key, l);
    }

    /// The start wrapper of one exported async fn, if materialized.
    pub(super) fn start_of(&self, fid: u32) -> Option<u32> {
        self.async_starts.get(&fid).copied()
    }

    /// Record the start wrapper of one exported async fn.
    pub(super) fn record_start(&mut self, fid: u32, sfid: u32) {
        self.async_starts.insert(fid, sfid);
    }

    /// The crossed call's annotation layout, if recorded.
    pub(super) fn crossed_layout_of(
        &self,
        key: (crate::pkg::scope::Site, IdentId),
    ) -> Option<Layout> {
        self.crossed_async.get(&key).copied()
    }

    /// Record the crossed call's annotation layout.
    pub(super) fn record_crossed_layout(
        &mut self,
        key: (crate::pkg::scope::Site, IdentId),
        l: Layout,
    ) {
        self.crossed_async.insert(key, l);
    }
}

/// Mint the async machinery of one async producer (idempotent per
/// fid): the hidden frame type, the checkpoint enum, the `Future<ret>`
/// designated slot row, and the yield slot. v20: the `Future<ret>` row
/// is the CLOSED struct's layout binding — an internal descriptor (one
/// designated yield slot per `Future<elem>`), not a trait: no impl
/// registers, nothing in source can name it.
pub(crate) fn ensure_layout(
    scope: &PkgScope,
    types: &mut Types,
    fid: u32,
    fname: rut_ir::Name,
    ret_ty: TypeId,
    param_fields: Vec<(rut_ir::Name, TypeId)>,
) -> Layout {
    if let Some(l) = types.mint_registry().async_layout.get(&fid) {
        return *l;
    }
    // the labels render ONCE, at mint: the synthesized row's text is
    // the string this site already builds (the interner keeps the id)
    let ckpt_label: Box<str> = format!("{}{}", af::CKPT_PREFIX, fname.text).into();
    let s0 = rut_ir::Name::new(rut_ir::sym::CKPT, "#s0");
    let ckpt_ty = {
        let name = rut_ir::Name::new(rut_ir::sym::CKPT, ckpt_label);
        types.push_row(RutType {
            name,
            inst: None,
            kind: TyKind::Enum {
                members: vec![(s0, 0)],
            },
        })
    };
    let frame_label: Box<str> = format!("{}{}", af::FRAME_PREFIX, fname.text).into();
    let field = |_scope: &PkgScope, _types: &mut Types, name: &str, ty: TypeId| FieldInfo {
        name: rut_ir::Name::new(rut_ir::sym::FRAME, name),
        ty,
        vis: FieldVis::Pub,
        is_const: false,
    };
    let mut fields = vec![
        field(scope, types, "state", ckpt_ty),
        field(scope, types, "cancelled", TY_BOOL),
        field(scope, types, "awaiter", TY_OPAQUE),
        field(scope, types, "pending", TY_OPAQUE),
        // the ANSWER lane (rut-ir/async_frame::ANSWER_FIELD): a
        // completing frame stores its value here before retiring the
        // state field; the awaiting frame's resume arm reads it
        field(scope, types, "answer", ret_ty),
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
        types.push_row(RutType {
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
    let fut_inst = types.mk_future_inst(sym::FUTURE, ret_ty);
    let slot = types
        .iface_slot(fut_inst, 0)
        .expect("Future has exactly one member");
    types
        .mint_mut()
        .extra_vtable_fills
        .push((frame_ty, slot, fid));
    types.mint_mut().frame_yield_slot.insert(frame_ty, slot);
    let l = Layout { frame_ty, ckpt_ty };
    types.mint_mut().async_layout.insert(fid, l);
    l
}

/// Patch the checkpoint enum after the body compiles: one member per
/// state (`s0` + one per await). In place through [`TypeTable::row_mut`]
/// — the type id is stable, and `NewCell` reads the frame's final field
/// list at runtime.
pub(crate) fn patch_members(types: &mut Types, ckpt_ty: TypeId, states: u32) {
    let mut members = Vec::new();
    for i in 0..states {
        let label: Box<str> = format!("#s{i}").into();
        members.push((rut_ir::Name::new(rut_ir::sym::CKPT, label), i as i64));
    }
    types.row_mut(ckpt_ty).kind = TyKind::Enum { members };
}

/// Append a binding's field to the frame type (the `mk_data_inst`
/// in-place patch law) — the runtime allocation grows with the body.
pub(crate) fn append_frame_field(
    types: &mut Types,
    frame_ty: TypeId,
    name: rut_ir::Name,
    ty: TypeId,
) {
    if let TyKind::AsyncFrame { fields, .. } = &mut types.row_mut(frame_ty).kind {
        fields.push(FieldInfo {
            name,
            ty,
            vis: FieldVis::Pub,
            is_const: false,
        });
    }
}
