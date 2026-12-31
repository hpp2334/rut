//! Core wasm module encoder for the compiler's structured backend.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};

use crate::vocab::types::{PrimTy, TyKind, TypeId, TY_BOOL, TY_I32, TY_NIL, TY_U32};
use rut_abi::packet::TrapKind;
use rut_abi::runtime::runtime_export;
use rut_ast::lexer::MAX_DEPTH;
use wasm_encoder::{
    BlockType, CodeSection, ConstExpr, DataSection, Elements, EntityType, ExportKind,
    ExportSection, Function, FunctionSection, GlobalType, ImportSection, Instruction as I, MemArg,
    MemoryType, Module, RefType, TableType, TypeSection, ValType,
};

use crate::keyed::BodyKey;
use crate::link::Linked;
use crate::session::Compilation;
use crate::wasm::ctx::{build_static, Ctx, StaticImage};
use crate::wasm::lower::lower_program;
use crate::wasm::plan::LoweredProgram;
use crate::wasm::plan::*;
use crate::wasm::{EmitFault, Emitted, HostDemandRow, OfferSig};

/// Fixed non-slot locals every FuncEmitter reserves before its colored slot
/// locals and on-demand scratch locals: trap, ret, state_ptr, guard span
/// start/end and guard trace.
const FIXED_LOCALS: u32 = 6;

#[derive(Clone, Debug)]
enum GenKind {
    Plan,
    ClosureWrap {
        direct: usize,
    },
    Offer {
        offer: usize,
        direct: usize,
    },
    PollSelector,
    Disposal {
        body: usize,
        cx_ty: TypeId,
    },
    Interface {
        body: usize,
        params: Vec<TypeId>,
        ret: TypeId,
    },
}

#[derive(Clone, Debug)]
struct GenFunc {
    kind: GenKind,
    type_idx: u32,
}

struct TypeReg {
    sigs: Vec<(Vec<WasmTy>, Option<WasmTy>)>,
}

impl TypeReg {
    fn new() -> TypeReg {
        TypeReg { sigs: Vec::new() }
    }
    fn intern(&mut self, params: &[WasmTy], result: Option<WasmTy>) -> u32 {
        for (i, (p, r)) in self.sigs.iter().enumerate() {
            if p.as_slice() == params && *r == result {
                return i as u32;
            }
        }
        self.sigs.push((params.to_vec(), result));
        (self.sigs.len() - 1) as u32
    }
}

struct Env<'a> {
    ctx: Ctx<'a>,
    prog: LoweredProgram,
    static_img: StaticImage,
    table_funcs: Vec<u32>,
    runtime_names: Vec<String>,
    runtime_func: HashMap<String, u32>,
    host_func: HashMap<u32, u32>,
    host_fields: Vec<(String, u32)>,
    gen_funcs: Vec<GenFunc>,
    import_funcs: u32,
    table_size: u32,
    offers: Vec<OfferSig>,
    host_demands: Vec<HostDemandRow>,
    offer_gen: Vec<usize>,
    selector_gen: usize,
    closure_call_types: HashMap<TypeId, u32>,
}

struct FuncEmitter<'e, 'a> {
    env: &'e Env<'a>,
    insns: Vec<I<'static>>,
    local_types: Vec<WasmTy>,
    nparams: u32,
    slot_local: Vec<u32>,
    slot_wasm: Vec<WasmTy>,
    slot_ty: Vec<TypeId>,
    slot_owned: Vec<bool>,
    /// Unique local indices holding owned slot values, released once each at
    /// function/poll exit even when several owned slots share a colored local.
    owned_locals: Vec<u32>,
    trap_local: u32,
    ret_local: u32,
    ret_wasm: WasmTy,
    scratch_locals: [Vec<u32>; 4],
    scratch_used: [usize; 4],
    ctrl: Vec<Ctrl>,
    has_state_ptr: bool,
    state_ptr_local: u32,
    guard_span_start_local: u32,
    guard_span_end_local: u32,
    guard_trace_local: u32,
    state_offsets: Vec<Option<u32>>,
    async_state: Option<AsyncState>,
    poll_traced: bool,
    /// active statement/control nesting depth
    depth: u32,
}

#[derive(Clone, Copy, Debug)]
enum Ctrl {
    Exit,
    If,
    BreakBlock,
    Loop,
    ContinueBlock,
}

fn body_key_fault(linked: &Linked, key: &BodyKey, fault: EmitFault) -> EmitFault {
    let BodyKey::Node { node, .. } = key;
    let span = linked
        .bodies
        .iter()
        .find(|b| &b.key == key)
        .map(|b| match &b.code {
            crate::link::LinkedBodyCode::Rut { ir, .. } => ir.span(ir.body),
            crate::link::LinkedBodyCode::Host { .. } => crate::session::files::ModuleFileSpan::NONE,
        })
        .unwrap_or(crate::session::files::ModuleFileSpan::NONE);
    fault.or_at(&node.pkg, span)
}

pub(crate) fn emit(compilation: &Compilation, linked: &Linked) -> Result<Emitted, EmitFault> {
    // The emitted typed-body copy: the async transform consumes it, then
    // the fuel/cancel placement pass inserts RuntimeIntrinsic nodes before
    // wasm codegen. The linked tables themselves stay read-only.
    let mut bodies = linked.clone();
    for body in &mut bodies.bodies {
        let crate::link::LinkedBodyCode::Rut { ir, .. } = &mut body.code else {
            continue;
        };
        let async_body = matches!(
            &body.key,
            BodyKey::Node { node, .. }
                if matches!(
                    node.node.kind,
                    rut_ast::NodeKindId::AsyncBlock | rut_ast::NodeKindId::Block
                )
        );
        crate::typed::placement::place_runtime_intrinsics(ir, async_body);
    }
    let linked = &bodies;
    let mut ctx = Ctx::new(linked)?;
    let prog = lower_program(&mut ctx, linked)?;
    // ensure every static string referenced by plans exists before building data
    ensure_plan_strings(&mut ctx, &prog);

    // Compute table index map (1-based; index 0 is reserved)
    let mut table_index: HashMap<TableTarget, u32> = HashMap::new();
    for (i, t) in prog.tables.iter().enumerate() {
        table_index.insert(t.clone(), i as u32 + 1);
    }
    let image = build_static(&mut ctx, &|t| table_index.get(t).copied())?;
    let table_size = prog.tables.len() as u32 + 1;

    // Build generated function list: plans first, then adapters/wrappers.
    let mut type_reg = TypeReg::new();
    let mut gen_funcs: Vec<GenFunc> = Vec::new();
    let plan_types: Vec<u32> = prog
        .funcs
        .iter()
        .enumerate()
        .map(|(i, p)| plan_type(&mut type_reg, p, i))
        .collect::<Result<Vec<_>, _>>()?;
    for type_idx in plan_types {
        gen_funcs.push(GenFunc {
            kind: GenKind::Plan,
            type_idx,
        });
    }
    let mut fnvalue_gen: HashMap<BodyKey, usize> = HashMap::new();
    let mut disposal_gen: HashMap<u32, usize> = HashMap::new();
    let mut interface_gen: HashMap<u32, usize> = HashMap::new();
    for target in &prog.tables {
        match target {
            TableTarget::FnValue(key) => {
                if !fnvalue_gen.contains_key(key) {
                    let direct = *prog.direct_funcs.get(key).ok_or_else(|| {
                        body_key_fault(
                            linked,
                            key,
                            EmitFault::new("fn-value target has no direct body"),
                        )
                    })?;
                    let direct_plan = &prog.funcs[direct];
                    let mut params = vec![WasmTy::I32];
                    params.extend(
                        direct_plan
                            .params
                            .iter()
                            .map(|s| direct_plan.slots[*s as usize].wasm),
                    );
                    let ret_wasm = WasmTy::of_type(&ctx, direct_plan.ret_ty);
                    let type_idx = type_reg.intern(&params, Some(ret_wasm));
                    let idx = gen_funcs.len();
                    gen_funcs.push(GenFunc {
                        kind: GenKind::ClosureWrap { direct },
                        type_idx,
                    });
                    fnvalue_gen.insert(key.clone(), idx);
                }
            }
            TableTarget::Disposal(body_id) => {
                if !disposal_gen.contains_key(body_id) {
                    let body = *body_id as usize;
                    let bx = scope_plan(linked, &prog, &ctx, body)?;
                    let cx_ty = ctx.disposal_ctx_ty;
                    let cx_ty = match cx_ty {
                        Some(t) => t,
                        None => {
                            let t = ctx.state_type(0, 0);
                            ctx.disposal_ctx_ty = Some(t);
                            t
                        }
                    };
                    let params = vec![WasmTy::I32];
                    let type_idx = type_reg.intern(&params, None);
                    let idx = gen_funcs.len();
                    gen_funcs.push(GenFunc {
                        kind: GenKind::Disposal { body: bx, cx_ty },
                        type_idx,
                    });
                    disposal_gen.insert(*body_id, idx);
                }
            }
            TableTarget::Interface(body_id) if !interface_gen.contains_key(body_id) => {
                let body = *body_id as usize;
                let bx = scope_plan(linked, &prog, &ctx, body)?;
                let body_plan = &prog.funcs[bx];
                let params: Vec<TypeId> = body_plan
                    .params
                    .iter()
                    .map(|s| body_plan.slots[*s as usize].ty)
                    .collect();
                let ret = body_plan.ret_ty;
                let if_params = vec![WasmTy::I32, WasmTy::I32];
                let type_idx = type_reg.intern(&if_params, Some(WasmTy::I32));
                let idx = gen_funcs.len();
                gen_funcs.push(GenFunc {
                    kind: GenKind::Interface {
                        body: bx,
                        params,
                        ret,
                    },
                    type_idx,
                });
                interface_gen.insert(*body_id, idx);
            }
            _ => {}
        }
    }
    // offer adapters
    let mut offer_sigs: Vec<OfferSig> = Vec::new();
    let mut offer_gen: Vec<usize> = Vec::new();
    for (oi, offer) in prog.offers.iter().enumerate() {
        let direct = offer.direct_fn;
        let params = [WasmTy::I32, WasmTy::I32];
        let type_idx = type_reg.intern(&params, Some(WasmTy::I32));
        let idx = gen_funcs.len();
        gen_funcs.push(GenFunc {
            kind: GenKind::Offer { offer: oi, direct },
            type_idx,
        });
        offer_gen.push(idx);
        let mut shapes = Vec::with_capacity(offer.params.len());
        for t in &offer.params {
            shapes.push(ctx.shape_of(*t)?);
        }
        let ret = ctx.shape_of(offer.ret)?;
        offer_sigs.push(OfferSig {
            name: offer.name.clone(),
            export_symbol: offer.export_symbol.clone(),
            params: shapes,
            ret,
        });
    }
    // poll selector
    let selector_params = [WasmTy::I32, WasmTy::I32, WasmTy::I32];
    let sel_type = type_reg.intern(&selector_params, Some(WasmTy::I32));
    let selector_gen = gen_funcs.len();
    gen_funcs.push(GenFunc {
        kind: GenKind::PollSelector,
        type_idx: sel_type,
    });

    // Resolve table target -> wasm function index (imports + gen index)
    // Imports function indices are assigned below; local index = import_funcs + gen_index.
    // First collect runtime names / host fields.
    let mut runtime_names: BTreeSet<String> = fixed_runtime_names();
    scan_plan_runtime_names(&prog, &mut runtime_names);
    // remove names not real runtime exports (defensive)
    runtime_names.retain(|n| runtime_export(n).is_some());
    let runtime_names: Vec<String> = runtime_names.into_iter().collect();
    let mut runtime_func: HashMap<String, u32> = HashMap::new();
    for (i, name) in runtime_names.iter().enumerate() {
        runtime_func.insert(name.clone(), i as u32);
    }
    let host_fields: Vec<(String, u32)> = ctx
        .host_imports
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let mut buf = [0u8; 9];
            let field =
                rut_abi::provider::write_binding_field(h.demand.binding_id, &mut buf).to_string();
            (field, (runtime_names.len() + i) as u32)
        })
        .collect();
    let mut host_func: HashMap<u32, u32> = HashMap::new();
    for (i, h) in ctx.host_imports.iter().enumerate() {
        host_func.insert(h.demand.binding_id, (runtime_names.len() + i) as u32);
    }
    let import_funcs = (runtime_names.len() + host_fields.len()) as u32;

    let local_of = |target: &TableTarget, prog: &LoweredProgram| -> Result<usize, EmitFault> {
        match target {
            TableTarget::Lambda(key) => prog
                .lambda_funcs
                .get(key)
                .copied()
                .ok_or_else(|| EmitFault::new("lambda table target has no function")),
            TableTarget::FnValue(key) => fnvalue_gen
                .get(key)
                .copied()
                .ok_or_else(|| EmitFault::new("fn-value table target has no wrapper")),
            TableTarget::Release(key) => prog
                .release_funcs
                .get(key)
                .copied()
                .ok_or_else(|| EmitFault::new("release table target has no function")),
            TableTarget::Disposal(id) => disposal_gen
                .get(id)
                .copied()
                .ok_or_else(|| EmitFault::new("disposal table target has no adapter")),
            TableTarget::Interface(id) => interface_gen
                .get(id)
                .copied()
                .ok_or_else(|| EmitFault::new("interface table target has no adapter")),
        }
    };
    let mut table_funcs: Vec<u32> = Vec::new();
    for t in &prog.tables {
        let li = local_of(t, &prog)?;
        table_funcs.push(import_funcs + li as u32);
    }

    // Intern import signatures (must happen before TypeSection encoding; type_reg mutation)
    let mut runtime_type_idx: Vec<u32> = Vec::new();
    for name in &runtime_names {
        let exp = runtime_export(name)
            .ok_or_else(|| EmitFault::new(format!("unknown runtime export imported: {name}")))?;
        let params: Vec<WasmTy> = exp
            .sig
            .params
            .iter()
            .map(|v| val_to_wasm(*v))
            .collect::<Result<_, _>>()?;
        let result = exp.sig.ret.map(val_to_wasm).transpose()?;
        runtime_type_idx.push(type_reg.intern(&params, result));
    }
    let host_type_idx = type_reg.intern(&[WasmTy::I32, WasmTy::I32], Some(WasmTy::I32));

    let mut closure_call_types: HashMap<TypeId, u32> = HashMap::new();
    for (i, row) in env_ctx_types(&ctx).into_iter().enumerate() {
        if let TyKind::Fn { params, ret } = row {
            let mut ps = vec![WasmTy::I32];
            for p in params {
                ps.push(WasmTy::of_type(&ctx, p));
            }
            let rt = WasmTy::of_type(&ctx, ret);
            let ti = type_reg.intern(&ps, Some(rt));
            closure_call_types.insert(TypeId::from_bits(i as u32), ti);
        }
    }

    let host_demands: Vec<HostDemandRow> =
        ctx.host_imports.iter().map(|h| h.demand.clone()).collect();

    let env = Env {
        ctx,
        prog,
        static_img: image,
        table_funcs,
        runtime_names,
        runtime_func,
        host_func,
        host_fields,
        gen_funcs,
        import_funcs,
        table_size,
        offers: offer_sigs,
        host_demands,
        offer_gen,
        selector_gen,
        closure_call_types,
    };

    // Encode module sections
    let mut module = Module::new();
    let mut types = TypeSection::new();
    for (params, result) in &type_reg.sigs {
        let p: Vec<ValType> = params.iter().map(|w| w.valtype()).collect();
        let r: Vec<ValType> = result.iter().map(|w| w.valtype()).collect();
        types.ty().function(p, r);
    }
    module.section(&types);

    let mut imports = ImportSection::new();
    imports.import(
        rut_abi::runtime::MEMORY_MODULE,
        rut_abi::runtime::MEMORY_NAME,
        EntityType::Memory(MemoryType {
            minimum: 0,
            maximum: None,
            memory64: false,
            shared: false,
            page_size_log2: None,
        }),
    );
    imports.import(
        rut_abi::runtime::TABLE_MODULE,
        rut_abi::runtime::TABLE_NAME,
        EntityType::Table(TableType {
            element_type: RefType::FUNCREF,
            table64: false,
            minimum: env.table_size as u64,
            maximum: Some(env.table_size as u64),
            shared: false,
        }),
    );
    imports.import(
        rut_abi::runtime::RUNTIME_MODULE,
        rut_abi::runtime::FUEL_GLOBAL,
        EntityType::Global(GlobalType {
            val_type: ValType::I64,
            mutable: true,
            shared: false,
        }),
    );
    imports.import(
        rut_abi::runtime::RUNTIME_MODULE,
        rut_abi::runtime::FUEL_USED_GLOBAL,
        EntityType::Global(GlobalType {
            val_type: ValType::I64,
            mutable: true,
            shared: false,
        }),
    );
    for (i, name) in env.runtime_names.iter().enumerate() {
        imports.import(
            rut_abi::runtime::RUNTIME_MODULE,
            name,
            EntityType::Function(runtime_type_idx[i]),
        );
    }
    for (field, _) in &env.host_fields {
        imports.import(
            rut_abi::runtime::HOST_MODULE,
            field,
            EntityType::Function(host_type_idx),
        );
    }
    module.section(&imports);

    let mut funcs_sec = FunctionSection::new();
    for g in &env.gen_funcs {
        funcs_sec.function(g.type_idx);
    }
    module.section(&funcs_sec);

    // Export offers + rut_poll
    let mut exports = ExportSection::new();
    for (i, sig) in env.offers.iter().enumerate() {
        let gen_idx = env.offer_gen[i];
        let wasm_idx = env.import_funcs + gen_idx as u32;
        exports.export(&sig.export_symbol, ExportKind::Func, wasm_idx);
    }
    let sel_wasm = env.import_funcs + env.selector_gen as u32;
    exports.export(
        rut_abi::thunks::POLL_SELECTOR_EXPORT,
        ExportKind::Func,
        sel_wasm,
    );
    module.section(&exports);

    if !env.table_funcs.is_empty() {
        let mut elems = wasm_encoder::ElementSection::new();
        let offset = ConstExpr::i32_const(1);
        let funcs: Vec<u32> = env.table_funcs.clone();
        elems.active(Some(0), &offset, Elements::Functions(Cow::Owned(funcs)));
        module.section(&elems);
    }

    module.section(&wasm_encoder::DataCountSection { count: 1 });
    let mut code = CodeSection::new();
    for (idx, g) in env.gen_funcs.iter().enumerate() {
        let body = emit_gen_func(&env, idx, g)?;
        code.function(&body);
    }
    module.section(&code);
    let mut data = DataSection::new();
    let offset = ConstExpr::i32_const(rut_abi::layout::STATIC_BASE as i32);
    data.active(0, &offset, env.static_img.bytes.iter().copied());
    module.section(&data);

    let bytes = module.finish();

    let _ = compilation;

    Ok(Emitted {
        module: bytes,
        static_end: env.static_img.end,
        table_size: env.table_size,
        offers: env.offers,
        host_demands: env.host_demands,
    })
}

fn env_ctx_types(ctx: &Ctx<'_>) -> Vec<TyKind> {
    ctx.linked
        .types
        .rows
        .iter()
        .map(|r| r.kind.clone())
        .collect()
}

fn scope_plan(
    linked: &Linked,
    prog: &LoweredProgram,
    ctx: &Ctx<'_>,
    body_id: usize,
) -> Result<usize, EmitFault> {
    let key = linked
        .bodies
        .get(body_id)
        .ok_or_else(|| EmitFault::new("table target names an unknown body id"))?
        .key
        .clone();
    prog.direct_funcs.get(&key).copied().ok_or_else(|| {
        let _ = (ctx, prog);
        body_key_fault(
            linked,
            &key,
            EmitFault::new("table target body has no direct compiled function"),
        )
    })
}

fn plan_sig(plan: &FuncPlan) -> Result<(Vec<WasmTy>, Option<WasmTy>), EmitFault> {
    let params: Vec<WasmTy> = match plan.kind {
        FuncKind::Direct | FuncKind::Lambda { .. } | FuncKind::Adapter => plan
            .params
            .iter()
            .map(|s| plan.slots[*s as usize].wasm)
            .collect(),
        FuncKind::Poll => vec![WasmTy::I32, WasmTy::I32],
        FuncKind::Release => vec![WasmTy::I32],
    };
    let result = match plan.kind {
        FuncKind::Release => None,
        FuncKind::Poll => Some(WasmTy::I32),
        _ => Some(plan.ret_wasm),
    };
    Ok((params, result))
}

fn plan_type(type_reg: &mut TypeReg, plan: &FuncPlan, _idx: usize) -> Result<u32, EmitFault> {
    let (p, r) = plan_sig(plan)?;
    Ok(type_reg.intern(&p, r))
}

fn val_to_wasm(v: rut_abi::sig::Val) -> Result<WasmTy, EmitFault> {
    match v {
        rut_abi::sig::Val::I32 => Ok(WasmTy::I32),
        rut_abi::sig::Val::I64 => Ok(WasmTy::I64),
        rut_abi::sig::Val::F32 => Ok(WasmTy::F32),
        rut_abi::sig::Val::F64 => Ok(WasmTy::F64),
    }
}

