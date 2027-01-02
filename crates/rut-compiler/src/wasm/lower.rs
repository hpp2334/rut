//! Typed IR → backend plan lowering. Sync bodies lower to structured
//! statements; async bodies lower to a state-record poll machine.

use std::collections::{HashMap, HashSet};

use crate::vocab::types::{PrimTy, TyKind, TypeId, TY_BOOL, TY_I32, TY_NIL, TY_U32};
use rut_ast::lexer::MAX_DEPTH;
use rut_ast::sym;
use rut_ast::IdentId;

use crate::key::Spec;
use crate::keyed::{BindingId, BodyKey, BuiltinOp, CallTarget, IntrinsicTable, TypeKey};
use crate::link::{Linked, LinkedBodyCode};
use crate::session::files::ModuleFileSpan;
use crate::typed::captures;
use crate::typed::{
    AssignTarget, BinKind, CallIr, ChildIr, FStrPart, IrNode, Kind, LitVal, LocalRef, PathPlan,
    PatternPlan, RecvIr, RuntimeIntrinsic, SliceKindIr, TypedIr, UnKind,
};
use crate::wasm::ctx::Ctx;
use crate::wasm::plan::*;
use crate::wasm::EmitFault;

pub(crate) struct ProgramBuilder {
    pub(crate) funcs: Vec<Option<FuncPlan>>,
    pub(crate) tables: Vec<TableTarget>,
    table_map: HashMap<TableTarget, u32>,
    pub(crate) offers: Vec<OfferPlan>,
    pub(crate) direct_funcs: HashMap<BodyKey, usize>,
    pub(crate) lambda_funcs: HashMap<BodyKey, usize>,
    pub(crate) release_funcs: HashMap<BodyKey, usize>,
    pub(crate) poll_funcs: Vec<(u32, usize)>,
    lowered: HashMap<BodyKey, LoweredInfo>,
    fnvalue_globals: HashMap<BodyKey, u32>,
}

#[derive(Clone, Debug)]
enum LoweredInfo {
    Direct,
    Lambda,
    Async(AsyncInfo),
}

#[derive(Clone, Debug)]
pub(crate) struct AsyncInfo {
    pub(crate) state_desc: TypeId,
    pub(crate) poll_id: u32,
    pub(crate) release_table: u32,
    pub(crate) capture_fields: Vec<ReleaseEntry>,
}

impl ProgramBuilder {
    fn new() -> ProgramBuilder {
        ProgramBuilder {
            funcs: Vec::new(),
            tables: Vec::new(),
            table_map: HashMap::new(),
            offers: Vec::new(),
            direct_funcs: HashMap::new(),
            lambda_funcs: HashMap::new(),
            release_funcs: HashMap::new(),
            poll_funcs: Vec::new(),
            lowered: HashMap::new(),
            fnvalue_globals: HashMap::new(),
        }
    }

    fn reserve_func(&mut self) -> usize {
        self.funcs.push(None);
        self.funcs.len() - 1
    }

    pub(crate) fn table_slot(&mut self, target: TableTarget) -> Result<u32, EmitFault> {
        if let Some(&idx) = self.table_map.get(&target) {
            return Ok(idx);
        }
        let idx = self.tables.len() as u32 + 1;
        self.tables.push(target.clone());
        self.table_map.insert(target, idx);
        Ok(idx)
    }

    /// The canonical closure global ordinal for one named-function value
    /// target, assigned in first-use order (deterministic).
    fn fnvalue_global(&mut self, key: &BodyKey) -> u32 {
        if let Some(&global) = self.fnvalue_globals.get(key) {
            return global;
        }
        let global =
            u32::try_from(self.fnvalue_globals.len()).expect("fn-value global count fits u32");
        self.fnvalue_globals.insert(key.clone(), global);
        global
    }
}

fn body_key_fault(linked: &Linked, key: &BodyKey, fault: EmitFault) -> EmitFault {
    let BodyKey::Node { node, .. } = key;
    let span = linked
        .bodies
        .iter()
        .find(|b| &b.key == key)
        .map(|b| match &b.code {
            LinkedBodyCode::Rut { ir, .. } => ir.span(ir.body),
            LinkedBodyCode::Host { .. } => ModuleFileSpan::NONE,
        })
        .unwrap_or(ModuleFileSpan::NONE);
    fault.or_at(&node.pkg, span)
}

fn body_fid_fault(linked: &Linked, fid: u32, fault: EmitFault) -> EmitFault {
    let Some(row) = linked.bodies.get(fid as usize) else {
        return fault;
    };
    let BodyKey::Node { node, .. } = &row.key;
    let span = match &row.code {
        LinkedBodyCode::Rut { ir, .. } => ir.span(ir.body),
        LinkedBodyCode::Host { .. } => ModuleFileSpan::NONE,
    };
    fault.or_at(&node.pkg, span)
}

pub(crate) fn lower_program(
    ctx: &mut Ctx<'_>,
    linked: &Linked,
) -> Result<LoweredProgram, EmitFault> {
    let mut builder = ProgramBuilder::new();
    // lower every root body first
    for (row_idx, body) in linked.bodies.iter().enumerate() {
        let LinkedBodyCode::Rut { ir, .. } = &body.code else {
            continue;
        };
        let is_child = matches!(
            body.key,
            BodyKey::Node { ref node, .. }
                if matches!(
                    node.node.kind,
                    rut_ast::NodeKindId::Lambda
                        | rut_ast::NodeKindId::Block
                        | rut_ast::NodeKindId::AsyncBlock
                )
        );
        if is_child {
            continue;
        }
        let _ = row_idx;
        lower_body_impl(ctx, &mut builder, body.key.clone(), ir, Role::Direct, &[])?;
    }
    // any child bodies reachable only through previously lowered roots are
    // already lowered recursively; a remaining child has no owner path
    for body in &linked.bodies {
        let LinkedBodyCode::Rut { ir, .. } = &body.code else {
            continue;
        };
        if !builder.lowered.contains_key(&body.key) {
            let role = match body.key {
                BodyKey::Node { ref node, .. } if node.node.kind == rut_ast::NodeKindId::Lambda => {
                    Role::Lambda
                }
                _ => {
                    let fault = EmitFault::new(format!(
                        "linked body `{}` was not reachable from a root body",
                        body.key.key_desc()
                    ));
                    return Err(body_key_fault(linked, &body.key, fault));
                }
            };
            // Lambda with no parent capture information: derive from its own use types is
            // not possible; lower with empty captures only if it truly captures none.
            let caps = captures::captures(ir);
            if caps.is_empty() {
                lower_body_impl(ctx, &mut builder, body.key.clone(), ir, role, &[])?;
            } else {
                let fault = EmitFault::new(format!(
                    "lambda body `{}` has captures but no lowering parent",
                    body.key.key_desc()
                ));
                return Err(body_key_fault(linked, &body.key, fault));
            }
        }
    }
    // runtime table targets: every filled interface method body gets a
    // guest funcref table slot.
    for b in connected_interface_bodies(linked) {
        builder.table_slot(TableTarget::Interface(b))?;
    }
    // offers: unique names + unique export symbols
    let mut offer_names: HashMap<String, ()> = HashMap::new();
    let mut offered: Vec<(String, BodyKey)> = Vec::new();
    for (name, body_fid) in &linked.offers {
        if offer_names.insert(name.clone(), ()).is_some() {
            let fault = EmitFault::new(format!("duplicate callable offer name `{name}`"));
            return Err(body_fid_fault(linked, *body_fid, fault));
        }
        let body = linked.bodies.get(*body_fid as usize).ok_or_else(|| {
            let fault = EmitFault::new(format!("offer `{name}` names no body"));
            body_fid_fault(linked, *body_fid, fault)
        })?;
        offered.push((name.clone(), body.key.clone()));
    }
    for (i, (name, key)) in offered.into_iter().enumerate() {
        let direct = *builder.direct_funcs.get(&key).ok_or_else(|| {
            let fault = EmitFault::new(format!("offer `{name}` has no direct body"));
            body_key_fault(linked, &key, fault)
        })?;
        builder.offers.push(OfferPlan {
            name,
            export_symbol: format!("rut_offer_{i}"),
            body: key.clone(),
            direct_fn: direct,
            params: Vec::new(),
            ret: TY_NIL,
        });
    }
    // fix offer metadata from linked body rows
    for offer in &mut builder.offers {
        let body = linked
            .bodies
            .iter()
            .find(|b| b.key == offer.body)
            .ok_or_else(|| {
                let fault = EmitFault::new("offer body vanished");
                body_key_fault(linked, &offer.body, fault)
            })?;
        if let LinkedBodyCode::Rut { params, ret, .. } = &body.code {
            offer.params = params.clone();
            offer.ret = *ret;
        }
    }
    debug_assert_eq!(
        builder.fnvalue_globals.len(),
        builder
            .tables
            .iter()
            .filter(|t| matches!(t, TableTarget::FnValue(_)))
            .count(),
        "every fn-value table target owns exactly one canonical closure global"
    );
    Ok(LoweredProgram {
        funcs: builder
            .funcs
            .into_iter()
            .map(|f| f.ok_or_else(|| EmitFault::new("reserved function slot was never filled")))
            .collect::<Result<Vec<_>, _>>()?,
        tables: builder.tables,
        offers: builder.offers,
        direct_funcs: builder.direct_funcs,
        lambda_funcs: builder.lambda_funcs,
        release_funcs: builder.release_funcs,
        poll_funcs: builder.poll_funcs,
        fnvalue_global_count: u32::try_from(builder.fnvalue_globals.len())
            .expect("fn-value global count fits u32"),
    })
}

trait KeyDesc {
    fn key_desc(&self) -> String;
}
impl KeyDesc for BodyKey {
    fn key_desc(&self) -> String {
        match self {
            BodyKey::Node { node, type_args } => format!(
                "node@{:?}:{}[{}]",
                node.pkg.pkg(),
                node.node.idx,
                type_args.len()
            ),
        }
    }
}