fn fixed_runtime_names() -> BTreeSet<String> {
    [
        "rut_runtime_fault_pending",
        "rut_runtime_fault_take",
        "rut_runtime_fault_raise",
        "rut_runtime_fault_new",
        "rut_runtime_terminal_trap",
        "rut_runtime_terminal_fault",
        "rut_runtime_future_await",
        "rut_runtime_future_take",
        "rut_runtime_future_raise",
        "rut_runtime_future_reject",
        "rut_runtime_future_cancel",
        "rut_runtime_future_cancelled",
        "rut_runtime_future_resolve",
        "rut_runtime_release_state",
        "rut_runtime_value_release",
        "rut_runtime_value_retain",
        "rut_runtime_value_field_get",
        "rut_runtime_value_field_set",
        "rut_runtime_value_new",
        "rut_runtime_value_new_tuple",
        "rut_runtime_value_new_opt",
        "rut_runtime_value_opt_inner",
        "rut_runtime_value_equal",
        "rut_runtime_value_new_enum",
        "rut_runtime_value_enum_member",
        "rut_runtime_value_new_array",
        "rut_runtime_value_array_len",
        "rut_runtime_value_array_push",
        "rut_runtime_value_array_get",
        "rut_runtime_value_array_set",
        "rut_runtime_value_array_pop",
        "rut_runtime_value_array_slice",
        "rut_runtime_value_map_new",
        "rut_runtime_value_map_put",
        "rut_runtime_value_map_get",
        "rut_runtime_value_map_has",
        "rut_runtime_value_map_remove",
        "rut_runtime_value_map_len",
        "rut_runtime_reflect_value_entries",
        "rut_runtime_reflect_packet_new",
        "rut_runtime_reflect_packet_push",
        "rut_runtime_reflect_packet_finish",
        "rut_runtime_reflect_packet_len",
        "rut_runtime_reflect_packet_decode_new",
        "rut_runtime_reflect_packet_take",
        "rut_runtime_reflect_packet_decode_end",
        "rut_runtime_reflect_packet_failed",
        "rut_runtime_value_str_len",
        "rut_runtime_value_str_slice",
        "rut_runtime_value_str_code_at",
        "rut_runtime_value_str_starts_with",
        "rut_runtime_value_str_from_code",
        "rut_runtime_value_str_join",
        "rut_runtime_value_str_concat",
        "rut_runtime_value_to_str",
        "rut_runtime_value_bytes_zeroed",
        "rut_runtime_value_bytes_slice",
        "rut_runtime_value_bytes_concat",
        "rut_runtime_value_bytes_decode_utf8_lossy",
        "rut_runtime_value_new_bytes",
        "rut_runtime_value_new_str",
        "rut_runtime_str_ptr",
        "rut_runtime_str_byte_len",
        "rut_runtime_bytes_ptr",
        "rut_runtime_bytes_len",
        "rut_runtime_value_str_ptr",
        "rut_runtime_value_str_byte_len",
        "rut_runtime_value_bytes_ptr",
        "rut_runtime_value_bytes_len",
        "rut_runtime_temp_alloc",
        "rut_runtime_temp_free",
        "rut_runtime_opaque_handle",
        "rut_runtime_value_opaque_box",
        "rut_runtime_value_opaque_downcast",
        "rut_runtime_value_opaque_unbox",
        "rut_runtime_check_length",
        "rut_runtime_value_opaque_new_provider",
        "rut_runtime_opaque_retain",
        "rut_runtime_adopt_host_result",
        "rut_runtime_future_from_host",
        "rut_runtime_packet_free",
        "rut_runtime_fuel_exhausted",
        "rut_runtime_trace_push",
        "rut_runtime_trace_pop",
        "rut_runtime_trace_site",
        "rut_runtime_site_set",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

fn scan_plan_runtime_names(prog: &LoweredProgram, out: &mut BTreeSet<String>) {
    for p in &prog.funcs {
        scan_stmts(&p.body, out);
    }
}

fn scan_stmts(stmts: &[Stmt], out: &mut BTreeSet<String>) {
    for s in stmts {
        match s {
            Stmt::Runtime(r) => {
                out.insert(r.name.to_string());
            }
            Stmt::If {
                then_body,
                else_body,
                ..
            } => {
                scan_stmts(then_body, out);
                scan_stmts(else_body, out);
            }
            Stmt::Loop {
                cond, body, update, ..
            } => {
                scan_stmts(cond, out);
                scan_stmts(body, out);
                scan_stmts(update, out);
            }
            Stmt::FloatMath { name, .. } => {
                out.insert((*name).to_string());
            }
            Stmt::HostCall { .. } => {
                out.insert("rut_runtime_temp_alloc".into());
                out.insert("rut_runtime_temp_free".into());
                out.insert("rut_runtime_adopt_host_result".into());
                out.insert("rut_runtime_future_from_host".into());
            }
            Stmt::Await { .. } => {
                out.insert("rut_runtime_future_await".into());
                out.insert("rut_runtime_future_take".into());
                out.insert("rut_runtime_future_raise".into());
                out.insert("rut_runtime_future_reject".into());
                out.insert("rut_runtime_future_cancel".into());
                out.insert("rut_runtime_release_state".into());
            }
            Stmt::AsyncStart { .. } => {
                out.insert("rut_runtime_state_alloc".into());
                out.insert("rut_runtime_future_mint".into());
            }
            Stmt::PollDispatch { blocks } => {
                for b in blocks {
                    scan_stmts(b, out);
                }
            }
            _ => {}
        }
    }
}

fn ensure_plan_strings(ctx: &mut Ctx<'_>, prog: &LoweredProgram) {
    fn walk(ctx: &mut Ctx<'_>, stmts: &[Stmt]) {
        for s in stmts {
            match s {
                Stmt::ConstStr { val, .. } => {
                    ctx.ensure_string(val);
                }
                Stmt::BytesIndex { .. } => {
                    ctx.ensure_string("bytes index ");
                    ctx.ensure_string(" out of bounds (len ");
                    ctx.ensure_string(")");
                }
                Stmt::If {
                    then_body,
                    else_body,
                    ..
                } => {
                    walk(ctx, then_body);
                    walk(ctx, else_body);
                }
                Stmt::Loop {
                    cond, body, update, ..
                } => {
                    walk(ctx, cond);
                    walk(ctx, body);
                    walk(ctx, update);
                }
                Stmt::PollDispatch { blocks } => {
                    for b in blocks {
                        walk(ctx, b);
                    }
                }
                _ => {}
            }
        }
    }
    for p in &prog.funcs {
        walk(ctx, &p.body);
    }
    for msg in [
        "arithmetic overflow — use `x.wrapping_add(y)`/`wrapping_sub`/`wrapping_mul`",
        "arithmetic overflow",
        "negate overflow",
        "shift overflow",
        "division by zero",
        "mod by zero",
        "nil dereference",
        "index out of bounds",
        "interface dispatch has no implementation",
        "no implementation for interface slot",
        "await on failed future",
        "map entries unavailable",
        "map entry box mismatch",
    ] {
        ctx.ensure_string(msg);
    }
}

impl WasmTy {
    fn valtype(self) -> ValType {
        match self {
            WasmTy::I32 => ValType::I32,
            WasmTy::I64 => ValType::I64,
            WasmTy::F32 => ValType::F32,
            WasmTy::F64 => ValType::F64,
        }
    }
}

fn p_type_id(p: PrimTy) -> TypeId {
    use crate::vocab::types::*;
    match p {
        PrimTy::U8 => TY_U8,
        PrimTy::U16 => TY_U16,
        PrimTy::U32 => TY_U32,
        PrimTy::U64 => TY_U64,
        PrimTy::I8 => TY_I8,
        PrimTy::I16 => TY_I16,
        PrimTy::I32 => TY_I32,
        PrimTy::I64 => TY_I64,
        PrimTy::F32 => TY_F32,
        PrimTy::F64 => TY_F64,
        PrimTy::Bool => TY_BOOL,
    }
}

fn emit_gen_func(env: &Env<'_>, idx: usize, g: &GenFunc) -> Result<Function, EmitFault> {
    match &g.kind {
        GenKind::Plan => {
            let plan = &env.prog.funcs[idx];
            emit_plan(env, plan)
        }
        GenKind::ClosureWrap { direct } => emit_closure_wrap(env, *direct),
        GenKind::Offer { offer, direct } => emit_offer(env, *offer, *direct),
        GenKind::PollSelector => emit_poll_selector(env),
        GenKind::Disposal { body, cx_ty } => emit_disposal(env, *body, *cx_ty),
        GenKind::Interface { body, params, ret } => {
            emit_interface_adapter(env, *body, params, *ret)
        }
    }
}

#[derive(Clone, Copy)]
struct ScratchMark {
    used: [usize; 4],
}

trait InstrSink {
    fn write_ins(&mut self, insn: I<'static>);
}

impl InstrSink for Vec<I<'static>> {
    fn write_ins(&mut self, insn: I<'static>) {
        self.push(insn);
    }
}

impl InstrSink for Function {
    fn write_ins(&mut self, insn: I<'static>) {
        self.instruction(&insn);
    }
}

impl<'e, 'a> FuncEmitter<'e, 'a> {
    fn new(
        env: &'e Env<'a>,
        params: Vec<WasmTy>,
        result: Option<WasmTy>,
        _kind: FuncKind,
        extra: Vec<WasmTy>,
    ) -> FuncEmitter<'e, 'a> {
        let mut local_types: Vec<WasmTy> = Vec::with_capacity(FIXED_LOCALS as usize + extra.len());
        let nparams = params.len() as u32;
        let trap_local = nparams + local_types.len() as u32;
        local_types.push(WasmTy::I32);
        let ret_local = nparams + local_types.len() as u32;
        let ret_wasm = result.unwrap_or(WasmTy::I32);
        local_types.push(ret_wasm);
        // state ptr local for poll/async
        let state_ptr_local = nparams + local_types.len() as u32;
        local_types.push(WasmTy::I32);
        let guard_span_start_local = nparams + local_types.len() as u32;
        local_types.push(WasmTy::I32);
        let guard_span_end_local = nparams + local_types.len() as u32;
        local_types.push(WasmTy::I32);
        let guard_trace_local = nparams + local_types.len() as u32;
        local_types.push(WasmTy::I32);
        debug_assert_eq!(local_types.len() as u32, FIXED_LOCALS);
        local_types.extend(extra);
        FuncEmitter {
            env,
            insns: Vec::new(),
            local_types,
            nparams,
            slot_local: Vec::new(),
            slot_wasm: Vec::new(),
            slot_ty: Vec::new(),
            slot_owned: Vec::new(),
            owned_locals: Vec::new(),
            trap_local,
            ret_local,
            ret_wasm,
            scratch_locals: std::array::from_fn(|_| Vec::new()),
            scratch_used: [0; 4],
            ctrl: Vec::new(),
            has_state_ptr: false,
            state_ptr_local,
            guard_span_start_local,
            guard_span_end_local,
            guard_trace_local,
            state_offsets: Vec::new(),
            async_state: None,
            poll_traced: false,
            depth: 0,
        }
    }

    fn ins(&mut self, i: I<'static>) {
        self.insns.write_ins(i);
    }

    fn finish(self) -> Function {
        let mut func =
            Function::new_with_locals_types(self.local_types.iter().map(|w| w.valtype()));
        for insn in &self.insns {
            func.instruction(insn);
        }
        func
    }

    fn alloc_local(&mut self, ty: WasmTy) -> u32 {
        let idx = self.nparams + self.local_types.len() as u32;
        self.local_types.push(ty);
        idx
    }

    fn mark(&self) -> ScratchMark {
        ScratchMark {
            used: self.scratch_used,
        }
    }

    fn reset(&mut self, m: ScratchMark) {
        self.scratch_used = m.used;
    }

    /// Enter one structural statement body (block/if/loop) — the same
    /// AST-parent metric lowering counts; refuse past the shared cap
    /// before a host-recursive emit can overflow.
    fn nested<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, EmitFault>,
    ) -> Result<T, EmitFault> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            self.depth -= 1;
            return Err(EmitFault::new("nesting too deep"));
        }
        let r = f(self);
        self.depth -= 1;
        r
    }

    fn scratch_local(&mut self, pool: usize, ty: WasmTy) -> u32 {
        let depth = self.scratch_used[pool];
        let idx = if depth < self.scratch_locals[pool].len() {
            self.scratch_locals[pool][depth]
        } else {
            let idx = self.alloc_local(ty);
            self.scratch_locals[pool].push(idx);
            idx
        };
        self.scratch_used[pool] = depth + 1;
        idx
    }

    fn tmp_i32(&mut self) -> u32 {
        self.scratch_local(0, WasmTy::I32)
    }
    fn tmp_i64(&mut self) -> u32 {
        self.scratch_local(1, WasmTy::I64)
    }
    fn tmp_f32(&mut self) -> u32 {
        self.scratch_local(2, WasmTy::F32)
    }
    fn tmp_f64(&mut self) -> u32 {
        self.scratch_local(3, WasmTy::F64)
    }
    fn tmp(&mut self, ty: WasmTy) -> u32 {
        match ty {
            WasmTy::I32 => self.tmp_i32(),
            WasmTy::I64 => self.tmp_i64(),
            WasmTy::F32 => self.tmp_f32(),
            WasmTy::F64 => self.tmp_f64(),
        }
    }

    fn sweep_owned_locals(&self) -> Vec<u32> {
        let mut out: Vec<u32> = self
            .slot_owned
            .iter()
            .enumerate()
            .filter(|(i, owned)| **owned && self.slot_local.get(*i).is_some_and(|&l| l != u32::MAX))
            .map(|(i, _)| self.slot_local[i])
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    fn rt(&self, name: &str) -> Result<u32, EmitFault> {
        self.env
            .runtime_func
            .get(name)
            .copied()
            .ok_or_else(|| EmitFault::new(format!("runtime import missing: {name}")))
    }

    fn call_rt(&mut self, name: &str) -> Result<(), EmitFault> {
        let idx = self.rt(name)?;
        self.ins(I::Call(idx));
        Ok(())
    }

    fn slot_local(&self, slot: Slot) -> Result<u32, EmitFault> {
        self.slot_local
            .get(slot as usize)
            .copied()
            .ok_or_else(|| EmitFault::new("slot has no local"))
    }

    fn is_state_slot(&self, slot: Slot) -> bool {
        self.has_state_ptr
            && self
                .state_offsets
                .get(slot as usize)
                .is_some_and(|o| o.is_some())
    }

    /// The init-bit `(bitset word offset, bit mask)` of an owned state ref slot.
    fn state_slot_bit(&self, slot: Slot) -> Option<(u32, u32)> {
        let state = self.async_state.as_ref()?;
        let bit = (*state.bits.get(slot as usize)?)?;
        let word_off = STATE_BITS_OFFSET + (bit / 32) * 4;
        Some((word_off, 1u32 << (bit % 32)))
    }

    fn emit_state_bits_or(&mut self, state_local: u32, word_off: u32, mask: u32) {
        self.ins(I::LocalGet(state_local));
        self.ins(I::LocalGet(state_local));
        self.ins(I::I32Load(MemArg {
            offset: word_off as u64,
            align: 2,
            memory_index: 0,
        }));
        self.ins(I::I32Const(mask as i32));
        self.ins(I::I32Or);
        self.ins(I::I32Store(MemArg {
            offset: word_off as u64,
            align: 2,
            memory_index: 0,
        }));
    }

    fn emit_state_bits_and_not(&mut self, state_local: u32, word_off: u32, mask: u32) {
        self.ins(I::LocalGet(state_local));
        self.ins(I::LocalGet(state_local));
        self.ins(I::I32Load(MemArg {
            offset: word_off as u64,
            align: 2,
            memory_index: 0,
        }));
        self.ins(I::I32Const(!mask as i32));
        self.ins(I::I32And);
        self.ins(I::I32Store(MemArg {
            offset: word_off as u64,
            align: 2,
            memory_index: 0,
        }));
    }

    fn emit_state_field_release(
        &mut self,
        state_local: u32,
        field_off: u32,
        tmp: u32,
    ) -> Result<(), EmitFault> {
        self.ins(I::LocalGet(state_local));
        self.ins(I::I32Load(MemArg {
            offset: field_off as u64,
            align: 2,
            memory_index: 0,
        }));
        self.ins(I::LocalSet(tmp));
        self.ins(I::LocalGet(tmp));
        self.call_rt("rut_runtime_value_release")?;
        Ok(())
    }

    fn emit_slot_get(&mut self, slot: Slot) -> Result<(), EmitFault> {
        if self.is_state_slot(slot) {
            let off = self.state_offsets[slot as usize].unwrap();
            self.ins(I::LocalGet(self.state_ptr_local));
            self.ins(I::I32Load(MemArg {
                offset: off as u64,
                align: 2,
                memory_index: 0,
            }));
            return Ok(());
        }
        let l = self.slot_local(slot)?;
        self.ins(I::LocalGet(l));
        Ok(())
    }

    fn emit_slot_get_typed(&mut self, slot: Slot, ty: WasmTy) -> Result<(), EmitFault> {
        if self.is_state_slot(slot) {
            let off = self.state_offsets[slot as usize].unwrap();
            self.ins(I::LocalGet(self.state_ptr_local));
            match ty {
                WasmTy::I32 => self.ins(I::I32Load(MemArg {
                    offset: off as u64,
                    align: 2,
                    memory_index: 0,
                })),
                WasmTy::I64 => self.ins(I::I64Load(MemArg {
                    offset: off as u64,
                    align: 3,
                    memory_index: 0,
                })),
                WasmTy::F32 => self.ins(I::F32Load(MemArg {
                    offset: off as u64,
                    align: 2,
                    memory_index: 0,
                })),
                WasmTy::F64 => self.ins(I::F64Load(MemArg {
                    offset: off as u64,
                    align: 3,
                    memory_index: 0,
                })),
            }
            return Ok(());
        }
        self.emit_slot_get(slot)
    }

    /// Store value currently on stack into slot without releasing old value.
    fn emit_slot_set_raw(&mut self, slot: Slot) -> Result<(), EmitFault> {
        if self.is_state_slot(slot) {
            let off = self.state_offsets[slot as usize].unwrap();
            let wasm = self.slot_wasm[slot as usize];
            let bit = self.state_slot_bit(slot);
            let tmp = self.tmp(wasm);
            self.ins(I::LocalSet(tmp));
            self.ins(I::LocalGet(self.state_ptr_local));
            self.ins(I::LocalGet(tmp));
            match wasm {
                WasmTy::I32 => self.ins(I::I32Store(MemArg {
                    offset: off as u64,
                    align: 2,
                    memory_index: 0,
                })),
                WasmTy::I64 => self.ins(I::I64Store(MemArg {
                    offset: off as u64,
                    align: 3,
                    memory_index: 0,
                })),
                WasmTy::F32 => self.ins(I::F32Store(MemArg {
                    offset: off as u64,
                    align: 2,
                    memory_index: 0,
                })),
                WasmTy::F64 => self.ins(I::F64Store(MemArg {
                    offset: off as u64,
                    align: 3,
                    memory_index: 0,
                })),
            }
            if let Some((word_off, mask)) = bit {
                let state_local = self.state_ptr_local;
                self.ins(I::LocalGet(tmp));
                self.ins(I::If(BlockType::Empty));
                self.emit_state_bits_or(state_local, word_off, mask);
                self.ins(I::Else);
                self.emit_state_bits_and_not(state_local, word_off, mask);
                self.ins(I::End);
            }
            return Ok(());
        }
        let l = self.slot_local(slot)?;
        self.ins(I::LocalSet(l));
        Ok(())
    }

    fn release_slot_if_owned(&mut self, slot: Slot) -> Result<(), EmitFault> {
        if self.slot_owned[slot as usize] {
            let wasm = self.slot_wasm[slot as usize];
            if wasm != WasmTy::I32 {
                return Err(EmitFault::new("owned reference slot is not i32"));
            }
            self.emit_slot_get(slot)?;
            self.call_rt("rut_runtime_value_release")?;
            if let Some((word_off, mask)) = self.state_slot_bit(slot) {
                let state_local = self.state_ptr_local;
                self.emit_state_bits_and_not(state_local, word_off, mask);
            }
        }
        Ok(())
    }

    fn clear_slot_raw(&mut self, slot: Slot) -> Result<(), EmitFault> {
        match self.slot_wasm[slot as usize] {
            WasmTy::I32 => self.ins(I::I32Const(0)),
            WasmTy::I64 => {
                self.ins(I::I64Const(0));
            }
            WasmTy::F32 => {
                self.ins(I::F32Const(0.0f32.into()));
            }
            WasmTy::F64 => {
                self.ins(I::F64Const(0.0f64.into()));
            }
        }
        self.emit_slot_set_raw(slot)
    }

    fn check_fault(&mut self) -> Result<(), EmitFault> {
        let mark = self.mark();
        self.call_rt("rut_runtime_fault_pending")?;
        self.ins(I::If(BlockType::Empty));
        self.ctrl.push(Ctrl::If);
        self.call_rt("rut_runtime_fault_take")?;
        self.ins(I::LocalSet(self.trap_local));
        let depth = self.depth_to(Ctrl::Exit)?;
        self.ins(I::Br(depth));
        self.ins(I::End);
        self.ctrl.pop();
        self.reset(mark);
        Ok(())
    }

    fn depth_to(&self, want: Ctrl) -> Result<u32, EmitFault> {
        let idx = self
            .ctrl
            .iter()
            .rposition(|c| std::mem::discriminant(c) == std::mem::discriminant(&want))
            .ok_or_else(|| EmitFault::new("no matching control label"))?;
        Ok((self.ctrl.len() - 1 - idx) as u32)
    }

    fn raise_fault_branch(
        &mut self,
        kind: u32,
        msg: &str,
        trace_meta: u32,
    ) -> Result<(), EmitFault> {
        let addr = *self
            .env
            .ctx
            .strings
            .get(msg)
            .ok_or_else(|| EmitFault::new(format!("fault message string missing: {msg}")))?;
        self.ins(I::I32Const(kind as i32));
        self.ins(I::I32Const((addr + 32) as i32));
        self.ins(I::I32Const(msg.len() as i32));
        self.ins(I::LocalGet(self.guard_span_start_local));
        self.ins(I::LocalGet(self.guard_span_end_local));
        if trace_meta != 0 {
            self.ins(I::I32Const(trace_meta as i32));
        } else {
            self.ins(I::LocalGet(self.guard_trace_local));
        }
        self.call_rt("rut_runtime_fault_new")?;
        self.ins(I::LocalSet(self.trap_local));
        let depth = self.depth_to(Ctrl::Exit)?;
        self.ins(I::Br(depth));
        Ok(())
    }

    fn emit_fuel_tick(&mut self, cost: i64) -> Result<(), EmitFault> {
        emit_fuel_tick_ins(self.env, &mut self.insns, cost)
    }

    fn emit_cancel_check(&mut self) -> Result<(), EmitFault> {
        let state = self
            .async_state
            .clone()
            .ok_or_else(|| EmitFault::new("cancel check outside poll plan"))?;
        self.emit_slot_get(state.fut_slot)?;
        self.call_rt("rut_runtime_future_cancelled")?;
        self.ins(I::I32Const(0));
        self.ins(I::I32Ne);
        self.ins(I::If(BlockType::Empty));
        // Release state before cancelling/settling the future.
        self.ins(I::I32Const(state.release_table as i32));
        self.emit_slot_get(state.state_slot)?;
        self.call_rt("rut_runtime_release_state")?;
        self.emit_slot_get(state.fut_slot)?;
        self.call_rt("rut_runtime_future_cancel")?;
        self.emit_poll_return(3)?;
        self.ins(I::End);
        Ok(())
    }
}

fn emit_used_clamp<S: InstrSink + ?Sized>(f: &mut S, used: u32) {
    f.write_ins(I::GlobalGet(used));
    f.write_ins(I::I64Const(0));
    f.write_ins(I::I64LtS);
    f.write_ins(I::If(BlockType::Empty));
    f.write_ins(I::I64Const(i64::MAX));
    f.write_ins(I::GlobalSet(used));
    f.write_ins(I::End);
}

fn emit_fuel_tick_ins<S: InstrSink + ?Sized>(
    env: &Env<'_>,
    f: &mut S,
    cost: i64,
) -> Result<(), EmitFault> {
    // global 0 = __fuel, global 1 = __fuel_used (imported, in this order)
    let fuel = 0u32;
    let used = 1u32;
    let exhausted = *env
        .runtime_func
        .get("rut_runtime_fuel_exhausted")
        .ok_or_else(|| EmitFault::new("runtime import missing: rut_runtime_fuel_exhausted"))?;
    f.write_ins(I::GlobalGet(fuel));
    f.write_ins(I::I64Const(0));
    f.write_ins(I::I64LtS);
    f.write_ins(I::If(BlockType::Empty));
    // unbounded
    f.write_ins(I::GlobalGet(used));
    f.write_ins(I::I64Const(cost));
    f.write_ins(I::I64Add);
    f.write_ins(I::GlobalSet(used));
    emit_used_clamp(f, used);
    f.write_ins(I::Else);
    f.write_ins(I::GlobalGet(fuel));
    f.write_ins(I::I64Const(cost));
    f.write_ins(I::I64LtS);
    f.write_ins(I::If(BlockType::Empty));
    f.write_ins(I::Call(exhausted));
    f.write_ins(I::Unreachable);
    f.write_ins(I::End);
    f.write_ins(I::GlobalGet(fuel));
    f.write_ins(I::I64Const(cost));
    f.write_ins(I::I64Sub);
    f.write_ins(I::GlobalSet(fuel));
    f.write_ins(I::GlobalGet(used));
    f.write_ins(I::I64Const(cost));
    f.write_ins(I::I64Add);
    f.write_ins(I::GlobalSet(used));
    emit_used_clamp(f, used);
    f.write_ins(I::End);
    Ok(())
}

fn direct_slots(stmt: &Stmt, f: &mut impl FnMut(Slot)) {
    match stmt {
        Stmt::ConstStr { dst, .. }
        | Stmt::ConstI32 { dst, .. }
        | Stmt::ConstI64 { dst, .. }
        | Stmt::ConstF32 { dst, .. }
        | Stmt::ConstF64 { dst, .. }
        | Stmt::TypeId { dst, .. } => f(*dst),
        Stmt::Zero { dst } | Stmt::Clear { dst } => f(*dst),
        Stmt::RetainCopy { dst, src }
        | Stmt::Move { dst, src }
        | Stmt::Unary { dst, src, .. }
        | Stmt::IsZero { dst, src, .. }
        | Stmt::Cast { dst, src, .. }
        | Stmt::CastI64Low { dst, src }
        | Stmt::CastI64High { dst, src }
        | Stmt::MakeOpt { dst, src, .. }
        | Stmt::DerefOpt { dst, src, .. }
        | Stmt::OpaqueBox { dst, src, .. }
        | Stmt::OpaqueDowncast { dst, src, .. }
        | Stmt::OpaqueUnwrap { dst, src, .. } => {
            f(*dst);
            f(*src);
        }
        Stmt::Binary { dst, a, b, .. } | Stmt::Eq { dst, a, b, .. } => {
            f(*dst);
            f(*a);
            f(*b);
        }
        Stmt::MakeRecord { dst, fields, .. } => {
            f(*dst);
            for s in fields {
                f(*s);
            }
        }
        Stmt::ArrayNew { dst, cap, .. } => {
            f(*dst);
            if let Some(c) = cap {
                f(*c);
            }
        }
        Stmt::ArrayPush { arr, val, .. } => {
            f(*arr);
            f(*val);
        }
        Stmt::ArrayLen { dst, arr, .. }
        | Stmt::ArrayPop { dst, arr, .. }
        | Stmt::MapEntries { dst, map: arr, .. } => {
            f(*dst);
            f(*arr);
        }
        Stmt::ArrayGet { dst, arr, idx, .. } => {
            f(*dst);
            f(*arr);
            f(*idx);
        }
        Stmt::ArraySet { arr, idx, val, .. } => {
            f(*arr);
            f(*idx);
            f(*val);
        }
        Stmt::ArraySlice {
            dst, arr, from, to, ..
        } => {
            f(*dst);
            f(*arr);
            f(*from);
            f(*to);
        }
        Stmt::MapNew { dst, cap, .. } => {
            f(*dst);
            if let Some(c) = cap {
                f(*c);
            }
        }
        Stmt::MapPut {
            dst, map, key, val, ..
        } => {
            if let Some(d) = dst {
                f(*d);
            }
            f(*map);
            f(*key);
            if let Some(v) = val {
                f(*v);
            }
        }
        Stmt::MapGet { dst, map, key, .. }
        | Stmt::MapHas { dst, map, key }
        | Stmt::MapRemove { dst, map, key } => {
            f(*dst);
            f(*map);
            f(*key);
        }
        Stmt::MapEntryField { dst, pair, .. } => {
            f(*dst);
            f(*pair);
        }
        Stmt::Str {
            dst, recv, args, ..
        }
        | Stmt::Bytes {
            dst, recv, args, ..
        } => {
            f(*dst);
            if let Some(r) = recv {
                f(*r);
            }
            for a in args {
                f(*a);
            }
        }
        Stmt::BytesIndex {
            dst, bytes, idx, ..
        } => {
            f(*dst);
            f(*bytes);
            f(*idx);
        }
        Stmt::IntMethod { dst, a, b, .. } => {
            f(*dst);
            f(*a);
            f(*b);
        }
        Stmt::FloatMath { dst, args, .. } => {
            f(*dst);
            for a in args {
                f(*a);
            }
        }
        Stmt::Runtime(call) => {
            if let Some((d, _)) = call.dst {
                f(d);
            }
            for arg in &call.args {
                match arg {
                    RArg::Raw(s) | RArg::Bits(s, _) | RArg::BitsFromI32(s, _) => f(*s),
                    RArg::I32(_) | RArg::I64(_) | RArg::Desc(_) => {}
                }
            }
        }
        Stmt::Call { dst, args, .. } => {
            if let Some(d) = dst {
                f(*d);
            }
            for a in args {
                f(*a);
            }
        }
        Stmt::CallClosure {
            dst, callee, args, ..
        } => {
            if let Some(d) = dst {
                f(*d);
            }
            f(*callee);
            for a in args {
                f(*a);
            }
        }
        Stmt::CallInterface {
            dst, recv, args, ..
        } => {
            if let Some(d) = dst {
                f(*d);
            }
            f(*recv);
            for a in args {
                f(*a);
            }
        }
        Stmt::HostCall { dst, args, .. } => {
            if let Some(d) = dst {
                f(*d);
            }
            for a in args {
                f(*a);
            }
        }
        Stmt::MakeClosure { dst, captures, .. } | Stmt::AsyncStart { dst, captures, .. } => {
            f(*dst);
            for c in captures {
                f(*c);
            }
        }
        Stmt::Panic { msg, .. } => f(*msg),
        Stmt::Await { dst, fut, .. } => {
            f(*dst);
            f(*fut);
        }
        Stmt::Ret { val } => {
            if let Some(v) = val {
                f(*v);
            }
        }
        Stmt::If { cond, .. } => f(*cond),
        Stmt::Loop { cond_slot, .. } => f(*cond_slot),
        Stmt::PollDispatch { .. } => {}
        Stmt::CheckFault
        | Stmt::TraceSite { .. }
        | Stmt::FuelTick { .. }
        | Stmt::CancelCheck
        | Stmt::GuardSite { .. }
        | Stmt::SetState { .. }
        | Stmt::PollReturn { .. }
        | Stmt::Break
        | Stmt::Continue => {}
    }
}

struct LoopScope {
    start: u32,
    slots: HashSet<Slot>,
}

struct SlotIntervals {
    pos: u32,
    intervals: Vec<Option<(u32, u32)>>,
    loops: Vec<LoopScope>,
}

impl SlotIntervals {
    fn new(nslots: usize) -> Self {
        SlotIntervals {
            pos: 0,
            intervals: vec![None; nslots],
            loops: Vec::new(),
        }
    }

    fn extend(&mut self, slot: Slot, lo: u32, hi: u32) {
        if let Some(entry) = self.intervals.get_mut(slot as usize) {
            match entry {
                Some((a, b)) => {
                    *a = (*a).min(lo);
                    *b = (*b).max(hi);
                }
                None => *entry = Some((lo, hi)),
            }
        }
    }

    fn touch(&mut self, slot: Slot) {
        let p = self.pos;
        self.extend(slot, p, p);
        if let Some(scope) = self.loops.last_mut() {
            scope.slots.insert(slot);
        }
    }

    fn close_loop(&mut self) {
        let end = self.pos;
        let scope = self.loops.pop().expect("loop scope");
        let start = scope.start;
        for slot in scope.slots {
            self.extend(slot, start, end);
            if let Some(parent) = self.loops.last_mut() {
                parent.slots.insert(slot);
            }
        }
    }

    fn walk_stmts(&mut self, stmts: &[Stmt]) {
        for stmt in stmts {
            self.walk_stmt(stmt);
        }
    }

    fn walk_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::If {
                cond,
                then_body,
                else_body,
            } => {
                self.pos += 1;
                self.touch(*cond);
                self.walk_stmts(then_body);
                self.walk_stmts(else_body);
            }
            Stmt::Loop {
                cond,
                cond_slot,
                body,
                update,
            } => {
                self.pos += 1;
                let start = self.pos;
                self.loops.push(LoopScope {
                    start,
                    slots: HashSet::new(),
                });
                self.walk_stmts(cond);
                self.touch(*cond_slot);
                self.walk_stmts(body);
                self.walk_stmts(update);
                self.close_loop();
            }
            Stmt::PollDispatch { blocks } => {
                self.pos += 1;
                let start = self.pos;
                self.loops.push(LoopScope {
                    start,
                    slots: HashSet::new(),
                });
                for block in blocks {
                    self.walk_stmts(block);
                }
                self.close_loop();
            }
            _ => {
                self.pos += 1;
                let mut slots = Vec::new();
                direct_slots(stmt, &mut |s| slots.push(s));
                for s in slots {
                    self.touch(s);
                }
            }
        }
    }
}

fn pool_key(wasm: WasmTy, owned: bool) -> usize {
    let base = match wasm {
        WasmTy::I32 => 0,
        WasmTy::I64 => 1,
        WasmTy::F32 => 2,
        WasmTy::F64 => 3,
    };
    base + if owned { 4 } else { 0 }
}

fn pool_wasm(key: usize) -> WasmTy {
    match key % 4 {
        0 => WasmTy::I32,
        1 => WasmTy::I64,
        2 => WasmTy::F32,
        _ => WasmTy::F64,
    }
}

/// Color the plan's non-parameter, non-state slots into a small set of wasm
/// locals by conservative live intervals over the structured statement tree.
/// Owned and borrowed slots never share a local, and persistent owned slots
/// (released at the frame exit sweep) stay live to the end.
fn color_slots(
    plan: &FuncPlan,
    slot_local: &mut [u32],
    base: u32,
    state_offsets: Option<&[Option<u32>]>,
) -> Vec<WasmTy> {
    let nslots = plan.slots.len();
    let mut intervals = SlotIntervals::new(nslots);
    intervals.walk_stmts(&plan.body);
    let end = intervals.pos;
    for (i, info) in plan.slots.iter().enumerate() {
        if info.persistent && info.owned && intervals.intervals[i].is_some() {
            intervals.intervals[i] = Some((0, end));
        }
    }
    let mut pools: [Vec<(u32, u32, Slot)>; 8] = std::array::from_fn(|_| Vec::new());
    for i in 0..nslots {
        if slot_local[i] != u32::MAX {
            continue;
        }
        if state_offsets.is_some_and(|offs| offs.get(i).is_some_and(|o| o.is_some())) {
            continue;
        }
        let info = &plan.slots[i];
        let range = match intervals.intervals[i] {
            Some(range) => Some(range),
            None if info.owned => Some((end.saturating_add(1), end.saturating_add(1))),
            None => None,
        };
        if let Some((start, hi)) = range {
            pools[pool_key(info.wasm, info.owned)].push((start, hi, i as Slot));
        }
    }
    let mut extra: Vec<WasmTy> = Vec::new();
    for (key, pool) in pools.iter_mut().enumerate() {
        pool.sort_by_key(|&(start, hi, _)| (start, hi));
        let mut colors: Vec<(u32, u32)> = Vec::new();
        let ty = pool_wasm(key);
        for &(start, hi, slot) in pool.iter() {
            let avail = colors.iter().position(|(last_end, _)| *last_end < start);
            let local = if let Some(ci) = avail {
                colors[ci].0 = hi;
                colors[ci].1
            } else {
                let local = base + extra.len() as u32;
                extra.push(ty);
                colors.push((hi, local));
                local
            };
            slot_local[slot as usize] = local;
        }
    }
    extra
}

// field placeholders added via patch below

fn emit_plan(env: &Env<'_>, plan: &FuncPlan) -> Result<Function, EmitFault> {
    match plan.kind {
        FuncKind::Poll => return emit_poll_plan(env, plan),
        FuncKind::Release => return emit_release_plan(env, plan),
        _ => {}
    }
    let (params, result) = plan_sig(plan)?;
    let nparams = params.len() as u32;
    let mut slot_local = vec![u32::MAX; plan.slots.len()];
    for (i, s) in plan.params.iter().enumerate() {
        if (*s as usize) >= slot_local.len() {
            return Err(EmitFault::new("plan param slot out of range"));
        }
        slot_local[*s as usize] = i as u32;
    }
    let extra = color_slots(plan, &mut slot_local, nparams + FIXED_LOCALS, None);
    let mut fe = FuncEmitter::new(env, params, result, plan.kind, extra);
    fe.slot_local = slot_local;
    fe.slot_wasm = plan.slots.iter().map(|s| s.wasm).collect();
    fe.slot_ty = plan.slots.iter().map(|s| s.ty).collect();
    fe.slot_owned = plan.slots.iter().map(|s| s.owned).collect();
    fe.owned_locals = fe.sweep_owned_locals();
    fe.ctrl.push(Ctrl::Exit);
    fe.ins(I::Block(BlockType::Empty));
    if let Some(fn_id) = plan.trace_fn {
        fe.ins(I::I32Const(fn_id as i32));
        fe.call_rt("rut_runtime_trace_push")?;
    }
    fe.nested(|fe| fe.emit_stmts(&plan.body))?;
    fe.ins(I::End);
    fe.ctrl.pop();
    // release every owned local left at return/fault (one per colored local)
    for i in 0..fe.owned_locals.len() {
        let local = fe.owned_locals[i];
        fe.ins(I::LocalGet(local));
        fe.call_rt("rut_runtime_value_release")?;
    }
    if plan.trace_fn.is_some() {
        fe.call_rt("rut_runtime_trace_pop")?;
    }
    fe.ins(I::LocalGet(fe.trap_local));
    fe.ins(I::If(BlockType::Result(fe.ret_wasm.valtype())));
    fe.ins(I::LocalGet(fe.trap_local));
    fe.call_rt("rut_runtime_fault_raise")?;
    match fe.ret_wasm {
        WasmTy::I32 => fe.ins(I::I32Const(0)),
        WasmTy::I64 => fe.ins(I::I64Const(0)),
        WasmTy::F32 => fe.ins(I::F32Const(0.0f32.into())),
        WasmTy::F64 => fe.ins(I::F64Const(0.0f64.into())),
    }
    fe.ins(I::Else);
    fe.ins(I::LocalGet(fe.ret_local));
    fe.ins(I::End);
    fe.ins(I::End);
    Ok(fe.finish())
}

impl<'e, 'a> FuncEmitter<'e, 'a> {
    fn emit_stmts(&mut self, stmts: &[Stmt]) -> Result<(), EmitFault> {
        for s in stmts {
            let mark = self.mark();
            let result = self.emit_stmt(s);
            self.reset(mark);
            result?;
        }
        Ok(())
    }

    fn emit_stmt(&mut self, stmt: &Stmt) -> Result<(), EmitFault> {
        match stmt {
            Stmt::ConstI32 { dst, val } => {
                self.release_slot_if_owned(*dst)?;
                self.ins(I::I32Const(*val));
                self.emit_slot_set_raw(*dst)?;
            }
            Stmt::ConstI64 { dst, val } => {
                self.release_slot_if_owned(*dst)?;
                self.ins(I::I64Const(*val));
                self.emit_slot_set_raw(*dst)?;
            }
            Stmt::ConstF32 { dst, val } => {
                self.release_slot_if_owned(*dst)?;
                self.ins(I::F32Const((*val).into()));
                self.emit_slot_set_raw(*dst)?;
            }
            Stmt::ConstF64 { dst, val } => {
                self.release_slot_if_owned(*dst)?;
                self.ins(I::F64Const((*val).into()));
                self.emit_slot_set_raw(*dst)?;
            }
            Stmt::ConstStr { dst, val } => {
                let addr = *self
                    .env
                    .ctx
                    .strings
                    .get(val.as_str())
                    .ok_or_else(|| EmitFault::new(format!("static string missing: {val}")))?;
                self.release_slot_if_owned(*dst)?;
                self.ins(I::I32Const(addr as i32));
                self.emit_slot_set_raw(*dst)?;
            }
            Stmt::Zero { dst } => {
                self.release_slot_if_owned(*dst)?;
                self.emit_zero_value(self.slot_wasm[*dst as usize]);
                self.emit_slot_set_raw(*dst)?;
            }
            Stmt::Clear { dst } => {
                self.emit_zero_value(self.slot_wasm[*dst as usize]);
                self.emit_slot_set_raw(*dst)?;
            }
            Stmt::RetainCopy { dst, src } => {
                self.release_slot_if_owned(*dst)?;
                self.emit_slot_get(*src)?;
                self.call_rt("rut_runtime_value_retain")?;
                self.emit_slot_set_raw(*dst)?;
            }
            Stmt::Move { dst, src } => {
                if dst != src {
                    self.release_slot_if_owned(*dst)?;
                    self.emit_slot_get_typed(*src, self.slot_wasm[*src as usize])?;
                    self.emit_slot_set_raw(*dst)?;
                    self.clear_slot_raw(*src)?;
                }
            }
            Stmt::IsZero { dst, src, invert } => {
                self.release_slot_if_owned(*dst)?;
                self.emit_slot_get_typed(*src, self.slot_wasm[*src as usize])?;
                match self.slot_wasm[*src as usize] {
                    WasmTy::I32 => {}
                    WasmTy::I64 => {
                        self.ins(I::I64Const(0));
                        self.ins(I::I64Eq);
                    }
                    _ => return Err(EmitFault::new("IsZero on non-integer slot")),
                }
                if self.slot_wasm[*src as usize] == WasmTy::I32 {
                    self.ins(I::I32Eqz);
                }
                if *invert {
                    self.ins(I::I32Eqz);
                }
                self.emit_slot_set_raw(*dst)?;
            }
            Stmt::Unary { dst, op, src, ty } => self.emit_unary(*dst, *op, *src, *ty)?,
            Stmt::Binary { dst, op, a, b, ty } => self.emit_binary(*dst, *op, *a, *b, *ty)?,
            Stmt::Eq {
                dst,
                mode,
                a,
                b,
                ty,
            } => self.emit_eq(*dst, *mode, *a, *b, *ty)?,
            Stmt::Cast { dst, from, to, src } => self.emit_cast(*dst, *from, *to, *src)?,
            Stmt::CastI64Low { dst, src } => {
                self.release_slot_if_owned(*dst)?;
                self.emit_slot_get_typed(*src, WasmTy::I64)?;
                self.ins(I::I32WrapI64);
                self.emit_slot_set_raw(*dst)?;
            }
            Stmt::CastI64High { dst, src } => {
                self.release_slot_if_owned(*dst)?;
                self.emit_slot_get_typed(*src, WasmTy::I64)?;
                self.ins(I::I64Const(32));
                self.ins(I::I64ShrU);
                self.ins(I::I32WrapI64);
                self.emit_slot_set_raw(*dst)?;
            }
            Stmt::TypeId { dst, ty } => {
                self.release_slot_if_owned(*dst)?;
                self.ins(I::I32Const(ty.as_bits() as i32));
                self.emit_slot_set_raw(*dst)?;
            }
            Stmt::MakeOpt { dst, opt_ty, src } => self.emit_make_opt(*dst, *opt_ty, *src)?,
            Stmt::DerefOpt { dst, opt_ty, src } => self.emit_deref_opt(*dst, *opt_ty, *src)?,
            Stmt::MakeRecord { dst, ty, fields } => self.emit_make_record(*dst, *ty, fields)?,
            Stmt::ArrayNew { dst, ty, cap } => {
                self.release_slot_if_owned(*dst)?;
                self.ins(I::I32Const(ty.as_bits() as i32));
                match cap {
                    Some(c) => {
                        self.emit_slot_get_typed(*c, WasmTy::I32)?;
                    }
                    None => {
                        self.ins(I::I32Const(0));
                    }
                }
                self.call_rt("rut_runtime_value_new_array")?;
                self.emit_slot_set_raw(*dst)?;
                self.check_fault()?;
            }
            Stmt::ArrayPush { arr, val, elem_ty } => {
                self.emit_slot_get_typed(*arr, WasmTy::I32)?;
                self.emit_bits_from_slot(*val, *elem_ty)?;
                self.call_rt("rut_runtime_value_array_push")?;
                self.ins(I::Drop);
                self.check_fault()?;
            }
            Stmt::ArrayLen { dst, arr, recv_ty } => {
                self.release_slot_if_owned(*dst)?;
                self.emit_slot_get_typed(*arr, WasmTy::I32)?;
                let name = match self.env.ctx.kind(*recv_ty) {
                    Some(TyKind::Str) => "rut_runtime_value_str_len",
                    Some(TyKind::Bytes) => "rut_runtime_value_bytes_len",
                    _ => "rut_runtime_value_array_len",
                };
                self.call_rt(name)?;
                self.emit_slot_set_raw(*dst)?;
            }
            Stmt::ArrayGet {
                dst,
                arr,
                idx,
                elem_ty,
            } => {
                self.emit_slot_get_typed(*arr, WasmTy::I32)?;
                self.emit_slot_get_typed(*idx, WasmTy::I32)?;
                self.call_rt("rut_runtime_value_array_get")?;
                let bits = self.tmp_i64();
                self.ins(I::LocalSet(bits));
                self.check_fault()?;
                self.emit_slot_from_bits(*dst, *elem_ty, bits, true)?;
            }
            Stmt::ArraySet {
                arr,
                idx,
                val,
                elem_ty,
            } => {
                self.emit_slot_get_typed(*arr, WasmTy::I32)?;
                self.emit_slot_get_typed(*idx, WasmTy::I32)?;
                let bits = self.tmp_i64();
                self.emit_bits_to_local(*val, *elem_ty, bits)?;
                if self.env.ctx.is_ref(*elem_ty) {
                    self.clear_slot_raw(*val)?;
                }
                self.ins(I::LocalGet(bits));
                self.call_rt("rut_runtime_value_array_set")?;
                self.check_fault()?;
            }
            Stmt::ArrayPop { dst, arr, elem_ty } => {
                self.emit_slot_get_typed(*arr, WasmTy::I32)?;
                self.call_rt("rut_runtime_value_array_pop")?;
                let bits = self.tmp_i64();
                self.ins(I::LocalSet(bits));
                self.check_fault()?;
                self.emit_slot_from_bits(*dst, *elem_ty, bits, false)?;
            }
            Stmt::ArraySlice { dst, arr, from, to } => {
                self.release_slot_if_owned(*dst)?;
                self.emit_slot_get_typed(*arr, WasmTy::I32)?;
                self.emit_slot_get_typed(*from, WasmTy::I32)?;
                self.emit_slot_get_typed(*to, WasmTy::I32)?;
                self.call_rt("rut_runtime_value_array_slice")?;
                self.emit_slot_set_raw(*dst)?;
                self.check_fault()?;
            }
            Stmt::MapNew { dst, ty, cap } => {
                self.release_slot_if_owned(*dst)?;
                self.ins(I::I32Const(ty.as_bits() as i32));
                match cap {
                    Some(slot) => self.emit_slot_get_typed(*slot, WasmTy::I32)?,
                    None => {
                        self.ins(I::I32Const(0));
                    }
                }
                self.call_rt("rut_runtime_value_map_new")?;
                self.emit_slot_set_raw(*dst)?;
                self.check_fault()?;
            }
            Stmt::MapPut {
                dst,
                map,
                key,
                val,
                key_ty,
                val_ty,
            } => {
                self.emit_slot_get_typed(*map, WasmTy::I32)?;
                let kb = self.tmp_i64();
                self.emit_bits_to_local(*key, *key_ty, kb)?;
                if self.env.ctx.is_ref(*key_ty) {
                    self.clear_slot_raw(*key)?;
                }
                let vb = self.tmp_i64();
                if let Some(v) = val {
                    self.emit_bits_to_local(*v, *val_ty, vb)?;
                    if self.env.ctx.is_ref(*val_ty) {
                        self.clear_slot_raw(*v)?;
                    }
                } else {
                    self.ins(I::I64Const(0));
                    self.ins(I::LocalSet(vb));
                }
                self.ins(I::LocalGet(kb));
                self.ins(I::LocalGet(vb));
                self.call_rt("rut_runtime_value_map_put")?;
                let res = self.tmp_i32();
                self.ins(I::LocalSet(res));
                self.check_fault()?;
                if let Some(d) = dst {
                    self.release_slot_if_owned(*d)?;
                    self.ins(I::LocalGet(res));
                    self.emit_slot_set_raw(*d)?;
                }
            }
            Stmt::MapGet {
                dst,
                map,
                key,
                val_ty,
                opt_ty,
            } => {
                self.emit_map_get(*dst, *map, *key, *val_ty, *opt_ty)?;
            }
            Stmt::MapHas { dst, map, key } => {
                let key_ty = self
                    .env
                    .ctx
                    .map_kv(self.slot_ty[*map as usize])
                    .map(|(k, _)| k)
                    .ok_or_else(|| EmitFault::new("MapHas on non-map"))?;
                self.emit_slot_get_typed(*map, WasmTy::I32)?;
                self.emit_bits_from_slot(*key, key_ty)?;
                self.call_rt("rut_runtime_value_map_has")?;
                self.release_slot_if_owned(*dst)?;
                self.emit_slot_set_raw(*dst)?;
            }
            Stmt::MapRemove { dst, map, key } => {
                let key_ty = self
                    .env
                    .ctx
                    .map_kv(self.slot_ty[*map as usize])
                    .map(|(k, _)| k)
                    .ok_or_else(|| EmitFault::new("MapRemove on non-map"))?;
                self.emit_slot_get_typed(*map, WasmTy::I32)?;
                self.emit_bits_from_slot(*key, key_ty)?;
                self.call_rt("rut_runtime_value_map_remove")?;
                self.release_slot_if_owned(*dst)?;
                self.emit_slot_set_raw(*dst)?;
            }
            Stmt::MapEntries {
                dst,
                map,
                map_ty,
                arr_ty,
            } => {
                self.emit_map_entries(*dst, *map, *map_ty, *arr_ty)?;
            }
            Stmt::MapEntryField {
                dst,
                pair,
                field,
                ty,
            } => {
                self.emit_map_entry_field(*dst, *pair, *field, *ty)?;
            }
            Stmt::Str {
                dst,
                op,
                recv,
                args,
                arg_ty,
            } => {
                self.emit_str_op(*dst, *op, *recv, args, *arg_ty)?;
            }
            Stmt::Bytes {
                dst,
                op,
                recv,
                args,
                arr_ty,
                tuple_ty,
            } => {
                self.emit_bytes_op(*dst, *op, *recv, args, *arr_ty, *tuple_ty)?;
            }
            Stmt::BytesIndex {
                dst,
                bytes,
                idx,
                elem_ty,
            } => {
                self.emit_bytes_index(*dst, *bytes, *idx, *elem_ty)?;
            }
            Stmt::OpaqueBox { dst, src, inner_ty } => {
                let bits = self.tmp_i64();
                self.emit_bits_to_local(*src, *inner_ty, bits)?;
                if self.env.ctx.is_ref(*inner_ty) {
                    self.clear_slot_raw(*src)?;
                }
                self.release_slot_if_owned(*dst)?;
                self.ins(I::LocalGet(bits));
                self.ins(I::I32Const(inner_ty.as_bits() as i32));
                self.call_rt("rut_runtime_value_opaque_box")?;
                self.emit_slot_set_raw(*dst)?;
            }
            Stmt::OpaqueDowncast { dst, src, want_ty } => {
                self.release_slot_if_owned(*dst)?;
                self.emit_slot_get_typed(*src, WasmTy::I32)?;
                self.ins(I::I32Const(want_ty.as_bits() as i32));
                self.call_rt("rut_runtime_value_opaque_downcast")?;
                self.emit_slot_set_raw(*dst)?;
            }
            Stmt::OpaqueUnwrap { dst, src, want_ty } => {
                self.emit_opaque_unwrap(*dst, *src, *want_ty)?;
            }
            Stmt::IntMethod {
                dst,
                method,
                ty,
                a,
                b,
                tuple_ty,
            } => {
                self.emit_int_method(*dst, *method, *ty, *a, *b, *tuple_ty)?;
            }
            Stmt::FloatMath {
                dst,
                name,
                args,
                prim_ty,
            } => {
                self.release_slot_if_owned(*dst)?;
                let ty = if matches!(self.env.ctx.kind(*prim_ty), Some(TyKind::Prim(PrimTy::F32))) {
                    WasmTy::F32
                } else {
                    WasmTy::F64
                };
                for a in args {
                    self.emit_slot_get_typed(*a, ty)?;
                }
                let idx = self.rt(name)?;
                self.ins(I::Call(idx));
                self.emit_slot_set_raw(*dst)?;
            }
            Stmt::Runtime(call) => {
                self.emit_runtime_call(call)?;
                if runtime_call_may_fault(call.name) {
                    self.check_fault()?;
                }
            }
            Stmt::Call {
                dst,
                body,
                args,
                ret_ty,
            } => {
                let fidx = *self
                    .env
                    .prog
                    .direct_funcs
                    .get(body)
                    .ok_or_else(|| EmitFault::new("direct call target missing"))?;
                let wasm_call = self.env.import_funcs + fidx as u32;
                // evaluate args on stack in order (owned moves); clear arg slots after call
                for a in args {
                    self.emit_slot_get_typed(*a, self.slot_wasm[*a as usize])?;
                }
                self.ins(I::Call(wasm_call));
                if let Some(d) = dst {
                    let tmp = self.tmp(self.slot_wasm[*d as usize]);
                    self.ins(I::LocalSet(tmp));
                    for a in args {
                        let mark = self.mark();
                        self.clear_slot_raw(*a)?;
                        self.reset(mark);
                    }
                    self.release_slot_if_owned(*d)?;
                    self.ins(I::LocalGet(tmp));
                    self.emit_slot_set_raw(*d)?;
                } else {
                    // returns i32 by our convention even for nil; drop it
                    for a in args {
                        let mark = self.mark();
                        self.clear_slot_raw(*a)?;
                        self.reset(mark);
                    }
                    self.ins(I::Drop);
                }
                self.check_fault()?;
                let _ = ret_ty;
            }
            Stmt::CallClosure {
                dst,
                callee,
                args,
                fn_ty,
            } => {
                self.emit_call_closure(*dst, *callee, args, *fn_ty)?;
            }
            Stmt::CallInterface {
                dst,
                slot,
                recv,
                args,
                ret_ty,
            } => {
                self.emit_call_interface(*dst, *slot, *recv, args, *ret_ty)?;
            }
            Stmt::HostCall {
                dst,
                binding_id,
                args,
                inner_ret_ty,
                is_async,
                ret_ty,
            } => {
                self.emit_host_call(*dst, *binding_id, args, *inner_ret_ty, *is_async, *ret_ty)?;
            }
            Stmt::MakeClosure {
                dst,
                table_index,
                captures,
                capture_tys,
                closure_ty,
            } => {
                self.emit_make_closure(*dst, *table_index, captures, capture_tys, *closure_ty)?;
            }
            Stmt::AsyncStart {
                dst,
                state_desc,
                poll_id,
                release_table,
                capture_fields,
                captures,
            } => {
                self.emit_async_start(
                    *dst,
                    *state_desc,
                    *poll_id,
                    *release_table,
                    capture_fields,
                    captures,
                )?;
            }
            Stmt::Panic { msg, trace_meta } => {
                self.emit_panic(*msg, *trace_meta)?;
            }
            Stmt::CheckFault => self.check_fault()?,
            Stmt::TraceSite { site } => {
                self.ins(I::I32Const(*site as i32));
                self.call_rt("rut_runtime_trace_site")?;
            }
            Stmt::FuelTick { cost } => self.emit_fuel_tick(*cost)?,
            Stmt::CancelCheck => self.emit_cancel_check()?,
            Stmt::GuardSite {
                span_start,
                span_end,
                trace_meta,
            } => {
                self.ins(I::I32Const(*span_start as i32));
                self.ins(I::LocalSet(self.guard_span_start_local));
                self.ins(I::I32Const(*span_end as i32));
                self.ins(I::LocalSet(self.guard_span_end_local));
                self.ins(I::I32Const(*trace_meta as i32));
                self.ins(I::LocalSet(self.guard_trace_local));
                self.ins(I::I32Const(*span_start as i32));
                self.ins(I::I32Const(*span_end as i32));
                self.ins(I::I32Const(*trace_meta as i32));
                self.call_rt("rut_runtime_site_set")?;
                self.ins(I::I32Const(*trace_meta as i32));
                self.call_rt("rut_runtime_trace_site")?;
            }
            Stmt::SetState { state } => {
                self.ins(I::LocalGet(self.state_ptr_local));
                self.ins(I::I32Const(*state as i32));
                self.ins(I::I32Store(MemArg {
                    offset: 0,
                    align: 2,
                    memory_index: 0,
                }));
            }
            Stmt::PollReturn { status } => {
                self.emit_poll_return(*status)?;
            }
            Stmt::PollDispatch { blocks } => {
                self.emit_poll_dispatch(blocks)?;
            }
            Stmt::Await { dst, fut, elem_ty } => {
                self.emit_await(*dst, *fut, *elem_ty)?;
            }
            Stmt::Ret { val } => {
                self.emit_ret(*val)?;
            }
            Stmt::If {
                cond,
                then_body,
                else_body,
            } => {
                self.emit_slot_get_typed(*cond, WasmTy::I32)?;
                self.ins(I::If(BlockType::Empty));
                self.ctrl.push(Ctrl::If);
                self.nested(|this| this.emit_stmts(then_body))?;
                if !else_body.is_empty() {
                    self.ins(I::Else);
                    self.nested(|this| this.emit_stmts(else_body))?;
                }
                self.ins(I::End);
                self.ctrl.pop();
            }
            Stmt::Loop {
                cond,
                cond_slot,
                body,
                update,
            } => {
                self.ins(I::Block(BlockType::Empty));
                self.ctrl.push(Ctrl::BreakBlock);
                self.ins(I::Loop(BlockType::Empty));
                self.ctrl.push(Ctrl::Loop);
                self.emit_stmts(cond)?;
                self.emit_slot_get_typed(*cond_slot, WasmTy::I32)?;
                self.ins(I::I32Eqz);
                let depth = self.depth_to(Ctrl::BreakBlock)?;
                self.ins(I::BrIf(depth));
                // body's `continue` must resume at the update, not the head
                self.ins(I::Block(BlockType::Empty));
                self.ctrl.push(Ctrl::ContinueBlock);
                self.nested(|this| this.emit_stmts(body))?;
                self.ins(I::End);
                self.ctrl.pop();
                self.emit_stmts(update)?;
                let d = self.depth_to(Ctrl::Loop)?;
                self.ins(I::Br(d));
                self.ins(I::End);
                self.ctrl.pop();
                self.ins(I::End);
                self.ctrl.pop();
            }
            Stmt::Break => {
                let d = self.depth_to(Ctrl::BreakBlock)?;
                self.ins(I::Br(d));
            }
            Stmt::Continue => {
                let d = match self.depth_to(Ctrl::ContinueBlock) {
                    Ok(d) => d,
                    Err(_) => self.depth_to(Ctrl::Loop)?,
                };
                self.ins(I::Br(d));
            }
        }
        Ok(())
    }