fn connected_interface_bodies(linked: &Linked) -> Vec<u32> {
    let mut out = Vec::new();
    for row in &linked.vtables {
        for b in row.iter().flatten().copied() {
            if !out.contains(&b) {
                out.push(b);
            }
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Direct,
    Lambda,
    Async,
}

fn lower_body_impl(
    ctx: &mut Ctx<'_>,
    builder: &mut ProgramBuilder,
    key: BodyKey,
    ir: &TypedIr,
    role: Role,
    cap_tys: &[TypeId],
) -> Result<(), EmitFault> {
    if builder.lowered.contains_key(&key) {
        return Ok(());
    }
    let BodyKey::Node { ref node, .. } = key;
    let pkg = node.pkg.clone();
    let body_span = ir.span(ir.body);
    let result: Result<(), EmitFault> = (|| {
        let key_for_map = key.clone();
        let body_id = *ctx
            .body_ids
            .get(&key)
            .ok_or_else(|| EmitFault::new("lowering a body not present in link"))?;
        let trace_fn = body_id;
        match role {
            Role::Direct => {
                let fn_idx = builder.reserve_func();
                let plan = lower_sync_body(ctx, builder, &key, ir, None, trace_fn)?;
                builder.funcs[fn_idx] = Some(plan);
                builder.direct_funcs.insert(key.clone(), fn_idx);
                builder.lowered.insert(key_for_map, LoweredInfo::Direct);
            }
            Role::Lambda => {
                let fn_idx = builder.reserve_func();
                let plan = lower_sync_body(ctx, builder, &key, ir, Some(cap_tys), trace_fn)?;
                builder.funcs[fn_idx] = Some(plan);
                builder.lambda_funcs.insert(key.clone(), fn_idx);
                builder.lowered.insert(key_for_map, LoweredInfo::Lambda);
                let _ = node;
            }
            Role::Async => {
                let poll_idx = builder.reserve_func();
                let release_idx = builder.reserve_func();
                let info = lower_async_body(
                    ctx,
                    builder,
                    &key,
                    ir,
                    cap_tys,
                    trace_fn,
                    poll_idx,
                    release_idx,
                )?;
                builder.release_funcs.insert(key.clone(), release_idx);
                builder.poll_funcs.push((info.poll_id, poll_idx));
                builder
                    .lowered
                    .insert(key_for_map, LoweredInfo::Async(info));
            }
        }
        Ok(())
    })();
    result.map_err(|f| f.or_at(&pkg, body_span))
}

#[derive(Clone, Copy, Debug)]
struct BindingCell {
    slot: Slot,
    inner_ty: TypeId,
    /// `true` when `slot` holds a heap `CaptureCell` handle; `false` when
    /// it is a direct local slot holding the value itself.
    cell: bool,
}

struct Lowerer<'a, 'b, 'c> {
    ctx: &'b mut Ctx<'a>,
    builder: &'b mut ProgramBuilder,
    ir: &'c TypedIr,
    key: BodyKey,
    trace_fn: u32,
    slots: Vec<SlotInfo>,
    /// per-slot explicit backing offset for async state (None for local)
    offsets: Vec<Option<u32>>,
    bindings: HashMap<LocalRef, BindingCell>,
    /// this body's bindings captured by a nested child (always heap cells)
    captured: HashSet<BindingId>,
    out: Vec<Vec<Stmt>>,
    params: Vec<Slot>,
    /// mark stack for open evaluation regions (slot count at region open)
    region_marks: Vec<usize>,
    /// slot-count floor of each enclosing loop's per-iteration region
    loop_floors: Vec<usize>,
    last_site_meta: u32,
    /// active expression/statement node nesting; the innermost node owns
    /// the fault-site metadata of any fallible instruction it lowers
    site_stack: Vec<IrNode>,
    /// last GuardSite metadata written in each open statement block;
    /// consecutive identical sites in one linear block coalesce into one
    /// update, and control transfers/trace changes start a fresh block state
    guard_state: Vec<Option<(u32, u32, u32)>>,
    /// active AST nesting depth (one level per expression/statement node)
    depth: u32,
}

fn lower_sync_body(
    ctx: &mut Ctx<'_>,
    builder: &mut ProgramBuilder,
    key: &BodyKey,
    ir: &TypedIr,
    cap_tys: Option<&[TypeId]>,
    trace_fn: u32,
) -> Result<FuncPlan, EmitFault> {
    lower_sync_body_inner(ctx, builder, key, ir, cap_tys, trace_fn)
}

fn resolve_key(ctx: &Ctx<'_>, key: &TypeKey) -> Result<TypeId, EmitFault> {
    ctx.resolve_key(key)
        .ok_or_else(|| EmitFault::new(format!("unresolved type key in lowering: {key:?}")))
}

fn lower_sync_body_inner(
    ctx: &mut Ctx<'_>,
    builder: &mut ProgramBuilder,
    key: &BodyKey,
    ir: &TypedIr,
    cap_tys: Option<&[TypeId]>,
    trace_fn: u32,
) -> Result<FuncPlan, EmitFault> {
    let ret_ty = resolve_key(ctx, &ir.ret)?;
    let ret_wasm = WasmTy::of_type(ctx, ret_ty);
    let captures::CaptureScan {
        escaping: cap_refs,
        captured,
    } = captures::analyze(ir);
    let mut l = Lowerer {
        ctx,
        builder,
        ir,
        key: key.clone(),
        trace_fn,
        slots: Vec::new(),
        offsets: Vec::new(),
        bindings: HashMap::new(),
        captured: captured.into_iter().collect(),
        out: vec![Vec::new()],
        params: Vec::new(),
        region_marks: Vec::new(),
        loop_floors: Vec::new(),
        last_site_meta: 0,
        site_stack: Vec::new(),
        guard_state: vec![None],
        depth: 0,
    };
    let mut kind = FuncKind::Direct;
    // Prologue allocations (capture cells and captured parameters) have no
    // statement node of their own: anchor their guard site on the body root
    // so an allocation terminal trap never reads a stale/zero site.
    l.site_stack.push(ir.body);
    if let Some(cap_tys) = cap_tys {
        let closure_ty = TypeId::from_bits(13); // i32 ref slot for the hidden closure handle
        let closure_slot = l.alloc_slot(closure_ty, false, false);
        l.params.push(closure_slot);
        kind = FuncKind::Lambda { closure_slot };
        if cap_refs.len() != cap_tys.len() {
            return Err(EmitFault::new(format!(
                "lambda capture arity drift: {} refs vs {} types",
                cap_refs.len(),
                cap_tys.len()
            )));
        }
        for (i, (lr, cty)) in cap_refs.iter().zip(cap_tys.iter()).enumerate() {
            let cty = *cty;
            let inner_ty = l
                .ctx
                .cell_inner(cty)
                .ok_or_else(|| EmitFault::new("lambda capture type is not a capture cell"))?;
            let slot = l.alloc_slot(cty, false, false);
            l.mark_persistent(slot);
            l.emit(Stmt::Runtime(RuntimeCall {
                dst: Some((slot, RetKind::Bits(cty))),
                name: "rut_runtime_value_field_get",
                args: vec![RArg::Raw(closure_slot), RArg::I32((i + 1) as i32)],
            }));
            let slot = if l.ctx.is_ref(inner_ty) {
                slot
            } else {
                // primitive captures copy by value: each invocation gets
                // its own cell seeded from the closure snapshot.
                let val = l.read_cell(BindingCell {
                    slot,
                    inner_ty,
                    cell: true,
                });
                let fresh = l.alloc_owned(cty);
                l.mark_persistent(fresh);
                l.rt(
                    Some((fresh, RetKind::OwnedHandle)),
                    "rut_runtime_value_new",
                    vec![RArg::Desc(cty)],
                );
                l.store_cell_field(
                    BindingCell {
                        slot: fresh,
                        inner_ty,
                        cell: true,
                    },
                    val,
                );
                fresh
            };
            l.bindings.insert(
                *lr,
                BindingCell {
                    slot,
                    inner_ty,
                    cell: true,
                },
            );
        }
    }
    for pb in &ir.params {
        let ty = l.ty(&pb.ty)?;
        let slot = l.alloc_slot(ty, true, false);
        l.mark_persistent(slot);
        l.params.push(slot);
        l.bind_value_cell(
            LocalRef {
                up: 0,
                binding: pb.binding,
            },
            ty,
            slot,
            true,
        )?;
    }
    l.site_stack.pop();
    let is_field_init = matches!(
        key,
        BodyKey::Node { node, .. } if node.node.kind == rut_ast::NodeKindId::FieldDecl
    );
    if !is_field_init && matches!(ir.node(ir.body).kind, Kind::Block { .. }) {
        l.enter_depth_at(ir.body)?;
    }
    if is_field_init {
        let val = l.eval_protected(|l| l.expr(ir.body))?;
        l.emit_return(Some(val));
    } else if let Kind::Block {
        stmts,
        tail,
        tail_if,
        ..
    } = &ir.node(ir.body).kind
    {
        for s in stmts {
            l.stmt(*s)?;
        }
        if let Some(t) = tail {
            let v = l.eval_protected(|l| l.expr(*t))?;
            l.emit_return(Some(v));
        } else if let Some(ti) = tail_if {
            let v = l.eval_tail_if(*ti)?;
            l.emit_return(v);
        } else {
            l.emit_return(None);
        }
    } else {
        let v = l.eval_protected(|l| l.expr(ir.body))?;
        l.emit_return(Some(v));
    }
    l.guard_state.pop();
    let body = l.out.pop().unwrap();
    let slots = l.slots;
    let params = l.params;
    Ok(FuncPlan {
        kind,
        params,
        slots,
        body,
        ret_ty,
        ret_wasm,
        trace_fn: Some(trace_fn),
        state: None,
        release_entries: Vec::new(),
    })
}

#[allow(clippy::too_many_arguments)] // ctx + builder + key + IR + caps + trace + reserved slots
fn lower_async_body(
    ctx: &mut Ctx<'_>,
    builder: &mut ProgramBuilder,
    key: &BodyKey,
    ir: &TypedIr,
    cap_tys: &[TypeId],
    trace_fn: u32,
    poll_idx: usize,
    release_idx: usize,
) -> Result<AsyncInfo, EmitFault> {
    let ret_ty = resolve_key(ctx, &ir.ret)?;
    let ret_wasm = WasmTy::of_type(ctx, ret_ty);
    let captures::CaptureScan {
        escaping: cap_refs,
        captured,
    } = captures::analyze(ir);
    let mut l = Lowerer {
        ctx,
        builder,
        ir,
        key: key.clone(),
        trace_fn,
        slots: Vec::new(),
        offsets: Vec::new(),
        bindings: HashMap::new(),
        captured: captured.into_iter().collect(),
        out: vec![Vec::new()],
        params: Vec::new(),
        region_marks: Vec::new(),
        loop_floors: Vec::new(),
        last_site_meta: 0,
        site_stack: Vec::new(),
        guard_state: vec![None],
        depth: 0,
    };
    if cap_refs.len() != cap_tys.len() {
        return Err(EmitFault::new(format!(
            "async capture arity drift: {} refs vs {} types",
            cap_refs.len(),
            cap_tys.len()
        )));
    }
    if !ir.params.is_empty() {
        return Err(EmitFault::new(
            "async child body with explicit params is unsupported",
        ));
    }
    let mut cap_slot_indices = Vec::new();
    for (lr, cty) in cap_refs.iter().zip(cap_tys.iter()) {
        let cty = *cty;
        let inner_ty = l
            .ctx
            .cell_inner(cty)
            .ok_or_else(|| EmitFault::new("async capture type is not a capture cell"))?;
        let slot = l.alloc_slot(cty, true, false);
        l.mark_persistent(slot);
        cap_slot_indices.push(slot);
        l.bindings.insert(
            *lr,
            BindingCell {
                slot,
                inner_ty,
                cell: true,
            },
        );
    }
    if matches!(ir.node(ir.body).kind, Kind::Block { .. }) {
        l.enter_depth_at(ir.body)?;
    }
    // body
    if let Kind::Block {
        stmts,
        tail,
        tail_if,
        ..
    } = &ir.node(ir.body).kind
    {
        for st in stmts {
            l.stmt(*st)?;
        }
        if let Some(t) = tail {
            let v = l.eval_protected(|l| l.expr(*t))?;
            l.emit_return(Some(v));
        } else if let Some(ti) = tail_if {
            let v = l.eval_tail_if(*ti)?;
            l.emit_return(v);
        } else {
            l.emit_return(None);
        }
    } else {
        let v = l.eval_protected(|l| l.expr(ir.body))?;
        l.emit_return(Some(v));
    }
    l.guard_state.pop();
    let sync_body = l.out.pop().unwrap();
    let base_slots = l.slots.clone();
    let n = base_slots.len();
    // append poll params slots
    let fut_slot = n as Slot;
    let state_slot = (n + 1) as Slot;
    let mut slots = base_slots.clone();
    slots.push(SlotInfo {
        ty: TY_I32,
        wasm: WasmTy::I32,
        owned: false,
        persistent: true,
    });
    slots.push(SlotInfo {
        ty: TY_I32,
        wasm: WasmTy::I32,
        owned: false,
        persistent: true,
    });
    let poll_id = l.ctx.poll_id(key);
    let release_table = l.builder.table_slot(TableTarget::Release(key.clone()))?;
    // transform structured plan into CFG state blocks
    let ref_flags: Vec<bool> = slots.iter().map(|s| l.ctx.is_ref(s.ty)).collect();
    let placeholder = AsyncState {
        offsets: Vec::new(),
        bits: Vec::new(),
        release_table,
        fut_slot,
        state_slot,
    };
    let blocks = transform_async_body(sync_body, &slots, &placeholder, ret_ty, ref_flags.clone())?;
    let _ = ret_wasm;
    let max_state = blocks.len();
    if max_state > u16::MAX as usize {
        return Err(EmitFault::new("async state machine has too many states"));
    }
    // Promote only slots live across an await boundary; capture cells are
    // the state's incoming environment and always live in the record.
    let mut promoted = async_live_across_await(&blocks, n, &base_slots, &ref_flags[..n]);
    for &s in &cap_slot_indices {
        promoted[s as usize] = true;
    }
    let promoted_fields = promoted.iter().filter(|&&p| p).count() as u32;
    let mut bits: Vec<Option<u32>> = vec![None; n];
    let mut bit_count = 0u32;
    for i in 0..n {
        if promoted[i] && base_slots[i].owned && l.ctx.is_ref(base_slots[i].ty) {
            bits[i] = Some(bit_count);
            bit_count += 1;
        }
    }
    let fields_base = state_fields_base(bit_count);
    let mut offsets: Vec<Option<u32>> = vec![None; n];
    let mut release_entries = Vec::new();
    let mut field_idx = 0u32;
    for i in 0..n {
        if promoted[i] {
            let off = fields_base + field_idx * 8;
            field_idx += 1;
            offsets[i] = Some(off);
            if let Some(bit) = bits[i] {
                release_entries.push(ReleaseEntry { offset: off, bit });
            }
        }
    }
    offsets.push(None);
    offsets.push(None);
    bits.push(None);
    bits.push(None);
    let state_desc = l.ctx.state_type(bit_count, promoted_fields);
    let mut capture_fields = Vec::with_capacity(cap_slot_indices.len());
    for &s in &cap_slot_indices {
        let offset = offsets[s as usize]
            .ok_or_else(|| EmitFault::new("async capture slot is not a state field"))?;
        let bit =
            bits[s as usize].ok_or_else(|| EmitFault::new("async capture slot has no init bit"))?;
        capture_fields.push(ReleaseEntry { offset, bit });
    }
    let async_state = AsyncState {
        offsets,
        bits,
        release_table,
        fut_slot,
        state_slot,
    };
    let poll_plan = FuncPlan {
        kind: FuncKind::Poll,
        params: vec![fut_slot, state_slot],
        slots,
        body: vec![Stmt::PollDispatch { blocks }],
        ret_ty: TY_I32,
        ret_wasm: WasmTy::I32,
        trace_fn: Some(trace_fn),
        state: Some(async_state),
        release_entries: Vec::new(),
    };
    let release_plan = FuncPlan {
        kind: FuncKind::Release,
        params: Vec::new(),
        slots: Vec::new(),
        body: Vec::new(),
        ret_ty: TY_NIL,
        ret_wasm: WasmTy::I32,
        trace_fn: Some(trace_fn),
        state: None,
        release_entries,
    };
    builder.funcs[poll_idx] = Some(poll_plan);
    builder.funcs[release_idx] = Some(release_plan);
    Ok(AsyncInfo {
        state_desc,
        poll_id,
        release_table,
        capture_fields,
    })
}

fn collect_stmt_access(
    stmt: &Stmt,
    slots: &[SlotInfo],
    refs: &[bool],
    uses: &mut [bool],
    defs: &mut [bool],
) {
    let owned = |s: Slot| slots.get(s as usize).is_some_and(|i| i.owned);
    let is_ref = |s: Slot| refs.get(s as usize).copied().unwrap_or(false);
    macro_rules! u {
        ($s:expr) => {
            if let Some(b) = uses.get_mut($s as usize) {
                *b = true;
            }
        };
    }
    macro_rules! d {
        ($s:expr) => {
            if let Some(b) = defs.get_mut($s as usize) {
                *b = true;
            }
        };
    }
    match stmt {
        Stmt::ConstStr { dst, .. }
        | Stmt::ConstI32 { dst, .. }
        | Stmt::ConstI64 { dst, .. }
        | Stmt::ConstF32 { dst, .. }
        | Stmt::ConstF64 { dst, .. }
        | Stmt::TypeId { dst, .. } => d!(*dst),
        Stmt::Zero { dst } => {
            if owned(*dst) {
                u!(*dst);
            }
            d!(*dst);
        }
        Stmt::Clear { dst } => d!(*dst),
        Stmt::RetainCopy { dst, src } => {
            u!(*src);
            d!(*dst);
        }
        Stmt::Move { dst, src } => {
            if dst != src {
                u!(*src);
                d!(*dst);
                d!(*src);
            }
        }
        Stmt::Unary { dst, src, .. } => {
            u!(*src);
            d!(*dst);
        }
        Stmt::Binary { dst, a, b, .. } => {
            u!(*a);
            u!(*b);
            d!(*dst);
        }
        Stmt::Eq { dst, a, b, .. } => {
            u!(*a);
            u!(*b);
            d!(*dst);
        }
        Stmt::Cast { dst, src, .. } => {
            u!(*src);
            d!(*dst);
        }
        Stmt::CastI64Low { dst, src } | Stmt::CastI64High { dst, src } => {
            u!(*src);
            d!(*dst);
        }
        Stmt::MakeOpt { dst, src, .. } => {
            u!(*src);
            if is_ref(*src) {
                d!(*src);
            }
            d!(*dst);
        }
        Stmt::DerefOpt { dst, src, .. } => {
            u!(*src);
            d!(*dst);
        }
        Stmt::MakeRecord { dst, fields, .. } => {
            for f in fields {
                u!(*f);
                if is_ref(*f) {
                    d!(*f);
                }
            }
            d!(*dst);
        }
        Stmt::ArrayNew { dst, cap, .. } => {
            if let Some(c) = cap {
                u!(*c);
            }
            d!(*dst);
        }
        Stmt::ArrayPush { arr, val, .. } => {
            u!(*arr);
            u!(*val);
        }
        Stmt::ArrayLen { dst, arr, .. } => {
            u!(*arr);
            d!(*dst);
        }
        Stmt::ArrayGet { dst, arr, idx, .. } => {
            u!(*arr);
            u!(*idx);
            d!(*dst);
        }
        Stmt::ArraySet { arr, idx, val, .. } => {
            u!(*arr);
            u!(*idx);
            u!(*val);
            if is_ref(*val) {
                d!(*val);
            }
        }
        Stmt::ArrayPop { dst, arr, .. } => {
            u!(*arr);
            d!(*dst);
        }
        Stmt::ArraySlice { dst, arr, from, to } => {
            u!(*arr);
            u!(*from);
            u!(*to);
            d!(*dst);
        }
        Stmt::MapNew { dst, cap, .. } => {
            if let Some(c) = cap {
                u!(*c);
            }
            d!(*dst);
        }
        Stmt::MapPut {
            dst, map, key, val, ..
        } => {
            u!(*map);
            u!(*key);
            if is_ref(*key) {
                d!(*key);
            }
            if let Some(v) = val {
                u!(*v);
                if is_ref(*v) {
                    d!(*v);
                }
            }
            if let Some(dst) = dst {
                d!(*dst);
            }
        }
        Stmt::MapGet { dst, map, key, .. } => {
            u!(*map);
            u!(*key);
            d!(*dst);
        }
        Stmt::MapHas { dst, map, key } => {
            u!(*map);
            u!(*key);
            d!(*dst);
        }
        Stmt::MapRemove { dst, map, key } => {
            u!(*map);
            u!(*key);
            d!(*dst);
        }
        Stmt::MapEntries { dst, map, .. } => {
            u!(*map);
            d!(*dst);
        }
        Stmt::MapEntryField { dst, pair, .. } => {
            u!(*pair);
            d!(*dst);
        }
        Stmt::Str {
            dst,
            op,
            recv,
            args,
            ..
        } => {
            if let Some(r) = recv {
                u!(*r);
            }
            for a in args {
                u!(*a);
            }
            match op {
                StrOp::Concat | StrOp::ConcatAccum => {
                    for a in args {
                        if is_ref(*a) && owned(*a) {
                            d!(*a);
                        }
                    }
                }
                StrOp::FromVal => {
                    if let Some(&v) = args.first() {
                        if is_ref(v) && owned(v) {
                            d!(v);
                        }
                    }
                }
                _ => {}
            }
            d!(*dst);
        }
        Stmt::Bytes {
            dst, recv, args, ..
        } => {
            if let Some(r) = recv {
                u!(*r);
            }
            for a in args {
                u!(*a);
            }
            d!(*dst);
        }
        Stmt::BytesIndex {
            dst, bytes, idx, ..
        } => {
            u!(*bytes);
            u!(*idx);
            d!(*dst);
        }
        Stmt::OpaqueBox { dst, src, .. } => {
            u!(*src);
            if is_ref(*src) {
                d!(*src);
            }
            d!(*dst);
        }
        Stmt::OpaqueDowncast { dst, src, .. } => {
            u!(*src);
            d!(*dst);
        }
        Stmt::OpaqueUnwrap { dst, src, .. } => {
            u!(*src);
            d!(*dst);
        }
        Stmt::IntMethod { dst, a, b, .. } => {
            u!(*a);
            u!(*b);
            d!(*dst);
        }
        Stmt::FloatMath { dst, args, .. } => {
            for a in args {
                u!(*a);
            }
            d!(*dst);
        }
        Stmt::Runtime(call) => {
            for arg in &call.args {
                match arg {
                    RArg::Raw(s) | RArg::Bits(s, _) | RArg::BitsFromI32(s, _) => u!(*s),
                    RArg::I32(_) | RArg::I64(_) | RArg::Desc(_) => {}
                }
            }
            if let Some((dst, _)) = call.dst {
                d!(dst);
            }
        }
        Stmt::Call { dst, args, .. } => {
            for a in args {
                u!(*a);
                d!(*a);
            }
            if let Some(dst) = dst {
                d!(*dst);
            }
        }
        Stmt::CallClosure {
            dst, callee, args, ..
        } => {
            u!(*callee);
            for a in args {
                u!(*a);
                d!(*a);
            }
            if is_ref(*callee) && owned(*callee) {
                d!(*callee);
            }
            if let Some(dst) = dst {
                d!(*dst);
            }
        }
        Stmt::CallInterface {
            dst, recv, args, ..
        } => {
            u!(*recv);
            for a in args {
                u!(*a);
                d!(*a);
            }
            if owned(*recv) {
                d!(*recv);
            }
            if let Some(dst) = dst {
                d!(*dst);
            }
        }
        Stmt::HostCall { dst, args, .. } => {
            for a in args {
                u!(*a);
                if is_ref(*a) && owned(*a) {
                    d!(*a);
                }
            }
            if let Some(dst) = dst {
                d!(*dst);
            }
        }
        Stmt::MakeClosure { dst, captures, .. } | Stmt::AsyncStart { dst, captures, .. } => {
            for c in captures {
                u!(*c);
            }
            d!(*dst);
        }
        Stmt::GlobalClosure { dst, .. } => d!(*dst),
        Stmt::IsZero { dst, src, .. } => {
            u!(*src);
            d!(*dst);
        }
        Stmt::Panic { msg, .. } => u!(*msg),
        Stmt::PollReturn { .. } => {
            // A persistent owned slot (binding cell or capture) stays owned
            // until the poll exits; the poll-exit sweep releases it when it
            // is not a state field, so it is live to every exit.
            for (i, info) in slots.iter().enumerate() {
                if info.persistent && info.owned {
                    if let Some(b) = uses.get_mut(i) {
                        *b = true;
                    }
                }
            }
        }
        Stmt::CheckFault
        | Stmt::TraceSite { .. }
        | Stmt::FuelTick { .. }
        | Stmt::CancelCheck
        | Stmt::GuardSite { .. }
        | Stmt::SetState { .. }
        | Stmt::Break
        | Stmt::Continue => {}
        Stmt::PollDispatch { blocks } => {
            for block in blocks {
                for s in block {
                    collect_stmt_access(s, slots, refs, uses, defs);
                }
            }
        }
        Stmt::Await { dst, fut, .. } => {
            u!(*fut);
            d!(*dst);
        }
        Stmt::Ret { val } => {
            if let Some(v) = val {
                u!(*v);
            }
        }
        Stmt::If {
            cond,
            then_body,
            else_body,
        } => {
            u!(*cond);
            for s in then_body {
                collect_stmt_access(s, slots, refs, uses, defs);
            }
            for s in else_body {
                collect_stmt_access(s, slots, refs, uses, defs);
            }
        }
        Stmt::Loop {
            cond,
            cond_slot,
            body,
            update,
        } => {
            for s in cond {
                collect_stmt_access(s, slots, refs, uses, defs);
            }
            u!(*cond_slot);
            for s in body {
                collect_stmt_access(s, slots, refs, uses, defs);
            }
            for s in update {
                collect_stmt_access(s, slots, refs, uses, defs);
            }
        }
    }
}

fn block_successors(block: &[Stmt]) -> Vec<usize> {
    match block.last() {
        Some(Stmt::Continue) => block
            .iter()
            .rev()
            .find_map(|s| match s {
                Stmt::SetState { state } => Some(*state as usize),
                _ => None,
            })
            .into_iter()
            .collect(),
        Some(Stmt::If {
            then_body,
            else_body,
            ..
        }) => {
            let mut out = Vec::new();
            for body in [then_body, else_body] {
                if let Some(t) = body.iter().find_map(|s| match s {
                    Stmt::SetState { state } => Some(*state as usize),
                    _ => None,
                }) {
                    out.push(t);
                }
            }
            out
        }
        _ => Vec::new(),
    }
}

/// Standard backward liveness over the async block CFG, returning the slots
/// live at any `await` suspension point (live before the await: its `fut`
/// plus every value needed after it, minus the `dst` it defines).
fn async_live_across_await(
    blocks: &[Vec<Stmt>],
    base: usize,
    slots: &[SlotInfo],
    refs: &[bool],
) -> Vec<bool> {
    let nb = blocks.len();
    let mut succs = Vec::with_capacity(nb);
    let mut use_b = vec![vec![false; base]; nb];
    let mut def_b = vec![vec![false; base]; nb];
    for (bi, block) in blocks.iter().enumerate() {
        succs.push(block_successors(block));
        for stmt in block {
            let (mut su, mut sd) = (vec![false; base], vec![false; base]);
            collect_stmt_access(stmt, slots, refs, &mut su, &mut sd);
            for i in 0..base {
                if su[i] && !def_b[bi][i] {
                    use_b[bi][i] = true;
                }
                if sd[i] {
                    def_b[bi][i] = true;
                }
            }
        }
    }
    let mut live_in = vec![vec![false; base]; nb];
    let mut changed = true;
    while changed {
        changed = false;
        for b in 0..nb {
            let mut out = vec![false; base];
            for &s in &succs[b] {
                if s < nb {
                    for i in 0..base {
                        out[i] |= live_in[s][i];
                    }
                }
            }
            let mut inn = use_b[b].clone();
            for i in 0..base {
                if out[i] && !def_b[b][i] {
                    inn[i] = true;
                }
            }
            if inn != live_in[b] {
                live_in[b] = inn;
                changed = true;
            }
        }
    }
    let mut across = vec![false; base];
    for (bi, block) in blocks.iter().enumerate() {
        let mut live = vec![false; base];
        for &s in &succs[bi] {
            if s < nb {
                for i in 0..base {
                    live[i] |= live_in[s][i];
                }
            }
        }
        for stmt in block.iter().rev() {
            if let Stmt::Await { dst, fut, .. } = stmt {
                let mut before = live.clone();
                if (*dst as usize) < base {
                    before[*dst as usize] = false;
                }
                if (*fut as usize) < base {
                    before[*fut as usize] = true;
                }
                for i in 0..base {
                    if before[i] {
                        across[i] = true;
                    }
                }
                live = before;
            } else {
                let mut su = vec![false; base];
                let mut sd = vec![false; base];
                collect_stmt_access(stmt, slots, refs, &mut su, &mut sd);
                for i in 0..base {
                    if sd[i] {
                        live[i] = false;
                    }
                    if su[i] {
                        live[i] = true;
                    }
                }
            }
        }
    }
    across
}

struct AsyncTransform<'a> {
    state: &'a AsyncState,
    ret_ty: TypeId,
    slot_is_ref: Vec<bool>,
    blocks: Vec<Vec<Stmt>>,
    loops: Vec<(usize, usize)>,
}

fn transform_async_body(
    body: Vec<Stmt>,
    slots: &[SlotInfo],
    state: &AsyncState,
    ret_ty: TypeId,
    ref_flags: Vec<bool>,
) -> Result<Vec<Vec<Stmt>>, EmitFault> {
    let _ = slots;
    let mut t = AsyncTransform {
        state,
        ret_ty,
        slot_is_ref: ref_flags,
        blocks: Vec::new(),
        loops: Vec::new(),
    };
    // block 0 is the function entry; block 1 is the unreachable fallthrough
    let entry = t.new_block();
    debug_assert_eq!(entry, 0);
    let fallthrough = t.new_block();
    let _ = t.compile_into(entry, &body, fallthrough)?;
    t.blocks[fallthrough].push(Stmt::PollReturn { status: 0 });
    Ok(t.blocks)
}