    fn emit_poll_return(&mut self, status: i32) -> Result<(), EmitFault> {
        if self.poll_traced {
            self.call_rt("rut_runtime_trace_pop")?;
        }
        // Release non-state owned locals still held as the poll invocation
        // exits (state fields are owned by the state release thunk).
        for i in 0..self.owned_locals.len() {
            let local = self.owned_locals[i];
            self.ins(I::LocalGet(local));
            self.call_rt("rut_runtime_value_release")?;
        }
        self.ins(I::I32Const(status));
        self.ins(I::Return);
        Ok(())
    }

    fn emit_zero_value(&mut self, ty: WasmTy) {
        match ty {
            WasmTy::I32 => self.ins(I::I32Const(0)),
            WasmTy::I64 => self.ins(I::I64Const(0)),
            WasmTy::F32 => self.ins(I::F32Const(0.0f32.into())),
            WasmTy::F64 => self.ins(I::F64Const(0.0f64.into())),
        }
    }

    fn emit_ret(&mut self, val: Option<Slot>) -> Result<(), EmitFault> {
        match val {
            Some(v) => {
                self.emit_slot_get_typed(v, self.slot_wasm[v as usize])?;
                self.ins(I::LocalSet(self.ret_local));
                if self.slot_owned[v as usize] {
                    self.clear_slot_raw(v)?;
                }
            }
            None => {
                self.emit_zero_value(self.ret_wasm);
                self.ins(I::LocalSet(self.ret_local));
            }
        }
        let depth = self.depth_to(Ctrl::Exit)?;
        self.ins(I::Br(depth));
        Ok(())
    }
}

impl<'e, 'a> FuncEmitter<'e, 'a> {
    fn emit_value_to_bits(&mut self, ty: TypeId) -> Result<(), EmitFault> {
        if self.env.ctx.is_ref(ty) {
            self.ins(I::I64ExtendI32U);
            return Ok(());
        }
        match self.env.ctx.kind(ty) {
            Some(TyKind::Prim(PrimTy::I64)) | Some(TyKind::Prim(PrimTy::U64)) => {}
            Some(TyKind::Prim(PrimTy::F32)) => {
                self.ins(I::I32ReinterpretF32);
                self.ins(I::I64ExtendI32U);
            }
            Some(TyKind::Prim(PrimTy::F64)) => {
                self.ins(I::I64ReinterpretF64);
            }
            Some(TyKind::Prim(PrimTy::I8))
            | Some(TyKind::Prim(PrimTy::I16))
            | Some(TyKind::Prim(PrimTy::I32)) => {
                self.ins(I::I64ExtendI32S);
            }
            Some(TyKind::Prim(_)) => {
                self.ins(I::I64ExtendI32U);
            }
            _ => {
                self.ins(I::I64ExtendI32U);
            }
        }
        Ok(())
    }

    fn emit_bits_from_slot(&mut self, slot: Slot, ty: TypeId) -> Result<(), EmitFault> {
        self.emit_slot_get_typed(slot, self.slot_wasm[slot as usize])?;
        self.emit_value_to_bits(ty)
    }

    fn emit_bits_to_local(&mut self, slot: Slot, ty: TypeId, dst: u32) -> Result<(), EmitFault> {
        self.emit_bits_from_slot(slot, ty)?;
        self.ins(I::LocalSet(dst));
        Ok(())
    }

    fn emit_slot_from_bits(
        &mut self,
        dst: Slot,
        ty: TypeId,
        bits: u32,
        retain_ref: bool,
    ) -> Result<(), EmitFault> {
        self.release_slot_if_owned(dst)?;
        if self.env.ctx.is_ref(ty) {
            self.ins(I::LocalGet(bits));
            self.ins(I::I32WrapI64);
            if retain_ref {
                self.call_rt("rut_runtime_value_retain")?;
            }
            self.emit_slot_set_raw(dst)?;
            return Ok(());
        }
        match self.env.ctx.kind(ty) {
            Some(TyKind::Prim(PrimTy::Bool)) => {
                self.ins(I::LocalGet(bits));
                self.ins(I::I32WrapI64);
                self.ins(I::I32Const(0));
                self.ins(I::I32Ne);
            }
            Some(TyKind::Prim(PrimTy::I8)) => {
                self.ins(I::LocalGet(bits));
                self.ins(I::I32WrapI64);
                self.ins(I::I32Extend8S);
            }
            Some(TyKind::Prim(PrimTy::I16)) => {
                self.ins(I::LocalGet(bits));
                self.ins(I::I32WrapI64);
                self.ins(I::I32Extend16S);
            }
            Some(TyKind::Prim(PrimTy::U8)) => {
                self.ins(I::LocalGet(bits));
                self.ins(I::I32WrapI64);
                self.ins(I::I32Const(0xff));
                self.ins(I::I32And);
            }
            Some(TyKind::Prim(PrimTy::U16)) => {
                self.ins(I::LocalGet(bits));
                self.ins(I::I32WrapI64);
                self.ins(I::I32Const(0xffff));
                self.ins(I::I32And);
            }
            Some(TyKind::Prim(PrimTy::I32)) | Some(TyKind::Prim(PrimTy::U32)) => {
                self.ins(I::LocalGet(bits));
                self.ins(I::I32WrapI64);
            }
            Some(TyKind::Prim(PrimTy::I64)) | Some(TyKind::Prim(PrimTy::U64)) => {
                self.ins(I::LocalGet(bits));
            }
            Some(TyKind::Prim(PrimTy::F32)) => {
                self.ins(I::LocalGet(bits));
                self.ins(I::I32WrapI64);
                self.ins(I::F32ReinterpretI32);
            }
            Some(TyKind::Prim(PrimTy::F64)) => {
                self.ins(I::LocalGet(bits));
                self.ins(I::F64ReinterpretI64);
            }
            _ => {
                self.ins(I::LocalGet(bits));
                self.ins(I::I32WrapI64);
            }
        }
        self.emit_slot_set_raw(dst)
    }

    fn emit_runtime_call(&mut self, call: &RuntimeCall) -> Result<(), EmitFault> {
        for a in &call.args {
            match a {
                RArg::Raw(slot) => {
                    self.emit_slot_get_typed(*slot, self.slot_wasm[*slot as usize])?;
                }
                RArg::Bits(slot, ty) => {
                    self.emit_bits_from_slot(*slot, *ty)?;
                }
                RArg::I32(v) => {
                    self.ins(I::I32Const(*v));
                }
                RArg::I64(v) => {
                    self.ins(I::I64Const(*v));
                }
                RArg::Desc(ty) => {
                    self.ins(I::I32Const(ty.as_bits() as i32));
                }
                RArg::BitsFromI32(slot, ty) => {
                    self.emit_slot_get_typed(*slot, WasmTy::I32)?;
                    if self.env.ctx.is_ref(*ty) {
                        self.ins(I::I64ExtendI32U);
                    } else {
                        match self.env.ctx.kind(*ty) {
                            Some(TyKind::Prim(PrimTy::I8))
                            | Some(TyKind::Prim(PrimTy::I16))
                            | Some(TyKind::Prim(PrimTy::I32)) => {
                                self.ins(I::I64ExtendI32S);
                            }
                            _ => {
                                self.ins(I::I64ExtendI32U);
                            }
                        }
                    }
                }
            }
        }
        let fidx = self.rt(call.name)?;
        self.ins(I::Call(fidx));
        let exp = runtime_export(call.name)
            .ok_or_else(|| EmitFault::new(format!("runtime call export missing: {}", call.name)))?;
        let ret_wasm = exp.sig.ret.map(val_to_wasm).transpose()?;
        match call.dst {
            Some((dst, kind)) => {
                let rw = match kind {
                    RetKind::Bits(_) | RetKind::BorrowedBits(_) => WasmTy::I64,
                    RetKind::Raw | RetKind::OwnedHandle | RetKind::Scalar(_) => {
                        ret_wasm.unwrap_or(WasmTy::I32)
                    }
                };
                let tmp = self.tmp(rw);
                self.ins(I::LocalSet(tmp));
                match kind {
                    RetKind::Raw | RetKind::OwnedHandle => {
                        self.release_slot_if_owned(dst)?;
                        self.ins(I::LocalGet(tmp));
                        self.emit_slot_set_raw(dst)?;
                    }
                    RetKind::Bits(ty) => match rw {
                        WasmTy::I64 => self.emit_slot_from_bits(dst, ty, tmp, false)?,
                        WasmTy::I32 => {
                            self.release_slot_if_owned(dst)?;
                            self.ins(I::LocalGet(tmp));
                            self.emit_slot_set_raw(dst)?;
                        }
                        _ => return Err(EmitFault::new("Bits result type mismatch")),
                    },
                    RetKind::BorrowedBits(ty) => {
                        if rw != WasmTy::I64 {
                            return Err(EmitFault::new("BorrowedBits result type mismatch"));
                        }
                        self.emit_slot_from_bits(dst, ty, tmp, true)?;
                    }
                    RetKind::Scalar(ty) => {
                        self.release_slot_if_owned(dst)?;
                        match self.slot_wasm[dst as usize] {
                            WasmTy::I32 => {
                                self.ins(I::LocalGet(tmp));
                                if matches!(self.env.ctx.kind(ty), Some(TyKind::Prim(PrimTy::Bool)))
                                {
                                    self.ins(I::I32Const(0));
                                    self.ins(I::I32Ne);
                                }
                                self.emit_slot_set_raw(dst)?;
                            }
                            WasmTy::I64 => {
                                self.ins(I::LocalGet(tmp));
                                match self.env.ctx.kind(ty) {
                                    Some(TyKind::Prim(PrimTy::I64)) => {
                                        self.ins(I::I64ExtendI32S);
                                    }
                                    _ => {
                                        self.ins(I::I64ExtendI32U);
                                    }
                                }
                                self.emit_slot_set_raw(dst)?;
                            }
                            _ => {
                                return Err(EmitFault::new("Scalar result to non-int slot"));
                            }
                        }
                    }
                }
            }
            None => {
                if ret_wasm.is_some() {
                    self.ins(I::Drop);
                }
            }
        }
        Ok(())
    }

    fn emit_make_opt(&mut self, dst: Slot, opt_ty: TypeId, src: Slot) -> Result<(), EmitFault> {
        let elem = self
            .env
            .ctx
            .opt_elem(opt_ty)
            .ok_or_else(|| EmitFault::new("MakeOpt on non-opt type"))?;
        let bits = self.tmp_i64();
        self.emit_bits_to_local(src, elem, bits)?;
        if self.env.ctx.is_ref(elem) {
            self.clear_slot_raw(src)?;
        }
        self.release_slot_if_owned(dst)?;
        self.ins(I::I32Const(opt_ty.as_bits() as i32));
        self.ins(I::LocalGet(bits));
        self.call_rt("rut_runtime_value_new_opt")?;
        self.emit_slot_set_raw(dst)?;
        self.check_fault()?;
        Ok(())
    }

    fn emit_deref_opt(&mut self, dst: Slot, opt_ty: TypeId, src: Slot) -> Result<(), EmitFault> {
        let elem = self
            .env
            .ctx
            .opt_elem(opt_ty)
            .ok_or_else(|| EmitFault::new("DerefOpt on non-opt type"))?;
        let handle = self.tmp_i32();
        self.emit_slot_get_typed(src, WasmTy::I32)?;
        self.ins(I::LocalSet(handle));
        self.ins(I::LocalGet(handle));
        self.ins(I::I32Eqz);
        self.ins(I::If(BlockType::Empty));
        self.ctrl.push(Ctrl::If);
        self.raise_fault_branch(TrapKind::NilDeref.as_u32(), "nil dereference", 0)?;
        self.ins(I::End);
        self.ctrl.pop();
        if self.env.ctx.is_ref(elem) {
            // If the handle is an Opt cell (kind 14), use its inner;
            // otherwise it is a flattened raw payload (reflect rows).
            let kind = self.tmp_i32();
            self.ins(I::LocalGet(handle));
            self.ins(I::I32Load(MemArg {
                offset: 12,
                align: 2,
                memory_index: 0,
            }));
            self.ins(I::LocalSet(kind));
            let inner = self.tmp_i32();
            self.ins(I::LocalGet(kind));
            self.ins(I::I32Const(14));
            self.ins(I::I32Eq);
            self.ins(I::If(BlockType::Empty));
            self.ins(I::LocalGet(handle));
            self.call_rt("rut_runtime_value_opt_inner")?;
            self.ins(I::I32WrapI64);
            self.ins(I::LocalSet(inner));
            self.ins(I::Else);
            self.ins(I::LocalGet(handle));
            self.ins(I::LocalSet(inner));
            self.ins(I::End);
            self.release_slot_if_owned(dst)?;
            self.ins(I::LocalGet(inner));
            self.call_rt("rut_runtime_value_retain")?;
            self.emit_slot_set_raw(dst)?;
        } else {
            self.ins(I::LocalGet(handle));
            self.call_rt("rut_runtime_value_opt_inner")?;
            let bits = self.tmp_i64();
            self.ins(I::LocalSet(bits));
            self.emit_slot_from_bits(dst, elem, bits, false)?;
        }
        Ok(())
    }

    fn emit_make_record(
        &mut self,
        dst: Slot,
        ty: TypeId,
        fields: &[Slot],
    ) -> Result<(), EmitFault> {
        let field_tys = self
            .env
            .ctx
            .struct_fields(ty)
            .ok_or_else(|| EmitFault::new("MakeRecord on non-record type"))?;
        if field_tys.len() != fields.len() {
            return Err(EmitFault::new(format!(
                "record field arity mismatch: descriptor {} vs {} values",
                field_tys.len(),
                fields.len()
            )));
        }
        let rec = self.tmp_i32();
        self.ins(I::I32Const(ty.as_bits() as i32));
        self.call_rt("rut_runtime_value_new")?;
        self.check_fault()?;
        self.ins(I::LocalSet(rec));
        for (i, (f, fty)) in fields.iter().zip(field_tys.iter()).enumerate() {
            let mark = self.mark();
            let bits = self.tmp_i64();
            self.emit_bits_to_local(*f, *fty, bits)?;
            if self.env.ctx.is_ref(*fty) {
                self.clear_slot_raw(*f)?;
            }
            self.ins(I::LocalGet(rec));
            self.ins(I::I32Const(i as i32));
            self.ins(I::LocalGet(bits));
            self.ins(I::I32Const(fty.as_bits() as i32));
            self.call_rt("rut_runtime_value_field_set")?;
            self.ins(I::Drop);
            self.reset(mark);
        }
        self.release_slot_if_owned(dst)?;
        self.ins(I::LocalGet(rec));
        self.emit_slot_set_raw(dst)?;
        Ok(())
    }

    fn emit_map_get(
        &mut self,
        dst: Slot,
        map: Slot,
        key: Slot,
        val_ty: TypeId,
        opt_ty: TypeId,
    ) -> Result<(), EmitFault> {
        let key_ty = self
            .env
            .ctx
            .map_kv(self.slot_ty[map as usize])
            .map(|(k, _)| k)
            .unwrap_or(TY_NIL);
        let ptr = self.tmp_i32();
        self.ins(I::I32Const(8));
        self.call_rt("rut_runtime_temp_alloc")?;
        self.ins(I::LocalSet(ptr));
        self.emit_slot_get_typed(map, WasmTy::I32)?;
        self.emit_bits_from_slot(key, key_ty)?;
        self.ins(I::LocalGet(ptr));
        self.call_rt("rut_runtime_value_map_get")?;
        let found = self.tmp_i32();
        self.ins(I::LocalSet(found));
        self.check_fault()?;
        let val_bits = self.tmp_i64();
        self.ins(I::LocalGet(ptr));
        self.ins(I::I64Load(MemArg {
            offset: 0,
            align: 3,
            memory_index: 0,
        }));
        self.ins(I::LocalSet(val_bits));
        self.ins(I::LocalGet(ptr));
        self.call_rt("rut_runtime_temp_free")?;
        self.ins(I::Drop);
        self.release_slot_if_owned(dst)?;
        self.ins(I::I32Const(0));
        self.emit_slot_set_raw(dst)?;
        self.ins(I::LocalGet(found));
        self.ins(I::If(BlockType::Empty));
        if val_ty == TY_NIL {
            // unit map: both present and absent lookups answer nil
        } else if self.env.ctx.is_ref(val_ty) {
            let retained = self.tmp_i32();
            self.ins(I::LocalGet(val_bits));
            self.ins(I::I32WrapI64);
            self.call_rt("rut_runtime_value_retain")?;
            self.ins(I::LocalSet(retained));
            self.ins(I::I32Const(opt_ty.as_bits() as i32));
            self.ins(I::LocalGet(retained));
            self.ins(I::I64ExtendI32U);
            self.call_rt("rut_runtime_value_new_opt")?;
            self.emit_slot_set_raw(dst)?;
        } else {
            self.ins(I::I32Const(opt_ty.as_bits() as i32));
            self.ins(I::LocalGet(val_bits));
            self.call_rt("rut_runtime_value_new_opt")?;
            self.emit_slot_set_raw(dst)?;
        }
        self.ins(I::End);
        Ok(())
    }

    fn emit_map_entries(
        &mut self,
        dst: Slot,
        map: Slot,
        map_ty: TypeId,
        arr_ty: TypeId,
    ) -> Result<(), EmitFault> {
        let map_h = self.tmp_i32();
        self.emit_slot_get_typed(map, WasmTy::I32)?;
        self.call_rt("rut_runtime_value_retain")?;
        self.ins(I::LocalSet(map_h));
        let box_h = self.tmp_i32();
        self.ins(I::LocalGet(map_h));
        self.ins(I::I64ExtendI32U);
        self.ins(I::I32Const(map_ty.as_bits() as i32));
        self.call_rt("rut_runtime_value_opaque_box")?;
        self.ins(I::LocalSet(box_h));
        let entries = self.tmp_i32();
        self.ins(I::LocalGet(box_h));
        self.call_rt("rut_runtime_reflect_value_entries")?;
        self.ins(I::LocalSet(entries));
        self.ins(I::LocalGet(box_h));
        self.call_rt("rut_runtime_value_release")?;
        self.ins(I::LocalGet(entries));
        self.ins(I::I32Eqz);
        self.ins(I::If(BlockType::Empty));
        self.ctrl.push(Ctrl::If);
        self.raise_fault_branch(TrapKind::Invalid.as_u32(), "map entries unavailable", 0)?;
        self.ins(I::End);
        self.ctrl.pop();
        let opt = self.tmp_i32();
        self.ins(I::LocalGet(entries));
        self.ins(I::I32Const(arr_ty.as_bits() as i32));
        self.call_rt("rut_runtime_value_opaque_downcast")?;
        self.ins(I::LocalSet(opt));
        self.ins(I::LocalGet(entries));
        self.call_rt("rut_runtime_value_release")?;
        self.ins(I::LocalGet(opt));
        self.ins(I::I32Eqz);
        self.ins(I::If(BlockType::Empty));
        self.ctrl.push(Ctrl::If);
        self.raise_fault_branch(TrapKind::Invalid.as_u32(), "map entries unavailable", 0)?;
        self.ins(I::End);
        self.ctrl.pop();
        let bits = self.tmp_i64();
        self.ins(I::LocalGet(opt));
        self.call_rt("rut_runtime_value_opt_inner")?;
        self.ins(I::LocalSet(bits));
        let arr_h = self.tmp_i32();
        if self.env.ctx.is_ref(arr_ty) {
            self.ins(I::LocalGet(bits));
            self.ins(I::I32WrapI64);
            self.call_rt("rut_runtime_value_retain")?;
            self.ins(I::LocalSet(arr_h));
        } else {
            self.ins(I::LocalGet(bits));
            self.ins(I::I32WrapI64);
            self.ins(I::LocalSet(arr_h));
        }
        self.ins(I::LocalGet(opt));
        self.call_rt("rut_runtime_value_release")?;
        self.release_slot_if_owned(dst)?;
        self.ins(I::LocalGet(arr_h));
        self.emit_slot_set_raw(dst)?;
        Ok(())
    }

    fn emit_map_entry_field(
        &mut self,
        dst: Slot,
        pair: Slot,
        field: u32,
        ty: TypeId,
    ) -> Result<(), EmitFault> {
        let pair_h = self.tmp_i32();
        self.emit_slot_get_typed(pair, WasmTy::I32)?;
        self.ins(I::LocalSet(pair_h));
        let vrec = self.tmp_i32();
        self.ins(I::LocalGet(pair_h));
        self.ins(I::I32Const(field as i32));
        self.call_rt("rut_runtime_value_field_get")?;
        self.ins(I::I32WrapI64);
        self.ins(I::LocalSet(vrec));
        let box_h = self.tmp_i32();
        self.ins(I::LocalGet(vrec));
        self.ins(I::I32Const(0));
        self.call_rt("rut_runtime_value_field_get")?;
        self.ins(I::I32WrapI64);
        self.ins(I::LocalSet(box_h));
        let opt = self.tmp_i32();
        self.ins(I::LocalGet(box_h));
        self.ins(I::I32Const(ty.as_bits() as i32));
        self.call_rt("rut_runtime_value_opaque_downcast")?;
        self.ins(I::LocalSet(opt));
        self.ins(I::LocalGet(opt));
        self.ins(I::I32Eqz);
        self.ins(I::If(BlockType::Empty));
        self.ctrl.push(Ctrl::If);
        self.raise_fault_branch(TrapKind::Invalid.as_u32(), "map entry box mismatch", 0)?;
        self.ins(I::End);
        self.ctrl.pop();
        let bits = self.tmp_i64();
        self.ins(I::LocalGet(opt));
        self.call_rt("rut_runtime_value_opt_inner")?;
        self.ins(I::LocalSet(bits));
        if self.env.ctx.is_ref(ty) {
            let h = self.tmp_i32();
            self.ins(I::LocalGet(bits));
            self.ins(I::I32WrapI64);
            self.call_rt("rut_runtime_value_retain")?;
            self.ins(I::LocalSet(h));
            self.ins(I::LocalGet(opt));
            self.call_rt("rut_runtime_value_release")?;
            self.ins(I::LocalGet(h));
            self.ins(I::I64ExtendI32U);
            self.ins(I::LocalSet(bits));
        } else {
            self.ins(I::LocalGet(opt));
            self.call_rt("rut_runtime_value_release")?;
        }
        self.emit_slot_from_bits(dst, ty, bits, false)?;
        Ok(())
    }