impl AsyncTransform<'_> {
    fn new_block(&mut self) -> usize {
        self.blocks.push(Vec::new());
        self.blocks.len() - 1
    }
    fn push_stmt(&mut self, block: usize, stmt: Stmt) {
        self.blocks[block].push(stmt);
    }
    fn transition(&mut self, block: usize, target: usize) {
        self.push_stmt(
            block,
            Stmt::SetState {
                state: target as u16,
            },
        );
        self.push_stmt(block, Stmt::Continue);
    }
    fn completion(&mut self, block: usize, val: Option<Slot>) {
        if !matches!(self.blocks[block].last(), Some(Stmt::CancelCheck)) {
            self.push_stmt(block, Stmt::CancelCheck);
        }
        let st = self.state;
        let mut args = vec![RArg::Raw(st.fut_slot)];
        match val {
            Some(v) => {
                args.push(RArg::Bits(v, self.ret_ty));
                args.push(RArg::Desc(self.ret_ty));
                self.push_stmt(
                    block,
                    Stmt::Runtime(RuntimeCall {
                        dst: None,
                        name: "rut_runtime_future_resolve",
                        args,
                    }),
                );
                if self.slot_is_ref.get(v as usize).copied().unwrap_or(false) {
                    self.push_stmt(block, Stmt::Clear { dst: v });
                }
            }
            None => {
                args.push(RArg::I64(0));
                args.push(RArg::Desc(self.ret_ty));
                self.push_stmt(
                    block,
                    Stmt::Runtime(RuntimeCall {
                        dst: None,
                        name: "rut_runtime_future_resolve",
                        args,
                    }),
                );
            }
        }
        self.push_stmt(
            block,
            Stmt::Runtime(RuntimeCall {
                dst: None,
                name: "rut_runtime_release_state",
                args: vec![RArg::I32(st.release_table as i32), RArg::Raw(st.state_slot)],
            }),
        );
        self.push_stmt(block, Stmt::PollReturn { status: 1 });
    }
    /// Compile a statement sequence starting in `cur`; on normal completion
    /// transition to `next`. Returns false when the block ended in an
    /// unconditional terminator (return/poll-return/break/continue).
    fn compile_into(
        &mut self,
        mut cur: usize,
        seq: &[Stmt],
        next: usize,
    ) -> Result<bool, EmitFault> {
        for s in seq {
            match s {
                Stmt::Ret { val } => {
                    self.completion(cur, *val);
                    return Ok(false);
                }
                Stmt::PollReturn { status } => {
                    self.push_stmt(cur, Stmt::PollReturn { status: *status });
                    return Ok(false);
                }
                Stmt::Break => {
                    let target =
                        self.loops.last().map(|&(b, _)| b).ok_or_else(|| {
                            EmitFault::new("break outside loop in async lowering")
                        })?;
                    self.transition(cur, target);
                    return Ok(false);
                }
                Stmt::Continue => {
                    let target =
                        self.loops.last().map(|&(_, c)| c).ok_or_else(|| {
                            EmitFault::new("continue outside loop in async lowering")
                        })?;
                    self.transition(cur, target);
                    return Ok(false);
                }
                Stmt::Await { dst, fut, elem_ty } => {
                    let cont = self.new_block();
                    let await_block = self.new_block();
                    let mut moved = Vec::new();
                    while matches!(self.blocks[cur].last(), Some(Stmt::GuardSite { .. })) {
                        if let Some(s) = self.blocks[cur].pop() {
                            moved.push(s);
                        }
                    }
                    for s in moved.into_iter().rev() {
                        self.push_stmt(await_block, s);
                    }
                    self.transition(cur, await_block);
                    self.push_stmt(
                        await_block,
                        Stmt::Await {
                            dst: *dst,
                            fut: *fut,
                            elem_ty: *elem_ty,
                        },
                    );
                    self.transition(await_block, cont);
                    cur = cont;
                }
                Stmt::If {
                    cond,
                    then_body,
                    else_body,
                } => {
                    let join = self.new_block();
                    let then_entry = self.compile_seq(then_body, join)?;
                    let else_entry = if else_body.is_empty() {
                        join
                    } else {
                        self.compile_seq(else_body, join)?
                    };
                    let mut then_b = vec![
                        Stmt::SetState {
                            state: then_entry as u16,
                        },
                        Stmt::Continue,
                    ];
                    let mut else_b = vec![
                        Stmt::SetState {
                            state: else_entry as u16,
                        },
                        Stmt::Continue,
                    ];
                    if then_b.is_empty() {
                        then_b = Vec::new();
                    }
                    if else_b.is_empty() {
                        else_b = Vec::new();
                    }
                    self.push_stmt(
                        cur,
                        Stmt::If {
                            cond: *cond,
                            then_body: then_b,
                            else_body: else_b,
                        },
                    );
                    cur = join;
                }
                Stmt::Loop {
                    cond,
                    cond_slot,
                    body,
                    update,
                } => {
                    let exit = self.new_block();
                    let check = self.new_block();
                    let cond_entry = self.compile_seq(cond, check)?;
                    let update_entry = if update.is_empty() {
                        cond_entry
                    } else {
                        self.compile_seq(update, cond_entry)?
                    };
                    self.loops.push((exit, update_entry));
                    let body_entry = self.compile_seq(body, update_entry)?;
                    self.loops.pop();
                    self.push_stmt(
                        check,
                        Stmt::If {
                            cond: *cond_slot,
                            then_body: vec![
                                Stmt::SetState {
                                    state: body_entry as u16,
                                },
                                Stmt::Continue,
                            ],
                            else_body: vec![Stmt::SetState { state: exit as u16 }, Stmt::Continue],
                        },
                    );
                    self.transition(cur, cond_entry);
                    cur = exit;
                }
                Stmt::PollDispatch { .. } | Stmt::AsyncStart { .. } => {
                    self.push_stmt(cur, s.clone());
                }
                other => self.push_stmt(cur, other.clone()),
            }
        }
        self.transition(cur, next);
        Ok(true)
    }
    fn compile_seq(&mut self, seq: &[Stmt], next: usize) -> Result<usize, EmitFault> {
        let entry = self.new_block();
        self.compile_into(entry, seq, next)?;
        Ok(entry)
    }
}

/// One structural AST parent per expression node; the leaf atoms
/// (`Lit`/`Path`/`SelfExpr`) add no AST parent. Format-string
/// interpolation targets are those path/self leaves — the `FStr` node
/// already owns their one parent.
fn expr_counts_depth(kind: &Kind) -> bool {
    !matches!(
        kind,
        Kind::Lit { .. } | Kind::Path { .. } | Kind::SelfExpr { .. }
    )
}

/// One structural AST parent per statement node; `ExprStmt` is the
/// IR-only wrapper (its expression node counts) and `RuntimeIntrinsic`
/// is compiler-inserted (it has no source AST node).
fn stmt_counts_depth(kind: &Kind) -> bool {
    !matches!(kind, Kind::ExprStmt { .. } | Kind::RuntimeIntrinsic { .. })
}

impl<'a, 'b, 'c> Lowerer<'a, 'b, 'c> {
    fn body_pkg(&self) -> &Spec {
        let BodyKey::Node { node, .. } = &self.key;
        &node.pkg
    }

    fn locate(&self, node: IrNode, fault: EmitFault) -> EmitFault {
        fault.or_at(self.body_pkg(), self.ir.span(node))
    }

    fn current_site_fault(&self, msg: impl Into<String>) -> EmitFault {
        let mut fault = EmitFault::new(msg);
        if let Some(&node) = self.site_stack.last() {
            fault = self.locate(node, fault);
        }
        fault
    }