    fn emit_make_closure(
        &mut self,
        dst: Slot,
        table_index: u32,
        captures: &[Slot],
        capture_tys: &[TypeId],
        closure_ty: TypeId,
    ) -> Result<(), EmitFault> {
        let field_tys = self
            .env
            .ctx
            .struct_fields(closure_ty)
            .or_else(|| Some(Vec::new()))
            .unwrap_or_default();
        let _ = field_tys;
        let rec = self.tmp_i32();
        self.ins(I::I32Const(closure_ty.as_bits() as i32));
        self.call_rt("rut_runtime_value_new")?;
        self.check_fault()?;
        self.ins(I::LocalSet(rec));
        // field 0 = table index (u32)
        self.ins(I::LocalGet(rec));
        self.ins(I::I32Const(0));
        self.ins(I::I64Const(table_index as i64));
        self.ins(I::I32Const(TY_U32.as_bits() as i32));
        self.call_rt("rut_runtime_value_field_set")?;
        self.ins(I::Drop);
        for (i, (cap, cell_ty)) in captures.iter().zip(capture_tys.iter()).enumerate() {
            self.ins(I::LocalGet(rec));
            self.ins(I::I32Const((i + 1) as i32));
            // retain the parent cell and store it into the closure field
            self.emit_slot_get_typed(*cap, WasmTy::I32)?;
            self.call_rt("rut_runtime_value_retain")?;
            self.ins(I::I64ExtendI32U);
            self.ins(I::I32Const(cell_ty.as_bits() as i32));
            self.call_rt("rut_runtime_value_field_set")?;
            self.ins(I::Drop);
        }
        self.release_slot_if_owned(dst)?;
        self.ins(I::LocalGet(rec));
        self.emit_slot_set_raw(dst)?;
        Ok(())
    }

    fn emit_panic(&mut self, msg: Slot, trace_meta: u32) -> Result<(), EmitFault> {
        let ptr = self.tmp_i32();
        let len = self.tmp_i32();
        self.emit_slot_get_typed(msg, WasmTy::I32)?;
        self.call_rt("rut_runtime_str_ptr")?;
        self.ins(I::LocalSet(ptr));
        self.emit_slot_get_typed(msg, WasmTy::I32)?;
        self.call_rt("rut_runtime_str_byte_len")?;
        self.ins(I::LocalSet(len));
        self.ins(I::I32Const(TrapKind::Panic.as_u32() as i32));
        self.ins(I::LocalGet(ptr));
        self.ins(I::LocalGet(len));
        self.ins(I::LocalGet(self.guard_span_start_local));
        self.ins(I::LocalGet(self.guard_span_end_local));
        if trace_meta != 0 {
            self.ins(I::I32Const(trace_meta as i32));
        } else {
            self.ins(I::LocalGet(self.guard_trace_local));
        }
        self.call_rt("rut_runtime_fault_new")?;
        self.ins(I::LocalSet(self.trap_local));
        let depth = self.depth_to(Ctrl::Exit)?;
        self.ins(I::Br(depth));
        Ok(())
    }
}

impl<'e, 'a> FuncEmitter<'e, 'a> {
    fn emit_fault_if(&mut self, kind: u32, msg: &str) -> Result<(), EmitFault> {
        // condition i32 on stack
        self.ins(I::If(BlockType::Empty));
        self.ctrl.push(Ctrl::If);
        self.raise_fault_branch(kind, msg, 0)?;
        self.ins(I::End);
        self.ctrl.pop();
        Ok(())
    }

    fn emit_unary(&mut self, dst: Slot, op: UnOp, src: Slot, ty: TypeId) -> Result<(), EmitFault> {
        match op {
            UnOp::Not => {
                self.release_slot_if_owned(dst)?;
                let k = self.env.ctx.kind(ty).cloned();
                match k {
                    Some(TyKind::Prim(p)) if p.is_int() && !matches!(p, PrimTy::Bool) => {
                        self.emit_slot_get_typed(src, self.slot_wasm[src as usize])?;
                        if self.slot_wasm[src as usize] == WasmTy::I32 {
                            self.ins(I::I32Const(-1));
                            self.ins(I::I32Xor);
                        } else {
                            self.ins(I::I64Const(-1));
                            self.ins(I::I64Xor);
                        }
                        self.emit_slot_set_raw(dst)?;
                    }
                    _ => {
                        self.emit_slot_get_typed(src, WasmTy::I32)?;
                        self.ins(I::I32Eqz);
                        self.emit_slot_set_raw(dst)?;
                    }
                }
            }
            UnOp::Neg => {
                match self.env.ctx.kind(ty).cloned() {
                    Some(TyKind::Prim(PrimTy::F32)) => {
                        self.release_slot_if_owned(dst)?;
                        self.emit_slot_get_typed(src, WasmTy::F32)?;
                        self.ins(I::F32Neg);
                        self.emit_slot_set_raw(dst)?;
                    }
                    Some(TyKind::Prim(PrimTy::F64)) => {
                        self.release_slot_if_owned(dst)?;
                        self.emit_slot_get_typed(src, WasmTy::F64)?;
                        self.ins(I::F64Neg);
                        self.emit_slot_set_raw(dst)?;
                    }
                    Some(TyKind::Prim(p)) if p.is_int() => {
                        let v = self.tmp_i64();
                        self.emit_bits_to_local(src, ty, v)?;
                        if p.is_unsigned() {
                            // any nonzero unsigned negation overflows
                            self.ins(I::LocalGet(v));
                            self.ins(I::I64Const(0));
                            self.ins(I::I64Ne);
                            self.emit_fault_if(TrapKind::Overflow.as_u32(), "negate overflow")?;
                            let zero = self.tmp_i64();
                            self.ins(I::I64Const(0));
                            self.ins(I::LocalSet(zero));
                            self.emit_slot_from_bits(dst, ty, zero, false)?;
                        } else {
                            let min = match p {
                                PrimTy::I8 => i8::MIN as i64,
                                PrimTy::I16 => i16::MIN as i64,
                                PrimTy::I32 => i32::MIN as i64,
                                _ => i64::MIN,
                            };
                            self.ins(I::LocalGet(v));
                            self.ins(I::I64Const(min));
                            self.ins(I::I64Eq);
                            self.emit_fault_if(TrapKind::Overflow.as_u32(), "negate overflow")?;
                            let r = self.tmp_i64();
                            self.ins(I::I64Const(0));
                            self.ins(I::LocalGet(v));
                            self.ins(I::I64Sub);
                            self.ins(I::LocalSet(r));
                            self.emit_slot_from_bits(dst, ty, r, false)?;
                        }
                    }
                    _ => return Err(EmitFault::new("unary neg on non-numeric type")),
                }
            }
        }
        Ok(())
    }

    fn emit_binary(
        &mut self,
        dst: Slot,
        op: BinOp,
        a: Slot,
        b: Slot,
        ty: TypeId,
    ) -> Result<(), EmitFault> {
        match op {
            BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge => {
                let p = match self.env.ctx.prim(ty) {
                    Some(p) => p,
                    None => return Err(EmitFault::new("comparison on non-primitive")),
                };
                self.release_slot_if_owned(dst)?;
                self.emit_slot_get_typed(a, self.slot_wasm[a as usize])?;
                self.emit_slot_get_typed(b, self.slot_wasm[b as usize])?;
                let i = match (p, op) {
                    (PrimTy::F32 | PrimTy::F64, BinOp::Lt) => I::F64Lt,
                    _ => I::Nop,
                };
                // select instruction directly for float/int
                match p {
                    PrimTy::F32 | PrimTy::F64 => match op {
                        BinOp::Lt => self.ins(if p == PrimTy::F32 { I::F32Lt } else { I::F64Lt }),
                        BinOp::Gt => self.ins(if p == PrimTy::F32 { I::F32Gt } else { I::F64Gt }),
                        BinOp::Le => self.ins(if p == PrimTy::F32 { I::F32Le } else { I::F64Le }),
                        BinOp::Ge => self.ins(if p == PrimTy::F32 { I::F32Ge } else { I::F64Ge }),
                        _ => unreachable!(),
                    },
                    _ => {
                        let uns = p.is_unsigned();
                        let wide = self.slot_wasm[a as usize] == WasmTy::I64;
                        let ins = match (wide, uns, op) {
                            (false, false, BinOp::Lt) => I::I32LtS,
                            (false, false, BinOp::Gt) => I::I32GtS,
                            (false, false, BinOp::Le) => I::I32LeS,
                            (false, false, BinOp::Ge) => I::I32GeS,
                            (false, true, BinOp::Lt) => I::I32LtU,
                            (false, true, BinOp::Gt) => I::I32GtU,
                            (false, true, BinOp::Le) => I::I32LeU,
                            (false, true, BinOp::Ge) => I::I32GeU,
                            (true, false, BinOp::Lt) => I::I64LtS,
                            (true, false, BinOp::Gt) => I::I64GtS,
                            (true, false, BinOp::Le) => I::I64LeS,
                            (true, false, BinOp::Ge) => I::I64GeS,
                            (true, true, BinOp::Lt) => I::I64LtU,
                            (true, true, BinOp::Gt) => I::I64GtU,
                            (true, true, BinOp::Le) => I::I64LeU,
                            (true, true, BinOp::Ge) => I::I64GeU,
                            _ => unreachable!(),
                        };
                        self.ins(ins);
                    }
                }
                let _ = i;
                self.emit_slot_set_raw(dst)?;
                return Ok(());
            }
            _ => {}
        }
        match self.env.ctx.kind(ty).cloned() {
            Some(TyKind::Prim(p)) if p.is_float() => {
                self.release_slot_if_owned(dst)?;
                let w = if p == PrimTy::F32 {
                    WasmTy::F32
                } else {
                    WasmTy::F64
                };
                self.emit_slot_get_typed(a, w)?;
                self.emit_slot_get_typed(b, w)?;
                let ins = match (p, op) {
                    (PrimTy::F32, BinOp::Add) => I::F32Add,
                    (PrimTy::F32, BinOp::Sub) => I::F32Sub,
                    (PrimTy::F32, BinOp::Mul) => I::F32Mul,
                    (PrimTy::F32, BinOp::Div) => I::F32Div,
                    (PrimTy::F64, BinOp::Add) => I::F64Add,
                    (PrimTy::F64, BinOp::Sub) => I::F64Sub,
                    (PrimTy::F64, BinOp::Mul) => I::F64Mul,
                    (PrimTy::F64, BinOp::Div) => I::F64Div,
                    _ => return Err(EmitFault::new("bad float binary op")),
                };
                self.ins(ins);
                self.emit_slot_set_raw(dst)?;
                return Ok(());
            }
            Some(TyKind::Prim(p)) if p.is_int() => {
                return self.emit_int_binary(dst, op, a, b, ty, p);
            }
            _ => {}
        }
        Err(EmitFault::new("binary op on unsupported type"))
    }

    fn int_fits_i64(&mut self, val_local: u32, p: PrimTy) -> Result<(), EmitFault> {
        // leaves i32 boolean on stack: val in [min,max] of p
        match p {
            PrimTy::I8 | PrimTy::I16 | PrimTy::I32 => {
                let (min, max) = match p {
                    PrimTy::I8 => (i8::MIN as i64, i8::MAX as i64),
                    PrimTy::I16 => (i16::MIN as i64, i16::MAX as i64),
                    _ => (i32::MIN as i64, i32::MAX as i64),
                };
                self.ins(I::LocalGet(val_local));
                self.ins(I::I64Const(min));
                self.ins(I::I64GeS);
                self.ins(I::LocalGet(val_local));
                self.ins(I::I64Const(max));
                self.ins(I::I64LeS);
                self.ins(I::I32And);
            }
            PrimTy::U8 | PrimTy::U16 | PrimTy::U32 => {
                let max = match p {
                    PrimTy::U8 => u8::MAX as i64,
                    PrimTy::U16 => u16::MAX as i64,
                    _ => u32::MAX as i64,
                };
                self.ins(I::LocalGet(val_local));
                self.ins(I::I64Const(0));
                self.ins(I::I64GeS);
                self.ins(I::LocalGet(val_local));
                self.ins(I::I64Const(max));
                self.ins(I::I64LeS);
                self.ins(I::I32And);
            }
            _ => {
                self.ins(I::I32Const(1));
            }
        }
        Ok(())
    }

    fn emit_int_binary(
        &mut self,
        dst: Slot,
        op: BinOp,
        a: Slot,
        b: Slot,
        ty: TypeId,
        p: PrimTy,
    ) -> Result<(), EmitFault> {
        let av = self.tmp_i64();
        let bv = self.tmp_i64();
        self.emit_bits_to_local(a, ty, av)?;
        self.emit_bits_to_local(b, ty, bv)?;
        let wide64 = matches!(p, PrimTy::I64 | PrimTy::U64);
        let unsigned = p.is_unsigned();
        match op {
            BinOp::And | BinOp::Or | BinOp::Xor => {
                let r = self.tmp_i64();
                self.ins(I::LocalGet(av));
                self.ins(I::LocalGet(bv));
                self.ins(match op {
                    BinOp::And => I::I64And,
                    BinOp::Or => I::I64Or,
                    _ => I::I64Xor,
                });
                self.ins(I::LocalSet(r));
                self.emit_slot_from_bits(dst, ty, r, false)?;
            }
            BinOp::Shl | BinOp::Shr => {
                let r = self.tmp_i64();
                let mask = self.tmp_i64();
                self.ins(I::I64Const(63));
                self.ins(I::LocalSet(mask));
                self.ins(I::LocalGet(av));
                self.ins(I::LocalGet(bv));
                self.ins(I::LocalGet(mask));
                self.ins(I::I64And);
                let ins = match (op, unsigned) {
                    (BinOp::Shl, _) => I::I64Shl,
                    (BinOp::Shr, true) => I::I64ShrU,
                    _ => I::I64ShrS,
                };
                self.ins(ins);
                self.ins(I::LocalSet(r));
                if wide64 {
                    self.emit_slot_from_bits(dst, ty, r, false)?;
                } else {
                    self.int_fits_i64(r, p)?;
                    self.ins(I::I32Eqz);
                    self.emit_fault_if(TrapKind::Overflow.as_u32(), "shift overflow")?;
                    self.emit_slot_from_bits(dst, ty, r, false)?;
                }
            }
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Mod => {
                if matches!(op, BinOp::Div | BinOp::Mod) {
                    self.ins(I::LocalGet(bv));
                    self.ins(I::I64Const(0));
                    self.ins(I::I64Eq);
                    self.emit_fault_if(
                        TrapKind::DivByZero.as_u32(),
                        if matches!(op, BinOp::Mod) {
                            "mod by zero"
                        } else {
                            "division by zero"
                        },
                    )?;
                }
                let r = self.tmp_i64();
                let is_divmod = matches!(op, BinOp::Div | BinOp::Mod);
                let signed_min_overflow =
                    !unsigned && is_divmod && !wide64 || (!unsigned && is_divmod && wide64);
                if signed_min_overflow {
                    let min = match p {
                        PrimTy::I8 => i8::MIN as i64,
                        PrimTy::I16 => i16::MIN as i64,
                        PrimTy::I32 => i32::MIN as i64,
                        _ => i64::MIN,
                    };
                    self.ins(I::LocalGet(av));
                    self.ins(I::I64Const(min));
                    self.ins(I::I64Eq);
                    self.ins(I::LocalGet(bv));
                    self.ins(I::I64Const(-1));
                    self.ins(I::I64Eq);
                    self.ins(I::I32And);
                    self.emit_fault_if(TrapKind::Overflow.as_u32(), "arithmetic overflow")?;
                }
                if wide64 {
                    match op {
                        BinOp::Add => {
                            self.ins(I::LocalGet(av));
                            self.ins(I::LocalGet(bv));
                            self.ins(I::I64Add);
                            self.ins(I::LocalSet(r));
                            if unsigned {
                                // r < a (unsigned) means carry
                                self.ins(I::LocalGet(r));
                                self.ins(I::LocalGet(av));
                                self.ins(I::I64LtU);
                            } else {
                                self.ins(I::LocalGet(av));
                                self.ins(I::LocalGet(r));
                                self.ins(I::I64Xor);
                                self.ins(I::LocalGet(bv));
                                self.ins(I::LocalGet(r));
                                self.ins(I::I64Xor);
                                self.ins(I::I64And);
                                self.ins(I::I64Const(0));
                                self.ins(I::I64LtS);
                            }
                            self.emit_fault_if(
                                TrapKind::Overflow.as_u32(),
                                "arithmetic overflow — use `x.wrapping_add(y)`/`wrapping_sub`/`wrapping_mul`",
                            )?;
                        }
                        BinOp::Sub => {
                            self.ins(I::LocalGet(av));
                            self.ins(I::LocalGet(bv));
                            self.ins(I::I64Sub);
                            self.ins(I::LocalSet(r));
                            if unsigned {
                                self.ins(I::LocalGet(av));
                                self.ins(I::LocalGet(bv));
                                self.ins(I::I64LtU);
                            } else {
                                self.ins(I::LocalGet(av));
                                self.ins(I::LocalGet(bv));
                                self.ins(I::I64Xor);
                                self.ins(I::LocalGet(av));
                                self.ins(I::LocalGet(r));
                                self.ins(I::I64Xor);
                                self.ins(I::I64And);
                                self.ins(I::I64Const(0));
                                self.ins(I::I64LtS);
                            }
                            self.emit_fault_if(
                                TrapKind::Overflow.as_u32(),
                                "arithmetic overflow — use `x.wrapping_add(y)`/`wrapping_sub`/`wrapping_mul`",
                            )?;
                        }
                        BinOp::Mul => {
                            self.ins(I::LocalGet(av));
                            self.ins(I::LocalGet(bv));
                            self.ins(I::I64Mul);
                            self.ins(I::LocalSet(r));
                            // overflow check: b != 0 && r / b != a
                            self.ins(I::LocalGet(bv));
                            self.ins(I::I64Const(0));
                            self.ins(I::I64Ne);
                            self.ins(I::If(BlockType::Empty));
                            self.ins(I::LocalGet(r));
                            self.ins(I::LocalGet(bv));
                            self.ins(if unsigned { I::I64DivU } else { I::I64DivS });
                            self.ins(I::LocalGet(av));
                            self.ins(I::I64Ne);
                            self.emit_fault_if(
                                TrapKind::Overflow.as_u32(),
                                "arithmetic overflow — use `x.wrapping_add(y)`/`wrapping_sub`/`wrapping_mul`",
                            )?;
                            self.ins(I::End);
                            if !unsigned {
                                self.ins(I::LocalGet(av));
                                self.ins(I::I64Const(i64::MIN));
                                self.ins(I::I64Eq);
                                self.ins(I::LocalGet(bv));
                                self.ins(I::I64Const(-1));
                                self.ins(I::I64Eq);
                                self.ins(I::I32And);
                                self.emit_fault_if(
                                    TrapKind::Overflow.as_u32(),
                                    "arithmetic overflow",
                                )?;
                            }
                        }
                        BinOp::Div | BinOp::Mod => {
                            self.ins(I::LocalGet(av));
                            self.ins(I::LocalGet(bv));
                            self.ins(match (op, unsigned) {
                                (BinOp::Div, true) => I::I64DivU,
                                (BinOp::Div, false) => I::I64DivS,
                                (BinOp::Mod, true) => I::I64RemU,
                                _ => I::I64RemS,
                            });
                            self.ins(I::LocalSet(r));
                        }
                        _ => unreachable!(),
                    }
                } else {
                    self.ins(I::LocalGet(av));
                    self.ins(I::LocalGet(bv));
                    self.ins(match (op, unsigned) {
                        (BinOp::Add, _) => I::I64Add,
                        (BinOp::Sub, _) => I::I64Sub,
                        (BinOp::Mul, _) => I::I64Mul,
                        (BinOp::Div, true) => I::I64DivU,
                        (BinOp::Div, false) => I::I64DivS,
                        (BinOp::Mod, true) => I::I64RemU,
                        _ => I::I64RemS,
                    });
                    self.ins(I::LocalSet(r));
                    self.int_fits_i64(r, p)?;
                    self.ins(I::I32Eqz);
                    self.emit_fault_if(
                        TrapKind::Overflow.as_u32(),
                        "arithmetic overflow — use `x.wrapping_add(y)`/`wrapping_sub`/`wrapping_mul`",
                    )?;
                }
                self.emit_slot_from_bits(dst, ty, r, false)?;
            }
            BinOp::Lt | BinOp::Gt | BinOp::Le | BinOp::Ge => {
                return Err(EmitFault::new("comparison routed to binary arithmetic"));
            }
        }
        Ok(())
    }
}

impl<'e, 'a> FuncEmitter<'e, 'a> {
    fn emit_eq(
        &mut self,
        dst: Slot,
        mode: EqMode,
        a: Slot,
        b: Slot,
        ty: TypeId,
    ) -> Result<(), EmitFault> {
        self.release_slot_if_owned(dst)?;
        let kind = self.env.ctx.kind(ty).cloned();
        match kind {
            Some(TyKind::Opt { elem }) => {
                self.emit_opt_eq(dst, a, b, elem, mode)?;
                return Ok(());
            }
            Some(TyKind::Prim(p)) if p.is_float() => {
                let w = if p == PrimTy::F32 {
                    WasmTy::F32
                } else {
                    WasmTy::F64
                };
                self.emit_slot_get_typed(a, w)?;
                self.emit_slot_get_typed(b, w)?;
                self.ins(match (mode, p) {
                    (EqMode::Eq, PrimTy::F32) => I::F32Eq,
                    (EqMode::Eq, _) => I::F64Eq,
                    (EqMode::Ne, PrimTy::F32) => I::F32Ne,
                    (EqMode::Ne, _) => I::F64Ne,
                });
                self.emit_slot_set_raw(dst)?;
            }
            Some(TyKind::Prim(_)) => {
                self.emit_slot_get_typed(a, self.slot_wasm[a as usize])?;
                self.emit_slot_get_typed(b, self.slot_wasm[b as usize])?;
                let wide = self.slot_wasm[a as usize] == WasmTy::I64;
                self.ins(match (mode, wide) {
                    (EqMode::Eq, false) => I::I32Eq,
                    (EqMode::Eq, true) => I::I64Eq,
                    (EqMode::Ne, false) => I::I32Ne,
                    (EqMode::Ne, true) => I::I64Ne,
                });
                self.emit_slot_set_raw(dst)?;
            }
            Some(TyKind::Str) | Some(TyKind::Bytes) => {
                self.emit_bits_from_slot(a, ty)?;
                self.emit_bits_from_slot(b, ty)?;
                self.ins(I::I32Const(ty.as_bits() as i32));
                self.call_rt("rut_runtime_value_equal")?;
                if mode == EqMode::Ne {
                    self.ins(I::I32Eqz);
                }
                self.emit_slot_set_raw(dst)?;
            }
            Some(TyKind::Enum { .. }) => {
                self.emit_slot_get_typed(a, WasmTy::I32)?;
                self.call_rt("rut_runtime_value_enum_member")?;
                self.emit_slot_get_typed(b, WasmTy::I32)?;
                self.call_rt("rut_runtime_value_enum_member")?;
                self.ins(if mode == EqMode::Eq {
                    I::I32Eq
                } else {
                    I::I32Ne
                });
                self.emit_slot_set_raw(dst)?;
            }
            Some(TyKind::Nil) => {
                self.ins(I::I32Const(if mode == EqMode::Eq { 1 } else { 0 }));
                self.emit_slot_set_raw(dst)?;
            }
            _ => {
                self.emit_slot_get_typed(a, WasmTy::I32)?;
                self.emit_slot_get_typed(b, WasmTy::I32)?;
                self.ins(if mode == EqMode::Eq {
                    I::I32Eq
                } else {
                    I::I32Ne
                });
                self.emit_slot_set_raw(dst)?;
            }
        }
        Ok(())
    }

    fn emit_opt_eq(
        &mut self,
        dst: Slot,
        a: Slot,
        b: Slot,
        elem: TypeId,
        mode: EqMode,
    ) -> Result<(), EmitFault> {
        let ha = self.tmp_i32();
        let hb = self.tmp_i32();
        self.emit_slot_get_typed(a, WasmTy::I32)?;
        self.ins(I::LocalSet(ha));
        self.emit_slot_get_typed(b, WasmTy::I32)?;
        self.ins(I::LocalSet(hb));
        let res = self.tmp_i32();
        // res = (ha == 0 && hb == 0)
        self.ins(I::LocalGet(ha));
        self.ins(I::I32Eqz);
        self.ins(I::LocalGet(hb));
        self.ins(I::I32Eqz);
        self.ins(I::I32And);
        self.ins(I::LocalSet(res));
        // if both non-nil compare inner
        self.ins(I::LocalGet(ha));
        self.ins(I::I32Const(0));
        self.ins(I::I32Ne);
        self.ins(I::LocalGet(hb));
        self.ins(I::I32Const(0));
        self.ins(I::I32Ne);
        self.ins(I::I32And);
        self.ins(I::If(BlockType::Empty));
        let is_float_elem = matches!(
            self.env.ctx.kind(elem),
            Some(TyKind::Prim(PrimTy::F32)) | Some(TyKind::Prim(PrimTy::F64))
        );
        let ia = self.tmp_i64();
        let ib = self.tmp_i64();
        if self.env.ctx.is_ref(elem) {
            // both handles: if Opt cells use inner, else flattened raw
            self.emit_opt_inner_handle(ha, ia)?;
            self.emit_opt_inner_handle(hb, ib)?;
            match self.env.ctx.kind(elem).cloned() {
                Some(TyKind::Str) | Some(TyKind::Bytes) | Some(TyKind::Opt { .. }) => {
                    self.ins(I::LocalGet(ia));
                    self.ins(I::LocalGet(ib));
                    self.ins(I::I32Const(elem.as_bits() as i32));
                    self.call_rt("rut_runtime_value_equal")?;
                    self.ins(I::LocalSet(res));
                }
                _ => {
                    self.ins(I::LocalGet(ia));
                    self.ins(I::LocalGet(ib));
                    self.ins(I::I64Eq);
                    self.ins(I::LocalSet(res));
                }
            }
        } else if is_float_elem {
            let w = if matches!(self.env.ctx.kind(elem), Some(TyKind::Prim(PrimTy::F32))) {
                WasmTy::F32
            } else {
                WasmTy::F64
            };
            self.emit_bits_to_local_slot_handle(a, elem, ia)?;
            self.emit_bits_to_local_slot_handle(b, elem, ib)?;
            self.ins(I::LocalGet(ia));
            match w {
                WasmTy::F32 => {
                    self.ins(I::I32WrapI64);
                    self.ins(I::F32ReinterpretI32);
                }
                WasmTy::F64 => {
                    self.ins(I::F64ReinterpretI64);
                }
                _ => {}
            }
            self.ins(I::LocalGet(ib));
            match w {
                WasmTy::F32 => {
                    self.ins(I::I32WrapI64);
                    self.ins(I::F32ReinterpretI32);
                    self.ins(I::F32Eq);
                }
                WasmTy::F64 => {
                    self.ins(I::F64ReinterpretI64);
                    self.ins(I::F64Eq);
                }
                _ => {}
            }
            self.ins(I::LocalSet(res));
        } else {
            self.emit_opt_inner_bits(ha, ia)?;
            self.emit_opt_inner_bits(hb, ib)?;
            self.ins(I::LocalGet(ia));
            self.ins(I::LocalGet(ib));
            self.ins(I::I64Eq);
            self.ins(I::LocalSet(res));
        }
        self.ins(I::End);
        self.ins(I::LocalGet(res));
        if mode == EqMode::Ne {
            self.ins(I::I32Eqz);
        }
        self.emit_slot_set_raw(dst)?;
        Ok(())
    }

    fn emit_opt_inner_bits(&mut self, handle_local: u32, out: u32) -> Result<(), EmitFault> {
        self.ins(I::LocalGet(handle_local));
        self.call_rt("rut_runtime_value_opt_inner")?;
        self.ins(I::LocalSet(out));
        Ok(())
    }

    fn emit_opt_inner_handle(&mut self, handle_local: u32, out: u32) -> Result<(), EmitFault> {
        // out receives i64 bits (low i32 handle)
        let kind = self.tmp_i32();
        self.ins(I::LocalGet(handle_local));
        self.ins(I::I32Load(MemArg {
            offset: 12,
            align: 2,
            memory_index: 0,
        }));
        self.ins(I::LocalSet(kind));
        self.ins(I::LocalGet(kind));
        self.ins(I::I32Const(14));
        self.ins(I::I32Eq);
        self.ins(I::If(BlockType::Empty));
        self.ins(I::LocalGet(handle_local));
        self.call_rt("rut_runtime_value_opt_inner")?;
        self.ins(I::LocalSet(out));
        self.ins(I::Else);
        self.ins(I::LocalGet(handle_local));
        self.ins(I::I64ExtendI32U);
        self.ins(I::LocalSet(out));
        self.ins(I::End);
        Ok(())
    }

    fn emit_bits_to_local_slot_handle(
        &mut self,
        slot: Slot,
        _elem: TypeId,
        out: u32,
    ) -> Result<(), EmitFault> {
        // load opt handle, check kind; if Opt -> opt_inner bits, else raw bits
        let h = self.tmp_i32();
        self.emit_slot_get_typed(slot, WasmTy::I32)?;
        self.ins(I::LocalSet(h));
        let kind = self.tmp_i32();
        self.ins(I::LocalGet(h));
        self.ins(I::I32Load(MemArg {
            offset: 12,
            align: 2,
            memory_index: 0,
        }));
        self.ins(I::LocalSet(kind));
        self.ins(I::LocalGet(kind));
        self.ins(I::I32Const(14));
        self.ins(I::I32Eq);
        self.ins(I::If(BlockType::Empty));
        self.ins(I::LocalGet(h));
        self.call_rt("rut_runtime_value_opt_inner")?;
        self.ins(I::LocalSet(out));
        self.ins(I::Else);
        self.ins(I::LocalGet(h));
        self.ins(I::I64ExtendI32U);
        self.ins(I::LocalSet(out));
        self.ins(I::End);
        Ok(())
    }

    /// Float-to-int cast with the language's saturating semantics
    /// (truncate toward zero, clamp at the target bounds, NaN -> 0),
    /// rendered from MVP comparisons and trapping truncations so the
    /// guest stays inside the portable wasm feature allowlist.
    fn emit_float_to_int_saturating(
        &mut self,
        fp: PrimTy,
        tp: PrimTy,
        src: Slot,
    ) -> Result<u32, EmitFault> {
        let src_w = if fp == PrimTy::F32 {
            WasmTy::F32
        } else {
            WasmTy::F64
        };
        self.emit_slot_get_typed(src, src_w)?;
        if fp == PrimTy::F32 {
            self.ins(I::F64PromoteF32);
        }
        let x = self.tmp_f64();
        self.ins(I::LocalSet(x));
        let out = self.tmp_i64();
        self.ins(I::I64Const(0));
        self.ins(I::LocalSet(out));
        // NaN is the only value unequal to itself: leave 0 in `out`.
        self.ins(I::LocalGet(x));
        self.ins(I::LocalGet(x));
        self.ins(I::F64Eq);
        self.ins(I::If(BlockType::Empty));
        match tp {
            PrimTy::U64 => {
                self.ins(I::LocalGet(x));
                self.ins(I::F64Const(0.0f64.into()));
                self.ins(I::F64Le);
                self.ins(I::If(BlockType::Result(ValType::I64)));
                self.ins(I::I64Const(0));
                self.ins(I::Else);
                self.ins(I::LocalGet(x));
                self.ins(I::F64Const(18446744073709551616.0f64.into()));
                self.ins(I::F64Ge);
                self.ins(I::If(BlockType::Result(ValType::I64)));
                self.ins(I::I64Const(-1));
                self.ins(I::Else);
                self.ins(I::LocalGet(x));
                self.ins(I::I64TruncF64U);
                self.ins(I::End);
                self.ins(I::End);
                self.ins(I::LocalSet(out));
            }
            PrimTy::I64 => {
                self.ins(I::LocalGet(x));
                self.ins(I::F64Const(9223372036854775808.0f64.into()));
                self.ins(I::F64Ge);
                self.ins(I::If(BlockType::Result(ValType::I64)));
                self.ins(I::I64Const(i64::MAX));
                self.ins(I::Else);
                self.ins(I::LocalGet(x));
                self.ins(I::F64Const((-9223372036854775808.0f64).into()));
                self.ins(I::F64Le);
                self.ins(I::If(BlockType::Result(ValType::I64)));
                self.ins(I::I64Const(i64::MIN));
                self.ins(I::Else);
                self.ins(I::LocalGet(x));
                self.ins(I::I64TruncF64S);
                self.ins(I::End);
                self.ins(I::End);
                self.ins(I::LocalSet(out));
            }
            PrimTy::I8 | PrimTy::I16 | PrimTy::I32 => {
                let (lo, hi) = match tp {
                    PrimTy::I8 => (i8::MIN as f64, i8::MAX as f64),
                    PrimTy::I16 => (i16::MIN as f64, i16::MAX as f64),
                    _ => (i32::MIN as f64, i32::MAX as f64),
                };
                self.ins(I::LocalGet(x));
                self.ins(I::F64Const(lo.into()));
                self.ins(I::F64Max);
                self.ins(I::F64Const(hi.into()));
                self.ins(I::F64Min);
                self.ins(I::I32TruncF64S);
                self.ins(I::I64ExtendI32S);
                self.ins(I::LocalSet(out));
            }
            PrimTy::U8 | PrimTy::U16 | PrimTy::U32 => {
                let hi = match tp {
                    PrimTy::U8 => u8::MAX as f64,
                    PrimTy::U16 => u16::MAX as f64,
                    _ => u32::MAX as f64,
                };
                self.ins(I::LocalGet(x));
                self.ins(I::F64Const(0.0f64.into()));
                self.ins(I::F64Max);
                self.ins(I::F64Const(hi.into()));
                self.ins(I::F64Min);
                self.ins(I::I32TruncF64U);
                self.ins(I::I64ExtendI32U);
                self.ins(I::LocalSet(out));
            }
            _ => {
                return Err(EmitFault::new("float cast target is not an integer"));
            }
        }
        self.ins(I::End);
        Ok(out)
    }

    fn emit_cast(
        &mut self,
        dst: Slot,
        from: TypeId,
        to: TypeId,
        src: Slot,
    ) -> Result<(), EmitFault> {
        let fp = self
            .env
            .ctx
            .prim(from)
            .ok_or_else(|| EmitFault::new("cast source not primitive"))?;
        let tp = self
            .env
            .ctx
            .prim(to)
            .ok_or_else(|| EmitFault::new("cast target not primitive"))?;
        let out = self.tmp_i64();
        match (fp.is_float(), tp.is_float()) {
            (false, false) => {
                let tmp = self.tmp_i64();
                self.emit_bits_to_local(src, from, tmp)?;
                // truncate to target width and canonicalize
                self.ins(I::LocalGet(tmp));
                match tp {
                    PrimTy::I8 => {
                        self.ins(I::I32WrapI64);
                        self.ins(I::I32Extend8S);
                        self.ins(I::I64ExtendI32S);
                    }
                    PrimTy::I16 => {
                        self.ins(I::I32WrapI64);
                        self.ins(I::I32Extend16S);
                        self.ins(I::I64ExtendI32S);
                    }
                    PrimTy::I32 => {
                        self.ins(I::I32WrapI64);
                        self.ins(I::I64ExtendI32S);
                    }
                    PrimTy::U8 => {
                        self.ins(I::I32WrapI64);
                        self.ins(I::I32Const(0xff));
                        self.ins(I::I32And);
                        self.ins(I::I64ExtendI32U);
                    }
                    PrimTy::U16 => {
                        self.ins(I::I32WrapI64);
                        self.ins(I::I32Const(0xffff));
                        self.ins(I::I32And);
                        self.ins(I::I64ExtendI32U);
                    }
                    PrimTy::U32 => {
                        self.ins(I::I32WrapI64);
                        self.ins(I::I64ExtendI32U);
                    }
                    PrimTy::I64 | PrimTy::U64 => {}
                    _ => {
                        self.ins(I::I32WrapI64);
                        self.ins(I::I64ExtendI32S);
                    }
                }
                self.ins(I::LocalSet(out));
            }
            (false, true) => {
                let tmp = self.tmp_i64();
                self.emit_bits_to_local(src, from, tmp)?;
                self.ins(I::LocalGet(tmp));
                if tp == PrimTy::F32 {
                    self.ins(if fp.is_unsigned() {
                        I::F32ConvertI64U
                    } else {
                        I::F32ConvertI64S
                    });
                    self.ins(I::I32ReinterpretF32);
                    self.ins(I::I64ExtendI32U);
                } else {
                    self.ins(if fp.is_unsigned() {
                        I::F64ConvertI64U
                    } else {
                        I::F64ConvertI64S
                    });
                    self.ins(I::I64ReinterpretF64);
                }
                self.ins(I::LocalSet(out));
            }
            (true, false) => {
                let tmp = self.emit_float_to_int_saturating(fp, tp, src)?;
                self.ins(I::LocalGet(tmp));
                self.ins(I::LocalSet(out));
            }
            (true, true) => {
                let src_w = if fp == PrimTy::F32 {
                    WasmTy::F32
                } else {
                    WasmTy::F64
                };
                self.emit_slot_get_typed(src, src_w)?;
                if fp == tp {
                    match tp {
                        PrimTy::F32 => {
                            self.ins(I::I32ReinterpretF32);
                            self.ins(I::I64ExtendI32U);
                        }
                        _ => {
                            self.ins(I::I64ReinterpretF64);
                        }
                    }
                } else if fp == PrimTy::F32 {
                    self.ins(I::F64PromoteF32);
                    self.ins(I::I64ReinterpretF64);
                } else {
                    self.ins(I::F32DemoteF64);
                    self.ins(I::I32ReinterpretF32);
                    self.ins(I::I64ExtendI32U);
                }
                self.ins(I::LocalSet(out));
            }
        }
        self.emit_slot_from_bits(dst, to, out, false)
    }
}

impl<'e, 'a> FuncEmitter<'e, 'a> {
    fn emit_norm_bits_to_local(&mut self, p: PrimTy, src: u32, out: u32) -> Result<(), EmitFault> {
        // truncate/canonicalize i64 bits in src to the primitive width, store i64 in out
        self.ins(I::LocalGet(src));
        match p {
            PrimTy::I8 => {
                self.ins(I::I32WrapI64);
                self.ins(I::I32Extend8S);
                self.ins(I::I64ExtendI32S);
            }
            PrimTy::I16 => {
                self.ins(I::I32WrapI64);
                self.ins(I::I32Extend16S);
                self.ins(I::I64ExtendI32S);
            }
            PrimTy::I32 => {
                self.ins(I::I32WrapI64);
                self.ins(I::I64ExtendI32S);
            }
            PrimTy::U8 => {
                self.ins(I::I32WrapI64);
                self.ins(I::I32Const(0xff));
                self.ins(I::I32And);
                self.ins(I::I64ExtendI32U);
            }
            PrimTy::U16 => {
                self.ins(I::I32WrapI64);
                self.ins(I::I32Const(0xffff));
                self.ins(I::I32And);
                self.ins(I::I64ExtendI32U);
            }
            PrimTy::U32 => {
                self.ins(I::I32WrapI64);
                self.ins(I::I64ExtendI32U);
            }
            _ => {}
        }
        self.ins(I::LocalSet(out));
        Ok(())
    }

    fn emit_int_method(
        &mut self,
        dst: Slot,
        method: IntMethod,
        ty: TypeId,
        a: Slot,
        b: Slot,
        tuple_ty: Option<TypeId>,
    ) -> Result<(), EmitFault> {
        let p = self
            .env
            .ctx
            .prim(ty)
            .ok_or_else(|| EmitFault::new("int method on non-primitive"))?;
        let av = self.tmp_i64();
        let bv = self.tmp_i64();
        self.emit_bits_to_local(a, ty, av)?;
        self.emit_bits_to_local(b, ty, bv)?;
        let raw = self.tmp_i64();
        match method {
            IntMethod::WrappingAdd
            | IntMethod::WrappingSub
            | IntMethod::WrappingMul
            | IntMethod::WrappingShl => {
                match method {
                    IntMethod::WrappingAdd => {
                        self.ins(I::LocalGet(av));
                        self.ins(I::LocalGet(bv));
                        self.ins(I::I64Add);
                    }
                    IntMethod::WrappingSub => {
                        self.ins(I::LocalGet(av));
                        self.ins(I::LocalGet(bv));
                        self.ins(I::I64Sub);
                    }
                    IntMethod::WrappingMul => {
                        self.ins(I::LocalGet(av));
                        self.ins(I::LocalGet(bv));
                        self.ins(I::I64Mul);
                    }
                    _ => {
                        self.ins(I::LocalGet(av));
                        self.ins(I::LocalGet(bv));
                        self.ins(I::I64Const(63));
                        self.ins(I::I64And);
                        self.ins(I::I64Shl);
                    }
                }
                self.ins(I::LocalSet(raw));
                let norm = self.tmp_i64();
                self.emit_norm_bits_to_local(p, raw, norm)?;
                self.emit_slot_from_bits(dst, ty, norm, false)?;
                Ok(())
            }
            IntMethod::SaturatingAdd | IntMethod::SaturatingSub | IntMethod::SaturatingMul => {
                let wide64 = matches!(p, PrimTy::I64 | PrimTy::U64);
                if !wide64 {
                    match method {
                        IntMethod::SaturatingAdd => {
                            self.ins(I::LocalGet(av));
                            self.ins(I::LocalGet(bv));
                            self.ins(I::I64Add);
                        }
                        IntMethod::SaturatingSub => {
                            self.ins(I::LocalGet(av));
                            self.ins(I::LocalGet(bv));
                            self.ins(I::I64Sub);
                        }
                        _ => {
                            self.ins(I::LocalGet(av));
                            self.ins(I::LocalGet(bv));
                            self.ins(I::I64Mul);
                        }
                    }
                    self.ins(I::LocalSet(raw));
                    let (min, max) = if p.is_unsigned() {
                        (
                            0i64,
                            match p {
                                PrimTy::U8 => u8::MAX as i64,
                                PrimTy::U16 => u16::MAX as i64,
                                PrimTy::U32 => u32::MAX as i64,
                                _ => i64::MAX,
                            },
                        )
                    } else {
                        (
                            match p {
                                PrimTy::I8 => i8::MIN as i64,
                                PrimTy::I16 => i16::MIN as i64,
                                PrimTy::I32 => i32::MIN as i64,
                                _ => i64::MIN,
                            },
                            match p {
                                PrimTy::I8 => i8::MAX as i64,
                                PrimTy::I16 => i16::MAX as i64,
                                PrimTy::I32 => i32::MAX as i64,
                                _ => i64::MAX,
                            },
                        )
                    };
                    let clamped = self.tmp_i64();
                    self.ins(I::LocalGet(raw));
                    self.ins(I::I64Const(min));
                    self.ins(I::I64LtS);
                    self.ins(I::If(BlockType::Result(ValType::I64)));
                    self.ins(I::I64Const(min));
                    self.ins(I::Else);
                    self.ins(I::LocalGet(raw));
                    self.ins(I::I64Const(max));
                    self.ins(I::I64GtS);
                    self.ins(I::If(BlockType::Result(ValType::I64)));
                    self.ins(I::I64Const(max));
                    self.ins(I::Else);
                    self.ins(I::LocalGet(raw));
                    self.ins(I::End);
                    self.ins(I::End);
                    self.ins(I::LocalSet(clamped));
                    self.emit_slot_from_bits(dst, ty, clamped, false)?;
                } else {
                    // 64-bit saturating: compute with overflow clamp
                    self.emit_sat64(dst, method, p, av, bv)?;
                }
                Ok(())
            }
            IntMethod::CheckedAdd | IntMethod::CheckedSub | IntMethod::CheckedMul => {
                let wide64 = matches!(p, PrimTy::I64 | PrimTy::U64);
                let ok = self.tmp_i32();
                if !wide64 {
                    match method {
                        IntMethod::CheckedAdd => {
                            self.ins(I::LocalGet(av));
                            self.ins(I::LocalGet(bv));
                            self.ins(I::I64Add);
                        }
                        IntMethod::CheckedSub => {
                            self.ins(I::LocalGet(av));
                            self.ins(I::LocalGet(bv));
                            self.ins(I::I64Sub);
                        }
                        _ => {
                            self.ins(I::LocalGet(av));
                            self.ins(I::LocalGet(bv));
                            self.ins(I::I64Mul);
                        }
                    }
                    self.ins(I::LocalSet(raw));
                    self.int_fits_i64(raw, p)?;
                    self.ins(I::LocalSet(ok));
                } else {
                    self.emit_checked64(p, method, av, bv, raw, ok)?;
                }
                let norm = self.tmp_i64();
                self.emit_norm_bits_to_local(p, raw, norm)?;
                let tty =
                    tuple_ty.ok_or_else(|| EmitFault::new("checked method lacks tuple type"))?;
                self.release_slot_if_owned(dst)?;
                let rec = self.tmp_i32();
                self.ins(I::I32Const(tty.as_bits() as i32));
                self.call_rt("rut_runtime_value_new")?;
                self.check_fault()?;
                self.ins(I::LocalSet(rec));
                self.ins(I::LocalGet(rec));
                self.ins(I::I32Const(0));
                self.ins(I::LocalGet(norm));
                self.ins(I::I32Const(ty.as_bits() as i32));
                self.call_rt("rut_runtime_value_field_set")?;
                self.ins(I::Drop);
                self.ins(I::LocalGet(rec));
                self.ins(I::I32Const(1));
                self.ins(I::LocalGet(ok));
                self.ins(I::I64ExtendI32U);
                self.ins(I::I32Const(TY_BOOL.as_bits() as i32));
                self.call_rt("rut_runtime_value_field_set")?;
                self.ins(I::Drop);
                self.ins(I::LocalGet(rec));
                self.emit_slot_set_raw(dst)?;
                Ok(())
            }
        }
    }

    fn emit_sat64(
        &mut self,
        dst: Slot,
        method: IntMethod,
        p: PrimTy,
        av: u32,
        bv: u32,
    ) -> Result<(), EmitFault> {
        let r = self.tmp_i64();
        let ov = self.tmp_i32();
        match (method, p) {
            (IntMethod::SaturatingAdd, PrimTy::U64) => {
                self.ins(I::LocalGet(av));
                self.ins(I::LocalGet(bv));
                self.ins(I::I64Add);
                self.ins(I::LocalSet(r));
                self.ins(I::LocalGet(r));
                self.ins(I::LocalGet(av));
                self.ins(I::I64LtU);
                self.ins(I::LocalSet(ov));
                self.ins(I::LocalGet(ov));
                self.ins(I::If(BlockType::Result(ValType::I64)));
                self.ins(I::I64Const(-1));
                self.ins(I::Else);
                self.ins(I::LocalGet(r));
                self.ins(I::End);
                self.ins(I::LocalSet(r));
            }
            (IntMethod::SaturatingSub, PrimTy::U64) => {
                self.ins(I::LocalGet(av));
                self.ins(I::LocalGet(bv));
                self.ins(I::I64Sub);
                self.ins(I::LocalSet(r));
                self.ins(I::LocalGet(av));
                self.ins(I::LocalGet(bv));
                self.ins(I::I64LtU);
                self.ins(I::If(BlockType::Result(ValType::I64)));
                self.ins(I::I64Const(0));
                self.ins(I::Else);
                self.ins(I::LocalGet(r));
                self.ins(I::End);
                self.ins(I::LocalSet(r));
            }
            (IntMethod::SaturatingAdd, PrimTy::I64) => {
                self.ins(I::LocalGet(av));
                self.ins(I::LocalGet(bv));
                self.ins(I::I64Add);
                self.ins(I::LocalSet(r));
                // if a>0 && r< a -> max; if a<0 && r> a -> min
                self.ins(I::LocalGet(av));
                self.ins(I::I64Const(0));
                self.ins(I::I64GtS);
                self.ins(I::LocalGet(r));
                self.ins(I::LocalGet(av));
                self.ins(I::I64LtS);
                self.ins(I::I32And);
                self.ins(I::If(BlockType::Empty));
                self.ins(I::I64Const(i64::MAX));
                self.ins(I::LocalSet(r));
                self.ins(I::End);
                self.ins(I::LocalGet(av));
                self.ins(I::I64Const(0));
                self.ins(I::I64LtS);
                self.ins(I::LocalGet(r));
                self.ins(I::LocalGet(av));
                self.ins(I::I64GtS);
                self.ins(I::I32And);
                self.ins(I::If(BlockType::Empty));
                self.ins(I::I64Const(i64::MIN));
                self.ins(I::LocalSet(r));
                self.ins(I::End);
            }
            (IntMethod::SaturatingSub, PrimTy::I64) => {
                self.ins(I::LocalGet(av));
                self.ins(I::LocalGet(bv));
                self.ins(I::I64Sub);
                self.ins(I::LocalSet(r));
                self.ins(I::LocalGet(av));
                self.ins(I::I64Const(0));
                self.ins(I::I64GeS);
                self.ins(I::LocalGet(bv));
                self.ins(I::I64Const(0));
                self.ins(I::I64LtS);
                self.ins(I::I32And);
                self.ins(I::LocalGet(r));
                self.ins(I::LocalGet(av));
                self.ins(I::I64LtS);
                self.ins(I::I32And);
                self.ins(I::If(BlockType::Empty));
                self.ins(I::I64Const(i64::MAX));
                self.ins(I::LocalSet(r));
                self.ins(I::End);
                self.ins(I::LocalGet(av));
                self.ins(I::I64Const(0));
                self.ins(I::I64LtS);
                self.ins(I::LocalGet(bv));
                self.ins(I::I64Const(0));
                self.ins(I::I64GtS);
                self.ins(I::I32And);
                self.ins(I::LocalGet(r));
                self.ins(I::LocalGet(av));
                self.ins(I::I64GtS);
                self.ins(I::I32And);
                self.ins(I::If(BlockType::Empty));
                self.ins(I::I64Const(i64::MIN));
                self.ins(I::LocalSet(r));
                self.ins(I::End);
            }
            (IntMethod::SaturatingMul, _) => {
                // use checked mul then clamp
                let ok = self.tmp_i32();
                self.emit_checked64(p, IntMethod::CheckedMul, av, bv, r, ok)?;
                self.ins(I::LocalGet(ok));
                self.ins(I::I32Eqz);
                self.ins(I::If(BlockType::Empty));
                // determine sign for clamp
                if p.is_unsigned() {
                    self.ins(I::I64Const(-1));
                    self.ins(I::LocalSet(r));
                } else {
                    self.ins(I::LocalGet(av));
                    self.ins(I::I64Const(0));
                    self.ins(I::I64LtS);
                    self.ins(I::LocalGet(bv));
                    self.ins(I::I64Const(0));
                    self.ins(I::I64LtS);
                    self.ins(I::I32Eq);
                    self.ins(I::If(BlockType::Result(ValType::I64)));
                    self.ins(I::I64Const(i64::MAX));
                    self.ins(I::Else);
                    self.ins(I::I64Const(i64::MIN));
                    self.ins(I::End);
                    self.ins(I::LocalSet(r));
                }
                self.ins(I::End);
            }
            _ => {}
        }
        self.emit_slot_from_bits(dst, p_type_id(p), r, false)?;
        Ok(())
    }