    /// Enter one AST parent's lowering frame; refuse past the shared cap
    /// before a host-recursive walk can overflow, anchored at the node.
    fn enter_depth_at(&mut self, node: IrNode) -> Result<(), EmitFault> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            self.depth -= 1;
            return Err(self.locate(node, EmitFault::new("nesting too deep")));
        }
        Ok(())
    }

    fn leave_depth(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    fn check_depth_at(&self, node: IrNode) -> Result<(), EmitFault> {
        if self.depth > MAX_DEPTH {
            return Err(self.locate(node, EmitFault::new("nesting too deep")));
        }
        Ok(())
    }

    fn nested_at<T>(
        &mut self,
        node: IrNode,
        f: impl FnOnce(&mut Self) -> Result<T, EmitFault>,
    ) -> Result<T, EmitFault> {
        self.enter_depth_at(node)?;
        let result = f(self);
        self.leave_depth();
        result.map_err(|e| self.locate(node, e))
    }

    fn ty(&self, key: &TypeKey) -> Result<TypeId, EmitFault> {
        self.ctx.resolve_key(key).ok_or_else(|| {
            self.current_site_fault(format!("unresolved type key in lowering: {key:?}"))
        })
    }

    fn node_ty(&self, node: IrNode) -> Result<TypeId, EmitFault> {
        self.ty(&self.ir.node(node).ty)
            .map_err(|f| self.locate(node, f))
    }

    fn alloc_slot(&mut self, ty: TypeId, owned: bool, _transient: bool) -> Slot {
        let wasm = WasmTy::of_type(self.ctx, ty);
        let owned = owned && self.ctx.is_ref(ty);
        let s = self.slots.len() as Slot;
        self.slots.push(SlotInfo {
            ty,
            wasm,
            owned,
            persistent: false,
        });
        self.offsets.push(None);
        self.out.push(Vec::new());
        let _ = self.out.pop();
        s
    }

    fn mark_persistent(&mut self, slot: Slot) {
        self.slots[slot as usize].persistent = true;
    }

    fn open_region(&mut self) -> usize {
        let mark = self.slots.len();
        self.region_marks.push(mark);
        mark
    }

    fn pop_region(&mut self, mark: usize) {
        // Normal close pops the region on top; on an error bubble any inner
        // region opened under the same mark is discarded with it.
        if let Some(pos) = self.region_marks.iter().rposition(|&m| m == mark) {
            self.region_marks.truncate(pos);
        }
    }

    fn close_region(&mut self, mark: usize, keep: &[Slot]) {
        self.pop_region(mark);
        self.emit_drops_from(mark, keep);
    }

    fn emit_drops_from(&mut self, floor: usize, keep: &[Slot]) {
        let drops: Vec<Slot> = self
            .slots
            .iter()
            .enumerate()
            .skip(floor)
            .filter_map(|(i, info)| {
                (info.owned && !info.persistent && !keep.contains(&(i as Slot)))
                    .then_some(i as Slot)
            })
            .collect();
        for s in drops {
            self.emit(Stmt::Zero { dst: s });
        }
    }

    /// Evaluate one expression as its own region, keeping only its result slot
    /// alive past the region's end; every other temporary dies here.
    fn eval_protected(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<Slot, EmitFault>,
    ) -> Result<Slot, EmitFault> {
        let mark = self.open_region();
        match f(self) {
            Ok(slot) => {
                self.close_region(mark, &[slot]);
                Ok(slot)
            }
            Err(e) => {
                self.pop_region(mark);
                Err(e)
            }
        }
    }

    fn eval_tail_if(&mut self, node: IrNode) -> Result<Option<Slot>, EmitFault> {
        let mark = self.open_region();
        match self.child_tail_if(node) {
            Ok(slot) => {
                match slot {
                    Some(s) => self.close_region(mark, &[s]),
                    None => self.close_region(mark, &[]),
                }
                Ok(slot)
            }
            Err(e) => {
                self.pop_region(mark);
                Err(e)
            }
        }
    }

    fn child_tail_if(&mut self, node: IrNode) -> Result<Option<Slot>, EmitFault> {
        self.nested_at(node, |l| l.if_stmt_value(node))
    }

    /// Drop every active region's temporaries before an early exit,
    /// sparing `keep` (the return-value slot).
    fn emit_active_drops(&mut self, keep: &[Slot]) {
        let floor = self.region_marks.iter().copied().min().unwrap_or(0);
        self.emit_drops_from(floor, keep);
    }

    fn emit_return(&mut self, val: Option<Slot>) {
        let keep: Vec<Slot> = val.into_iter().collect();
        self.emit_active_drops(&keep);
        self.emit(Stmt::Ret { val });
    }

    fn alloc_owned(&mut self, ty: TypeId) -> Slot {
        self.alloc_slot(ty, true, false)
    }

    fn alloc_i32(&mut self) -> Slot {
        self.alloc_slot(TY_I32, false, true)
    }

    fn alloc_bool(&mut self) -> Slot {
        self.alloc_slot(TY_BOOL, false, true)
    }

    fn emit(&mut self, stmt: Stmt) {
        if self.stmt_may_fault(&stmt) {
            self.emit_guard_here();
        }
        let resets = matches!(
            &stmt,
            Stmt::Runtime(_)
                | Stmt::TraceSite { .. }
                | Stmt::If { .. }
                | Stmt::Loop { .. }
                | Stmt::PollDispatch { .. }
                | Stmt::Call { .. }
                | Stmt::CallClosure { .. }
                | Stmt::CallInterface { .. }
                | Stmt::HostCall { .. }
                | Stmt::Await { .. }
                | Stmt::Panic { .. }
                | Stmt::Ret { .. }
                | Stmt::Break
                | Stmt::Continue
        );
        self.out.last_mut().unwrap().push(stmt);
        if resets {
            *self.guard_state.last_mut().unwrap() = None;
        }
    }

    fn runtime_intrinsic(&mut self, intrinsic: RuntimeIntrinsic) {
        match intrinsic {
            RuntimeIntrinsic::FuelTick { cost } => self.emit(Stmt::FuelTick { cost: cost as i64 }),
            RuntimeIntrinsic::CancelCheck => self.emit(Stmt::CancelCheck),
        }
    }

    fn push(&mut self) {
        self.out.push(Vec::new());
        self.guard_state.push(None);
    }

    fn pop(&mut self) -> Vec<Stmt> {
        self.guard_state.pop();
        self.out.pop().unwrap()
    }

    fn bool_ty(&self) -> TypeId {
        TypeId::from_bits(11)
    }

    fn rt(&mut self, dst: Option<(Slot, RetKind)>, name: &'static str, args: Vec<RArg>) {
        self.emit(Stmt::Runtime(RuntimeCall { dst, name, args }));
    }

    fn const_i32(&mut self, ty: TypeId, val: i32) -> Slot {
        let dst = self.alloc_owned(ty);
        self.emit(Stmt::ConstI32 { dst, val });
        dst
    }

    fn const_bool(&mut self, b: bool) -> Slot {
        let dst = self.alloc_bool();
        self.emit(Stmt::ConstI32 { dst, val: b as i32 });
        dst
    }

    fn const_str(&mut self, s: &str) -> Slot {
        let dst = self.alloc_owned(TypeId::from_bits(12));
        self.ctx.ensure_string(s);
        self.emit(Stmt::ConstStr {
            dst,
            val: s.to_string(),
        });
        dst
    }

    fn zero_slot(&mut self, ty: TypeId) -> Slot {
        let dst = self.alloc_owned(ty);
        self.emit(Stmt::Zero { dst });
        dst
    }

    fn capture_cell_type(&self, binding: BindingId, inner_ty: TypeId) -> Result<TypeId, EmitFault> {
        let key = TypeKey::CaptureCell {
            body: self.key.clone(),
            binding,
        };
        let ty = self.ctx.resolve_key(&key).ok_or_else(|| {
            EmitFault::new(format!(
                "capture cell row missing for binding {} in {}",
                binding.0,
                self.key.key_desc()
            ))
        })?;
        let got = self
            .ctx
            .cell_inner(ty)
            .ok_or_else(|| EmitFault::new("capture cell row is not a one-field record"))?;
        if got != inner_ty {
            return Err(EmitFault::new(format!(
                "capture cell field type mismatch: `{}` vs `{}`",
                self.ctx.type_name(got),
                self.ctx.type_name(inner_ty)
            )));
        }
        Ok(ty)
    }

    fn copy_capture_cell(&mut self, parent: BindingCell) -> Result<Slot, EmitFault> {
        debug_assert!(parent.cell, "copy_capture_cell expects a capture cell");
        let cty = self.slots[parent.slot as usize].ty;
        let val = self.read_cell(parent);
        let fresh = self.alloc_owned(cty);
        self.rt(
            Some((fresh, RetKind::OwnedHandle)),
            "rut_runtime_value_new",
            vec![RArg::Desc(cty)],
        );
        self.store_cell_field(
            BindingCell {
                slot: fresh,
                inner_ty: parent.inner_ty,
                cell: true,
            },
            val,
        );
        Ok(fresh)
    }

    fn bind_value_cell(
        &mut self,
        lr: LocalRef,
        inner_ty: TypeId,
        val: Slot,
        consume_val: bool,
    ) -> Result<BindingCell, EmitFault> {
        if let Some(bc) = self.bindings.get(&lr).copied() {
            if bc.cell {
                if consume_val {
                    self.store_cell_field(bc, val);
                } else {
                    let tmp = self.retain_slot(val, inner_ty);
                    self.store_cell_field(bc, tmp);
                }
            } else if consume_val {
                self.emit(Stmt::Move {
                    dst: bc.slot,
                    src: val,
                });
            } else {
                self.store_direct_copy(bc, val);
            }
            return Ok(bc);
        }
        let bc = if self.captured.contains(&lr.binding) {
            let cell_ty = self.capture_cell_type(lr.binding, inner_ty)?;
            let cell_slot = self.alloc_owned(cell_ty);
            self.mark_persistent(cell_slot);
            self.rt(
                Some((cell_slot, RetKind::OwnedHandle)),
                "rut_runtime_value_new",
                vec![RArg::Desc(cell_ty)],
            );
            BindingCell {
                slot: cell_slot,
                inner_ty,
                cell: true,
            }
        } else {
            let slot = self.alloc_slot(inner_ty, true, false);
            self.mark_persistent(slot);
            BindingCell {
                slot,
                inner_ty,
                cell: false,
            }
        };
        self.bindings.insert(lr, bc);
        if bc.cell {
            if consume_val {
                self.store_cell_field(bc, val);
            } else {
                let tmp = self.retain_slot(val, inner_ty);
                self.store_cell_field(bc, tmp);
            }
        } else if consume_val {
            self.emit(Stmt::Move {
                dst: bc.slot,
                src: val,
            });
        } else {
            self.store_direct_copy(bc, val);
        }
        Ok(bc)
    }

    fn store_direct_copy(&mut self, bc: BindingCell, val: Slot) {
        debug_assert!(!bc.cell, "store_direct_copy expects a direct local");
        if self.ctx.is_ref(bc.inner_ty) {
            self.emit(Stmt::RetainCopy {
                dst: bc.slot,
                src: val,
            });
        } else if self.ctx.prim(bc.inner_ty).is_some() {
            self.emit(Stmt::Cast {
                dst: bc.slot,
                from: bc.inner_ty,
                to: bc.inner_ty,
                src: val,
            });
        } else {
            self.emit(Stmt::Zero { dst: bc.slot });
        }
    }

    fn read_binding(&mut self, bc: BindingCell) -> Slot {
        if bc.cell {
            self.read_cell(bc)
        } else {
            self.read_direct(bc)
        }
    }

    fn read_direct(&mut self, bc: BindingCell) -> Slot {
        debug_assert!(!bc.cell, "read_direct expects a direct local");
        let dst = self.alloc_owned(bc.inner_ty);
        if self.ctx.is_ref(bc.inner_ty) {
            self.emit(Stmt::RetainCopy { dst, src: bc.slot });
        } else if self.ctx.prim(bc.inner_ty).is_some() {
            self.emit(Stmt::Cast {
                dst,
                from: bc.inner_ty,
                to: bc.inner_ty,
                src: bc.slot,
            });
        } else {
            self.emit(Stmt::Clear { dst });
        }
        dst
    }

    fn write_binding(&mut self, bc: BindingCell, val: Slot) {
        if bc.cell {
            self.store_cell_field(bc, val);
        } else {
            self.emit(Stmt::Move {
                dst: bc.slot,
                src: val,
            });
        }
    }

    fn retain_slot(&mut self, src: Slot, ty: TypeId) -> Slot {
        if self.ctx.is_ref(ty) {
            let dst = self.alloc_owned(ty);
            self.emit(Stmt::RetainCopy { dst, src });
            dst
        } else {
            let dst = self.alloc_owned(ty);
            self.emit(Stmt::Move { dst, src });
            dst
        }
    }

    fn store_cell_field(&mut self, bc: BindingCell, val: Slot) {
        debug_assert!(bc.cell, "store_cell_field expects a capture cell");
        let tmp_i = self.alloc_i32();
        self.rt(
            Some((tmp_i, RetKind::Raw)),
            "rut_runtime_value_field_set",
            vec![
                RArg::Raw(bc.slot),
                RArg::I32(0),
                RArg::Bits(val, bc.inner_ty),
                RArg::Desc(bc.inner_ty),
            ],
        );
        if self.ctx.is_ref(bc.inner_ty) {
            self.emit(Stmt::Clear { dst: val });
        }
    }

    fn read_cell(&mut self, bc: BindingCell) -> Slot {
        debug_assert!(bc.cell, "read_cell expects a capture cell");
        let dst = self.alloc_owned(bc.inner_ty);
        self.rt(
            Some((dst, RetKind::BorrowedBits(bc.inner_ty))),
            "rut_runtime_value_field_get",
            vec![RArg::Raw(bc.slot), RArg::I32(0)],
        );
        dst
    }

    fn place(&self, lr: LocalRef) -> Result<BindingCell, EmitFault> {
        self.bindings.get(&lr).copied().ok_or_else(|| {
            EmitFault::new(format!(
                "unplaced local {lr:?} in {} (bound: {:?})",
                self.key.key_desc(),
                self.bindings.keys().collect::<Vec<_>>()
            ))
        })
    }

    fn current_type_args(&self) -> Vec<TypeKey> {
        match &self.key {
            BodyKey::Node { type_args, .. } => type_args.clone(),
        }
    }

    fn is_nil_lit(&self, node: IrNode) -> bool {
        matches!(self.ir.node(node).kind, Kind::Lit { lit: LitVal::Nil })
    }

    fn site_of(&mut self, node: IrNode) -> (u32, u32, u32) {
        let sp = self.ir.span(node).span();
        let (line, col) = self.ir.pos.get(node.0 as usize).copied().unwrap_or((0, 0));
        let trace_meta = if line != 0 || col != 0 {
            self.ctx.next_site(self.trace_fn, line, col)
        } else {
            0
        };
        (sp.lo, sp.hi, trace_meta)
    }

    /// The single fault-site rule: a fallible instruction carries the
    /// innermost active source node's span and trace metadata, emitted
    /// immediately before it and never restored afterwards.
    fn emit_guard_here(&mut self) {
        let Some(node) = self.site_stack.last().copied() else {
            return;
        };
        let site = self.site_of(node);
        let state = self.guard_state.last_mut().unwrap();
        if *state == Some(site) {
            return;
        }
        *state = Some(site);
        let (span_start, span_end, trace_meta) = site;
        self.out.last_mut().unwrap().push(Stmt::GuardSite {
            span_start,
            span_end,
            trace_meta,
        });
    }

    fn stmt_may_fault(&self, stmt: &Stmt) -> bool {
        match stmt {
            Stmt::Runtime(call) => runtime_call_may_fault(call.name),
            Stmt::Binary { op, ty, .. } => {
                let Some(p) = self.ctx.prim(*ty) else {
                    return false;
                };
                if !p.is_int() {
                    return false;
                }
                match op {
                    BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => true,
                    BinOp::Shl | BinOp::Shr => !matches!(p, PrimTy::I64 | PrimTy::U64),
                    _ => false,
                }
            }
            Stmt::Unary {
                op: UnOp::Neg, ty, ..
            } => self.ctx.prim(*ty).is_some_and(|p| p.is_int()),
            Stmt::Str { op, .. } => !matches!(op, StrOp::Len | StrOp::StartsWith),
            Stmt::IntMethod { method, .. } => matches!(
                method,
                IntMethod::CheckedAdd | IntMethod::CheckedSub | IntMethod::CheckedMul
            ),
            Stmt::DerefOpt { .. }
            | Stmt::MakeOpt { .. }
            | Stmt::MakeRecord { .. }
            | Stmt::ArrayNew { .. }
            | Stmt::ArrayPush { .. }
            | Stmt::ArrayGet { .. }
            | Stmt::ArraySet { .. }
            | Stmt::ArrayPop { .. }
            | Stmt::ArraySlice { .. }
            | Stmt::MapNew { .. }
            | Stmt::MapPut { .. }
            | Stmt::MapGet { .. }
            | Stmt::MapEntries { .. }
            | Stmt::MapEntryField { .. }
            | Stmt::Bytes { .. }
            | Stmt::BytesIndex { .. }
            | Stmt::OpaqueBox { .. }
            | Stmt::OpaqueDowncast { .. }
            | Stmt::OpaqueUnwrap { .. }
            | Stmt::Call { .. }
            | Stmt::CallClosure { .. }
            | Stmt::CallInterface { .. }
            | Stmt::HostCall { .. }
            | Stmt::MakeClosure { .. }
            | Stmt::GlobalClosure { .. }
            | Stmt::AsyncStart { .. }
            | Stmt::Panic { .. }
            | Stmt::Await { .. }
            | Stmt::FuelTick { .. } => true,
            _ => false,
        }
    }

    fn expr(&mut self, node: IrNode) -> Result<Slot, EmitFault> {
        let counted = expr_counts_depth(&self.ir.node(node).kind);
        if counted {
            self.enter_depth_at(node)?;
        }
        self.site_stack.push(node);
        let result = self.expr_inner(node);
        self.site_stack.pop();
        if counted {
            self.leave_depth();
        }
        result.map_err(|e| self.locate(node, e))
    }

    fn expr_inner(&mut self, node: IrNode) -> Result<Slot, EmitFault> {
        self.check_depth_at(node)?;
        let data = self.ir.node(node).clone();
        let mut slot = self.form(node, &data.kind)?;
        if let Some(ek) = data.expected {
            // Argument nodes at a generic call site may carry the
            // callee's open `#T` placeholder as their expected type;
            // an open key has no coercion row here and is skipped.
            let Some(e) = self.ctx.resolve_key(&ek) else {
                return Ok(slot);
            };
            let mut t = self.slots[slot as usize].ty;
            while t != e {
                if let Some(elem) = self.ctx.opt_elem(e) {
                    if elem == t {
                        let dst = self.alloc_owned(e);
                        self.emit(Stmt::MakeOpt {
                            dst,
                            opt_ty: e,
                            src: slot,
                        });
                        slot = dst;
                        t = e;
                        continue;
                    }
                }
                break;
            }
        }
        Ok(slot)
    }

    fn form(&mut self, node: IrNode, kind: &Kind) -> Result<Slot, EmitFault> {
        self.check_depth_at(node)?;
        match kind {
            Kind::Block { value, .. } => {
                if *value {
                    match self.lower_block_value(node)? {
                        Some(s) => Ok(s),
                        None => Ok(self.zero_slot(TY_NIL)),
                    }
                } else {
                    self.lower_block_stmt(node)?;
                    Ok(self.zero_slot(TY_NIL))
                }
            }
            Kind::Lit { lit } => {
                let ty = self.node_ty(node)?;
                self.lit(lit, ty)
            }
            Kind::Path { plan } | Kind::SelfExpr { plan } => self.path(node, plan),
            Kind::Call { call } | Kind::Method { call, .. } => self.call(node, call),
            Kind::Field {
                recv,
                name,
                index,
                field_ty,
                recv_ty,
            } => {
                let r = self.expr(*recv)?;
                let rt = self.slots[r as usize].ty;
                let idx = match index {
                    Some(i) => *i,
                    None => {
                        let fields = self
                            .ctx
                            .kind(rt)
                            .cloned()
                            .and_then(|k| match k {
                                TyKind::Struct { fields } => Some(fields),
                                _ => None,
                            })
                            .ok_or_else(|| {
                                EmitFault::new(format!(
                                    "open field `{}` on `{}`",
                                    name.text,
                                    self.ctx.type_name(rt)
                                ))
                            })?;
                        fields
                            .iter()
                            .position(|f| f.name.id == name.id)
                            .ok_or_else(|| {
                                EmitFault::new(format!(
                                    "field `{}` not found on `{}`",
                                    name.text,
                                    self.ctx.type_name(rt)
                                ))
                            })? as u32
                    }
                };
                let fty = self.ty(field_ty)?;
                let _ = recv_ty;
                let dst = self.alloc_owned(fty);
                self.rt(
                    Some((dst, RetKind::BorrowedBits(fty))),
                    "rut_runtime_value_field_get",
                    vec![RArg::Raw(r), RArg::I32(idx as i32)],
                );
                Ok(dst)
            }
            Kind::Index {
                recv,
                idx,
                map,
                slice,
                elem,
                ..
            } => self.index(node, *recv, *idx, *map, *slice, elem),
            Kind::Assert { operand, .. } => {
                let s = self.expr(*operand)?;
                let opt_ty = self.slots[s as usize].ty;
                let inner = self
                    .ctx
                    .opt_elem(opt_ty)
                    .ok_or_else(|| EmitFault::new("assert on non-opt"))?;
                let dst = self.alloc_owned(inner);
                self.emit(Stmt::DerefOpt {
                    dst,
                    opt_ty,
                    src: s,
                });
                Ok(dst)
            }
            Kind::Unary { op, operand } => {
                let src = self.expr(*operand)?;
                let ty = if matches!(op, UnKind::Not) {
                    self.bool_ty()
                } else {
                    self.slots[src as usize].ty
                };
                let dst = self.alloc_owned(ty);
                self.emit(Stmt::Unary {
                    dst,
                    op: match op {
                        UnKind::Neg => UnOp::Neg,
                        UnKind::Not => UnOp::Not,
                    },
                    src,
                    ty,
                });
                Ok(dst)
            }
            Kind::Binary { op, lhs, rhs } => self.binary(node, *op, *lhs, *rhs),
            Kind::Assign {
                op,
                target,
                value,
                acc_parts,
            } => {
                self.assign(*op, target, *value, acc_parts.as_deref())?;
                Ok(self.zero_slot(TY_NIL))
            }
            Kind::Lambda { child } => self.lambda(node, child),
            Kind::AsyncBlock { child } => self.async_start(node, child),
            Kind::FStr { parts } => self.fstr(parts),
            Kind::Record {
                sty,
                fields,
                entries,
                is_map,
            } => self.record(node, sty, fields, entries, *is_map),
            Kind::Tuple { elems } => {
                let ty = self.node_ty(node)?;
                let mut vals = Vec::with_capacity(elems.len());
                for e in elems {
                    vals.push(self.expr(*e)?);
                }
                let dst = self.alloc_owned(ty);
                self.emit(Stmt::MakeRecord {
                    dst,
                    ty,
                    fields: vals,
                });
                Ok(dst)
            }
            Kind::ArrayLit { elems, elem } => {
                let ty = self.node_ty(node)?;
                let elem_ty = self.ty(elem)?;
                let cap = self.const_i32(TY_I32, elems.len() as i32);
                let dst = self.alloc_owned(ty);
                self.emit(Stmt::ArrayNew {
                    dst,
                    ty,
                    cap: Some(cap),
                });
                for e in elems {
                    let v = self.expr(*e)?;
                    self.emit(Stmt::ArrayPush {
                        arr: dst,
                        val: v,
                        elem_ty,
                    });
                }
                Ok(dst)
            }
            Kind::ArrayRepeat {
                value,
                count,
                elem,
                zero_fill,
            } => self.array_repeat(node, *value, *count, elem, *zero_fill),
            Kind::WhenExpr {
                scrut,
                result_ty,
                arms,
            } => self.when(node, *scrut, result_ty.as_ref(), arms, false),
            Kind::When {
                scrut,
                result_ty,
                arms,
            } => self.when(node, *scrut, result_ty.as_ref(), arms, true),
            Kind::IfExpr {
                cond,
                rest,
                has_else,
            } => self.if_expr(node, *cond, rest, *has_else),
            Kind::IfStmt { .. } => match self.if_stmt_value(node)? {
                Some(s) => Ok(s),
                None => Ok(self.zero_slot(TY_NIL)),
            },
            Kind::Await { operand, elem } => {
                let fut = self.expr(*operand)?;
                let elem_ty = self.ty(elem)?;
                let dst = self.alloc_owned(elem_ty);
                self.emit(Stmt::Await { dst, fut, elem_ty });
                Ok(dst)
            }
            Kind::Typeid { ty } => {
                let t = self.ty(ty)?;
                let dst = self.alloc_owned(TypeId::from_bits(3));
                self.emit(Stmt::TypeId { dst, ty: t });
                Ok(dst)
            }
            Kind::Cast { operand, from, to } => {
                let src = self.expr(*operand)?;
                let from = self.ty(from)?;
                let to = self.ty(to)?;
                let dst = self.alloc_owned(to);
                self.emit(Stmt::Cast { dst, from, to, src });
                Ok(dst)
            }
            Kind::RuntimeIntrinsic { intrinsic } => {
                self.runtime_intrinsic(*intrinsic);
                Ok(self.zero_slot(TY_NIL))
            }
            Kind::ErrorExpr
            | Kind::Let { .. }
            | Kind::While { .. }
            | Kind::ForOf { .. }
            | Kind::ForC { .. }
            | Kind::Return { .. }
            | Kind::Break
            | Kind::Continue
            | Kind::ExprStmt { .. }
            | Kind::ErrorStmt => Err(EmitFault::new("statement in expression position")),
        }
    }

    fn lit(&mut self, lit: &LitVal, ty: TypeId) -> Result<Slot, EmitFault> {
        let dst = self.alloc_owned(ty);
        match lit {
            LitVal::Int(v, _) => match self.ctx.kind(ty) {
                Some(TyKind::Prim(PrimTy::I64)) | Some(TyKind::Prim(PrimTy::U64)) => {
                    self.emit(Stmt::ConstI64 {
                        dst,
                        val: *v as i64,
                    });
                }
                Some(TyKind::Prim(PrimTy::Bool)) => {
                    self.emit(Stmt::ConstI32 {
                        dst,
                        val: (*v != 0) as i32,
                    });
                }
                Some(TyKind::Prim(p)) if p.is_int() => {
                    self.emit(Stmt::ConstI32 {
                        dst,
                        val: norm_i32(*v as i64, *p),
                    });
                }
                _ => self.emit(Stmt::Zero { dst }),
            },
            LitVal::Float(bits, _) => {
                let f = f64::from_bits(*bits);
                if matches!(self.ctx.kind(ty), Some(TyKind::Prim(PrimTy::F32))) {
                    self.emit(Stmt::ConstF32 { dst, val: f as f32 });
                } else {
                    self.emit(Stmt::ConstF64 { dst, val: f });
                }
            }
            LitVal::Str(s) | LitVal::RawStr(s) => {
                self.ctx.ensure_string(s);
                self.emit(Stmt::ConstStr {
                    dst,
                    val: s.to_string(),
                });
            }
            LitVal::Bool(b) => self.emit(Stmt::ConstI32 {
                dst,
                val: *b as i32,
            }),
            LitVal::Nil => self.emit(Stmt::Zero { dst }),
        }
        Ok(dst)
    }

    fn path(&mut self, node: IrNode, plan: &PathPlan) -> Result<Slot, EmitFault> {
        match plan {
            PathPlan::Local(lr) => {
                let bc = self.place(*lr)?;
                Ok(self.read_binding(bc))
            }
            PathPlan::ConstBits { ty, bits, .. } => {
                let t = self.ty(ty)?;
                let dst = self.alloc_owned(t);
                match self.ctx.kind(t).cloned() {
                    Some(TyKind::Prim(PrimTy::F64)) => {
                        self.emit(Stmt::ConstF64 {
                            dst,
                            val: f64::from_bits(*bits),
                        });
                    }
                    Some(TyKind::Prim(PrimTy::F32)) => {
                        self.emit(Stmt::ConstF32 {
                            dst,
                            val: f32::from_bits(*bits as u32),
                        });
                    }
                    Some(TyKind::Prim(PrimTy::I64)) | Some(TyKind::Prim(PrimTy::U64)) => {
                        self.emit(Stmt::ConstI64 {
                            dst,
                            val: *bits as i64,
                        });
                    }
                    Some(TyKind::Prim(PrimTy::Bool)) => {
                        self.emit(Stmt::ConstI32 {
                            dst,
                            val: (*bits != 0) as i32,
                        });
                    }
                    Some(TyKind::Prim(p)) if p.is_int() => {
                        self.emit(Stmt::ConstI32 {
                            dst,
                            val: norm_i32(*bits as i64, p),
                        });
                    }
                    _ => self.emit(Stmt::Zero { dst }),
                }
                Ok(dst)
            }
            PathPlan::ConstStr { s, .. } => Ok(self.const_str(s)),
            PathPlan::EnumNew { ty, member } => {
                let t = self.ty(ty)?;
                let dst = self.alloc_owned(t);
                self.rt(
                    Some((dst, RetKind::OwnedHandle)),
                    "rut_runtime_value_new_enum",
                    vec![RArg::Desc(t), RArg::I32(*member as i32)],
                );
                Ok(dst)
            }
            PathPlan::FieldChain { head, hops } => {
                let bc = self.place(*head)?;
                let mut cur = self.read_binding(bc);
                for hop in hops {
                    let fty = self.ty(&hop.ty)?;
                    let dst = self.alloc_owned(fty);
                    self.rt(
                        Some((dst, RetKind::BorrowedBits(fty))),
                        "rut_runtime_value_field_get",
                        vec![RArg::Raw(cur), RArg::I32(hop.index as i32)],
                    );
                    cur = dst;
                }
                Ok(cur)
            }
            PathPlan::FnValue { key } => {
                let fn_ty = self.node_ty(node)?;
                let table_index = self.builder.table_slot(TableTarget::FnValue(key.clone()))?;
                let global = self.builder.fnvalue_global(key);
                let closure_ty = self.ctx.closure_type(key, &[]).0;
                let dst = self.alloc_owned(fn_ty);
                self.emit(Stmt::GlobalClosure {
                    dst,
                    global,
                    closure_ty,
                    table_index,
                });
                Ok(dst)
            }
            PathPlan::Defer => Err(EmitFault::new("deferred path reached wasm lowering")),
        }
    }

    fn index(
        &mut self,
        node: IrNode,
        recv: IrNode,
        idx: IrNode,
        map: bool,
        slice: Option<SliceKindIr>,
        elem: &TypeKey,
    ) -> Result<Slot, EmitFault> {
        let r = self.expr(recv)?;
        let rt = self.slots[r as usize].ty;
        let i = self.expr(idx)?;
        if map {
            let (_, val_ty) = self
                .ctx
                .map_kv(rt)
                .ok_or_else(|| EmitFault::new("map index on non-map"))?;
            let opt_ty = self.node_ty(node)?;
            let dst = self.alloc_owned(opt_ty);
            self.emit(Stmt::MapGet {
                dst,
                map: r,
                key: i,
                val_ty,
                opt_ty,
            });
            return Ok(dst);
        }
        let elem_ty = self.ty(elem)?;
        let dst = self.alloc_owned(elem_ty);
        match slice.ok_or_else(|| EmitFault::new("index without slice kind"))? {
            SliceKindIr::Array => {
                self.emit(Stmt::ArrayGet {
                    dst,
                    arr: r,
                    idx: i,
                    elem_ty,
                });
            }
            SliceKindIr::Str => {
                let cp = self.alloc_owned(TY_U32);
                self.rt(
                    Some((cp, RetKind::Raw)),
                    "rut_runtime_value_str_code_at",
                    vec![RArg::Raw(r), RArg::Raw(i)],
                );
                self.rt(
                    Some((dst, RetKind::OwnedHandle)),
                    "rut_runtime_value_str_from_code",
                    vec![RArg::Raw(cp)],
                );
            }
            SliceKindIr::Bytes => {
                let out = self.alloc_owned(elem_ty);
                self.emit(Stmt::BytesIndex {
                    dst: out,
                    bytes: r,
                    idx: i,
                    elem_ty,
                });
                return Ok(out);
            }
        }
        Ok(dst)
    }

    fn binary(
        &mut self,
        node: IrNode,
        op: BinKind,
        lhs: IrNode,
        rhs: IrNode,
    ) -> Result<Slot, EmitFault> {
        self.check_depth_at(node)?;
        use BinKind::*;
        if matches!(op, And | Or) {
            let l = self.expr(lhs)?;
            let dst = self.alloc_bool();
            self.push();
            let r = self.expr(rhs)?;
            self.emit(Stmt::Move { dst, src: r });
            let rhs_b = self.pop();
            let const_b = if op == And {
                vec![Stmt::ConstI32 { dst, val: 0 }]
            } else {
                vec![Stmt::ConstI32 { dst, val: 1 }]
            };
            let (then_body, else_body) = if op == And {
                // cond true -> eval rhs; false -> false
                (rhs_b, const_b)
            } else {
                // cond true -> true; false -> eval rhs
                (const_b, rhs_b)
            };
            self.emit(Stmt::If {
                cond: l,
                then_body,
                else_body,
            });
            return Ok(dst);
        }
        if matches!(op, Eq | Ne) {
            let lhs_is_nil = self.is_nil_lit(lhs);
            let rhs_is_nil = self.is_nil_lit(rhs);
            if lhs_is_nil || rhs_is_nil {
                let other = if lhs_is_nil { rhs } else { lhs };
                let s = self.expr(other)?;
                let ty = self.slots[s as usize].ty;
                let dst = self.alloc_bool();
                if self.ctx.is_ref(ty) || ty == TY_NIL {
                    self.emit(Stmt::IsZero {
                        dst,
                        src: s,
                        invert: op == Ne,
                    });
                } else {
                    let zero = self.const_i32(ty, 0);
                    self.emit(Stmt::Eq {
                        dst,
                        mode: if op == Eq { EqMode::Eq } else { EqMode::Ne },
                        a: s,
                        b: zero,
                        ty,
                    });
                }
                return Ok(dst);
            }
            let a = self.expr(lhs)?;
            let b = self.expr(rhs)?;
            let ty = self.slots[a as usize].ty;
            let dst = self.alloc_bool();
            self.emit(Stmt::Eq {
                dst,
                mode: if op == Eq { EqMode::Eq } else { EqMode::Ne },
                a,
                b,
                ty,
            });
            return Ok(dst);
        }
        let a = self.expr(lhs)?;
        let b = self.expr(rhs)?;
        let ty = self.slots[a as usize].ty;
        let dst = {
            let rty = self.node_ty(node)?;
            self.alloc_owned(rty)
        };
        let bop = match op {
            Add => BinOp::Add,
            Sub => BinOp::Sub,
            Mul => BinOp::Mul,
            Div => BinOp::Div,
            Mod => BinOp::Mod,
            BitAnd => BinOp::And,
            BitOr => BinOp::Or,
            BitXor => BinOp::Xor,
            Shl => BinOp::Shl,
            Shr => BinOp::Shr,
            Lt => BinOp::Lt,
            Gt => BinOp::Gt,
            Le => BinOp::Le,
            Ge => BinOp::Ge,
            _ => return Err(EmitFault::new("bad binary op")),
        };
        self.emit(Stmt::Binary {
            dst,
            op: bop,
            a,
            b,
            ty,
        });
        Ok(dst)
    }

    fn read_local(&mut self, lr: LocalRef) -> Result<Slot, EmitFault> {
        let bc = self.place(lr)?;
        Ok(self.read_binding(bc))
    }

    fn write_local(&mut self, lr: LocalRef, val: Slot) -> Result<(), EmitFault> {
        let bc = self.place(lr)?;
        self.write_binding(bc, val);
        Ok(())
    }

    fn compound(&mut self, bin: BinKind, ty: TypeId, a: Slot, b: Slot) -> Result<Slot, EmitFault> {
        let dst = self.alloc_owned(ty);
        let bop = match bin {
            BinKind::Add => BinOp::Add,
            BinKind::Sub => BinOp::Sub,
            BinKind::Mul => BinOp::Mul,
            BinKind::Div => BinOp::Div,
            BinKind::Mod => BinOp::Mod,
            BinKind::BitAnd => BinOp::And,
            BinKind::BitOr => BinOp::Or,
            BinKind::BitXor => BinOp::Xor,
            BinKind::Shl => BinOp::Shl,
            BinKind::Shr => BinOp::Shr,
            _ => return Err(EmitFault::new("bad compound assign op")),
        };
        self.emit(Stmt::Binary {
            dst,
            op: bop,
            a,
            b,
            ty,
        });
        Ok(dst)
    }

    fn store_field_slot(&mut self, obj: Slot, index: u32, field_ty: TypeId, val: Slot) {
        let dummy = self.alloc_i32();
        self.rt(
            Some((dummy, RetKind::Raw)),
            "rut_runtime_value_field_set",
            vec![
                RArg::Raw(obj),
                RArg::I32(index as i32),
                RArg::Bits(val, field_ty),
                RArg::Desc(field_ty),
            ],
        );
        if self.ctx.is_ref(field_ty) {
            self.emit(Stmt::Clear { dst: val });
        }
    }

    fn assign(
        &mut self,
        op: Option<BinKind>,
        target: &AssignTarget,
        value: Option<IrNode>,
        acc_parts: Option<&[FStrPart]>,
    ) -> Result<(), EmitFault> {
        match target {
            AssignTarget::Local {
                local,
                ty,
                accumulate_fstr,
            } => {
                let ty_id = self.ty(ty)?;
                if *accumulate_fstr {
                    let cur = self.read_local(*local)?;
                    let mut parts = vec![cur];
                    if let Some(ps) = acc_parts {
                        for p in ps {
                            match p {
                                FStrPart::Lit(s) => parts.push(self.const_str(s)),
                                FStrPart::Interpolation(e) => {
                                    let v = self.expr(*e)?;
                                    let vt = self.slots[v as usize].ty;
                                    if vt == TypeId::from_bits(12) {
                                        parts.push(v);
                                    } else {
                                        let dst = self.alloc_owned(TypeId::from_bits(12));
                                        self.emit(Stmt::Str {
                                            dst,
                                            op: StrOp::FromVal,
                                            recv: None,
                                            args: vec![v],
                                            arg_ty: Some(vt),
                                        });
                                        parts.push(dst);
                                    }
                                }
                            }
                        }
                    }
                    let dst = self.alloc_owned(TypeId::from_bits(12));
                    self.emit(Stmt::Str {
                        dst,
                        op: StrOp::ConcatAccum,
                        recv: None,
                        args: parts,
                        arg_ty: None,
                    });
                    self.write_local(*local, dst)?;
                    return Ok(());
                }
                match op {
                    None => {
                        let v = self
                            .expr(value.ok_or_else(|| EmitFault::new("assign without value"))?)?;
                        self.write_local(*local, v)?;
                    }
                    Some(bin) => {
                        let cur = self.read_local(*local)?;
                        let v = self.expr(
                            value.ok_or_else(|| EmitFault::new("compound assign without value"))?,
                        )?;
                        let res = self.compound(bin, ty_id, cur, v)?;
                        self.write_local(*local, res)?;
                    }
                }
                Ok(())
            }
            AssignTarget::Chain { head, hops, last } => {
                let bc = self.place(*head)?;
                let mut cur = self.read_binding(bc);
                for hop in hops {
                    let fty = self.ty(&hop.ty)?;
                    let dst = self.alloc_owned(fty);
                    self.rt(
                        Some((dst, RetKind::BorrowedBits(fty))),
                        "rut_runtime_value_field_get",
                        vec![RArg::Raw(cur), RArg::I32(hop.index as i32)],
                    );
                    cur = dst;
                }
                let fty = self.ty(&last.ty)?;
                self.assign_field(cur, last.index, fty, op, value)
            }
            AssignTarget::Field { recv, index, ty } => {
                let r = self.expr(*recv)?;
                let fty = self.ty(ty)?;
                self.assign_field(r, *index, fty, op, value)
            }
            AssignTarget::IndexMap {
                recv,
                idx,
                key,
                val: _,
            } => {
                let map = self.expr(*recv)?;
                let mt = self.slots[map as usize].ty;
                let (key_ty, val_ty) = self
                    .ctx
                    .map_kv(mt)
                    .ok_or_else(|| EmitFault::new("map assignment on non-map"))?;
                let k = self.expr(*idx)?;
                let _ = key;
                match op {
                    None => {
                        let v = match value {
                            Some(n) => Some(self.expr(n)?),
                            None => None,
                        };
                        self.emit(Stmt::MapPut {
                            dst: None,
                            map,
                            key: k,
                            val: if val_ty == TY_NIL { None } else { v },
                            key_ty,
                            val_ty,
                        });
                    }
                    Some(bin) => {
                        let opt_ty_key = TypeKey::Opt(Box::new(self.type_key_of(val_ty)?));
                        let opt_ty = self
                            .ctx
                            .resolve_key(&opt_ty_key)
                            .ok_or_else(|| EmitFault::new("missing opt row for map val"))?;
                        let got = self.alloc_owned(opt_ty);
                        self.emit(Stmt::MapGet {
                            dst: got,
                            map,
                            key: k,
                            val_ty,
                            opt_ty,
                        });
                        let cur = self.alloc_owned(val_ty);
                        self.emit(Stmt::DerefOpt {
                            dst: cur,
                            opt_ty,
                            src: got,
                        });
                        let v = self.expr(
                            value.ok_or_else(|| EmitFault::new("map compound without value"))?,
                        )?;
                        let res = self.compound(bin, val_ty, cur, v)?;
                        self.emit(Stmt::MapPut {
                            dst: None,
                            map,
                            key: k,
                            val: Some(res),
                            key_ty,
                            val_ty,
                        });
                    }
                }
                Ok(())
            }
            AssignTarget::IndexSeq {
                recv,
                idx,
                elem,
                source,
            } => {
                let r = self.expr(*recv)?;
                let _rt = self.slots[r as usize].ty;
                let i = self.expr(*idx)?;
                let elem_ty = self.ty(elem)?;
                let kind = match source {
                    SliceKindIr::Array => IndexKind::Array,
                    SliceKindIr::Str => IndexKind::Str,
                    SliceKindIr::Bytes => IndexKind::Bytes,
                };
                let _ = kind;
                if !matches!(source, SliceKindIr::Array) {
                    return Err(EmitFault::new(
                        "index assignment to immutable string/bytes is not supported",
                    ));
                }
                match op {
                    None => {
                        let v = self.expr(
                            value.ok_or_else(|| EmitFault::new("index assign without value"))?,
                        )?;
                        self.emit(Stmt::ArraySet {
                            arr: r,
                            idx: i,
                            val: v,
                            elem_ty,
                        });
                    }
                    Some(bin) => {
                        let cur = self.alloc_owned(elem_ty);
                        self.emit(Stmt::ArrayGet {
                            dst: cur,
                            arr: r,
                            idx: i,
                            elem_ty,
                        });
                        let v = self.expr(
                            value.ok_or_else(|| EmitFault::new("index compound without value"))?,
                        )?;
                        let res = self.compound(bin, elem_ty, cur, v)?;
                        self.emit(Stmt::ArraySet {
                            arr: r,
                            idx: i,
                            val: res,
                            elem_ty,
                        });
                    }
                }
                Ok(())
            }
            AssignTarget::Defer => Err(EmitFault::new("deferred assign target")),
        }
    }

    fn type_key_of(&self, ty: TypeId) -> Result<TypeKey, EmitFault> {
        if (ty.as_bits() as usize) < self.ctx.linked.types.rows.len() {
            // reverse map via linked.type_ids
            for (k, &id) in &self.ctx.linked.type_ids {
                if id == ty {
                    return Ok(k.clone());
                }
            }
            return Ok(TypeKey::Fixed(ty));
        }
        Err(EmitFault::new(format!(
            "no key for synthetic type {}",
            self.ctx.type_name(ty)
        )))
    }

    fn assign_field(
        &mut self,
        obj: Slot,
        index: u32,
        field_ty: TypeId,
        op: Option<BinKind>,
        value: Option<IrNode>,
    ) -> Result<(), EmitFault> {
        let v = self.expr(value.ok_or_else(|| EmitFault::new("field assign without value"))?)?;
        match op {
            None => self.store_field_slot(obj, index, field_ty, v),
            Some(bin) => {
                let cur = self.alloc_owned(field_ty);
                self.rt(
                    Some((cur, RetKind::BorrowedBits(field_ty))),
                    "rut_runtime_value_field_get",
                    vec![RArg::Raw(obj), RArg::I32(index as i32)],
                );
                let res = self.compound(bin, field_ty, cur, v)?;
                self.store_field_slot(obj, index, field_ty, res);
            }
        }
        Ok(())
    }

    fn lambda(&mut self, node: IrNode, child: &ChildIr) -> Result<Slot, EmitFault> {
        let child_key = BodyKey::Node {
            node: child.node.clone(),
            type_args: self.current_type_args(),
        };
        let cap_refs = captures::captures(&child.ir);
        let mut cap_tys = Vec::with_capacity(cap_refs.len());
        let mut cap_slots = Vec::with_capacity(cap_refs.len());
        for cap in &cap_refs {
            let parent_ref = LocalRef {
                up: cap
                    .up
                    .checked_sub(1)
                    .ok_or_else(|| EmitFault::new("capture LocalRef with up==0 in lambda child"))?,
                binding: cap.binding,
            };
            let bc = self.place(parent_ref)?;
            if !bc.cell {
                return Err(EmitFault::new(format!(
                    "lambda capture binding {} in {} is not a capture cell",
                    cap.binding.0,
                    self.key.key_desc()
                )));
            }
            let cty = self.slots[bc.slot as usize].ty;
            cap_tys.push(cty);
            let slot = if self.ctx.is_ref(bc.inner_ty) {
                bc.slot
            } else {
                self.copy_capture_cell(bc)?
            };
            cap_slots.push(slot);
        }
        lower_body_impl(
            self.ctx,
            self.builder,
            child_key.clone(),
            &child.ir,
            Role::Lambda,
            &cap_tys,
        )?;
        let closure_ty = self.ctx.closure_type(&child_key, &cap_tys).0;
        let table_index = self
            .builder
            .table_slot(TableTarget::Lambda(child_key.clone()))?;
        let node_ty = self.node_ty(node)?;
        let dst = self.alloc_owned(node_ty);
        self.emit(Stmt::MakeClosure {
            dst,
            table_index,
            captures: cap_slots,
            capture_tys: cap_tys,
            closure_ty,
        });
        Ok(dst)
    }

    fn async_start(&mut self, node: IrNode, child: &ChildIr) -> Result<Slot, EmitFault> {
        let child_key = BodyKey::Node {
            node: child.node.clone(),
            type_args: self.current_type_args(),
        };
        let cap_refs = captures::captures(&child.ir);
        let mut cap_tys = Vec::with_capacity(cap_refs.len());
        let mut cap_slots = Vec::with_capacity(cap_refs.len());
        for cap in &cap_refs {
            let parent_ref = LocalRef {
                up: cap
                    .up
                    .checked_sub(1)
                    .ok_or_else(|| EmitFault::new("capture LocalRef with up==0 in async child"))?,
                binding: cap.binding,
            };
            let bc = self.place(parent_ref)?;
            if !bc.cell {
                return Err(EmitFault::new(format!(
                    "async capture binding {} in {} is not a capture cell",
                    cap.binding.0,
                    self.key.key_desc()
                )));
            }
            let cty = self.slots[bc.slot as usize].ty;
            cap_tys.push(cty);
            let slot = if self.ctx.is_ref(bc.inner_ty) {
                bc.slot
            } else {
                self.copy_capture_cell(bc)?
            };
            cap_slots.push(slot);
        }
        lower_body_impl(
            self.ctx,
            self.builder,
            child_key.clone(),
            &child.ir,
            Role::Async,
            &cap_tys,
        )?;
        let info = match self.builder.lowered.get(&child_key) {
            Some(LoweredInfo::Async(info)) => info.clone(),
            _ => return Err(EmitFault::new("async child lowering produced no info")),
        };
        let fut_ty = self.node_ty(node)?;
        let dst = self.alloc_owned(fut_ty);
        self.emit(Stmt::AsyncStart {
            dst,
            state_desc: info.state_desc,
            poll_id: info.poll_id,
            release_table: info.release_table,
            capture_fields: info.capture_fields,
            captures: cap_slots,
        });
        Ok(dst)
    }

    fn fstr(&mut self, parts: &[FStrPart]) -> Result<Slot, EmitFault> {
        let mut slots = Vec::new();
        for p in parts {
            match p {
                FStrPart::Lit(s) => slots.push(self.const_str(s)),
                FStrPart::Interpolation(e) => {
                    let v = self.expr(*e)?;
                    let vt = self.slots[v as usize].ty;
                    if vt == TypeId::from_bits(12) {
                        slots.push(v);
                    } else {
                        let dst = self.alloc_owned(TypeId::from_bits(12));
                        self.emit(Stmt::Str {
                            dst,
                            op: StrOp::FromVal,
                            recv: None,
                            args: vec![v],
                            arg_ty: Some(vt),
                        });
                        slots.push(dst);
                    }
                }
            }
        }
        if slots.len() == 1 {
            return Ok(slots[0]);
        }
        let dst = self.alloc_owned(TypeId::from_bits(12));
        self.emit(Stmt::Str {
            dst,
            op: StrOp::Concat,
            recv: None,
            args: slots,
            arg_ty: None,
        });
        Ok(dst)
    }

    fn record(
        &mut self,
        _node: IrNode,
        sty: &TypeKey,
        fields: &[crate::typed::RecordFieldIr],
        entries: &[crate::typed::MapEntryIr],
        is_map: bool,
    ) -> Result<Slot, EmitFault> {
        let ty = self.ty(sty)?;
        if is_map {
            let (key_ty, val_ty) = self
                .ctx
                .map_kv(ty)
                .ok_or_else(|| EmitFault::new("map literal not map type"))?;
            let dst = self.alloc_owned(ty);
            self.emit(Stmt::MapNew { dst, ty, cap: None });
            for e in entries {
                let k = self.expr(e.key)?;
                let v = self.expr(e.val)?;
                self.emit(Stmt::MapPut {
                    dst: None,
                    map: dst,
                    key: k,
                    val: if val_ty == TY_NIL { None } else { Some(v) },
                    key_ty,
                    val_ty,
                });
            }
            return Ok(dst);
        }
        let mut vals: Vec<Option<Slot>> = vec![None; fields.len()];
        let mut explicit: Vec<(usize, IrNode)> = Vec::new();
        for (i, f) in fields.iter().enumerate() {
            if let Some(v) = f.value {
                explicit.push((i, v));
            }
        }
        explicit.sort_by_key(|(_, n)| n.0);
        for (i, v) in explicit {
            vals[i] = Some(self.expr(v)?);
        }
        for (i, f) in fields.iter().enumerate() {
            if vals[i].is_some() {
                continue;
            }
            let init = f
                .init
                .as_deref()
                .ok_or_else(|| EmitFault::new("record field without value or initializer"))?;
            let key = BodyKey::Node {
                node: init.field.clone(),
                type_args: init.type_args.clone(),
            };
            let fty = self.ty(&f.ty)?;
            let dst = self.alloc_owned(fty);
            self.emit(Stmt::Call {
                dst: Some(dst),
                body: key,
                args: Vec::new(),
                ret_ty: fty,
            });
            vals[i] = Some(dst);
        }
        let fields_vals: Vec<Slot> = vals
            .into_iter()
            .map(|v| v.ok_or_else(|| EmitFault::new("record field missing")))
            .collect::<Result<_, _>>()?;
        let dst = self.alloc_owned(ty);
        self.emit(Stmt::MakeRecord {
            dst,
            ty,
            fields: fields_vals,
        });
        Ok(dst)
    }

    fn array_repeat(
        &mut self,
        node: IrNode,
        value: IrNode,
        count: IrNode,
        elem: &TypeKey,
        zero_fill: bool,
    ) -> Result<Slot, EmitFault> {
        let ty = self.node_ty(node)?;
        let elem_ty = self.ty(elem)?;
        let val = if zero_fill {
            self.zero_slot(elem_ty)
        } else {
            self.expr(value)?
        };
        let count_slot = self.expr(count)?;
        let checked_count = self.alloc_owned(TY_I32);
        self.rt(
            Some((checked_count, RetKind::Raw)),
            "rut_runtime_check_length",
            vec![RArg::I32(1), RArg::Raw(count_slot)],
        );
        let dst = self.alloc_owned(ty);
        self.emit(Stmt::ArrayNew {
            dst,
            ty,
            cap: Some(checked_count),
        });
        let idx = self.const_i32(TY_I32, 0);
        let cond = self.alloc_bool();
        let one = self.const_i32(TY_I32, 1);
        let cond_instrs = vec![Stmt::Binary {
            dst: cond,
            op: BinOp::Lt,
            a: idx,
            b: checked_count,
            ty: TY_I32,
        }];
        self.push();
        self.emit(Stmt::FuelTick { cost: 1 });
        self.emit(Stmt::ArrayPush {
            arr: dst,
            val,
            elem_ty,
        });
        let body = self.pop();
        self.push();
        self.emit(Stmt::Binary {
            dst: idx,
            op: BinOp::Add,
            a: idx,
            b: one,
            ty: TY_I32,
        });
        let update = self.pop();
        self.emit(Stmt::Loop {
            cond: cond_instrs,
            cond_slot: cond,
            body,
            update,
        });
        // release the repeated value? val slot is owned; cleanup handles it.
        Ok(dst)
    }

    fn pattern_cond(
        &mut self,
        plan: &PatternPlan,
        scrut: Slot,
        scrut_ty: TypeId,
    ) -> Result<Slot, EmitFault> {
        match plan {
            PatternPlan::Always => Ok(self.const_bool(true)),
            PatternPlan::Lit { lit, ty, .. } => {
                let t = self.ty(ty)?;
                let l = self.lit(lit, t)?;
                let dst = self.alloc_bool();
                self.emit(Stmt::Eq {
                    dst,
                    mode: EqMode::Eq,
                    a: scrut,
                    b: l,
                    ty: scrut_ty,
                });
                Ok(dst)
            }
            PatternPlan::Enum { enum_ty: _, member } => {
                let m = self.alloc_owned(TY_U32);
                self.rt(
                    Some((m, RetKind::Raw)),
                    "rut_runtime_value_enum_member",
                    vec![RArg::Raw(scrut)],
                );
                let want = self.const_i32(TY_U32, *member as i32);
                let dst = self.alloc_bool();
                self.emit(Stmt::Eq {
                    dst,
                    mode: EqMode::Eq,
                    a: m,
                    b: want,
                    ty: TY_U32,
                });
                Ok(dst)
            }
        }
    }

    fn when(
        &mut self,
        _node: IrNode,
        scrut: IrNode,
        result_ty: Option<&TypeKey>,
        arms: &[crate::typed::WhenArmIr],
        as_stmt: bool,
    ) -> Result<Slot, EmitFault> {
        let s = self.eval_protected(|l| l.expr(scrut))?;
        let st = self.slots[s as usize].ty;
        let rty = match result_ty {
            Some(k) => self.ty(k)?,
            None => TY_NIL,
        };
        let result_slot = if !as_stmt && rty != TY_NIL {
            Some(self.alloc_owned(rty))
        } else {
            None
        };
        self.when_arms(arms, 0, s, st, result_slot)?;
        match result_slot {
            Some(r) => Ok(r),
            None => Ok(self.zero_slot(TY_NIL)),
        }
    }

    fn when_arms(
        &mut self,
        arms: &[crate::typed::WhenArmIr],
        idx: usize,
        scrut: Slot,
        scrut_ty: TypeId,
        result_slot: Option<Slot>,
    ) -> Result<(), EmitFault> {
        if idx >= arms.len() {
            return Ok(());
        }
        let arm = &arms[idx];
        let cond = if arm.pats.is_empty() {
            self.const_bool(true)
        } else if arm.pats.len() == 1 {
            self.pattern_cond(&arm.pats[0], scrut, scrut_ty)?
        } else {
            let cond = self.alloc_bool();
            self.emit(Stmt::ConstI32 { dst: cond, val: 0 });
            for p in &arm.pats {
                let t = self.pattern_cond(p, scrut, scrut_ty)?;
                self.push();
                self.emit(Stmt::ConstI32 { dst: cond, val: 1 });
                let then_b = self.pop();
                self.emit(Stmt::If {
                    cond: t,
                    then_body: then_b,
                    else_body: Vec::new(),
                });
            }
            cond
        };
        self.push();
        if let Some(r) = result_slot {
            if let Some(body_slot) = self.branch_expr(arm.body)? {
                self.emit(Stmt::Move {
                    dst: r,
                    src: body_slot,
                });
            }
        } else {
            self.branch_stmt(arm.body)?;
        }
        let then_b = self.pop();
        // avoid unreachable empty else generating weird if; still valid
        self.push();
        self.when_arms(arms, idx + 1, scrut, scrut_ty, result_slot)?;
        let else_b = self.pop();
        if then_b.is_empty() {
            // keep
        }
        self.emit(Stmt::If {
            cond,
            then_body: then_b,
            else_body: else_b,
        });
        Ok(())
    }

    fn if_expr(
        &mut self,
        node: IrNode,
        cond: IrNode,
        rest: &[IrNode],
        has_else: bool,
    ) -> Result<Slot, EmitFault> {
        let c = self.eval_protected(|l| l.expr(cond))?;
        let ty = self.node_ty(node)?;
        let dst = self.alloc_owned(ty);
        let then_b = {
            self.push();
            if let Some(then) = rest.first() {
                if let Some(s) = self.branch_expr(*then)? {
                    self.emit(Stmt::Move { dst, src: s });
                } else {
                    self.emit(Stmt::Zero { dst });
                }
            } else {
                self.emit(Stmt::Zero { dst });
            }
            self.pop()
        };
        let mut else_b = Vec::new();
        if has_else {
            self.push();
            if let Some(els) = rest.get(1) {
                if let Some(s) = self.branch_expr(*els)? {
                    self.emit(Stmt::Move { dst, src: s });
                } else {
                    self.emit(Stmt::Zero { dst });
                }
            } else {
                self.emit(Stmt::Zero { dst });
            }
            else_b = self.pop();
        }
        if !has_else {
            // wasm else missing leaves dst updated in then only; initialize 0 before if
            self.emit(Stmt::Zero { dst });
        }
        self.emit(Stmt::If {
            cond: c,
            then_body: then_b,
            else_body: else_b,
        });
        Ok(dst)
    }

    fn branch_expr(&mut self, node: IrNode) -> Result<Option<Slot>, EmitFault> {
        match &self.ir.node(node).kind.clone() {
            Kind::Block { .. } => self.nested_at(node, |l| l.lower_block_value(node)),
            Kind::IfStmt { .. } => self.nested_at(node, |l| l.if_stmt_value(node)),
            _ => Ok(Some(self.expr(node)?)),
        }
    }

    fn if_stmt_value(&mut self, node: IrNode) -> Result<Option<Slot>, EmitFault> {
        let Kind::IfStmt {
            cond,
            rest,
            has_else,
            value_mode,
        } = self.ir.node(node).kind.clone()
        else {
            return Err(EmitFault::new("expected if statement"));
        };
        let c = self.eval_protected(|l| l.expr(cond))?;
        let ty = self.node_ty(node)?;
        let dst = if value_mode && ty != TY_NIL {
            Some(self.alloc_owned(ty))
        } else {
            None
        };
        self.push();
        if let Some(then) = rest.first() {
            match self.branch_expr(*then)? {
                Some(s) => {
                    if let Some(d) = dst {
                        self.emit(Stmt::Move { dst: d, src: s });
                    }
                }
                None => {
                    if let Some(d) = dst {
                        self.emit(Stmt::Zero { dst: d });
                    }
                }
            }
        } else if let Some(d) = dst {
            self.emit(Stmt::Zero { dst: d });
        }
        let then_b = self.pop();
        let mut else_b = Vec::new();
        if has_else {
            self.push();
            if let Some(els) = rest.get(1) {
                match self.branch_expr(*els)? {
                    Some(s) => {
                        if let Some(d) = dst {
                            self.emit(Stmt::Move { dst: d, src: s });
                        }
                    }
                    None => {
                        if let Some(d) = dst {
                            self.emit(Stmt::Zero { dst: d });
                        }
                    }
                }
            } else if let Some(d) = dst {
                self.emit(Stmt::Zero { dst: d });
            }
            else_b = self.pop();
        }
        self.emit(Stmt::If {
            cond: c,
            then_body: then_b,
            else_body: else_b,
        });
        Ok(dst)
    }

    fn lower_block_stmt(&mut self, node: IrNode) -> Result<(), EmitFault> {
        let Kind::Block {
            stmts,
            tail,
            tail_if,
            ..
        } = self.ir.node(node).kind.clone()
        else {
            return Err(EmitFault::new("expected block"));
        };
        for s in stmts {
            self.stmt(s)?;
        }
        if let Some(t) = tail {
            let mark = self.open_region();
            let result = self.expr(t);
            match result {
                Ok(_) => self.close_region(mark, &[]),
                Err(e) => {
                    self.pop_region(mark);
                    return Err(e);
                }
            }
        }
        if let Some(t) = tail_if {
            let mark = self.open_region();
            let result = self.child_tail_if(t);
            match result {
                Ok(_) => self.close_region(mark, &[]),
                Err(e) => {
                    self.pop_region(mark);
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    fn lower_block_value(&mut self, node: IrNode) -> Result<Option<Slot>, EmitFault> {
        let Kind::Block {
            stmts,
            tail,
            tail_if,
            ..
        } = self.ir.node(node).kind.clone()
        else {
            return Ok(Some(self.expr(node)?));
        };
        for s in stmts {
            self.stmt(s)?;
        }
        if let Some(t) = tail {
            let mark = self.open_region();
            let result = self.expr(t);
            match result {
                Ok(slot) => {
                    self.close_region(mark, &[slot]);
                    return Ok(Some(slot));
                }
                Err(e) => {
                    self.pop_region(mark);
                    return Err(e);
                }
            }
        }
        if let Some(t) = tail_if {
            let mark = self.open_region();
            let result = self.child_tail_if(t);
            match result {
                Ok(slot) => {
                    match slot {
                        Some(s) => self.close_region(mark, &[s]),
                        None => self.close_region(mark, &[]),
                    }
                    return Ok(slot);
                }
                Err(e) => {
                    self.pop_region(mark);
                    return Err(e);
                }
            }
        }
        Ok(None)
    }

    fn stmt(&mut self, node: IrNode) -> Result<(), EmitFault> {
        let counted = stmt_counts_depth(&self.ir.node(node).kind);
        if counted {
            self.enter_depth_at(node)?;
        }
        self.site_stack.push(node);
        let mark = self.open_region();
        let result = self.stmt_inner(node);
        if counted {
            self.leave_depth();
        }
        let out = match result {
            Ok(()) => {
                self.close_region(mark, &[]);
                Ok(())
            }
            Err(e) => {
                self.pop_region(mark);
                Err(e)
            }
        };
        self.site_stack.pop();
        out.map_err(|e| self.locate(node, e))
    }

    fn stmt_inner(&mut self, node: IrNode) -> Result<(), EmitFault> {
        let kind = self.ir.node(node).kind.clone();
        match kind {
            Kind::Block { .. } => self.lower_block_stmt(node),
            Kind::Let {
                init,
                ty,
                bindings,
                destructure,
            } => self.let_stmt(init, &ty, &bindings, destructure),
            Kind::IfStmt {
                cond,
                rest,
                has_else,
                value_mode,
            } => {
                if value_mode {
                    let _ = self.if_stmt_value(node)?;
                } else {
                    let c = self.eval_protected(|l| l.expr(cond))?;
                    self.push();
                    if let Some(t) = rest.first() {
                        self.branch_stmt(*t)?;
                    }
                    let then_b = self.pop();
                    let mut else_b = Vec::new();
                    if has_else {
                        self.push();
                        if let Some(e) = rest.get(1) {
                            self.branch_stmt(*e)?;
                        }
                        else_b = self.pop();
                    }
                    self.emit(Stmt::If {
                        cond: c,
                        then_body: then_b,
                        else_body: else_b,
                    });
                }
                Ok(())
            }
            Kind::While { cond, body, .. } => {
                let floor = self.slots.len();
                self.loop_floors.push(floor);
                self.push();
                let mark = self.open_region();
                let c = match self.expr(cond) {
                    Ok(c) => {
                        self.close_region(mark, &[c]);
                        c
                    }
                    Err(e) => {
                        self.pop_region(mark);
                        self.loop_floors.pop();
                        return Err(e);
                    }
                };
                let cond_b = self.pop();
                self.push();
                let body_mark = self.open_region();
                let body_res = self.block_stmt_guarded(body);
                match body_res {
                    Ok(()) => {
                        self.close_region(body_mark, &[]);
                    }
                    Err(e) => {
                        self.pop_region(body_mark);
                        self.loop_floors.pop();
                        return Err(e);
                    }
                }
                let body_b = self.pop();
                self.loop_floors.pop();
                self.emit(Stmt::Loop {
                    cond: cond_b,
                    cond_slot: c,
                    body: body_b,
                    update: Vec::new(),
                });
                Ok(())
            }
            Kind::ForOf {
                iter,
                body,
                loop_bindings,
                destructure,
                map,
            } => self.for_of(iter, &body, &loop_bindings, destructure, map),
            Kind::ForC {
                init,
                cond,
                update,
                body,
                binding,
            } => self.for_c(init, &cond, &update, &body, &binding),
            Kind::Return { value } => {
                let v = match value {
                    Some(n) => Some(self.eval_protected(|l| l.expr(n))?),
                    None => None,
                };
                self.emit_return(v);
                Ok(())
            }
            Kind::When {
                scrut,
                result_ty,
                arms,
            } => {
                let _ = self.when(node, scrut, result_ty.as_ref(), &arms, true)?;
                Ok(())
            }
            Kind::Break => {
                if let Some(&floor) = self.loop_floors.last() {
                    self.emit_drops_from(floor, &[]);
                } else {
                    self.emit_active_drops(&[]);
                }
                self.emit(Stmt::Break);
                Ok(())
            }
            Kind::Continue => {
                if let Some(&floor) = self.loop_floors.last() {
                    self.emit_drops_from(floor, &[]);
                } else {
                    self.emit_active_drops(&[]);
                }
                self.emit(Stmt::Continue);
                Ok(())
            }
            Kind::ExprStmt { expr } => {
                let _ = self.expr(expr)?;
                Ok(())
            }
            Kind::RuntimeIntrinsic { intrinsic } => {
                self.runtime_intrinsic(intrinsic);
                Ok(())
            }
            Kind::ErrorStmt => Err(EmitFault::new("error statement lowered")),
            _ => Err(EmitFault::new("expression in statement position")),
        }
    }

    fn branch_stmt(&mut self, node: IrNode) -> Result<(), EmitFault> {
        match &self.ir.node(node).kind {
            Kind::Block { .. } => self.block_stmt_guarded(node),
            Kind::IfStmt { .. } => self.stmt(node),
            _ => {
                let _ = self.expr(node)?;
                Ok(())
            }
        }
    }

    fn block_stmt_guarded(&mut self, node: IrNode) -> Result<(), EmitFault> {
        self.nested_at(node, |l| l.lower_block_stmt(node))
    }

    fn let_stmt(
        &mut self,
        init: IrNode,
        _ty: &TypeKey,
        bindings: &[(crate::keyed::BindingId, TypeKey)],
        destructure: bool,
    ) -> Result<(), EmitFault> {
        let v = self.expr(init)?;
        if !destructure {
            if let Some((b, bty)) = bindings.first() {
                let t = self.ty(bty)?;
                self.bind_value_cell(LocalRef { up: 0, binding: *b }, t, v, true)?;
            }
            Ok(())
        } else {
            let tuple_ty = self.slots[v as usize].ty;
            let fields = self
                .ctx
                .struct_fields(tuple_ty)
                .ok_or_else(|| EmitFault::new("destructure on non-record"))?;
            for (i, (b, bty)) in bindings.iter().enumerate() {
                let fty = fields.get(i).copied().unwrap_or(TY_NIL);
                let field = self.alloc_owned(fty);
                self.rt(
                    Some((field, RetKind::BorrowedBits(fty))),
                    "rut_runtime_value_field_get",
                    vec![RArg::Raw(v), RArg::I32(i as i32)],
                );
                let t = self.ty(bty)?;
                self.bind_value_cell(LocalRef { up: 0, binding: *b }, t, field, true)?;
            }
            Ok(())
        }
    }

    fn for_c(
        &mut self,
        init: IrNode,
        cond: &IrNode,
        update: &IrNode,
        body: &IrNode,
        binding: &(crate::keyed::BindingId, TypeKey),
    ) -> Result<(), EmitFault> {
        let floor = self.slots.len();
        self.loop_floors.push(floor);
        let v = match self.eval_protected(|l| l.expr(init)) {
            Ok(v) => v,
            Err(e) => {
                self.loop_floors.pop();
                return Err(e);
            }
        };
        let bty = self.ty(&binding.1)?;
        self.bind_value_cell(
            LocalRef {
                up: 0,
                binding: binding.0,
            },
            bty,
            v,
            true,
        )?;
        self.push();
        let c = self.eval_protected(|l| l.expr(*cond))?;
        let cond_b = self.pop();
        self.push();
        let body_mark = self.open_region();
        let body_res = self.block_stmt_guarded(*body);
        match body_res {
            Ok(()) => self.close_region(body_mark, &[]),
            Err(e) => {
                self.pop_region(body_mark);
                self.loop_floors.pop();
                return Err(e);
            }
        }
        let body_b = self.pop();
        self.push();
        let update_mark = self.open_region();
        let update_res = self.expr(*update);
        match update_res {
            Ok(_) => self.close_region(update_mark, &[]),
            Err(e) => {
                self.pop_region(update_mark);
                self.loop_floors.pop();
                return Err(e);
            }
        }
        let update_b = self.pop();
        self.loop_floors.pop();
        self.emit(Stmt::Loop {
            cond: cond_b,
            cond_slot: c,
            body: body_b,
            update: update_b,
        });
        Ok(())
    }

    fn predeclare_loop_bindings(
        &mut self,
        loop_bindings: &[(crate::keyed::BindingId, TypeKey)],
    ) -> Result<(), EmitFault> {
        for (b, bty) in loop_bindings {
            let t = self.ty(bty)?;
            let zero = self.zero_slot(t);
            self.bind_value_cell(LocalRef { up: 0, binding: *b }, t, zero, true)?;
        }
        Ok(())
    }

    fn for_of(
        &mut self,
        iter: IrNode,
        body: &IrNode,
        loop_bindings: &[(crate::keyed::BindingId, TypeKey)],
        destructure: bool,
        map: bool,
    ) -> Result<(), EmitFault> {
        if map {
            return self.for_of_map(iter, body, loop_bindings, destructure);
        }
        let it = self.eval_protected(|l| l.expr(iter))?;
        let iter_ty = self.slots[it as usize].ty;
        let (elem_ty, len_slot) = match self.ctx.kind(iter_ty).cloned() {
            Some(TyKind::Array { elem }) => {
                let len = self.alloc_i32();
                self.rt(
                    Some((len, RetKind::Raw)),
                    "rut_runtime_value_array_len",
                    vec![RArg::Raw(it)],
                );
                (elem, len)
            }
            Some(TyKind::Str) => {
                let len = self.alloc_i32();
                let _ = len;
                let len2 = self.alloc_i32();
                self.rt(
                    Some((len2, RetKind::Raw)),
                    "rut_runtime_value_str_len",
                    vec![RArg::Raw(it)],
                );
                (TypeId::from_bits(12), len2)
            }
            Some(TyKind::Bytes) => {
                let len = self.alloc_i32();
                self.rt(
                    Some((len, RetKind::Raw)),
                    "rut_runtime_value_bytes_len",
                    vec![RArg::Raw(it)],
                );
                (TypeId::from_bits(1), len)
            }
            _ => return Err(EmitFault::new("for-of iterable type unsupported")),
        };
        let idx = self.const_i32(TY_I32, 0);
        let one = self.const_i32(TY_I32, 1);
        // predeclare bindings as initialized binding cells
        self.predeclare_loop_bindings(loop_bindings)?;
        let cond = self.alloc_bool();
        let cond_b = vec![Stmt::Binary {
            dst: cond,
            op: BinOp::Lt,
            a: idx,
            b: len_slot,
            ty: TY_I32,
        }];
        self.push();
        let body_mark = self.open_region();
        self.loop_floors.push(body_mark);
        let elem_slot = self.alloc_owned(elem_ty);
        match self.ctx.kind(iter_ty).cloned() {
            Some(TyKind::Array { .. }) => {
                self.emit(Stmt::ArrayGet {
                    dst: elem_slot,
                    arr: it,
                    idx,
                    elem_ty,
                });
            }
            Some(TyKind::Str) => {
                let cp = self.alloc_owned(TY_U32);
                self.rt(
                    Some((cp, RetKind::Raw)),
                    "rut_runtime_value_str_code_at",
                    vec![RArg::Raw(it), RArg::Raw(idx)],
                );
                self.rt(
                    Some((elem_slot, RetKind::OwnedHandle)),
                    "rut_runtime_value_str_from_code",
                    vec![RArg::Raw(cp)],
                );
            }
            Some(TyKind::Bytes) => {
                self.emit(Stmt::BytesIndex {
                    dst: elem_slot,
                    bytes: it,
                    idx,
                    elem_ty,
                });
            }
            _ => unreachable!(),
        }
        if destructure {
            let fields = self
                .ctx
                .struct_fields(elem_ty)
                .ok_or_else(|| EmitFault::new("destructured for binding not tuple"))?;
            for (i, (b, bty)) in loop_bindings.iter().enumerate() {
                let fty = fields.get(i).copied().unwrap_or(TY_NIL);
                let f = self.alloc_owned(fty);
                self.rt(
                    Some((f, RetKind::BorrowedBits(fty))),
                    "rut_runtime_value_field_get",
                    vec![RArg::Raw(elem_slot), RArg::I32(i as i32)],
                );
                let t = self.ty(bty)?;
                let bc = self.place(LocalRef { up: 0, binding: *b })?;
                self.write_binding(bc, f);
                let _ = t;
            }
        } else if let Some((b, _)) = loop_bindings.first() {
            let bc = self.place(LocalRef { up: 0, binding: *b })?;
            self.write_binding(bc, elem_slot);
        }
        let body_res = self.block_stmt_guarded(*body);
        match body_res {
            Ok(()) => self.close_region(body_mark, &[]),
            Err(e) => {
                self.pop_region(body_mark);
                self.loop_floors.pop();
                return Err(e);
            }
        }
        self.loop_floors.pop();
        let body_b = self.pop();
        self.push();
        self.emit(Stmt::Binary {
            dst: idx,
            op: BinOp::Add,
            a: idx,
            b: one,
            ty: TY_I32,
        });
        let update = self.pop();
        self.emit(Stmt::Loop {
            cond: cond_b,
            cond_slot: cond,
            body: body_b,
            update,
        });
        self.emit(Stmt::Zero { dst: elem_slot });
        Ok(())
    }

    fn for_of_map(
        &mut self,
        iter: IrNode,
        body: &IrNode,
        loop_bindings: &[(crate::keyed::BindingId, TypeKey)],
        destructure: bool,
    ) -> Result<(), EmitFault> {
        let it = self.eval_protected(|l| l.expr(iter))?;
        let iter_ty = self.slots[it as usize].ty;
        let (key_ty, val_ty) = self
            .ctx
            .map_kv(iter_ty)
            .ok_or_else(|| EmitFault::new("map for-of on non-map"))?;
        let (pair_ty, arr_ty) = self.ctx.map_entry_tys();
        let arr_slot = self.alloc_owned(arr_ty);
        self.emit(Stmt::MapEntries {
            dst: arr_slot,
            map: it,
            map_ty: iter_ty,
            arr_ty,
        });
        let len_slot = self.alloc_i32();
        self.emit(Stmt::ArrayLen {
            dst: len_slot,
            arr: arr_slot,
            recv_ty: arr_ty,
        });
        let idx = self.const_i32(TY_I32, 0);
        let one = self.const_i32(TY_I32, 1);
        self.predeclare_loop_bindings(loop_bindings)?;
        let cond = self.alloc_bool();
        let cond_b = vec![Stmt::Binary {
            dst: cond,
            op: BinOp::Lt,
            a: idx,
            b: len_slot,
            ty: TY_I32,
        }];
        self.push();
        let body_mark = self.open_region();
        self.loop_floors.push(body_mark);
        let pair_slot = self.alloc_owned(pair_ty);
        self.emit(Stmt::ArrayGet {
            dst: pair_slot,
            arr: arr_slot,
            idx,
            elem_ty: pair_ty,
        });
        let kslot = self.alloc_owned(key_ty);
        self.emit(Stmt::MapEntryField {
            dst: kslot,
            pair: pair_slot,
            field: 0,
            ty: key_ty,
        });
        let vslot = self.alloc_owned(val_ty);
        self.emit(Stmt::MapEntryField {
            dst: vslot,
            pair: pair_slot,
            field: 1,
            ty: val_ty,
        });
        if destructure {
            for (i, (b, bty)) in loop_bindings.iter().enumerate() {
                let t = self.ty(bty)?;
                let src = match i {
                    0 => kslot,
                    1 => vslot,
                    _ => return Err(EmitFault::new("map for-of destructure arity")),
                };
                let bc = self.place(LocalRef { up: 0, binding: *b })?;
                if self.slots[src as usize].ty != t {
                    return Err(EmitFault::new("map destructure binding type mismatch"));
                }
                self.write_binding(bc, src);
            }
        } else if let Some((b, bty)) = loop_bindings.first() {
            let t = self.ty(bty)?;
            let tuple_slot = self.alloc_owned(t);
            self.emit(Stmt::MakeRecord {
                dst: tuple_slot,
                ty: t,
                fields: vec![kslot, vslot],
            });
            let bc = self.place(LocalRef { up: 0, binding: *b })?;
            self.write_binding(bc, tuple_slot);
        }
        let body_res = self.block_stmt_guarded(*body);
        match body_res {
            Ok(()) => self.close_region(body_mark, &[]),
            Err(e) => {
                self.pop_region(body_mark);
                self.loop_floors.pop();
                return Err(e);
            }
        }
        self.loop_floors.pop();
        let body_b = self.pop();
        self.push();
        self.emit(Stmt::Binary {
            dst: idx,
            op: BinOp::Add,
            a: idx,
            b: one,
            ty: TY_I32,
        });
        let update = self.pop();
        self.emit(Stmt::Loop {
            cond: cond_b,
            cond_slot: cond,
            body: body_b,
            update,
        });
        self.emit(Stmt::Zero { dst: pair_slot });
        self.emit(Stmt::Zero { dst: arr_slot });
        Ok(())
    }

    fn mark_site(&mut self, node: IrNode) {
        let (_, _, site) = self.site_of(node);
        if site != 0 {
            self.last_site_meta = site;
            self.emit(Stmt::TraceSite { site });
        }
    }

    fn body_code(&self, key: &BodyKey) -> Result<(&LinkedBodyCode, u32), EmitFault> {
        let id = *self.ctx.body_ids.get(key).ok_or_else(|| {
            EmitFault::new(format!("call target body not linked: {}", key.key_desc()))
        })?;
        let linked = self.ctx.linked;
        let body = linked
            .bodies
            .get(id as usize)
            .ok_or_else(|| EmitFault::new("body id out of range"))?;
        Ok((&body.code, id))
    }

    fn call(&mut self, node: IrNode, call: &CallIr) -> Result<Slot, EmitFault> {
        let node_ty = self.node_ty(node)?;
        let mut recv_slot: Option<Slot> = None;
        let mut recv_ty: Option<TypeId> = None;
        if let Some(recv) = &call.recv {
            match recv {
                RecvIr::Local(lr) => {
                    let bc = self.place(*lr)?;
                    recv_slot = Some(self.read_binding(bc));
                    recv_ty = Some(bc.inner_ty);
                }
                RecvIr::Expr(n) => {
                    let s = self.expr(*n)?;
                    recv_slot = Some(s);
                    recv_ty = Some(self.slots[s as usize].ty);
                }
            }
        }
        for p in &call.pre_args {
            let _ = self.expr(*p)?;
        }
        let mut args: Vec<Slot> = Vec::new();
        let mut arg_tys: Vec<TypeId> = Vec::new();
        if let CallTarget::Host { type_args, .. } = &call.target {
            for ta in type_args {
                let t = self.ty(ta)?;
                let dst = self.alloc_owned(TypeId::from_bits(3));
                self.emit(Stmt::TypeId { dst, ty: t });
                args.push(dst);
                arg_tys.push(TypeId::from_bits(3));
            }
        }
        let mut callee_slot: Option<Slot> = None;
        if let CallTarget::FnValue { callee, .. } = &call.target {
            let s = self.expr(*callee)?;
            callee_slot = Some(s);
        }
        for a in &call.args {
            let s = self.expr(*a)?;
            args.push(s);
            arg_tys.push(self.slots[s as usize].ty);
        }
        self.mark_site(node);
        match &call.target {
            CallTarget::Free { decl, type_args } => {
                let key = BodyKey::Node {
                    node: decl.clone(),
                    type_args: type_args.clone(),
                };
                let code = self.body_code(&key)?.0.clone();
                let _ = &code;
                match &code {
                    LinkedBodyCode::Rut { .. } => {
                        let dst = self.alloc_owned(node_ty);
                        self.emit(Stmt::Call {
                            dst: Some(dst),
                            body: key.clone(),
                            args,
                            ret_ty: node_ty,
                        });
                        Ok(dst)
                    }
                    LinkedBodyCode::Host { .. } => {
                        if let Some(&idx) = self.ctx.host_by_body.get(&key) {
                            let info = self.ctx.host_imports[idx].clone();
                            let dst = if self.ctx.is_ref(node_ty) || node_ty != TY_NIL {
                                Some(self.alloc_owned(node_ty))
                            } else {
                                None
                            };
                            self.emit(Stmt::HostCall {
                                dst,
                                binding_id: info.demand.binding_id,
                                args,
                                inner_ret_ty: info.inner_ret,
                                is_async: info.is_async,
                                ret_ty: node_ty,
                            });
                            Ok(dst.unwrap_or_else(|| self.zero_slot(TY_NIL)))
                        } else {
                            let host_key = match &code {
                                LinkedBodyCode::Host { host_key, .. } => host_key.clone(),
                                _ => unreachable!(),
                            };
                            self.lower_builtin_host_call(&host_key.name, node_ty, args)
                        }
                    }
                }
            }
            CallTarget::Host { decl, .. } => {
                let key = BodyKey::Node {
                    node: decl.clone(),
                    type_args: Vec::new(),
                };
                let code = self.body_code(&key)?.0.clone();
                if let Some(&idx) = self.ctx.host_by_body.get(&key) {
                    let info = self.ctx.host_imports[idx].clone();
                    let dst = self.alloc_owned(node_ty);
                    self.emit(Stmt::HostCall {
                        dst: Some(dst),
                        binding_id: info.demand.binding_id,
                        args,
                        inner_ret_ty: info.inner_ret,
                        is_async: info.is_async,
                        ret_ty: node_ty,
                    });
                    Ok(dst)
                } else if let LinkedBodyCode::Host { host_key, .. } = &code {
                    self.lower_builtin_host_call(&host_key.name, node_ty, args)
                } else {
                    Err(EmitFault::new("Host target is not a host body"))
                }
            }
            CallTarget::Method(mk) => {
                let Some(key) = &mk.body else {
                    return Err(EmitFault::new("method call target has no body"));
                };
                let code = self.body_code(key)?.0.clone();
                let is_host = matches!(code, LinkedBodyCode::Host { .. });
                if is_host {
                    if let Some(&idx) = self.ctx.host_by_body.get(key) {
                        let info = self.ctx.host_imports[idx].clone();
                        let mut all = args;
                        if mk.sig.takes_self {
                            if let Some(r) = recv_slot {
                                all.insert(0, r);
                            }
                        }
                        let dst = self.alloc_owned(node_ty);
                        self.emit(Stmt::HostCall {
                            dst: Some(dst),
                            binding_id: info.demand.binding_id,
                            args: all,
                            inner_ret_ty: info.inner_ret,
                            is_async: info.is_async,
                            ret_ty: node_ty,
                        });
                        return Ok(dst);
                    }
                    let host_name = match &code {
                        LinkedBodyCode::Host { host_key, .. } => host_key.name.to_string(),
                        _ => unreachable!(),
                    };
                    return self
                        .lower_intrinsic_runtime_method(&host_name, node_ty, recv_slot, &args);
                }
                // normal method body — receiver inserted when it takes self
                let mut all = args;
                if mk.sig.takes_self {
                    if let Some(r) = recv_slot {
                        all.insert(0, r);
                    }
                }
                let dst = self.alloc_owned(node_ty);
                self.emit(Stmt::Call {
                    dst: Some(dst),
                    body: key.clone(),
                    args: all,
                    ret_ty: node_ty,
                });
                Ok(dst)
            }
            CallTarget::FnValue { fn_ty, .. } => {
                let fty = self.ty(fn_ty)?;
                let callee = callee_slot
                    .ok_or_else(|| EmitFault::new("fn value without evaluated callee"))?;
                let dst = self.alloc_owned(node_ty);
                self.emit(Stmt::CallClosure {
                    dst: Some(dst),
                    callee,
                    args,
                    fn_ty: fty,
                });
                Ok(dst)
            }
            CallTarget::Builtin(BuiltinOp { symbol }) => {
                let owned_sym = *symbol;
                self.lower_builtin(
                    node_ty,
                    owned_sym,
                    recv_slot,
                    recv_ty,
                    args,
                    arg_tys,
                    &call.facts,
                )
            }
            CallTarget::Interface { iface, method, .. } => {
                let global_iface = *self
                    .ctx
                    .linked
                    .iface_ids
                    .get(iface)
                    .ok_or_else(|| EmitFault::new("interface id missing from link"))?;
                let slot = self
                    .ctx
                    .linked
                    .iface_slots
                    .iter()
                    .position(|&(i, m)| i == global_iface && m == *method as u32)
                    .ok_or_else(|| EmitFault::new("interface slot missing from link"))?
                    as u32;
                let recv = recv_slot.unwrap_or_else(|| self.zero_slot(TY_NIL));
                let dst = self.alloc_owned(node_ty);
                self.emit(Stmt::CallInterface {
                    dst: Some(dst),
                    slot,
                    recv,
                    args,
                    ret_ty: node_ty,
                });
                Ok(dst)
            }
            CallTarget::Open {
                method, receiver, ..
            } => {
                let rt = self.ty(receiver)?;
                // builtin receiver fallback
                if let Some(rs) = recv_slot {
                    match self.ctx.kind(rt).cloned() {
                        Some(TyKind::Prim(_))
                        | Some(TyKind::Str)
                        | Some(TyKind::Bytes)
                        | Some(TyKind::Array { .. })
                        | Some(TyKind::Map { .. }) => {
                            return self.lower_builtin(
                                node_ty,
                                method.id,
                                Some(rs),
                                Some(rt),
                                args,
                                arg_tys,
                                &call.facts,
                            );
                        }
                        Some(TyKind::IfaceObj { iface_id, .. }) => {
                            // find iface key by descriptor id
                            let desc = self
                                .ctx
                                .linked
                                .ifaces
                                .get(iface_id as usize)
                                .cloned()
                                .ok_or_else(|| EmitFault::new("open iface descriptor missing"))?;
                            if let Some((m, _)) = desc
                                .methods
                                .iter()
                                .enumerate()
                                .find(|(_, mm)| mm.name.id == method.id)
                            {
                                let slot = self
                                    .ctx
                                    .linked
                                    .iface_slots
                                    .iter()
                                    .position(|&(i, mi)| i == iface_id && mi == m as u32)
                                    .ok_or_else(|| EmitFault::new("open iface slot missing"))?
                                    as u32;
                                let recv = rs;
                                let dst = self.alloc_owned(node_ty);
                                self.emit(Stmt::CallInterface {
                                    dst: Some(dst),
                                    slot,
                                    recv,
                                    args,
                                    ret_ty: node_ty,
                                });
                                return Ok(dst);
                            }
                        }
                        _ => {}
                    }
                }
                Err(EmitFault::new(format!(
                    "unresolved open method `{}` in wasm lowering",
                    method.text
                )))
            }
            CallTarget::Intrinsic(id) => {
                self.lower_intrinsic(*id, node_ty, recv_slot, &args, &arg_tys, &call.facts)
            }
        }
    }

    fn lower_builtin_host_call(
        &mut self,
        leaf: &str,
        ret_ty: TypeId,
        args: Vec<Slot>,
    ) -> Result<Slot, EmitFault> {
        let export = rut_abi::runtime::IntrinsicTable::get()
            .export(leaf)
            .ok_or_else(|| {
                EmitFault::new(format!("builtin host row `{leaf}` has no runtime export"))
            })?;
        let dst = self.alloc_owned(ret_ty);
        let ret_kind = runtime_ret_kind(self.ctx, ret_ty, export)?;
        let rargs: Vec<RArg> = args.iter().map(|&s| RArg::Raw(s)).collect();
        self.rt(Some((dst, ret_kind)), export, rargs);
        Ok(dst)
    }

    fn lower_intrinsic_runtime_method(
        &mut self,
        host: &str,
        node_ty: TypeId,
        recv_slot: Option<Slot>,
        args: &[Slot],
    ) -> Result<Slot, EmitFault> {
        let entry = IntrinsicTable::get()
            .lookup_runtime_leaf(host)
            .ok_or_else(|| {
                EmitFault::new(format!("unknown intrinsic method `{host}` in lowering"))
            })?;
        let export = entry.export().ok_or_else(|| {
            EmitFault::new(format!("intrinsic method `{host}` has no runtime export"))
        })?;
        let name = entry.name;
        if name == sym::CAPTURE {
            let hidden = self.field0_ty(node_ty)?;
            let hidden_slot = self.alloc_owned(hidden);
            self.rt(
                Some((hidden_slot, RetKind::OwnedHandle)),
                export,
                Vec::new(),
            );
            let dst = self.alloc_owned(node_ty);
            self.emit(Stmt::MakeRecord {
                dst,
                ty: node_ty,
                fields: vec![hidden_slot],
            });
            return Ok(dst);
        }
        if name == sym::LEN
            || name == sym::NAME
            || name == sym::LINE
            || name == sym::COL
            || name == sym::RENDER
        {
            let recv = recv_slot
                .ok_or_else(|| EmitFault::new(format!("`{host}` needs a StackTrace receiver")))?;
            let hidden = self.field0_ty(self.slots[recv as usize].ty)?;
            let hidden_slot = self.alloc_owned(hidden);
            self.rt(
                Some((hidden_slot, RetKind::BorrowedBits(hidden))),
                "rut_runtime_value_field_get",
                vec![RArg::Raw(recv), RArg::I32(0)],
            );
            let dst = self.alloc_owned(node_ty);
            let rk = runtime_ret_kind(self.ctx, node_ty, export)?;
            let mut rargs = vec![RArg::Raw(hidden_slot)];
            for &a in args {
                rargs.push(RArg::Raw(a));
            }
            self.rt(Some((dst, rk)), export, rargs);
            return Ok(dst);
        }
        if name == sym::NEW {
            let recv_ty = node_ty;
            let hidden = self.field0_ty(recv_ty)?;
            let val = args
                .first()
                .copied()
                .ok_or_else(|| EmitFault::new("`Weak::new` needs one argument"))?;
            let val_ty = self.slots[val as usize].ty;
            // The runtime validates the descriptor before the handle;
            // a non-reference argument's handle word is ignored.
            let first = if matches!(WasmTy::of_type(self.ctx, val_ty), WasmTy::I32) {
                RArg::Raw(val)
            } else {
                RArg::I32(0)
            };
            let hidden_slot = self.alloc_owned(hidden);
            self.rt(
                Some((hidden_slot, RetKind::OwnedHandle)),
                export,
                vec![first, RArg::Desc(val_ty)],
            );
            if self.slots[val as usize].owned {
                self.rt(None, "rut_runtime_value_release", vec![RArg::Raw(val)]);
                self.emit(Stmt::Clear { dst: val });
            }
            let dst = self.alloc_owned(recv_ty);
            self.emit(Stmt::MakeRecord {
                dst,
                ty: recv_ty,
                fields: vec![hidden_slot],
            });
            return Ok(dst);
        }
        if name == sym::UPGRADE {
            let recv = recv_slot.ok_or_else(|| EmitFault::new("weak_upgrade needs a receiver"))?;
            let hidden = self.field0_ty(self.slots[recv as usize].ty)?;
            let hidden_slot = self.alloc_owned(hidden);
            self.rt(
                Some((hidden_slot, RetKind::BorrowedBits(hidden))),
                "rut_runtime_value_field_get",
                vec![RArg::Raw(recv), RArg::I32(0)],
            );
            let weak_cell = self.alloc_owned(node_ty);
            // weak_upgrade returns the referent handle or 0
            let referent = self.alloc_i32();
            self.rt(
                Some((referent, RetKind::Raw)),
                export,
                vec![RArg::Raw(hidden_slot)],
            );
            let elem = self
                .ctx
                .opt_elem(node_ty)
                .ok_or_else(|| EmitFault::new("weak_upgrade result not optional"))?;
            let is_some = self.alloc_bool();
            self.emit(Stmt::IsZero {
                dst: is_some,
                src: referent,
                invert: true,
            });
            self.push();
            let opt = self.alloc_owned(node_ty);
            self.rt(
                Some((opt, RetKind::OwnedHandle)),
                "rut_runtime_value_new_opt",
                vec![RArg::Desc(node_ty), RArg::BitsFromI32(referent, elem)],
            );
            self.emit(Stmt::Move {
                dst: weak_cell,
                src: opt,
            });
            let then_b = self.pop();
            self.push();
            self.emit(Stmt::Zero { dst: weak_cell });
            let else_b = self.pop();
            self.emit(Stmt::If {
                cond: is_some,
                then_body: then_b,
                else_body: else_b,
            });
            return Ok(weak_cell);
        }
        Err(EmitFault::new(format!(
            "unknown intrinsic method `{host}` in lowering"
        )))
    }

    fn field0_ty(&self, ty: TypeId) -> Result<TypeId, EmitFault> {
        self.ctx
            .struct_fields(ty)
            .and_then(|f| f.first().copied())
            .ok_or_else(|| {
                EmitFault::new(format!(
                    "intrinsic struct `{}` has no hidden slot",
                    self.ctx.type_name(ty)
                ))
            })
    }

    fn lower_intrinsic(
        &mut self,
        id: crate::keyed::IntrinsicId,
        node_ty: TypeId,
        _recv: Option<Slot>,
        args: &[Slot],
        _arg_tys: &[TypeId],
        _facts: &crate::typed::CallFacts,
    ) -> Result<Slot, EmitFault> {
        let e = IntrinsicTable::get()
            .entry(id)
            .ok_or_else(|| EmitFault::new("unknown intrinsic"))?;
        let name = e.name;
        if name == sym::PANIC {
            let msg = *args.first().ok_or_else(|| EmitFault::new("panic arity"))?;
            let meta = self.current_site_meta();
            self.emit(Stmt::Panic {
                msg,
                trace_meta: meta,
            });
            self.emit(Stmt::CheckFault);
            return Ok(self.zero_slot(TY_NIL));
        }
        let export = e.export().ok_or_else(|| {
            EmitFault::new(format!(
                "intrinsic `{}` has no runtime export",
                self.ctx.type_name(node_ty)
            ))
        })?;
        if name == sym::LAUNCH {
            let fut = *args.first().ok_or_else(|| EmitFault::new("launch arity"))?;
            let dummy = self.alloc_i32();
            self.rt(Some((dummy, RetKind::Raw)), export, vec![RArg::Raw(fut)]);
            return Ok(self.zero_slot(TY_NIL));
        }
        if name == sym::ABORT {
            let fut = *args.first().ok_or_else(|| EmitFault::new("abort arity"))?;
            let dst = self.alloc_owned(node_ty);
            self.rt(
                Some((dst, RetKind::Scalar(node_ty))),
                export,
                vec![RArg::Raw(fut)],
            );
            return Ok(dst);
        }
        if name == sym::SLEEP {
            let ms = *args.first().ok_or_else(|| EmitFault::new("sleep arity"))?;
            let mty = self.slots[ms as usize].ty;
            let dst = self.alloc_owned(node_ty);
            self.rt(
                Some((dst, RetKind::OwnedHandle)),
                export,
                vec![RArg::Bits(ms, mty)],
            );
            return Ok(dst);
        }
        if name == sym::RACE2 {
            let a = *args.first().ok_or_else(|| EmitFault::new("race2 arity"))?;
            let b = *args.get(1).ok_or_else(|| EmitFault::new("race2 arity"))?;
            let dst = self.alloc_owned(node_ty);
            self.rt(
                Some((dst, RetKind::OwnedHandle)),
                export,
                vec![RArg::Raw(a), RArg::Raw(b)],
            );
            return Ok(dst);
        }
        if name == sym::RACE_ALL {
            let a = *args
                .first()
                .ok_or_else(|| EmitFault::new("race_all arity"))?;
            let dst = self.alloc_owned(node_ty);
            self.rt(
                Some((dst, RetKind::OwnedHandle)),
                export,
                vec![RArg::Raw(a)],
            );
            return Ok(dst);
        }
        if name == sym::COMPLETER {
            let dst = self.alloc_owned(node_ty);
            self.rt(Some((dst, RetKind::OwnedHandle)), export, Vec::new());
            return Ok(dst);
        }
        if name == sym::RESOLVE {
            let fut = *args
                .first()
                .ok_or_else(|| EmitFault::new("resolve arity"))?;
            let v = *args.get(1).ok_or_else(|| EmitFault::new("resolve arity"))?;
            let vty = self.slots[v as usize].ty;
            let dst = self.alloc_owned(node_ty);
            self.rt(
                Some((dst, RetKind::Scalar(node_ty))),
                export,
                vec![RArg::Raw(fut), RArg::Bits(v, vty), RArg::Desc(vty)],
            );
            return Ok(dst);
        }
        if name == sym::ENCODE_UTF8 {
            let s = *args
                .first()
                .ok_or_else(|| EmitFault::new("encode_utf8 arity"))?;
            let dst = self.alloc_owned(node_ty);
            self.rt(
                Some((dst, RetKind::OwnedHandle)),
                export,
                vec![RArg::Raw(s)],
            );
            return Ok(dst);
        }
        if name == sym::DECODE_UTF8 {
            let b = *args
                .first()
                .ok_or_else(|| EmitFault::new("decode_utf8 arity"))?;
            let raw = self.alloc_owned(TypeId::from_bits(8)); // i64
            self.rt(Some((raw, RetKind::Raw)), export, vec![RArg::Raw(b)]);
            let dst = self.alloc_owned(node_ty);
            self.lower_decode_tuple(dst, node_ty, raw)?;
            return Ok(dst);
        }
        if name == sym::DECODE_UTF8_LOSSY {
            let b = *args
                .first()
                .ok_or_else(|| EmitFault::new("decode_utf8_lossy arity"))?;
            let dst = self.alloc_owned(node_ty);
            self.rt(
                Some((dst, RetKind::OwnedHandle)),
                export,
                vec![RArg::Raw(b)],
            );
            return Ok(dst);
        }
        Err(EmitFault::new(format!(
            "intrinsic `{}` has no wasm lowering",
            self.ctx.type_name(node_ty)
        )))
    }

    fn current_site_meta(&mut self) -> u32 {
        // recompute the site id of the most recent call site if possible;
        // fallback 0
        self.last_site_meta
    }

    fn lower_decode_tuple(
        &mut self,
        dst: Slot,
        tuple_ty: TypeId,
        raw: Slot,
    ) -> Result<(), EmitFault> {
        let fields = self
            .ctx
            .struct_fields(tuple_ty)
            .ok_or_else(|| EmitFault::new("decode tuple is not a record"))?;
        let ok_ty = fields[0];
        let err_ty = fields[1];
        let ok_elem = self.ctx.opt_elem(ok_ty).unwrap_or(TypeId::from_bits(12));
        let err_elem = self.ctx.opt_elem(err_ty).unwrap_or(TypeId::from_bits(12));
        let low = self.alloc_i32();
        self.emit(Stmt::CastI64Low { dst: low, src: raw });
        let high = self.alloc_i32();
        self.emit(Stmt::CastI64High {
            dst: high,
            src: raw,
        });
        let ok_slot = self.alloc_owned(ok_ty);
        let err_slot = self.alloc_owned(err_ty);
        let is_ok = self.alloc_bool();
        self.emit(Stmt::IsZero {
            dst: is_ok,
            src: low,
            invert: true,
        });
        self.push();
        self.rt(
            Some((ok_slot, RetKind::OwnedHandle)),
            "rut_runtime_value_new_opt",
            vec![RArg::Desc(ok_ty), RArg::BitsFromI32(low, ok_elem)],
        );
        self.emit(Stmt::Zero { dst: err_slot });
        let then_b = self.pop();
        self.push();
        self.emit(Stmt::Zero { dst: ok_slot });
        self.rt(
            Some((err_slot, RetKind::OwnedHandle)),
            "rut_runtime_value_new_opt",
            vec![RArg::Desc(err_ty), RArg::BitsFromI32(high, err_elem)],
        );
        let else_b = self.pop();
        self.emit(Stmt::If {
            cond: is_ok,
            then_body: then_b,
            else_body: else_b,
        });
        self.emit(Stmt::MakeRecord {
            dst,
            ty: tuple_ty,
            fields: vec![ok_slot, err_slot],
        });
        Ok(())
    }

    #[allow(clippy::too_many_arguments)] // the call shape carries recv, args and facts as separate pass inputs
    fn lower_builtin(
        &mut self,
        node_ty: TypeId,
        symbol: IdentId,
        recv: Option<Slot>,
        recv_ty: Option<TypeId>,
        args: Vec<Slot>,
        arg_tys: Vec<TypeId>,
        facts: &crate::typed::CallFacts,
    ) -> Result<Slot, EmitFault> {
        if let Some(r) = recv {
            if let Some(rt) = recv_ty {
                if let Some(p) = self.ctx.prim(rt) {
                    if p.is_int() {
                        if let Some(m) = int_method(rt, symbol) {
                            let b = *args
                                .first()
                                .ok_or_else(|| EmitFault::new("int method arity"))?;
                            let dst = self.alloc_owned(node_ty);
                            let tuple_ty = matches!(
                                m,
                                IntMethod::CheckedAdd
                                    | IntMethod::CheckedSub
                                    | IntMethod::CheckedMul
                            )
                            .then_some(node_ty);
                            self.emit(Stmt::IntMethod {
                                dst,
                                method: m,
                                ty: rt,
                                a: r,
                                b,
                                tuple_ty,
                            });
                            return Ok(dst);
                        }
                    }
                    if p.is_float() {
                        if let Some(name) = float_export_name(p, symbol) {
                            let dst = self.alloc_owned(node_ty);
                            let mut all = vec![r];
                            all.extend_from_slice(&args);
                            self.emit(Stmt::FloatMath {
                                dst,
                                name,
                                args: all,
                                prim_ty: rt,
                            });
                            return Ok(dst);
                        }
                    }
                }
                match self.ctx.kind(rt).cloned() {
                    Some(TyKind::Str) => {
                        return self.lower_str_builtin(symbol, r, &args, node_ty);
                    }
                    Some(TyKind::Bytes) => {
                        let dst = self.alloc_owned(node_ty);
                        if symbol == sym::LEN {
                            self.rt(
                                Some((dst, RetKind::Raw)),
                                "rut_runtime_value_bytes_len",
                                vec![RArg::Raw(r)],
                            );
                            return Ok(dst);
                        }
                        if symbol == sym::SLICE {
                            let from = *args
                                .first()
                                .ok_or_else(|| EmitFault::new("bytes slice arity"))?;
                            let to = *args
                                .get(1)
                                .ok_or_else(|| EmitFault::new("bytes slice arity"))?;
                            self.rt(
                                Some((dst, RetKind::OwnedHandle)),
                                "rut_runtime_value_bytes_slice",
                                vec![RArg::Raw(r), RArg::Raw(from), RArg::Raw(to)],
                            );
                            return Ok(dst);
                        }
                    }
                    Some(TyKind::Array { elem }) => {
                        let dst = self.alloc_owned(node_ty);
                        if symbol == sym::LEN {
                            self.rt(
                                Some((dst, RetKind::Raw)),
                                "rut_runtime_value_array_len",
                                vec![RArg::Raw(r)],
                            );
                            return Ok(dst);
                        }
                        if symbol == sym::PUSH {
                            let v = *args.first().ok_or_else(|| EmitFault::new("push arity"))?;
                            self.emit(Stmt::ArrayPush {
                                arr: r,
                                val: v,
                                elem_ty: elem,
                            });
                            self.emit(Stmt::Zero { dst });
                            return Ok(dst);
                        }
                        if symbol == sym::POP {
                            self.emit(Stmt::ArrayPop {
                                dst,
                                arr: r,
                                elem_ty: elem,
                            });
                            return Ok(dst);
                        }
                        if symbol == sym::SLICE {
                            let from =
                                *args.first().ok_or_else(|| EmitFault::new("slice arity"))?;
                            let to = *args.get(1).ok_or_else(|| EmitFault::new("slice arity"))?;
                            self.emit(Stmt::ArraySlice {
                                dst,
                                arr: r,
                                from,
                                to,
                            });
                            return Ok(dst);
                        }
                    }
                    Some(TyKind::Map {
                        key: key_ty,
                        val: val_ty,
                    }) => {
                        if symbol == sym::LEN {
                            let dst = self.alloc_owned(node_ty);
                            self.rt(
                                Some((dst, RetKind::Raw)),
                                "rut_runtime_value_map_len",
                                vec![RArg::Raw(r)],
                            );
                            return Ok(dst);
                        }
                        let key = *args.first().ok_or_else(|| EmitFault::new("map arity"))?;
                        if symbol == sym::GET {
                            let dst = self.alloc_owned(node_ty);
                            self.emit(Stmt::MapGet {
                                dst,
                                map: r,
                                key,
                                val_ty,
                                opt_ty: node_ty,
                            });
                            return Ok(dst);
                        }
                        if symbol == sym::PUT {
                            let dst = self.alloc_owned(node_ty);
                            let v = *args.get(1).ok_or_else(|| EmitFault::new("map put arity"))?;
                            self.emit(Stmt::MapPut {
                                dst: Some(dst),
                                map: r,
                                key,
                                val: Some(v),
                                key_ty,
                                val_ty,
                            });
                            return Ok(dst);
                        }
                        if symbol == sym::HAS {
                            let dst = self.alloc_bool();
                            self.emit(Stmt::MapHas { dst, map: r, key });
                            return Ok(dst);
                        }
                        if symbol == sym::REMOVE {
                            let dst = self.alloc_bool();
                            self.emit(Stmt::MapRemove { dst, map: r, key });
                            return Ok(dst);
                        }
                    }
                    _ => {}
                }
            }
        }
        if symbol == sym::IS_SAME_TYPE {
            let dst = self.const_bool(facts.folded_bool.unwrap_or(false));
            return Ok(dst);
        }
        if symbol == sym::OPAQUE {
            let v = *args.first().ok_or_else(|| EmitFault::new("opaque arity"))?;
            let inner_ty = *arg_tys
                .first()
                .ok_or_else(|| EmitFault::new("opaque arg type"))?;
            let dst = self.alloc_owned(node_ty);
            self.emit(Stmt::OpaqueBox {
                dst,
                src: v,
                inner_ty,
            });
            return Ok(dst);
        }
        if symbol == sym::UNOPAQUE {
            let h = *args
                .first()
                .ok_or_else(|| EmitFault::new("unopaque arity"))?;
            let want = self.ctx.opt_elem(node_ty).unwrap_or(node_ty);
            let dst = self.alloc_owned(node_ty);
            self.emit(Stmt::OpaqueUnwrap {
                dst,
                src: h,
                want_ty: want,
            });
            return Ok(dst);
        }
        if symbol == sym::STR {
            let v = *args
                .first()
                .ok_or_else(|| EmitFault::new("string() arity"))?;
            let vt = *arg_tys
                .first()
                .ok_or_else(|| EmitFault::new("string() arg type"))?;
            let dst = self.alloc_owned(node_ty);
            self.emit(Stmt::Str {
                dst,
                op: StrOp::FromVal,
                recv: None,
                args: vec![v],
                arg_ty: Some(vt),
            });
            return Ok(dst);
        }
        if symbol == sym::BYTES {
            let dst = self.alloc_owned(node_ty);
            let len = if let Some(&a) = args.first() {
                a
            } else {
                self.const_i32(TY_I32, 0)
            };
            self.emit(Stmt::Bytes {
                dst,
                op: BytesOp::NewZeroed,
                recv: None,
                args: vec![len],
                arr_ty: None,
                tuple_ty: None,
            });
            return Ok(dst);
        }
        if symbol == sym::NEW || symbol == sym::WITH_CAPACITY {
            let cap = if symbol == sym::WITH_CAPACITY {
                let arg = *args
                    .first()
                    .ok_or_else(|| EmitFault::new("with_capacity arity"))?;
                RArg::Raw(arg)
            } else {
                RArg::I32(0)
            };
            let dst = self.alloc_owned(node_ty);
            self.rt(
                Some((dst, RetKind::OwnedHandle)),
                "rut_runtime_value_map_new",
                vec![RArg::Desc(node_ty), cap],
            );
            return Ok(dst);
        }
        if symbol == sym::FROM {
            let arr = *args
                .first()
                .ok_or_else(|| EmitFault::new("bytes::from arity"))?;
            let _arr_ty = *arg_tys
                .first()
                .ok_or_else(|| EmitFault::new("bytes::from arg type"))?;
            let dst = self.alloc_owned(node_ty);
            self.emit(Stmt::Bytes {
                dst,
                op: BytesOp::FromArray,
                recv: Some(arr),
                args: Vec::new(),
                arr_ty: None,
                tuple_ty: None,
            });
            return Ok(dst);
        }
        if symbol == sym::ZEROED {
            let len = *args
                .first()
                .ok_or_else(|| EmitFault::new("bytes::zeroed arity"))?;
            let dst = self.alloc_owned(node_ty);
            self.emit(Stmt::Bytes {
                dst,
                op: BytesOp::NewZeroed,
                recv: None,
                args: vec![len],
                arr_ty: None,
                tuple_ty: None,
            });
            return Ok(dst);
        }
        if symbol == sym::CONCAT {
            let a = *args.first().ok_or_else(|| EmitFault::new("concat arity"))?;
            let b = *args.get(1).ok_or_else(|| EmitFault::new("concat arity"))?;
            let dst = self.alloc_owned(node_ty);
            self.emit(Stmt::Bytes {
                dst,
                op: BytesOp::Concat,
                recv: None,
                args: vec![a, b],
                arr_ty: None,
                tuple_ty: None,
            });
            return Ok(dst);
        }
        if symbol == sym::JOIN {
            let arr = *args
                .first()
                .ok_or_else(|| EmitFault::new("string::join arity"))?;
            let dst = self.alloc_owned(node_ty);
            self.emit(Stmt::Str {
                dst,
                op: StrOp::Join,
                recv: None,
                args: vec![arr],
                arg_ty: None,
            });
            return Ok(dst);
        }
        if symbol == sym::FROM_CODE {
            let cp = *args
                .first()
                .ok_or_else(|| EmitFault::new("string::from_code arity"))?;
            let dst = self.alloc_owned(node_ty);
            self.emit(Stmt::Str {
                dst,
                op: StrOp::FromCode,
                recv: None,
                args: vec![cp],
                arg_ty: None,
            });
            return Ok(dst);
        }
        if symbol == sym::DOWNCAST {
            let h = *args
                .first()
                .ok_or_else(|| EmitFault::new("downcast arity"))?;
            let want_ty = self
                .ctx
                .opt_elem(node_ty)
                .ok_or_else(|| EmitFault::new("downcast result not optional"))?;
            let dst = self.alloc_owned(node_ty);
            self.emit(Stmt::OpaqueDowncast {
                dst,
                src: h,
                want_ty,
            });
            return Ok(dst);
        }
        Err(EmitFault::new(format!(
            "builtin lowering missing for symbol {:?}",
            symbol
        )))
    }

    fn lower_str_builtin(
        &mut self,
        symbol: IdentId,
        recv: Slot,
        args: &[Slot],
        node_ty: TypeId,
    ) -> Result<Slot, EmitFault> {
        let dst = self.alloc_owned(node_ty);
        if symbol == sym::LEN {
            self.emit(Stmt::Str {
                dst,
                op: StrOp::Len,
                recv: Some(recv),
                args: Vec::new(),
                arg_ty: None,
            });
            return Ok(dst);
        }
        if symbol == sym::SLICE {
            let from = *args
                .first()
                .ok_or_else(|| EmitFault::new("string slice arity"))?;
            let to = *args
                .get(1)
                .ok_or_else(|| EmitFault::new("string slice arity"))?;
            self.emit(Stmt::Str {
                dst,
                op: StrOp::Slice,
                recv: Some(recv),
                args: vec![from, to],
                arg_ty: None,
            });
            return Ok(dst);
        }
        if symbol == sym::CODE_AT {
            let idx = *args
                .first()
                .ok_or_else(|| EmitFault::new("code_at arity"))?;
            self.emit(Stmt::Str {
                dst,
                op: StrOp::CodeAt,
                recv: Some(recv),
                args: vec![idx],
                arg_ty: None,
            });
            return Ok(dst);
        }
        if symbol == sym::STARTS_WITH {
            let head = *args
                .first()
                .ok_or_else(|| EmitFault::new("starts_with arity"))?;
            self.emit(Stmt::Str {
                dst,
                op: StrOp::StartsWith,
                recv: Some(recv),
                args: vec![head],
                arg_ty: None,
            });
            return Ok(dst);
        }
        Err(EmitFault::new("unhandled string builtin"))
    }
}

fn runtime_ret_kind(ctx: &Ctx<'_>, ret_ty: TypeId, _export: &str) -> Result<RetKind, EmitFault> {
    if ctx.is_ref(ret_ty) {
        Ok(RetKind::OwnedHandle)
    } else {
        Ok(RetKind::Scalar(ret_ty))
    }
}

fn norm_i32(v: i64, p: PrimTy) -> i32 {
    match p {
        PrimTy::U8 => (v as u8) as i32,
        PrimTy::U16 => (v as u16) as i32,
        PrimTy::U32 => (v as u32) as i32,
        PrimTy::I8 => (v as i8) as i32,
        PrimTy::I16 => (v as i16) as i32,
        _ => v as i32,
    }
}

fn int_method(ty: TypeId, symbol: IdentId) -> Option<IntMethod> {
    use crate::vocab::ops::Intrinsic as I;
    let (_, _, i) = crate::vocab::primitives::prim_methods()
        .into_iter()
        .find(|(t, n, _)| *t == ty && *n == symbol)?;
    Some(match i {
        I::WrappingAdd => IntMethod::WrappingAdd,
        I::WrappingSub => IntMethod::WrappingSub,
        I::WrappingMul => IntMethod::WrappingMul,
        I::WrappingShl => IntMethod::WrappingShl,
        I::SaturatingAdd => IntMethod::SaturatingAdd,
        I::SaturatingSub => IntMethod::SaturatingSub,
        I::SaturatingMul => IntMethod::SaturatingMul,
        I::CheckedAdd => IntMethod::CheckedAdd,
        I::CheckedSub => IntMethod::CheckedSub,
        I::CheckedMul => IntMethod::CheckedMul,
    })
}

fn float_export_name(p: PrimTy, symbol: IdentId) -> Option<&'static str> {
    use crate::vocab::ops::Nat;
    use rut_abi::runtime::values::{FLOAT_F32_NAMES, FLOAT_F64_NAMES};
    let prim_id = if matches!(p, PrimTy::F32) {
        sym::F32
    } else {
        sym::F64
    };
    let nat = crate::vocab::primitives::float_member(prim_id, symbol)?;
    let idx = match nat {
        Nat::F64Sqrt | Nat::F32Sqrt => 0,
        Nat::F64Floor | Nat::F32Floor => 1,
        Nat::F64Ceil | Nat::F32Ceil => 2,
        Nat::F64Round | Nat::F32Round => 3,
        Nat::F64Trunc | Nat::F32Trunc => 4,
        Nat::F64Exp | Nat::F32Exp => 5,
        Nat::F64Ln | Nat::F32Ln => 6,
        Nat::F64Log2 | Nat::F32Log2 => 7,
        Nat::F64Log10 | Nat::F32Log10 => 8,
        Nat::F64Sin | Nat::F32Sin => 9,
        Nat::F64Cos | Nat::F32Cos => 10,
        Nat::F64Tan | Nat::F32Tan => 11,
        Nat::F64Asin | Nat::F32Asin => 12,
        Nat::F64Acos | Nat::F32Acos => 13,
        Nat::F64Atan | Nat::F32Atan => 14,
        Nat::F64Sinh | Nat::F32Sinh => 15,
        Nat::F64Cosh | Nat::F32Cosh => 16,
        Nat::F64Tanh | Nat::F32Tanh => 17,
        Nat::F64Pow | Nat::F32Pow => 18,
        Nat::F64Atan2 | Nat::F32Atan2 => 19,
        Nat::F64Hypot | Nat::F32Hypot => 20,
        Nat::F64Copysign | Nat::F32Copysign => 21,
        Nat::F64Fma | Nat::F32Fma => 22,
        Nat::F64Abs | Nat::F32Abs => 23,
        Nat::F64Min | Nat::F32Min => 24,
        Nat::F64Max | Nat::F32Max => 25,
        Nat::F64Signum | Nat::F32Signum => 26,
    };
    Some(if matches!(p, PrimTy::F32) {
        FLOAT_F32_NAMES[idx]
    } else {
        FLOAT_F64_NAMES[idx]
    })
}