    fn emit_checked64(
        &mut self,
        p: PrimTy,
        method: IntMethod,
        av: u32,
        bv: u32,
        r: u32,
        ok: u32,
    ) -> Result<(), EmitFault> {
        let unsigned = p.is_unsigned();
        match method {
            IntMethod::CheckedAdd => {
                self.ins(I::LocalGet(av));
                self.ins(I::LocalGet(bv));
                self.ins(I::I64Add);
                self.ins(I::LocalSet(r));
                if unsigned {
                    self.ins(I::LocalGet(r));
                    self.ins(I::LocalGet(av));
                    self.ins(I::I64GeU);
                } else {
                    self.ins(I::LocalGet(av));
                    self.ins(I::LocalGet(r));
                    self.ins(I::I64Xor);
                    self.ins(I::LocalGet(bv));
                    self.ins(I::LocalGet(r));
                    self.ins(I::I64Xor);
                    self.ins(I::I64And);
                    self.ins(I::I64Const(0));
                    self.ins(I::I64GeS);
                }
                self.ins(I::LocalSet(ok));
            }
            IntMethod::CheckedSub => {
                self.ins(I::LocalGet(av));
                self.ins(I::LocalGet(bv));
                self.ins(I::I64Sub);
                self.ins(I::LocalSet(r));
                if unsigned {
                    self.ins(I::LocalGet(av));
                    self.ins(I::LocalGet(bv));
                    self.ins(I::I64GeU);
                } else {
                    self.ins(I::LocalGet(av));
                    self.ins(I::LocalGet(bv));
                    self.ins(I::I64Xor);
                    self.ins(I::LocalGet(av));
                    self.ins(I::LocalGet(r));
                    self.ins(I::I64Xor);
                    self.ins(I::I64And);
                    self.ins(I::I64Const(0));
                    self.ins(I::I64GeS);
                }
                self.ins(I::LocalSet(ok));
            }
            IntMethod::CheckedMul => {
                self.ins(I::LocalGet(av));
                self.ins(I::LocalGet(bv));
                self.ins(I::I64Mul);
                self.ins(I::LocalSet(r));
                // ok = b == 0 || r / b == a; signed extra min*-1 check
                self.ins(I::LocalGet(bv));
                self.ins(I::I64Const(0));
                self.ins(I::I64Eq);
                self.ins(I::If(BlockType::Empty));
                self.ins(I::I32Const(1));
                self.ins(I::LocalSet(ok));
                self.ins(I::Else);
                if !unsigned {
                    // check min * -1 before dividing
                    self.ins(I::LocalGet(av));
                    self.ins(I::I64Const(i64::MIN));
                    self.ins(I::I64Eq);
                    self.ins(I::LocalGet(bv));
                    self.ins(I::I64Const(-1));
                    self.ins(I::I64Eq);
                    self.ins(I::I32And);
                    self.ins(I::If(BlockType::Empty));
                    self.ins(I::I32Const(0));
                    self.ins(I::LocalSet(ok));
                    self.ins(I::Else);
                    self.ins(I::LocalGet(r));
                    self.ins(I::LocalGet(bv));
                    self.ins(I::I64DivS);
                    self.ins(I::LocalGet(av));
                    self.ins(I::I64Eq);
                    self.ins(I::LocalSet(ok));
                    self.ins(I::End);
                } else {
                    self.ins(I::LocalGet(r));
                    self.ins(I::LocalGet(bv));
                    self.ins(I::I64DivU);
                    self.ins(I::LocalGet(av));
                    self.ins(I::I64Eq);
                    self.ins(I::LocalSet(ok));
                }
                self.ins(I::End);
            }
            _ => return Err(EmitFault::new("bad checked method")),
        }
        Ok(())
    }

    fn emit_str_op(
        &mut self,
        dst: Slot,
        op: StrOp,
        recv: Option<Slot>,
        args: &[Slot],
        arg_ty: Option<TypeId>,
    ) -> Result<(), EmitFault> {
        match op {
            StrOp::Len => {
                self.emit_slot_get_typed(recv.unwrap(), WasmTy::I32)?;
                self.call_rt("rut_runtime_value_str_len")?;
                self.release_slot_if_owned(dst)?;
                self.emit_slot_set_raw(dst)?;
            }
            StrOp::Slice => {
                self.emit_slot_get_typed(recv.unwrap(), WasmTy::I32)?;
                self.emit_slot_get_typed(args[0], WasmTy::I32)?;
                self.emit_slot_get_typed(args[1], WasmTy::I32)?;
                self.call_rt("rut_runtime_value_str_slice")?;
                self.release_slot_if_owned(dst)?;
                self.emit_slot_set_raw(dst)?;
                self.check_fault()?;
            }
            StrOp::CodeAt => {
                self.emit_slot_get_typed(recv.unwrap(), WasmTy::I32)?;
                self.emit_slot_get_typed(args[0], WasmTy::I32)?;
                self.call_rt("rut_runtime_value_str_code_at")?;
                self.release_slot_if_owned(dst)?;
                self.emit_slot_set_raw(dst)?;
                self.check_fault()?;
            }
            StrOp::StartsWith => {
                self.emit_slot_get_typed(recv.unwrap(), WasmTy::I32)?;
                self.emit_slot_get_typed(args[0], WasmTy::I32)?;
                self.call_rt("rut_runtime_value_str_starts_with")?;
                self.release_slot_if_owned(dst)?;
                self.emit_slot_set_raw(dst)?;
            }
            StrOp::FromCode => {
                self.emit_slot_get_typed(args[0], WasmTy::I32)?;
                self.call_rt("rut_runtime_value_str_from_code")?;
                self.release_slot_if_owned(dst)?;
                self.emit_slot_set_raw(dst)?;
                self.check_fault()?;
            }
            StrOp::Join => {
                self.emit_slot_get_typed(args[0], WasmTy::I32)?;
                self.call_rt("rut_runtime_value_str_join")?;
                self.release_slot_if_owned(dst)?;
                self.emit_slot_set_raw(dst)?;
                self.check_fault()?;
            }
            StrOp::Concat | StrOp::ConcatAccum => {
                let accum = matches!(op, StrOp::ConcatAccum);
                let n = args.len();
                let bytes = self.tmp_i32();
                self.ins(I::I32Const((n * 4) as i32));
                self.call_rt("rut_runtime_temp_alloc")?;
                self.ins(I::LocalSet(bytes));
                for (i, a) in args.iter().enumerate() {
                    self.ins(I::LocalGet(bytes));
                    self.emit_slot_get_typed(*a, WasmTy::I32)?;
                    self.ins(I::I32Store(MemArg {
                        offset: (i * 4) as u64,
                        align: 2,
                        memory_index: 0,
                    }));
                }
                if accum {
                    self.emit_slot_get_typed(args[0], WasmTy::I32)?;
                } else {
                    self.ins(I::I32Const(0));
                }
                self.ins(I::LocalGet(bytes));
                self.ins(I::I32Const(n as i32));
                self.call_rt("rut_runtime_value_str_concat")?;
                let res = self.tmp_i32();
                self.ins(I::LocalSet(res));
                self.ins(I::LocalGet(bytes));
                self.call_rt("rut_runtime_temp_free")?;
                self.ins(I::Drop);
                self.check_fault()?;
                for a in args {
                    if self.env.ctx.is_ref(self.slot_ty[*a as usize])
                        && self.slot_owned[*a as usize]
                    {
                        let mark = self.mark();
                        self.emit_slot_get_typed(*a, WasmTy::I32)?;
                        self.call_rt("rut_runtime_value_release")?;
                        self.clear_slot_raw(*a)?;
                        self.reset(mark);
                    }
                }
                self.release_slot_if_owned(dst)?;
                self.ins(I::LocalGet(res));
                self.emit_slot_set_raw(dst)?;
            }
            StrOp::FromVal => {
                let v = args[0];
                let ty = arg_ty.unwrap();
                let bits = self.tmp_i64();
                self.emit_bits_to_local(v, ty, bits)?;
                self.ins(I::LocalGet(bits));
                self.ins(I::I32Const(ty.as_bits() as i32));
                self.call_rt("rut_runtime_value_to_str")?;
                let res = self.tmp_i32();
                self.ins(I::LocalSet(res));
                self.check_fault()?;
                if self.env.ctx.is_ref(ty) && self.slot_owned[v as usize] {
                    self.clear_slot_raw(v)?;
                }
                self.release_slot_if_owned(dst)?;
                self.ins(I::LocalGet(res));
                self.emit_slot_set_raw(dst)?;
            }
        }
        Ok(())
    }

    fn emit_bytes_op(
        &mut self,
        dst: Slot,
        op: BytesOp,
        recv: Option<Slot>,
        args: &[Slot],
        arr_ty: Option<TypeId>,
        _tuple_ty: Option<TypeId>,
    ) -> Result<(), EmitFault> {
        match op {
            BytesOp::NewZeroed => {
                self.emit_slot_get_typed(args[0], WasmTy::I32)?;
                self.call_rt("rut_runtime_value_bytes_zeroed")?;
                self.release_slot_if_owned(dst)?;
                self.emit_slot_set_raw(dst)?;
                self.check_fault()?;
            }
            BytesOp::FromArray => {
                let arr = recv.unwrap();
                let len = self.tmp_i32();
                self.emit_slot_get_typed(arr, WasmTy::I32)?;
                self.call_rt("rut_runtime_value_array_len")?;
                self.ins(I::LocalSet(len));
                let ptr = self.tmp_i32();
                // alloc at least one byte: an empty array never dereferences
                // the buffer but keeps a valid non-null pointer
                self.ins(I::LocalGet(len));
                self.ins(I::I32Const(1));
                self.ins(I::I32Add);
                self.call_rt("rut_runtime_temp_alloc")?;
                self.ins(I::LocalSet(ptr));
                let i = self.tmp_i32();
                self.ins(I::I32Const(0));
                self.ins(I::LocalSet(i));
                self.ins(I::Block(BlockType::Empty));
                self.ins(I::Loop(BlockType::Empty));
                self.ins(I::LocalGet(i));
                self.ins(I::LocalGet(len));
                self.ins(I::I32GeS);
                self.ins(I::BrIf(1));
                self.ins(I::LocalGet(ptr));
                self.ins(I::LocalGet(i));
                self.ins(I::I32Add);
                self.emit_slot_get_typed(arr, WasmTy::I32)?;
                self.ins(I::LocalGet(i));
                self.call_rt("rut_runtime_value_array_get")?;
                self.ins(I::I32WrapI64);
                self.ins(I::I32Store8(MemArg {
                    offset: 0,
                    align: 0,
                    memory_index: 0,
                }));
                self.ins(I::LocalGet(i));
                self.ins(I::I32Const(1));
                self.ins(I::I32Add);
                self.ins(I::LocalSet(i));
                self.ins(I::Br(0));
                self.ins(I::End);
                self.ins(I::End);
                self.ins(I::LocalGet(ptr));
                self.ins(I::LocalGet(len));
                self.call_rt("rut_runtime_value_new_bytes")?;
                let res = self.tmp_i32();
                self.ins(I::LocalSet(res));
                self.ins(I::LocalGet(ptr));
                self.call_rt("rut_runtime_temp_free")?;
                self.ins(I::Drop);
                self.check_fault()?;
                self.release_slot_if_owned(dst)?;
                self.ins(I::LocalGet(res));
                self.emit_slot_set_raw(dst)?;
                let _ = arr_ty;
            }
            BytesOp::Concat => {
                self.emit_slot_get_typed(args[0], WasmTy::I32)?;
                self.emit_slot_get_typed(args[1], WasmTy::I32)?;
                self.call_rt("rut_runtime_value_bytes_concat")?;
                self.release_slot_if_owned(dst)?;
                self.emit_slot_set_raw(dst)?;
                self.check_fault()?;
            }
        }
        Ok(())
    }

    fn emit_bytes_index(
        &mut self,
        dst: Slot,
        bytes: Slot,
        idx: Slot,
        _elem_ty: TypeId,
    ) -> Result<(), EmitFault> {
        let len = self.tmp_i32();
        self.emit_slot_get_typed(bytes, WasmTy::I32)?;
        self.call_rt("rut_runtime_bytes_len")?;
        self.ins(I::LocalSet(len));
        // bounds: idx >= 0 && idx < len
        self.emit_slot_get_typed(idx, WasmTy::I32)?;
        self.ins(I::I32Const(0));
        self.ins(I::I32LtS);
        self.emit_slot_get_typed(idx, WasmTy::I32)?;
        self.ins(I::LocalGet(len));
        self.ins(I::I32GeS);
        self.ins(I::I32Or);
        self.ins(I::If(BlockType::Empty));
        self.ctrl.push(Ctrl::If);
        self.emit_bytes_index_out_of_bounds(idx, len)?;
        self.ins(I::End);
        self.ctrl.pop();
        let ptr = self.tmp_i32();
        self.emit_slot_get_typed(bytes, WasmTy::I32)?;
        self.call_rt("rut_runtime_bytes_ptr")?;
        self.ins(I::LocalSet(ptr));
        self.release_slot_if_owned(dst)?;
        self.ins(I::LocalGet(ptr));
        self.emit_slot_get_typed(idx, WasmTy::I32)?;
        self.ins(I::I32Add);
        self.ins(I::I32Load8U(MemArg {
            offset: 0,
            align: 0,
            memory_index: 0,
        }));
        self.emit_slot_set_raw(dst)?;
        Ok(())
    }

    fn emit_bytes_index_out_of_bounds(&mut self, idx: Slot, len: u32) -> Result<(), EmitFault> {
        let idx_text = self.tmp_i32();
        self.emit_slot_get_typed(idx, WasmTy::I32)?;
        self.ins(I::I64ExtendI32S);
        self.ins(I::I32Const(TY_I32.as_bits() as i32));
        self.call_rt("rut_runtime_value_to_str")?;
        self.ins(I::LocalSet(idx_text));
        let len_text = self.tmp_i32();
        self.ins(I::LocalGet(len));
        self.ins(I::I64ExtendI32S);
        self.ins(I::I32Const(TY_I32.as_bits() as i32));
        self.call_rt("rut_runtime_value_to_str")?;
        self.ins(I::LocalSet(len_text));
        let prefix = *self
            .env
            .ctx
            .strings
            .get("bytes index ")
            .ok_or_else(|| EmitFault::new("missing static string: bytes index prefix"))?;
        let middle = *self
            .env
            .ctx
            .strings
            .get(" out of bounds (len ")
            .ok_or_else(|| EmitFault::new("missing static string: bytes index middle"))?;
        let suffix = *self
            .env
            .ctx
            .strings
            .get(")")
            .ok_or_else(|| EmitFault::new("missing static string: bytes index suffix"))?;
        let parts = self.tmp_i32();
        self.ins(I::I32Const(20));
        self.call_rt("rut_runtime_temp_alloc")?;
        self.ins(I::LocalSet(parts));
        for (off, handle) in [(0u64, prefix), (8, middle), (16, suffix)] {
            self.ins(I::LocalGet(parts));
            self.ins(I::I32Const(handle as i32));
            self.ins(I::I32Store(MemArg {
                offset: off,
                align: 2,
                memory_index: 0,
            }));
        }
        for (off, handle) in [(4u64, idx_text), (12, len_text)] {
            self.ins(I::LocalGet(parts));
            self.ins(I::LocalGet(handle));
            self.ins(I::I32Store(MemArg {
                offset: off,
                align: 2,
                memory_index: 0,
            }));
        }
        let msg = self.tmp_i32();
        self.ins(I::I32Const(0));
        self.ins(I::LocalGet(parts));
        self.ins(I::I32Const(5));
        self.call_rt("rut_runtime_value_str_concat")?;
        self.ins(I::LocalSet(msg));
        self.ins(I::LocalGet(parts));
        self.call_rt("rut_runtime_temp_free")?;
        self.ins(I::Drop);
        let mptr = self.tmp_i32();
        self.ins(I::LocalGet(msg));
        self.call_rt("rut_runtime_str_ptr")?;
        self.ins(I::LocalSet(mptr));
        let mlen = self.tmp_i32();
        self.ins(I::LocalGet(msg));
        self.call_rt("rut_runtime_str_byte_len")?;
        self.ins(I::LocalSet(mlen));
        self.ins(I::I32Const(TrapKind::IndexOutOfBounds.as_u32() as i32));
        self.ins(I::LocalGet(mptr));
        self.ins(I::LocalGet(mlen));
        self.ins(I::LocalGet(self.guard_span_start_local));
        self.ins(I::LocalGet(self.guard_span_end_local));
        self.ins(I::LocalGet(self.guard_trace_local));
        self.call_rt("rut_runtime_fault_new")?;
        self.ins(I::LocalSet(self.trap_local));
        for handle in [msg, idx_text, len_text] {
            self.ins(I::LocalGet(handle));
            self.call_rt("rut_runtime_value_release")?;
        }
        let depth = self.depth_to(Ctrl::Exit)?;
        self.ins(I::Br(depth));
        Ok(())
    }

    fn emit_opaque_unwrap(
        &mut self,
        dst: Slot,
        src: Slot,
        want_ty: TypeId,
    ) -> Result<(), EmitFault> {
        let bits = self.tmp_i64();
        self.emit_slot_get_typed(src, WasmTy::I32)?;
        self.ins(I::I32Const(want_ty.as_bits() as i32));
        self.call_rt("rut_runtime_value_opaque_unbox")?;
        self.ins(I::LocalSet(bits));
        self.check_fault()?;
        self.emit_slot_from_bits(dst, want_ty, bits, false)?;
        Ok(())
    }
}

impl<'e, 'a> FuncEmitter<'e, 'a> {
    fn emit_call_closure(
        &mut self,
        dst: Option<Slot>,
        callee: Slot,
        args: &[Slot],
        fn_ty: TypeId,
    ) -> Result<(), EmitFault> {
        let type_idx = *self.env.closure_call_types.get(&fn_ty).ok_or_else(|| {
            EmitFault::new(format!(
                "closure call type `{}` not interned",
                self.env.ctx.type_name(fn_ty)
            ))
        })?;
        let callee_local = self.tmp_i32();
        self.emit_slot_get_typed(callee, WasmTy::I32)?;
        self.ins(I::LocalSet(callee_local));
        let table_idx = self.tmp_i32();
        self.ins(I::LocalGet(callee_local));
        self.ins(I::I32Const(0));
        self.call_rt("rut_runtime_value_field_get")?;
        self.ins(I::I32WrapI64);
        self.ins(I::LocalSet(table_idx));
        self.ins(I::LocalGet(callee_local));
        for a in args {
            self.emit_slot_get_typed(*a, self.slot_wasm[*a as usize])?;
        }
        self.ins(I::LocalGet(table_idx));
        self.ins(I::CallIndirect {
            type_index: type_idx,
            table_index: 0,
        });
        let res = if let Some(d) = dst {
            let tmp = self.tmp(self.slot_wasm[d as usize]);
            self.ins(I::LocalSet(tmp));
            Some(tmp)
        } else {
            Some({
                self.ins(I::Drop);
                0
            })
        };
        for a in args {
            let mark = self.mark();
            self.clear_slot_raw(*a)?;
            self.reset(mark);
        }
        if self.env.ctx.is_ref(self.slot_ty[callee as usize]) && self.slot_owned[callee as usize] {
            self.emit_slot_get_typed(callee, WasmTy::I32)?;
            self.call_rt("rut_runtime_value_release")?;
            self.clear_slot_raw(callee)?;
        }
        if let (Some(d), Some(tmp)) = (dst, res) {
            if d != 0 || tmp != 0 || dst.is_some() {
                self.release_slot_if_owned(d)?;
                self.ins(I::LocalGet(tmp));
                self.emit_slot_set_raw(d)?;
            }
        }
        self.check_fault()?;
        Ok(())
    }

    fn emit_call_interface(
        &mut self,
        dst: Option<Slot>,
        slot: u32,
        recv: Slot,
        args: &[Slot],
        ret_ty: TypeId,
    ) -> Result<(), EmitFault> {
        let ret_wasm = WasmTy::of_type(&self.env.ctx, ret_ty);
        let res = self.tmp(ret_wasm);
        if let Some(d) = dst {
            self.release_slot_if_owned(d)?;
        }
        // use a dedicated result local zeroed
        self.emit_zero_value(ret_wasm);
        self.ins(I::LocalSet(res));
        let matched = self.tmp_i32();
        self.ins(I::I32Const(0));
        self.ins(I::LocalSet(matched));
        let recv_handle = self.tmp_i32();
        self.emit_slot_get_typed(recv, WasmTy::I32)?;
        self.ins(I::LocalSet(recv_handle));
        let type_id = self.tmp_i32();
        self.ins(I::LocalGet(recv_handle));
        self.ins(I::I32Load(MemArg {
            offset: 8,
            align: 2,
            memory_index: 0,
        }));
        self.ins(I::LocalSet(type_id));
        let linked = self.env.ctx.linked;
        let candidates: Vec<(u32, u32)> = linked
            .vtables
            .iter()
            .enumerate()
            .filter_map(|(t, row)| {
                row.get(slot as usize)
                    .copied()
                    .flatten()
                    .map(|body_id| (t as u32, body_id))
            })
            .collect();
        if candidates.is_empty() {
            self.raise_fault_branch(
                TrapKind::Invalid.as_u32(),
                "interface dispatch has no implementation",
                0,
            )?;
            return Ok(());
        }
        for (t, body_id) in candidates {
            let mark = self.mark();
            let body_key = linked
                .bodies
                .get(body_id as usize)
                .ok_or_else(|| EmitFault::new("vtable body id out of range"))?
                .key
                .clone();
            let direct = match self.env.prog.direct_funcs.get(&body_key).copied() {
                Some(d) => d,
                None => continue,
            };
            let wasm_idx = self.env.import_funcs + direct as u32;
            let takes_self = self.env.prog.funcs[direct].params.len() > args.len();
            self.ins(I::LocalGet(type_id));
            self.ins(I::I32Const(t as i32));
            self.ins(I::I32Eq);
            self.ins(I::If(BlockType::Empty));
            if takes_self {
                self.ins(I::LocalGet(recv_handle));
            }
            for a in args {
                self.emit_slot_get_typed(*a, self.slot_wasm[*a as usize])?;
            }
            self.ins(I::Call(wasm_idx));
            self.ins(I::LocalSet(res));
            self.ins(I::I32Const(1));
            self.ins(I::LocalSet(matched));
            for a in args {
                let arg_mark = self.mark();
                self.clear_slot_raw(*a)?;
                self.reset(arg_mark);
            }
            if takes_self && self.slot_owned[recv as usize] {
                let recv_mark = self.mark();
                self.clear_slot_raw(recv)?;
                self.reset(recv_mark);
            }
            self.ins(I::End);
            self.reset(mark);
        }
        self.ins(I::LocalGet(matched));
        self.ins(I::I32Eqz);
        self.emit_fault_if(
            TrapKind::Invalid.as_u32(),
            "no implementation for interface slot",
        )?;
        self.check_fault()?;
        if let Some(d) = dst {
            self.release_slot_if_owned(d)?;
            self.ins(I::LocalGet(res));
            self.emit_slot_set_raw(d)?;
        }
        Ok(())
    }

    fn emit_host_call(
        &mut self,
        dst: Option<Slot>,
        binding_id: u32,
        args: &[Slot],
        inner_ret_ty: TypeId,
        is_async: bool,
        ret_ty: TypeId,
    ) -> Result<(), EmitFault> {
        let import_idx = *self
            .env
            .host_func
            .get(&binding_id)
            .ok_or_else(|| EmitFault::new("host binding import missing"))?;
        let info = self
            .env
            .ctx
            .host_imports
            .iter()
            .find(|h| h.demand.binding_id == binding_id)
            .ok_or_else(|| EmitFault::new("host demand row missing"))?;
        if info.params.len() != args.len() {
            return Err(EmitFault::new(format!(
                "host call arity mismatch: {} args vs {} params",
                args.len(),
                info.params.len()
            )));
        }
        for pty in &info.params {
            packet_supported(&self.env.ctx, *pty)?;
        }
        packet_supported(&self.env.ctx, inner_ret_ty)?;
        if !is_async {
            packet_supported(&self.env.ctx, ret_ty)?;
        }
        // stage all args through the runtime packet encoder
        let enc = self.tmp_i32();
        self.call_rt("rut_runtime_reflect_packet_new")?;
        self.ins(I::LocalSet(enc));
        for (a, pty) in args.iter().zip(info.params.iter()) {
            let mark = self.mark();
            let b = self.tmp_i64();
            self.emit_bits_to_local(*a, *pty, b)?;
            self.ins(I::LocalGet(enc));
            self.ins(I::I32Const(pty.as_bits() as i32));
            self.ins(I::LocalGet(b));
            self.call_rt("rut_runtime_reflect_packet_push")?;
            self.reset(mark);
        }
        let ptr = self.tmp_i32();
        self.ins(I::LocalGet(enc));
        self.call_rt("rut_runtime_reflect_packet_finish")?;
        self.ins(I::LocalSet(ptr));
        // A fault from push/finish releases the built packet before exit.
        self.call_rt("rut_runtime_fault_pending")?;
        self.ins(I::If(BlockType::Empty));
        self.ctrl.push(Ctrl::If);
        self.ins(I::LocalGet(ptr));
        self.ins(I::If(BlockType::Empty));
        self.ins(I::LocalGet(ptr));
        self.call_rt("rut_runtime_packet_free")?;
        self.ins(I::Drop);
        self.ins(I::End);
        self.ins(I::End);
        self.ctrl.pop();
        self.check_fault()?;
        let total = self.tmp_i32();
        self.ins(I::LocalGet(ptr));
        self.call_rt("rut_runtime_reflect_packet_len")?;
        self.ins(I::LocalSet(total));
        self.call_rt("rut_runtime_fault_pending")?;
        self.ins(I::If(BlockType::Empty));
        self.ctrl.push(Ctrl::If);
        self.ins(I::LocalGet(ptr));
        self.call_rt("rut_runtime_packet_free")?;
        self.ins(I::Drop);
        self.ins(I::End);
        self.ctrl.pop();
        self.check_fault()?;
        // call host import
        self.ins(I::LocalGet(ptr));
        self.ins(I::LocalGet(total));
        self.ins(I::Call(import_idx));
        let token = self.tmp_i32();
        self.ins(I::LocalSet(token));
        self.ins(I::LocalGet(ptr));
        self.call_rt("rut_runtime_packet_free")?;
        self.ins(I::Drop);
        if is_async {
            self.ins(I::LocalGet(token));
            self.ins(I::I32Const(inner_ret_ty.as_bits() as i32));
            self.call_rt("rut_runtime_future_from_host")?;
            let res = self.tmp_i32();
            self.ins(I::LocalSet(res));
            self.check_fault()?;
            if let Some(d) = dst {
                self.release_slot_if_owned(d)?;
                self.ins(I::LocalGet(res));
                self.emit_slot_set_raw(d)?;
            }
        } else {
            self.ins(I::LocalGet(token));
            self.ins(I::I32Const(inner_ret_ty.as_bits() as i32));
            self.call_rt("rut_runtime_adopt_host_result")?;
            let res = self.tmp_i64();
            self.ins(I::LocalSet(res));
            self.check_fault()?;
            if let Some(d) = dst {
                self.emit_slot_from_bits(d, ret_ty, res, false)?;
            }
        }
        // release temporary argument values now consumed by the call
        for a in args {
            if self.env.ctx.is_ref(self.slot_ty[*a as usize]) && self.slot_owned[*a as usize] {
                let mark = self.mark();
                self.emit_slot_get_typed(*a, WasmTy::I32)?;
                self.call_rt("rut_runtime_value_release")?;
                self.clear_slot_raw(*a)?;
                self.reset(mark);
            }
        }
        Ok(())
    }
}

fn packet_unsupported(ctx: &Ctx<'_>, ty: TypeId) -> EmitFault {
    EmitFault::new(format!(
        "packet wire unsupported for type `{}`",
        ctx.type_name(ty)
    ))
}

/// Strict recursive packet-shape predicate: offers and host rows require every
/// nested field/element/key/value to be a packet shape.
fn packet_supported(ctx: &Ctx<'_>, ty: TypeId) -> Result<(), EmitFault> {
    let mut seen = HashSet::new();
    packet_supported_inner(ctx, ty, &mut seen)
}

fn packet_supported_inner(
    ctx: &Ctx<'_>,
    ty: TypeId,
    seen: &mut HashSet<TypeId>,
) -> Result<(), EmitFault> {
    if !seen.insert(ty) {
        return Ok(());
    }
    match ctx.kind(ty) {
        Some(TyKind::Nil)
        | Some(TyKind::Prim(_))
        | Some(TyKind::Str)
        | Some(TyKind::Bytes)
        | Some(TyKind::Opaque)
        | Some(TyKind::Enum { .. }) => Ok(()),
        Some(TyKind::Opt { elem }) | Some(TyKind::Array { elem }) => {
            packet_supported_inner(ctx, *elem, seen)
        }
        Some(TyKind::Map { key, val }) => {
            packet_supported_inner(ctx, *key, seen)?;
            packet_supported_inner(ctx, *val, seen)
        }
        Some(TyKind::Struct { fields }) => {
            for f in fields {
                packet_supported_inner(ctx, f.ty, seen)?;
            }
            Ok(())
        }
        Some(
            TyKind::IfaceObj { .. }
            | TyKind::Fn { .. }
            | TyKind::Future { .. }
            | TyKind::Param { .. }
            | TyKind::Err,
        )
        | None => Err(packet_unsupported(ctx, ty)),
    }
}

impl<'e, 'a> FuncEmitter<'e, 'a> {
    fn wasm_for_type(&self, ty: TypeId) -> WasmTy {
        WasmTy::of_type(&self.env.ctx, ty)
    }

    fn emit_local_to_bits(&mut self, local: u32, ty: TypeId, out: u32) -> Result<(), EmitFault> {
        self.ins(I::LocalGet(local));
        self.emit_value_to_bits(ty)?;
        self.ins(I::LocalSet(out));
        Ok(())
    }

    fn emit_local_from_bits(&mut self, local: u32, ty: TypeId, bits: u32) -> Result<(), EmitFault> {
        self.ins(I::LocalGet(bits));
        if self.env.ctx.is_ref(ty) {
            self.ins(I::I32WrapI64);
        } else {
            match self.env.ctx.kind(ty) {
                Some(TyKind::Prim(PrimTy::Bool)) => {
                    self.ins(I::I32WrapI64);
                    self.ins(I::I32Const(0));
                    self.ins(I::I32Ne);
                }
                Some(TyKind::Prim(PrimTy::I8)) => {
                    self.ins(I::I32WrapI64);
                    self.ins(I::I32Extend8S);
                }
                Some(TyKind::Prim(PrimTy::I16)) => {
                    self.ins(I::I32WrapI64);
                    self.ins(I::I32Extend16S);
                }
                Some(TyKind::Prim(PrimTy::U8)) => {
                    self.ins(I::I32WrapI64);
                    self.ins(I::I32Const(0xff));
                    self.ins(I::I32And);
                }
                Some(TyKind::Prim(PrimTy::U16)) => {
                    self.ins(I::I32WrapI64);
                    self.ins(I::I32Const(0xffff));
                    self.ins(I::I32And);
                }
                Some(TyKind::Prim(PrimTy::I32)) | Some(TyKind::Prim(PrimTy::U32)) => {
                    self.ins(I::I32WrapI64);
                }
                Some(TyKind::Prim(PrimTy::I64)) | Some(TyKind::Prim(PrimTy::U64)) => {}
                Some(TyKind::Prim(PrimTy::F32)) => {
                    self.ins(I::I32WrapI64);
                    self.ins(I::F32ReinterpretI32);
                }
                Some(TyKind::Prim(PrimTy::F64)) => {
                    self.ins(I::F64ReinterpretI64);
                }
                _ => {
                    self.ins(I::I32WrapI64);
                }
            }
        }
        self.ins(I::LocalSet(local));
        Ok(())
    }
}

fn emit_closure_wrap(env: &Env<'_>, direct: usize) -> Result<Function, EmitFault> {
    let plan = &env.prog.funcs[direct];
    let (params, _) = plan_sig(plan)?;
    let nparams = params.len();
    let mut f = Function::new_with_locals_types([]);
    emit_fuel_tick_ins(env, &mut f, 1)?;
    for i in 0..nparams {
        f.instruction(&I::LocalGet((i + 1) as u32));
    }
    let wasm_idx = env.import_funcs + direct as u32;
    f.instruction(&I::Call(wasm_idx));
    f.instruction(&I::End);
    Ok(f)
}

fn emit_poll_selector(env: &Env<'_>) -> Result<Function, EmitFault> {
    let mut f = Function::new_with_locals_types([]);
    emit_fuel_tick_ins(env, &mut f, 1)?;
    if env.prog.poll_funcs.is_empty() {
        f.instruction(&I::I32Const(0));
        f.instruction(&I::End);
        return Ok(f);
    }
    for (poll_id, plan_idx) in &env.prog.poll_funcs {
        f.instruction(&I::LocalGet(0));
        f.instruction(&I::I32Const(*poll_id as i32));
        f.instruction(&I::I32Eq);
        f.instruction(&I::If(BlockType::Empty));
        f.instruction(&I::LocalGet(1));
        f.instruction(&I::LocalGet(2));
        let wasm_idx = env.import_funcs + *plan_idx as u32;
        f.instruction(&I::Call(wasm_idx));
        f.instruction(&I::Return);
        f.instruction(&I::End);
    }
    f.instruction(&I::I32Const(0));
    f.instruction(&I::End);
    Ok(f)
}

fn emit_disposal(env: &Env<'_>, body: usize, cx_ty: TypeId) -> Result<Function, EmitFault> {
    let plan = &env.prog.funcs[body];
    let wasm_params: Vec<WasmTy> = plan
        .params
        .iter()
        .map(|s| plan.slots[*s as usize].wasm)
        .collect();
    let mut f = Function::new_with_locals_types([ValType::I32, ValType::I32]);
    emit_fuel_tick_ins(env, &mut f, 1)?;
    let self_ret = 1u32;
    let cx = 2u32;
    f.instruction(&I::LocalGet(0));
    // call value_retain
    let rt_retain = *env
        .runtime_func
        .get("rut_runtime_value_retain")
        .ok_or_else(|| EmitFault::new("retain import missing"))?;
    f.instruction(&I::Call(rt_retain));
    f.instruction(&I::LocalSet(self_ret));
    // create DisposalContext cell
    f.instruction(&I::I32Const(cx_ty.as_bits() as i32));
    let rt_new = *env
        .runtime_func
        .get("rut_runtime_value_new")
        .ok_or_else(|| EmitFault::new("value_new import missing"))?;
    f.instruction(&I::Call(rt_new));
    f.instruction(&I::LocalSet(cx));
    // call body with (self_ret, cx) matching plan params (if body expects 2);
    if wasm_params.len() >= 2 {
        f.instruction(&I::LocalGet(self_ret));
        f.instruction(&I::LocalGet(cx));
    } else if wasm_params.len() == 1 {
        f.instruction(&I::LocalGet(self_ret));
    }
    let wasm_idx = env.import_funcs + body as u32;
    f.instruction(&I::Call(wasm_idx));
    if plan_sig(plan)?.1.is_some() {
        f.instruction(&I::Drop);
    }
    f.instruction(&I::End);
    Ok(f)
}

fn emit_offer(env: &Env<'_>, offer: usize, direct: usize) -> Result<Function, EmitFault> {
    let o = &env.prog.offers[offer];
    emit_wire_adapter(env, &o.params, o.ret, direct, true)
}

fn emit_interface_adapter(
    env: &Env<'_>,
    body: usize,
    params: &[TypeId],
    ret: TypeId,
) -> Result<Function, EmitFault> {
    // Interface adapters are invoked only by runtime reflection dispatch;
    // ordinary interface calls use direct body dispatch. Existing language
    // features carry open/unsupported shapes (async methods return
    // `Future<T>`, `flow::Flow` holds a callback field), so emit the adapter
    // with the standard ref-handle conversions and let the runtime packet
    // codec return `InvalidPacket` if such an interface is actually
    // reflect-dispatched. Offers and host rows stay strictly validated.
    emit_wire_adapter(env, params, ret, body, false)
}

fn emit_wire_adapter(
    env: &Env<'_>,
    params: &[TypeId],
    ret: TypeId,
    direct: usize,
    validate_packet: bool,
) -> Result<Function, EmitFault> {
    if validate_packet {
        for p in params {
            packet_supported(&env.ctx, *p)?;
        }
        packet_supported(&env.ctx, ret)?;
    }
    let mut fe = FuncEmitter::new(
        env,
        vec![WasmTy::I32, WasmTy::I32],
        Some(WasmTy::I32),
        FuncKind::Adapter,
        Vec::new(),
    );
    fe.emit_fuel_tick(1)?;
    let ok_ptr = fe.tmp_i32();
    fe.ins(I::I32Const(0));
    fe.ins(I::LocalSet(ok_ptr));
    fe.ctrl.push(Ctrl::Exit);
    fe.ins(I::Block(BlockType::Empty));
    let cur = fe.tmp_i32();
    fe.ins(I::LocalGet(0));
    fe.ins(I::LocalGet(1));
    fe.call_rt("rut_runtime_reflect_packet_decode_new")?;
    fe.ins(I::LocalSet(cur));
    fe.check_fault()?;
    let mut locals = Vec::with_capacity(params.len());
    let bits = fe.tmp_i64();
    for p in params {
        fe.ins(I::LocalGet(cur));
        fe.ins(I::I32Const(p.as_bits() as i32));
        fe.call_rt("rut_runtime_reflect_packet_take")?;
        fe.ins(I::LocalSet(bits));
        let wasm = fe.wasm_for_type(*p);
        let l = fe.alloc_local(wasm);
        fe.emit_local_from_bits(l, *p, bits)?;
        locals.push(l);
    }
    fe.ins(I::LocalGet(cur));
    fe.call_rt("rut_runtime_reflect_packet_decode_end")?;
    // If decoding faulted, release any owned ref params already decoded
    // before branching to the trap packet path.
    fe.call_rt("rut_runtime_fault_pending")?;
    fe.ins(I::If(BlockType::Empty));
    fe.ctrl.push(Ctrl::If);
    for (p, l) in params.iter().zip(locals.iter()) {
        if env.ctx.is_ref(*p) {
            fe.ins(I::LocalGet(*l));
            fe.call_rt("rut_runtime_value_release")?;
        }
    }
    fe.ins(I::End);
    fe.ctrl.pop();
    fe.check_fault()?;
    for l in &locals {
        fe.ins(I::LocalGet(*l));
    }
    let direct_idx = env.import_funcs + direct as u32;
    fe.ins(I::Call(direct_idx));
    let ret_wasm = fe.wasm_for_type(ret);
    let result = fe.tmp(ret_wasm);
    fe.ins(I::LocalSet(result));
    fe.check_fault()?;
    let rbits = fe.tmp_i64();
    fe.emit_local_to_bits(result, ret, rbits)?;
    let enc = fe.tmp_i32();
    fe.call_rt("rut_runtime_reflect_packet_new")?;
    fe.ins(I::LocalSet(enc));
    fe.ins(I::LocalGet(enc));
    fe.ins(I::I32Const(ret.as_bits() as i32));
    fe.ins(I::LocalGet(rbits));
    fe.call_rt("rut_runtime_reflect_packet_push")?;
    let pkt = fe.tmp_i32();
    fe.ins(I::LocalGet(enc));
    fe.call_rt("rut_runtime_reflect_packet_finish")?;
    fe.ins(I::LocalSet(pkt));
    fe.check_fault()?;
    if env.ctx.is_ref(ret) {
        fe.ins(I::LocalGet(result));
        fe.call_rt("rut_runtime_value_release")?;
    }
    fe.ins(I::LocalGet(pkt));
    fe.ins(I::LocalSet(ok_ptr));
    let depth = fe.depth_to(Ctrl::Exit)?;
    fe.ins(I::Br(depth));
    fe.ins(I::End);
    fe.ctrl.pop();
    let trap_local = fe.trap_local;
    fe.ins(I::LocalGet(trap_local));
    fe.ins(I::If(BlockType::Empty));
    if env.ctx.is_ref(ret) {
        fe.ins(I::LocalGet(result));
        fe.call_rt("rut_runtime_value_release")?;
    }
    fe.ins(I::LocalGet(pkt));
    fe.ins(I::If(BlockType::Empty));
    fe.ins(I::LocalGet(pkt));
    fe.call_rt("rut_runtime_packet_free")?;
    fe.ins(I::Drop);
    fe.ins(I::End);
    let fpkt = fe.tmp_i32();
    fe.ins(I::LocalGet(trap_local));
    fe.call_rt("rut_runtime_reflect_packet_failed")?;
    fe.ins(I::LocalSet(fpkt));
    fe.ins(I::LocalGet(fpkt));
    fe.ins(I::LocalSet(ok_ptr));
    fe.ins(I::End);
    fe.ins(I::LocalGet(ok_ptr));
    fe.ins(I::End);
    Ok(fe.finish())
}

fn emit_release_plan(env: &Env<'_>, plan: &FuncPlan) -> Result<Function, EmitFault> {
    let mut fe = FuncEmitter::new(env, vec![WasmTy::I32], None, FuncKind::Release, Vec::new());
    if let Some(fn_id) = plan.trace_fn {
        fe.ins(I::I32Const(fn_id as i32));
        fe.call_rt("rut_runtime_trace_push")?;
    }
    fe.emit_fuel_tick(1)?;
    // O(1) scratch: one temp shared by every release entry; param 0 is the
    // state pointer.
    let tmp = fe.tmp_i32();
    for entry in &plan.release_entries {
        let word_off = STATE_BITS_OFFSET + (entry.bit / 32) * 4;
        let mask = 1u32 << (entry.bit % 32);
        fe.ins(I::LocalGet(0));
        fe.ins(I::I32Load(MemArg {
            offset: word_off as u64,
            align: 2,
            memory_index: 0,
        }));
        fe.ins(I::I32Const(mask as i32));
        fe.ins(I::I32And);
        fe.ins(I::If(BlockType::Empty));
        fe.emit_state_field_release(0, entry.offset, tmp)?;
        fe.emit_state_bits_and_not(0, word_off, mask);
        fe.ins(I::End);
    }
    if plan.trace_fn.is_some() {
        fe.call_rt("rut_runtime_trace_pop")?;
    }
    fe.ins(I::End);
    Ok(fe.finish())
}

fn emit_poll_plan(env: &Env<'_>, plan: &FuncPlan) -> Result<Function, EmitFault> {
    let state = plan
        .state
        .clone()
        .ok_or_else(|| EmitFault::new("poll plan missing async state"))?;
    let (params, result) = plan_sig(plan)?;
    let nparams = params.len() as u32;
    let mut slot_local = vec![u32::MAX; plan.slots.len()];
    for (i, s) in plan.params.iter().enumerate() {
        if (*s as usize) >= slot_local.len() {
            return Err(EmitFault::new("poll param slot out of range"));
        }
        slot_local[*s as usize] = i as u32;
    }
    let extra = color_slots(
        plan,
        &mut slot_local,
        nparams + FIXED_LOCALS,
        Some(&state.offsets),
    );
    let mut fe = FuncEmitter::new(env, params, result, plan.kind, extra);
    fe.slot_local = slot_local;
    fe.slot_wasm = plan.slots.iter().map(|s| s.wasm).collect();
    fe.slot_ty = plan.slots.iter().map(|s| s.ty).collect();
    fe.slot_owned = plan.slots.iter().map(|s| s.owned).collect();
    fe.owned_locals = fe.sweep_owned_locals();
    fe.has_state_ptr = true;
    fe.state_offsets = state.offsets.clone();
    fe.async_state = Some(state.clone());
    // state_ptr_local = state param local
    let state_local = fe.slot_local[state.state_slot as usize];
    fe.ins(I::LocalGet(state_local));
    fe.ins(I::LocalSet(fe.state_ptr_local));
    // poll-entry cancel check: release the state, cancel the future and
    // report CANCELLED before any state dispatch runs.
    fe.emit_cancel_check()?;
    fe.ctrl.push(Ctrl::Exit);
    fe.ins(I::Block(BlockType::Empty));
    if let Some(fn_id) = plan.trace_fn {
        fe.ins(I::I32Const(fn_id as i32));
        fe.call_rt("rut_runtime_trace_push")?;
        fe.poll_traced = true;
    }
    fe.emit_fuel_tick(1)?;
    fe.nested(|fe| fe.emit_stmts(&plan.body))?;
    fe.emit_poll_return(0)?;
    fe.ins(I::End);
    fe.ctrl.pop();
    // fault path: release the state, then reject this future with the
    // taken trap and report Failed to complete_poll.
    fe.ins(I::LocalGet(fe.trap_local));
    fe.ins(I::If(BlockType::Empty));
    fe.ins(I::I32Const(state.release_table as i32));
    fe.emit_slot_get(state.state_slot)?;
    fe.call_rt("rut_runtime_release_state")?;
    fe.emit_slot_get(state.fut_slot)?;
    fe.ins(I::LocalGet(fe.trap_local));
    fe.ins(I::I32Const(0));
    fe.call_rt("rut_runtime_future_reject")?;
    fe.emit_poll_return(2)?;
    fe.ins(I::End);
    fe.ins(I::I32Const(0));
    fe.ins(I::End);
    Ok(fe.finish())
}

impl<'e, 'a> FuncEmitter<'e, 'a> {
    fn emit_async_start(
        &mut self,
        dst: Slot,
        state_desc: TypeId,
        poll_id: u32,
        release_table: u32,
        capture_fields: &[ReleaseEntry],
        captures: &[Slot],
    ) -> Result<(), EmitFault> {
        if capture_fields.len() != captures.len() {
            return Err(EmitFault::new("async capture field/arity mismatch"));
        }
        let state_ptr = self.tmp_i32();
        self.ins(I::I32Const(state_desc.as_bits() as i32));
        self.call_rt("rut_runtime_state_alloc")?;
        self.ins(I::LocalSet(state_ptr));
        // state word = 0 (entry)
        self.ins(I::LocalGet(state_ptr));
        self.ins(I::I32Const(0));
        self.ins(I::I32Store(MemArg {
            offset: 0,
            align: 2,
            memory_index: 0,
        }));
        // store retained capture cell handles into state record, marking
        // each capture field initialized in the init bitset
        let cap_tmp = self.tmp_i32();
        for (field, cap) in capture_fields.iter().zip(captures.iter()) {
            self.emit_slot_get_typed(*cap, WasmTy::I32)?;
            self.call_rt("rut_runtime_value_retain")?;
            self.ins(I::LocalSet(cap_tmp));
            self.ins(I::LocalGet(state_ptr));
            self.ins(I::LocalGet(cap_tmp));
            self.ins(I::I32Store(MemArg {
                offset: field.offset as u64,
                align: 2,
                memory_index: 0,
            }));
            let word_off = STATE_BITS_OFFSET + (field.bit / 32) * 4;
            let mask = 1u32 << (field.bit % 32);
            self.emit_state_bits_or(state_ptr, word_off, mask);
        }
        let fut = self.tmp_i32();
        self.ins(I::I32Const(poll_id as i32));
        self.ins(I::I32Const(release_table as i32));
        self.ins(I::LocalGet(state_ptr));
        self.call_rt("rut_runtime_future_mint")?;
        self.ins(I::LocalSet(fut));
        self.release_slot_if_owned(dst)?;
        self.ins(I::LocalGet(fut));
        self.emit_slot_set_raw(dst)?;
        Ok(())
    }

    fn emit_poll_dispatch(&mut self, blocks: &[Vec<Stmt>]) -> Result<(), EmitFault> {
        self.ins(I::Loop(BlockType::Empty));
        self.ctrl.push(Ctrl::Loop);
        self.emit_fuel_tick(1)?;
        let st = self.tmp_i32();
        self.ins(I::LocalGet(self.state_ptr_local));
        self.ins(I::I32Load(MemArg {
            offset: 0,
            align: 2,
            memory_index: 0,
        }));
        self.ins(I::LocalSet(st));
        for (i, block) in blocks.iter().enumerate() {
            self.ins(I::LocalGet(st));
            self.ins(I::I32Const(i as i32));
            self.ins(I::I32Eq);
            self.ins(I::If(BlockType::Empty));
            self.ctrl.push(Ctrl::If);
            self.emit_stmts(block)?;
            self.ins(I::End);
            self.ctrl.pop();
        }
        self.emit_poll_return(0)?;
        self.ins(I::End);
        self.ctrl.pop();
        Ok(())
    }

    fn emit_await(&mut self, dst: Slot, fut: Slot, elem_ty: TypeId) -> Result<(), EmitFault> {
        let state = self
            .async_state
            .clone()
            .ok_or_else(|| EmitFault::new("await outside poll plan"))?;
        self.emit_cancel_check()?;
        let status = self.tmp_i32();
        self.emit_slot_get_typed(fut, WasmTy::I32)?;
        self.call_rt("rut_runtime_future_await")?;
        self.ins(I::LocalSet(status));
        // Ready (0): take the value and fall through to the next state
        self.ins(I::LocalGet(status));
        self.ins(I::I32Eqz);
        self.ins(I::If(BlockType::Empty));
        self.emit_slot_get_typed(fut, WasmTy::I32)?;
        self.ins(I::I32Const(elem_ty.as_bits() as i32));
        self.call_rt("rut_runtime_future_take")?;
        let bits = self.tmp_i64();
        self.ins(I::LocalSet(bits));
        self.emit_slot_from_bits(dst, elem_ty, bits, false)?;
        self.ins(I::Else);
        // Pending (1) or ColdStarted (4): return Pending with state unchanged
        self.ins(I::LocalGet(status));
        self.ins(I::I32Const(1));
        self.ins(I::I32Eq);
        self.ins(I::LocalGet(status));
        self.ins(I::I32Const(4));
        self.ins(I::I32Eq);
        self.ins(I::I32Or);
        self.ins(I::If(BlockType::Empty));
        self.emit_poll_return(0)?;
        self.ins(I::Else);
        // Failed (2)
        self.ins(I::LocalGet(status));
        self.ins(I::I32Const(2));
        self.ins(I::I32Eq);
        self.ins(I::If(BlockType::Empty));
        let trap = self.tmp_i32();
        self.emit_slot_get_typed(fut, WasmTy::I32)?;
        self.call_rt("rut_runtime_future_raise")?;
        self.ins(I::LocalSet(trap));
        self.ins(I::LocalGet(trap));
        self.ins(I::I32Eqz);
        self.ins(I::If(BlockType::Empty));
        let msg = "await on failed future";
        let addr = *self
            .env
            .ctx
            .strings
            .get(msg)
            .ok_or_else(|| EmitFault::new("missing await fault string"))?;
        self.ins(I::I32Const(TrapKind::Invalid.as_u32() as i32));
        self.ins(I::I32Const((addr + 32) as i32));
        self.ins(I::I32Const(msg.len() as i32));
        self.ins(I::LocalGet(self.guard_span_start_local));
        self.ins(I::LocalGet(self.guard_span_end_local));
        self.ins(I::LocalGet(self.guard_trace_local));
        self.call_rt("rut_runtime_fault_new")?;
        self.ins(I::LocalSet(trap));
        self.ins(I::End);
        // release state, then reject the current future
        self.ins(I::I32Const(state.release_table as i32));
        self.emit_slot_get(state.state_slot)?;
        self.call_rt("rut_runtime_release_state")?;
        self.emit_slot_get(state.fut_slot)?;
        self.ins(I::LocalGet(trap));
        self.ins(I::I32Const(0));
        self.call_rt("rut_runtime_future_reject")?;
        self.emit_poll_return(2)?;
        self.ins(I::Else);
        // Cancelled (3) or any unexpected status: release state, then cancel
        self.ins(I::I32Const(state.release_table as i32));
        self.emit_slot_get(state.state_slot)?;
        self.call_rt("rut_runtime_release_state")?;
        self.emit_slot_get(state.fut_slot)?;
        self.call_rt("rut_runtime_future_cancel")?;
        self.emit_poll_return(3)?;
        self.ins(I::End);
        self.ins(I::End);
        self.ins(I::End);
        Ok(())
    }
}
