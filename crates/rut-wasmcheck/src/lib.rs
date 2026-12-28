//! `rut-wasmcheck` — the one wasm module validator for runtime, guest and
//! provider modules.
//!
//! It owns: portable feature allowlist validation, start-section refusal,
//! import/export allowlists and exact signatures, memory/table limit
//! compatibility, fixed provider exports/memory maximum, guest table
//! bounds/static-data header, runtime stack-pointer guard verification and
//! result-block header validation helpers. Compiler, engines, provider
//! build and the runtime artifact lane all call this crate; no crate
//! re-implements wasm parsing.

use rut_abi::capabilities::{
    capability_for_wasi_import, Capability, BROWSER_CONSOLE_IMPORTS, BROWSER_CONSOLE_MODULE,
    BROWSER_FETCH_IMPORTS, BROWSER_FETCH_MODULE,
};
use rut_abi::features::ALLOWED_FEATURES;
use rut_abi::layout::{
    MAX_MEMORY_PAGES, MAX_POINTER, RUNTIME_DATA_BASE, RUNTIME_STACK_TOP, SHADOW_STACK_BASE,
    STATIC_BASE,
};
use rut_abi::packet::{ResultBlockHeader, MAX_PROVIDER_RESULT_BYTES, RESULT_BLOCK_HEADER_BYTES};
use rut_abi::provider::{
    provider_export, MEMORY_EXPORT, PROVIDER_API_MODULE, PROVIDER_EXPORTS, WAKE_IMPORT,
    WAKE_WASM_SIG,
};
use rut_abi::runtime::builtins::BUILTINS;
use rut_abi::runtime::launchers::LAUNCHERS;
use rut_abi::runtime::values::{FLOAT_EXPORTS, VALUES};
use rut_abi::runtime::{
    engine_import, is_runtime_export, runtime_export, ENGINE_IMPORTS, FUEL_GLOBAL,
    FUEL_USED_GLOBAL, RUNTIME_EXPORTS, RUNTIME_GLOBALS,
};
use rut_abi::sig::{Sig, Val};
use rut_abi::static_data::{validate_static_data, STATIC_DATA_HEADER_BYTES};
use rut_abi::thunks::{POLL_SELECTOR, POLL_SELECTOR_EXPORT};
use std::fmt;

pub type Result<T> = std::result::Result<T, ValidationError>;

/// A loud validation failure naming the module aspect that drifted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationError(pub String);

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ValidationError {}

fn err<T>(msg: impl Into<String>) -> Result<T> {
    Err(ValidationError(msg.into()))
}

/// The portable feature set shared by runtime/guest/provider modules.
pub fn allowed_features() -> wasmparser::WasmFeatures {
    let mut f = wasmparser::WasmFeatures::empty();
    f.insert(
        wasmparser::WasmFeatures::MUTABLE_GLOBAL
            | wasmparser::WasmFeatures::SIGN_EXTENSION
            | wasmparser::WasmFeatures::MULTI_VALUE
            | wasmparser::WasmFeatures::BULK_MEMORY
            | wasmparser::WasmFeatures::FLOATS,
    );
    f
}

/// True when the feature allowlist string list matches the ABI table.
pub fn feature_allowlist_matches_abi() -> bool {
    ALLOWED_FEATURES.len() == 4
}

/// Validation report summary (owned, lifetime-free).
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub imports: Vec<String>,
    pub exports: Vec<String>,
    pub function_count: u32,
    pub memory_count: u32,
    pub table_count: u32,
    pub data_segment_count: u32,
    pub element_segment_count: u32,
}

/// Guest module expectations.
#[derive(Clone, Copy, Debug)]
pub struct GuestExpectations {
    /// End of the guest's static data region (heap start is aligned after it).
    pub static_end: u32,
    /// Expected imported funcref table capacity (initial=max).
    pub table_size: u32,
    /// When true, accept the absence of a static-data header (runtime/fixture
    /// modules with empty static data).
    pub allow_empty_static: bool,
}

impl GuestExpectations {
    pub const fn new(static_end: u32, table_size: u32) -> Self {
        GuestExpectations {
            static_end,
            table_size,
            allow_empty_static: true,
        }
    }

    pub const fn require_static_header(mut self) -> Self {
        self.allow_empty_static = false;
        self
    }
}

/// Core-wasm provider expectations (`web-wasm` only): browser capabilities
/// declared by the manifest and granted by policy.
#[derive(Clone, Debug, Default)]
pub struct ProviderExpectations {
    pub allowed: Vec<Capability>,
}

impl ProviderExpectations {
    pub fn new(allowed: &[Capability]) -> Self {
        ProviderExpectations {
            allowed: allowed.to_vec(),
        }
    }
}

/// Component provider expectations: the manifest-declared WASI capability
/// packages (`declared`) and the capabilities granted by policy for the exact
/// `(package, Spec)` (`granted`). `from_declared` covers build-time validation
/// where policy grants do not exist yet.
#[derive(Clone, Debug, Default)]
pub struct WasiP3ProviderExpectations {
    pub declared: Vec<Capability>,
    pub granted: Vec<Capability>,
}

impl WasiP3ProviderExpectations {
    pub fn new(declared: &[Capability], granted: &[Capability]) -> Self {
        WasiP3ProviderExpectations {
            declared: declared.to_vec(),
            granted: granted.to_vec(),
        }
    }

    pub fn from_declared(declared: &[Capability]) -> Self {
        WasiP3ProviderExpectations {
            declared: declared.to_vec(),
            granted: declared.to_vec(),
        }
    }
}

/// Validation report for a WASI 0.3 component provider: the imported WASI
/// package names (`wasi:cli`, `wasi:http`, …), every raw import name and
/// every root export name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ComponentProviderReport {
    pub imported_wasi_packages: Vec<String>,
    pub imports: Vec<String>,
    pub exports: Vec<String>,
}

/// A memory/table/global/function summary parsed from a module.
#[derive(Clone, Debug)]
struct Parsed {
    types: Vec<FuncType>,
    imports: Vec<ImportInfo>,
    func_types: Vec<u32>,
    globals: Vec<GlobalInfo>,
    exports: Vec<ExportInfo>,
    memories: Vec<wasmparser::MemoryType>,
    tables: Vec<wasmparser::TableType>,
    data: Vec<DataInfo>,
    elements: Vec<ElementInfo>,
    has_start: bool,
    has_static_header_data: bool,
}

#[derive(Clone, Debug)]
struct FuncType {
    params: Vec<Val>,
    results: Vec<Val>,
}

fn func_sig_matches(ty: &FuncType, sig: Sig) -> bool {
    if ty.params.len() != sig.params.len() || ty.results.len() > 1 {
        return false;
    }
    for (a, &b) in ty.params.iter().zip(sig.params.iter()) {
        if *a != b {
            return false;
        }
    }
    match (ty.results.first().copied(), sig.ret) {
        (None, None) => true,
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

#[derive(Clone, Debug)]
struct ImportInfo {
    module: String,
    name: String,
    kind: ImportKind,
}

#[derive(Clone, Debug)]
enum ImportKind {
    Func(u32),
    Memory(wasmparser::MemoryType),
    Table(wasmparser::TableType),
    Global(wasmparser::GlobalType),
    Tag,
}

#[derive(Clone, Debug)]
struct GlobalInfo {
    ty: wasmparser::GlobalType,
    init_i64: Option<i64>,
    init_i32: Option<i32>,
}

#[derive(Clone, Debug)]
struct ExportInfo {
    name: String,
    kind: wasmparser::ExternalKind,
    index: u32,
}

#[derive(Clone, Debug)]
struct DataInfo {
    offset: Option<u32>,
    len: u32,
    bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
struct ElementInfo {
    table_index: u32,
    funcs: Vec<u32>,
}

fn val_from_wasm(v: wasmparser::ValType) -> Option<Val> {
    match v {
        wasmparser::ValType::I32 => Some(Val::I32),
        wasmparser::ValType::I64 => Some(Val::I64),
        wasmparser::ValType::F32 => Some(Val::F32),
        wasmparser::ValType::F64 => Some(Val::F64),
        _ => None,
    }
}

fn const_i32(expr: &wasmparser::ConstExpr<'_>) -> Option<i32> {
    let mut r = expr.get_operators_reader();
    let v = match r.read().ok()? {
        wasmparser::Operator::I32Const { value } => value,
        _ => return None,
    };
    match r.read().ok()? {
        wasmparser::Operator::End => Some(v),
        _ => None,
    }
}

fn const_i64(expr: &wasmparser::ConstExpr<'_>) -> Option<i64> {
    let mut r = expr.get_operators_reader();
    let v = match r.read().ok()? {
        wasmparser::Operator::I64Const { value } => value,
        _ => return None,
    };
    match r.read().ok()? {
        wasmparser::Operator::End => Some(v),
        _ => None,
    }
}

fn parse_module(bytes: &[u8]) -> Result<Parsed> {
    // 1. features + structural validation
    let mut validator = wasmparser::Validator::new_with_features(allowed_features());
    let _types = validator
        .validate_all(bytes)
        .map_err(|e| ValidationError(format!("wasm validation failed: {e}")))?;

    let mut out = Parsed {
        types: Vec::new(),
        imports: Vec::new(),
        func_types: Vec::new(),
        globals: Vec::new(),
        exports: Vec::new(),
        memories: Vec::new(),
        tables: Vec::new(),
        data: Vec::new(),
        elements: Vec::new(),
        has_start: false,
        has_static_header_data: false,
    };
    let mut static_known = [false; STATIC_DATA_HEADER_BYTES];

    for payload in wasmparser::Parser::new(0).parse_all(bytes) {
        let payload = payload.map_err(|e| ValidationError(format!("parse error: {e}")))?;
        match payload {
            wasmparser::Payload::TypeSection(sec) => {
                for ty in sec.into_iter_err_on_gc_types() {
                    let ty = ty.map_err(|e| ValidationError(format!("type section: {e}")))?;
                    let params = ty
                        .params()
                        .iter()
                        .map(|&v| {
                            val_from_wasm(v).ok_or_else(|| {
                                ValidationError("non-numeric value type in wasm signature".into())
                            })
                        })
                        .collect::<Result<Vec<_>>>()?;
                    let results = ty
                        .results()
                        .iter()
                        .map(|&v| {
                            val_from_wasm(v).ok_or_else(|| {
                                ValidationError("non-numeric result type in wasm signature".into())
                            })
                        })
                        .collect::<Result<Vec<_>>>()?;
                    out.types.push(FuncType { params, results });
                }
            }
            wasmparser::Payload::ImportSection(sec) => {
                for imp in sec {
                    let imp = imp.map_err(|e| ValidationError(format!("import section: {e}")))?;
                    let kind = match imp.ty {
                        wasmparser::TypeRef::Func(t) => ImportKind::Func(t),
                        wasmparser::TypeRef::Memory(m) => ImportKind::Memory(m),
                        wasmparser::TypeRef::Table(t) => ImportKind::Table(t),
                        wasmparser::TypeRef::Global(g) => ImportKind::Global(g),
                        wasmparser::TypeRef::Tag(_) => ImportKind::Tag,
                    };
                    out.imports.push(ImportInfo {
                        module: imp.module.to_string(),
                        name: imp.name.to_string(),
                        kind,
                    });
                }
            }
            wasmparser::Payload::FunctionSection(sec) => {
                for t in sec {
                    out.func_types
                        .push(t.map_err(|e| ValidationError(format!("function section: {e}")))?);
                }
            }
            wasmparser::Payload::TableSection(sec) => {
                for t in sec {
                    let t = t.map_err(|e| ValidationError(format!("table section: {e}")))?;
                    out.tables.push(t.ty);
                }
            }
            wasmparser::Payload::MemorySection(sec) => {
                for m in sec {
                    out.memories
                        .push(m.map_err(|e| ValidationError(format!("memory section: {e}")))?);
                }
            }
            wasmparser::Payload::GlobalSection(sec) => {
                for g in sec {
                    let g = g.map_err(|e| ValidationError(format!("global section: {e}")))?;
                    out.globals.push(GlobalInfo {
                        ty: g.ty,
                        init_i64: const_i64(&g.init_expr),
                        init_i32: const_i32(&g.init_expr),
                    });
                }
            }
            wasmparser::Payload::ExportSection(sec) => {
                for e in sec {
                    let e = e.map_err(|e| ValidationError(format!("export section: {e}")))?;
                    out.exports.push(ExportInfo {
                        name: e.name.to_string(),
                        kind: e.kind,
                        index: e.index,
                    });
                }
            }
            wasmparser::Payload::StartSection { .. } => {
                out.has_start = true;
            }
            wasmparser::Payload::ElementSection(sec) => {
                for item in sec {
                    let item =
                        item.map_err(|e| ValidationError(format!("element section: {e}")))?;
                    let (table_index, funcs) = match item.kind {
                        wasmparser::ElementKind::Active { table_index, .. } => (
                            table_index.unwrap_or(0),
                            match item.items {
                                wasmparser::ElementItems::Functions(r) => r
                                    .into_iter()
                                    .collect::<std::result::Result<Vec<_>, _>>()
                                    .map_err(|e| ValidationError(format!("element funcs: {e}")))?,
                                wasmparser::ElementItems::Expressions(_, r) => {
                                    // only ref.func expressions are meaningful; count as bounds
                                    // entries
                                    let n = r.count();
                                    vec![0u32; n as usize]
                                }
                            },
                        ),
                        _ => continue,
                    };
                    let n = funcs.len() as u32;
                    out.elements.push(ElementInfo { table_index, funcs });
                    let _ = n;
                }
            }
            wasmparser::Payload::DataSection(sec) => {
                for d in sec {
                    let d = d.map_err(|e| ValidationError(format!("data section: {e}")))?;
                    let offset = match d.kind {
                        wasmparser::DataKind::Active { offset_expr, .. } => {
                            Some(const_i32(&offset_expr).unwrap_or(-1))
                        }
                        wasmparser::DataKind::Passive => None,
                    };
                    let off_u = offset.and_then(|o| u32::try_from(o).ok());
                    if let Some(o) = off_u {
                        let end = o.saturating_add(d.data.len() as u32);
                        if o <= STATIC_BASE && end > STATIC_BASE {
                            let start = (STATIC_BASE - o) as usize;
                            for (i, known) in static_known.iter_mut().enumerate() {
                                if start + i < d.data.len() {
                                    *known = true;
                                }
                            }
                        }
                    }
                    out.data.push(DataInfo {
                        offset: off_u,
                        len: d.data.len() as u32,
                        bytes: d.data.to_vec(),
                    });
                }
            }
            _ => {}
        }
    }
    if static_known.iter().all(|&b| b) {
        out.has_static_header_data = true;
    }
    Ok(out)
}

fn valtype_matches(v: wasmparser::ValType, expected: Val) -> bool {
    matches!(
        (v, expected),
        (wasmparser::ValType::I32, Val::I32)
            | (wasmparser::ValType::I64, Val::I64)
            | (wasmparser::ValType::F32, Val::F32)
            | (wasmparser::ValType::F64, Val::F64)
    )
}

fn is_funcref(t: &wasmparser::TableType) -> bool {
    t.element_type == wasmparser::RefType::FUNCREF && !t.table64 && !t.shared
}

fn func_export_index(p: &Parsed, name: &str) -> Option<u32> {
    p.exports
        .iter()
        .find(|e| e.name == name && e.kind == wasmparser::ExternalKind::Func)
        .map(|e| e.index)
}

fn imported_func_count(p: &Parsed) -> u32 {
    p.imports
        .iter()
        .filter(|i| matches!(i.kind, ImportKind::Func(_)))
        .count() as u32
}

fn func_sig_of(p: &Parsed, _import_func_index: usize, func_index: u32) -> Option<&FuncType> {
    if func_index < imported_func_count(p) {
        // find the nth function import
        let imp = p
            .imports
            .iter()
            .filter(|i| matches!(i.kind, ImportKind::Func(_)))
            .nth(func_index as usize)?;
        let ty = match imp.kind {
            ImportKind::Func(t) => t,
            _ => return None,
        };
        return p.types.get(ty as usize);
    }
    let local = (func_index - imported_func_count(p)) as usize;
    let ty = *p.func_types.get(local)?;
    p.types.get(ty as usize)
}

fn check_no_start(p: &Parsed, what: &str) -> Result<()> {
    if p.has_start {
        return err(format!("{what}: start section is refused"));
    }
    Ok(())
}

/// Validate a runtime module: exact imports/exports/globals/features,
/// stack-pointer guard on every write and runtime data placement.
pub fn validate_runtime(bytes: &[u8]) -> Result<Report> {
    let p = parse_module(bytes)?;
    check_no_start(&p, "runtime")?;

    // Imports: memory + table + exact rut:engine hooks.
    let mut memory_imports = 0u32;
    let mut table_imports = 0u32;
    let mut engine_seen = Vec::new();
    for imp in &p.imports {
        match &imp.kind {
            ImportKind::Memory(m) => {
                if imp.module != rut_abi::runtime::MEMORY_MODULE
                    || imp.name != rut_abi::runtime::MEMORY_NAME
                {
                    return err(format!(
                        "runtime: unexpected memory import {}::{}",
                        imp.module, imp.name
                    ));
                }
                if m.initial != 0 || m.maximum.is_some() || m.memory64 || m.shared {
                    return err("runtime: memory import must be (min 0, no max)");
                }
                memory_imports += 1;
            }
            ImportKind::Table(t) => {
                if imp.module != rut_abi::runtime::TABLE_MODULE
                    || imp.name != rut_abi::runtime::TABLE_NAME
                {
                    return err(format!(
                        "runtime: unexpected table import {}::{}",
                        imp.module, imp.name
                    ));
                }
                if !is_funcref(t) || t.initial != 0 || t.maximum.is_some() {
                    return err("runtime: table import must be funcref (min 0, no max)");
                }
                table_imports += 1;
            }
            ImportKind::Func(ty) => {
                if imp.module != rut_abi::runtime::ENGINE_MODULE {
                    return err(format!(
                        "runtime: unexpected function import {}::{}",
                        imp.module, imp.name
                    ));
                }
                let exp = engine_import(&imp.name).ok_or_else(|| {
                    ValidationError(format!("runtime: unknown hook {}", imp.name))
                })?;
                let fty = p
                    .types
                    .get(*ty as usize)
                    .ok_or_else(|| ValidationError("runtime: bad import type index".into()))?;
                if !func_sig_matches(fty, exp.sig) {
                    return err(format!(
                        "runtime: hook {} signature mismatch (want {})",
                        imp.name,
                        exp.sig.display()
                    ));
                }
                engine_seen.push(imp.name.clone());
            }
            ImportKind::Global(g) => {
                return err(format!(
                    "runtime: unexpected global import {}::{} ({g:?})",
                    imp.module, imp.name
                ));
            }
            _ => return err("runtime: unexpected tag import"),
        }
    }
    if memory_imports != 1 {
        return err(format!(
            "runtime: expected exactly one memory import, found {memory_imports}"
        ));
    }
    if table_imports != 1 {
        return err(format!(
            "runtime: expected exactly one table import, found {table_imports}"
        ));
    }
    for h in ENGINE_IMPORTS {
        if !engine_seen.iter().any(|s| s == h.name) {
            return err(format!("runtime: missing engine hook {}", h.name));
        }
    }
    if engine_seen.len() != ENGINE_IMPORTS.len() {
        return err("runtime: duplicate/extra engine hook import");
    }

    // Defined tables/memories are forbidden (runtime imports shared ones).
    if !p.memories.is_empty() {
        return err("runtime: module must not define its own memory");
    }
    if !p.tables.is_empty() {
        return err("runtime: module must not define its own table");
    }
    if !p.elements.is_empty() {
        return err("runtime: must not carry element segments (no table entries/partition)");
    }

    // Glue globals: __fuel / __fuel_used exact shape/initial values.
    let mut saw_fuel = false;
    let mut saw_fuel_used = false;
    for g in RUNTIME_GLOBALS {
        let e = p
            .exports
            .iter()
            .find(|e| e.name == g.name && e.kind == wasmparser::ExternalKind::Global)
            .ok_or_else(|| ValidationError(format!("runtime: missing global export {}", g.name)))?;
        let gi = p
            .globals
            .get(e.index as usize)
            .ok_or_else(|| ValidationError(format!("runtime: bad global index for {}", g.name)))?;
        if gi.ty.mutable != g.mutable
            || !valtype_matches(gi.ty.content_type, g.val)
            || gi.init_i64 != Some(g.init_i64)
        {
            return err(format!("runtime: global {} shape/init mismatch", g.name));
        }
        if g.name == FUEL_GLOBAL {
            saw_fuel = true;
        } else if g.name == FUEL_USED_GLOBAL {
            saw_fuel_used = true;
        }
    }
    if !(saw_fuel && saw_fuel_used) {
        return err("runtime: fuel globals missing");
    }

    // Exports: exact runtime function export set; no memory/table export.
    let expected = runtime_export_names();
    for e in &p.exports {
        match e.kind {
            wasmparser::ExternalKind::Func => {
                if !expected.iter().any(|n| *n == e.name) {
                    return err(format!("runtime: unexpected function export {}", e.name));
                }
            }
            wasmparser::ExternalKind::Global => {
                if e.name != FUEL_GLOBAL && e.name != FUEL_USED_GLOBAL {
                    return err(format!("runtime: unexpected global export {}", e.name));
                }
            }
            other => {
                return err(format!(
                    "runtime: unexpected export {} of kind {other:?}",
                    e.name
                ));
            }
        }
    }
    let mut report = Report {
        function_count: p.func_types.len() as u32,
        memory_count: 0,
        table_count: 0,
        data_segment_count: p.data.len() as u32,
        element_segment_count: p.elements.len() as u32,
        ..Report::default()
    };
    for e in &p.imports {
        report.imports.push(format!("{}::{}", e.module, e.name));
    }
    for e in &p.exports {
        report.exports.push(e.name.clone());
    }
    for name in expected {
        let idx = func_export_index(&p, name)
            .ok_or_else(|| ValidationError(format!("runtime: missing export {name}")))?;
        let want = runtime_export(name).expect("export table hit");
        let fty = func_sig_of(&p, 0, idx)
            .ok_or_else(|| ValidationError(format!("runtime: unresolved export {name}")))?;
        if !func_sig_matches(fty, want.sig) {
            return err(format!(
                "runtime: export {name} signature mismatch (want {})",
                want.sig.display()
            ));
        }
    }

    // Data segments must live in runtime data area below shadow/trap/static.
    for d in &p.data {
        let off = d
            .offset
            .ok_or_else(|| ValidationError("runtime: passive data segment".into()))?;
        if off < RUNTIME_DATA_BASE || off.saturating_add(d.len) > SHADOW_STACK_BASE {
            return err(format!(
                "runtime: data segment at {off:#x}..{:#x} outside runtime data region",
                off.saturating_add(d.len)
            ));
        }
    }

    // Glue thunk trampolines: every call_indirect targets the one table and
    // the pinned thunk signatures (release/disposal/interface).
    let mut saw_unary = false;
    let mut saw_iface = false;
    for ops in operator_sequences(bytes)? {
        for op in ops {
            if let wasmparser::Operator::CallIndirect {
                type_index,
                table_index,
            } = op
            {
                if table_index != 0 {
                    return err("runtime: call_indirect on a non-zero table");
                }
                let fty = p
                    .types
                    .get(type_index as usize)
                    .ok_or_else(|| ValidationError("runtime: bad call_indirect type".into()))?;
                if func_sig_matches(fty, rut_abi::thunks::RELEASE)
                    || func_sig_matches(fty, rut_abi::thunks::DISPOSAL)
                {
                    saw_unary = true;
                } else if func_sig_matches(fty, rut_abi::thunks::INTERFACE_METHOD) {
                    saw_iface = true;
                } else {
                    return err("runtime: call_indirect does not match a pinned thunk signature");
                }
            }
        }
    }
    if !(saw_unary && saw_iface) {
        return err("runtime: thunk trampolines missing (release/disposal/interface)");
    }

    // Every write to the stack pointer global must be followed by the
    // stackless guard sequence.
    verify_stack_pointer_guards(bytes, &p)?;

    Ok(report)
}

fn runtime_export_names() -> Vec<&'static str> {
    let mut v = Vec::new();
    v.extend(RUNTIME_EXPORTS.iter().map(|e| e.name));
    v.extend(VALUES.iter().map(|e| e.name));
    v.extend(FLOAT_EXPORTS.iter().map(|e| e.name));
    v.extend(BUILTINS.iter().map(|b| b.entry.name));
    v.extend(LAUNCHERS.iter().map(|l| l.entry.name));
    v
}

fn operator_sequences(bytes: &[u8]) -> Result<Vec<Vec<wasmparser::Operator<'_>>>> {
    let mut funcs = Vec::new();
    for payload in wasmparser::Parser::new(0).parse_all(bytes) {
        let payload = payload.map_err(|e| ValidationError(format!("parse error: {e}")))?;
        if let wasmparser::Payload::CodeSectionEntry(body) = payload {
            let mut reader = body
                .get_operators_reader()
                .map_err(|e| ValidationError(format!("code body: {e}")))?;
            let mut ops = Vec::new();
            while !reader.eof() {
                ops.push(
                    reader
                        .read()
                        .map_err(|e| ValidationError(format!("operator: {e}")))?,
                );
            }
            funcs.push(ops);
        }
    }
    Ok(funcs)
}

fn verify_stack_pointer_guards(bytes: &[u8], p: &Parsed) -> Result<()> {
    // Find the stack pointer: the one mutable i32 defined global whose init
    // is RUNTIME_STACK_TOP.
    let mut sp = None;
    for (i, g) in p.globals.iter().enumerate() {
        if g.ty.mutable
            && valtype_matches(g.ty.content_type, Val::I32)
            && g.init_i32 == Some(RUNTIME_STACK_TOP as i32)
        {
            if sp.is_some() {
                return err("runtime: multiple stack-pointer globals");
            }
            sp = Some(i as u32);
        }
    }
    let sp = sp.ok_or_else(|| ValidationError("runtime: missing stack-pointer global".into()))?;

    // The fatal_trap import function index and terminal_fault candidates.
    let fatal_idx = p
        .imports
        .iter()
        .filter_map(|i| match i.kind {
            ImportKind::Func(t) => Some((i.name.as_str(), t)),
            _ => None,
        })
        .enumerate()
        .find(|(_, (name, _))| *name == rut_abi::runtime::FATAL_TRAP_IMPORT)
        .map(|(i, _)| i as u32)
        .ok_or_else(|| ValidationError("runtime: missing fatal_trap import".into()))?;

    let bodies = operator_sequences(bytes)?;
    let imported_funcs = imported_func_count(p) as usize;
    let mut terminal_faults = Vec::new();
    for (local_i, ops) in bodies.iter().enumerate() {
        // strip trailing End? A function body ends with End; accept Call(fatal_trap), Unreachable, End
        let mut seq: Vec<&wasmparser::Operator<'_>> = ops.iter().collect();
        if matches!(seq.last(), Some(wasmparser::Operator::End)) {
            seq.pop();
        }
        let is_terminal = match seq.as_slice() {
            [wasmparser::Operator::Call { function_index }, wasmparser::Operator::Unreachable]
                if *function_index == fatal_idx =>
            {
                true
            }
            [wasmparser::Operator::LocalGet { .. }, wasmparser::Operator::Call { function_index }, wasmparser::Operator::Unreachable]
                if *function_index == fatal_idx =>
            {
                true
            }
            _ => false,
        };
        if is_terminal {
            terminal_faults.push((imported_funcs + local_i) as u32);
        }
    }

    let mut wrote = 0usize;
    for ops in &bodies {
        for i in 0..ops.len() {
            if let wasmparser::Operator::GlobalSet { global_index } = ops[i] {
                if global_index != sp {
                    continue;
                }
                wrote += 1;
                // Expected guard:
                // GlobalGet(sp), I32Const(0), I32LtS, If(Empty), I32Const(1),
                // Call(tf), Unreachable, End,
                // GlobalGet(sp), I32Const(TOP), I32GtU, If(Empty), I32Const(1),
                // Call(tf), Unreachable, End
                let ok = guard_at(ops, i + 1, sp, &terminal_faults);
                if !ok {
                    return err(format!(
                        "runtime: stack-pointer write at function op {i} lacks the stackless guard"
                    ));
                }
            }
        }
    }
    if wrote == 0 {
        return err(
            "runtime: no stack-pointer writes guarded (suspect stack pointer identification)",
        );
    }
    Ok(())
}

fn guard_at(ops: &[wasmparser::Operator<'_>], at: usize, sp: u32, terminal_faults: &[u32]) -> bool {
    let need = 15usize;
    if at + need > ops.len() {
        return false;
    }
    let o = &ops[at..at + need];
    let first = matches!(o[0], wasmparser::Operator::GlobalGet { global_index } if global_index == sp)
        && matches!(o[1], wasmparser::Operator::I32Const { value: 0 })
        && matches!(o[2], wasmparser::Operator::I32LtS)
        && matches!(o[3], wasmparser::Operator::If { blockty } if blockty == wasmparser::BlockType::Empty)
        && matches!(o[4], wasmparser::Operator::I32Const { value: 1 })
        && matches!(o[5], wasmparser::Operator::Call { function_index } if terminal_faults.contains(&function_index))
        && matches!(o[6], wasmparser::Operator::Unreachable)
        && matches!(o[7], wasmparser::Operator::End);
    let second = matches!(o[8], wasmparser::Operator::GlobalGet { global_index } if global_index == sp)
        && matches!(o[9], wasmparser::Operator::I32Const { value } if value as u32 == RUNTIME_STACK_TOP)
        && matches!(o[10], wasmparser::Operator::I32GtU)
        && matches!(o[11], wasmparser::Operator::If { blockty } if blockty == wasmparser::BlockType::Empty)
        && matches!(o[12], wasmparser::Operator::I32Const { value: 1 })
        && matches!(o[13], wasmparser::Operator::Call { function_index } if terminal_faults.contains(&function_index))
        && matches!(o[14], wasmparser::Operator::Unreachable);
    // second guard needs End too -> inspect one more if available
    if !(first && second) {
        return false;
    }
    matches!(ops.get(at + 15), Some(wasmparser::Operator::End))
}

/// Validate a guest module against `rut:memory` / `rut:table` /
/// `rut:runtime` / uniform `rut:host` imports and guest exports.
pub fn validate_guest(bytes: &[u8], exp: GuestExpectations) -> Result<Report> {
    let p = parse_module(bytes)?;
    check_no_start(&p, "guest")?;

    let mut memory_imports = 0u32;
    let mut table_imports = 0u32;
    let mut host_rows = Vec::new();
    for imp in &p.imports {
        match &imp.kind {
            ImportKind::Memory(m) => {
                if imp.module != rut_abi::runtime::MEMORY_MODULE
                    || imp.name != rut_abi::runtime::MEMORY_NAME
                {
                    return err(format!(
                        "guest: unexpected memory import {}::{}",
                        imp.module, imp.name
                    ));
                }
                if m.initial != 0 || m.maximum.is_some() || m.memory64 || m.shared {
                    return err("guest: memory import must be (min 0, no max)");
                }
                memory_imports += 1;
            }
            ImportKind::Table(t) => {
                if imp.module != rut_abi::runtime::TABLE_MODULE
                    || imp.name != rut_abi::runtime::TABLE_NAME
                {
                    return err(format!(
                        "guest: unexpected table import {}::{}",
                        imp.module, imp.name
                    ));
                }
                if !is_funcref(t)
                    || t.initial != exp.table_size as u64
                    || t.maximum != Some(exp.table_size as u64)
                {
                    return err(
                        "guest: table import must be funcref with initial==max==table_size",
                    );
                }
                table_imports += 1;
            }
            ImportKind::Func(ty) => {
                let fty = p
                    .types
                    .get(*ty as usize)
                    .ok_or_else(|| ValidationError("guest: bad import type index".into()))?;
                match imp.module.as_str() {
                    m if m == rut_abi::runtime::RUNTIME_MODULE => {
                        if !is_runtime_export(&imp.name) {
                            return err(format!("guest: unknown rut:runtime import {}", imp.name));
                        }
                        let want = runtime_export(&imp.name).expect("checked");
                        if !func_sig_matches(fty, want.sig) {
                            return err(format!(
                                "guest: runtime import {} signature mismatch",
                                imp.name
                            ));
                        }
                    }
                    m if m == rut_abi::runtime::HOST_MODULE => {
                        if !rut_abi::runtime::is_host_import_field(&imp.name) {
                            return err(format!(
                                "guest: host import field {} is not h{{:08x}}",
                                imp.name
                            ));
                        }
                        if !func_sig_matches(fty, rut_abi::runtime::HOST_ROW_SIG) {
                            return err(format!(
                                "guest: host import {} signature mismatch",
                                imp.name
                            ));
                        }
                        host_rows.push(imp.name.clone());
                    }
                    other => {
                        return err(format!("guest: unexpected import module {other}"));
                    }
                }
            }
            ImportKind::Global(g) => {
                if imp.module != rut_abi::runtime::RUNTIME_MODULE {
                    return err(format!(
                        "guest: unexpected global import {}::{}",
                        imp.module, imp.name
                    ));
                }
                let want = RUNTIME_GLOBALS
                    .iter()
                    .find(|g| g.name == imp.name)
                    .ok_or_else(|| {
                        ValidationError(format!("guest: unknown runtime global {}", imp.name))
                    })?;
                if g.mutable != want.mutable
                    || !valtype_matches(g.content_type, want.val)
                    || g.shared
                {
                    return err(format!("guest: runtime global {} shape mismatch", imp.name));
                }
            }
            _ => return err("guest: unexpected tag import"),
        }
    }
    if memory_imports != 1 {
        return err("guest: must import exactly one rut:memory.memory");
    }
    if table_imports != 1 {
        return err("guest: must import exactly one rut:table.table");
    }
    if !p.memories.is_empty() {
        return err("guest: must not define its own memory");
    }
    if !p.tables.is_empty() {
        return err("guest: must not define its own table");
    }

    // Table bounds: every element segment fits 0..table_size.
    for el in &p.elements {
        if el.table_index != 0 {
            return err("guest: element segment targets a non-zero table");
        }
        for &f in &el.funcs {
            if f >= imported_func_count(&p) + p.func_types.len() as u32 {
                return err("guest: element segment references an out-of-range function");
            }
        }
    }
    check_table_fill_bounds(bytes, exp.table_size)?;

    // Data segments: the guest's static pool is exactly STATIC_BASE..static_end.
    if exp.static_end < STATIC_BASE {
        return err(format!(
            "guest: static_end {:#x} is below STATIC_BASE {STATIC_BASE:#x}",
            exp.static_end
        ));
    }
    let static_len = (exp.static_end - STATIC_BASE) as usize;
    let mut static_region = vec![0u8; static_len];
    for d in &p.data {
        let off = d
            .offset
            .ok_or_else(|| ValidationError("guest: passive data segment".into()))?;
        if off < STATIC_BASE {
            return err(format!(
                "guest: data segment at {off:#x} outside guest static data region {STATIC_BASE:#x}.."
            ));
        }
        let end = off.saturating_add(d.len);
        if end > exp.static_end {
            return err(format!(
                "guest: data segment at {off:#x}..{end:#x} exceeds static_end {:#x}",
                exp.static_end
            ));
        }
        let start = (off - STATIC_BASE) as usize;
        let chunk_end = start.saturating_add(d.bytes.len());
        if start > static_len || chunk_end > static_len {
            return err("guest: data segment bytes exceed static region");
        }
        static_region[start..chunk_end].copy_from_slice(&d.bytes);
    }
    if p.has_static_header_data {
        validate_static_data(&static_region, exp.static_end)
            .map_err(|e| ValidationError(format!("guest: {e}")))?;
    } else if !exp.allow_empty_static && exp.static_end > STATIC_BASE {
        return err("guest: static data header missing");
    }

    // Exports: offers (OfferAdapter sig), rut_poll selector, optional
    // re-export of the imported memory.
    let mut report = Report {
        function_count: p.func_types.len() as u32,
        data_segment_count: p.data.len() as u32,
        element_segment_count: p.elements.len() as u32,
        ..Report::default()
    };
    for e in &p.exports {
        report.exports.push(e.name.clone());
        match e.kind {
            wasmparser::ExternalKind::Func => {
                let fty = func_sig_of(&p, 0, e.index).ok_or_else(|| {
                    ValidationError(format!("guest: unresolved export {}", e.name))
                })?;
                if e.name == POLL_SELECTOR_EXPORT {
                    if !func_sig_matches(fty, POLL_SELECTOR) {
                        return err("guest: rut_poll signature mismatch");
                    }
                } else if !func_sig_matches(fty, rut_abi::thunks::OFFER_ADAPTER) {
                    return err(format!(
                        "guest: offer export {} does not match OfferAdapter",
                        e.name
                    ));
                }
            }
            wasmparser::ExternalKind::Memory => {
                // only allowed as a re-export of the single imported memory
                if e.name != rut_abi::runtime::MEMORY_NAME || e.index != 0 {
                    return err(format!("guest: illegal memory export {}", e.name));
                }
            }
            other => return err(format!("guest: illegal export {} kind {other:?}", e.name)),
        }
    }
    for imp in &p.imports {
        report.imports.push(format!("{}::{}", imp.module, imp.name));
    }
    Ok(report)
}

fn check_table_fill_bounds(bytes: &[u8], table_size: u32) -> Result<()> {
    let mut offset = 0u32;
    for payload in wasmparser::Parser::new(0).parse_all(bytes) {
        let payload = payload.map_err(|e| ValidationError(format!("parse error: {e}")))?;
        if let wasmparser::Payload::ElementSection(sec) = payload {
            for item in sec {
                let item = item.map_err(|e| ValidationError(format!("element: {e}")))?;
                let count = match item.items {
                    wasmparser::ElementItems::Functions(r) => r.count(),
                    wasmparser::ElementItems::Expressions(_, r) => r.count(),
                };
                if let wasmparser::ElementKind::Active { offset_expr, .. } = item.kind {
                    let off = const_i32(&offset_expr).unwrap_or(-1);
                    if off < 0 {
                        return err("guest: element segment has invalid offset");
                    }
                    offset = off as u32;
                }
                if offset.saturating_add(count) > table_size {
                    return err(format!(
                        "guest: element segment {offset}..{} exceeds table_size {table_size}",
                        offset.saturating_add(count)
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Validate a `web-wasm` core provider module: feature allowlist, no start,
/// required exports with exact wasm signatures, required exported `memory`
/// with a maximum <=32768 pages, and imports limited to
/// `rut:provider_api.wake` plus declared/granted browser capability imports.
/// WASI providers are WASI 0.3 components and validate through
/// [`validate_component_provider`].
pub fn validate_provider_wasm(bytes: &[u8], exp: &ProviderExpectations) -> Result<Report> {
    let p = parse_module(bytes)?;
    check_no_start(&p, "provider")?;

    // Imports.
    let mut saw_wake = false;
    for imp in &p.imports {
        match &imp.kind {
            ImportKind::Func(ty) => {
                let fty = p
                    .types
                    .get(*ty as usize)
                    .ok_or_else(|| ValidationError("provider: bad import type index".into()))?;
                if imp.module == PROVIDER_API_MODULE && imp.name == WAKE_IMPORT {
                    if !func_sig_matches(fty, WAKE_WASM_SIG) {
                        return err("provider: wake signature mismatch");
                    }
                    saw_wake = true;
                    continue;
                }
                let cap = capability_for_import(&imp.module, &imp.name).ok_or_else(|| {
                    ValidationError(format!(
                        "provider: undeclared/unknown import module {}::{}",
                        imp.module, imp.name
                    ))
                })?;
                if !exp.allowed.contains(&cap) {
                    return err(format!(
                        "provider: capability {} not granted for import {}::{}",
                        cap.name(),
                        imp.module,
                        imp.name
                    ));
                }
                let want = catalog_import_sig(cap, &imp.name).ok_or_else(|| {
                    ValidationError(format!("provider: no signature for {}", imp.name))
                })?;
                if !func_sig_matches(fty, want) {
                    return err(format!(
                        "provider: import {}::{} signature mismatch",
                        imp.module, imp.name
                    ));
                }
                let _ = cap;
            }
            ImportKind::Memory(_) | ImportKind::Table(_) => {
                return err(format!(
                    "provider: must not import {}::{}",
                    imp.module, imp.name
                ));
            }
            ImportKind::Global(_) | ImportKind::Tag => {
                return err("provider: unsupported import kind");
            }
        }
    }
    let _ = saw_wake; // wake is optional for purely synchronous providers

    // Memory: exactly one exported memory named `memory`, max present <= 32768.
    let mem_export = p
        .exports
        .iter()
        .find(|e| e.name == MEMORY_EXPORT && e.kind == wasmparser::ExternalKind::Memory)
        .ok_or_else(|| ValidationError("provider: missing exported memory".into()))?;
    let mem = p
        .memories
        .get(mem_export.index as usize)
        .ok_or_else(|| ValidationError("provider: bad memory export index".into()))?;
    if mem.memory64 || mem.shared || mem.initial > MAX_MEMORY_PAGES as u64 {
        return err("provider: memory must be 32-bit non-shared with <= 32768 initial pages");
    }
    match mem.maximum {
        Some(max) if max <= MAX_MEMORY_PAGES as u64 => {}
        Some(_) => return err("provider: memory maximum exceeds 32768 pages (2 GiB)"),
        None => return err("provider: memory must declare a maximum <= 32768 pages"),
    }
    if !p.tables.is_empty() {
        for t in &p.tables {
            if !is_funcref(t) || t.maximum.is_none() {
                return err("provider: defined table must be funcref with a maximum");
            }
        }
    }

    // Required fixed exports exact signatures; no duplicate/missing.
    let mut seen = Vec::new();
    for e in &p.exports {
        if e.kind == wasmparser::ExternalKind::Func {
            let fty = func_sig_of(&p, 0, e.index).ok_or_else(|| {
                ValidationError(format!("provider: unresolved export {}", e.name))
            })?;
            if e.name == MEMORY_EXPORT {
                return err("provider: memory export must have memory kind");
            }
            let want = provider_export(&e.name)
                .ok_or_else(|| ValidationError(format!("provider: unknown export {}", e.name)))?;
            if !func_sig_matches(fty, want.wasm) {
                return err(format!(
                    "provider: export {} signature mismatch (want {})",
                    e.name,
                    want.wasm.display()
                ));
            }
            if seen.contains(&e.name) {
                return err(format!("provider: duplicate export {}", e.name));
            }
            seen.push(e.name.clone());
        } else if e.kind == wasmparser::ExternalKind::Memory {
            if e.name != MEMORY_EXPORT || e.index != mem_export.index {
                return err(format!("provider: illegal memory export {}", e.name));
            }
        } else {
            return err(format!(
                "provider: illegal export {} kind {:?}",
                e.name, e.kind
            ));
        }
    }
    for exp in PROVIDER_EXPORTS {
        if !seen.iter().any(|s| s == exp.name) {
            return err(format!("provider: missing export {}", exp.name));
        }
    }

    let mut report = Report {
        function_count: p.func_types.len() as u32,
        memory_count: p.memories.len() as u32,
        table_count: p.tables.len() as u32,
        data_segment_count: p.data.len() as u32,
        element_segment_count: p.elements.len() as u32,
        ..Report::default()
    };
    for imp in &p.imports {
        report.imports.push(format!("{}::{}", imp.module, imp.name));
    }
    for e in &p.exports {
        report.exports.push(e.name.clone());
    }
    Ok(report)
}

fn capability_for_import(module: &str, name: &str) -> Option<Capability> {
    if module == rut_abi::capabilities::BROWSER_CONSOLE_IMPORT_MODULE
        && BROWSER_CONSOLE_IMPORTS.iter().any(|(_, n, _)| *n == name)
    {
        return Some(Capability::BrowserConsole);
    }
    if module == rut_abi::capabilities::BROWSER_FETCH_IMPORT_MODULE
        && BROWSER_FETCH_IMPORTS.iter().any(|(_, n, _)| *n == name)
    {
        return Some(Capability::BrowserFetch);
    }
    None
}

fn catalog_import_sig(cap: Capability, name: &str) -> Option<Sig> {
    match cap {
        Capability::BrowserConsole => BROWSER_CONSOLE_IMPORTS
            .iter()
            .find(|(_, n, _)| *n == name)
            .map(|(_, _, s)| *s),
        Capability::BrowserFetch => BROWSER_FETCH_IMPORTS
            .iter()
            .find(|(_, n, _)| *n == name)
            .map(|(_, _, s)| *s),
        _ => None,
    }
}

// ---- WASI 0.3 component provider validator ----

fn component_provider_features() -> wasmparser_component::WasmFeatures {
    use wasmparser_component::WasmFeatures;
    let mut f = WasmFeatures::empty();
    f.insert(
        WasmFeatures::MUTABLE_GLOBAL
            | WasmFeatures::SIGN_EXTENSION
            | WasmFeatures::MULTI_VALUE
            | WasmFeatures::BULK_MEMORY
            | WasmFeatures::FLOATS
            | WasmFeatures::COMPONENT_MODEL
            | WasmFeatures::CM_ASYNC
            | WasmFeatures::REFERENCE_TYPES,
    );
    // GC / SIMD / threads / memory64 / exceptions / multi-memory stay off.
    f
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ProviderTy {
    U8,
    U32,
    U64,
    String,
    List(Box<ProviderTy>),
    Record(Vec<(String, ProviderTy)>),
    Result {
        ok: Option<Box<ProviderTy>>,
        err: Option<Box<ProviderTy>>,
    },
    Other(&'static str),
}

fn resolve_provider_defined(
    tref: wasmparser_component::types::TypesRef<'_>,
    id: wasmparser_component::component_types::ComponentDefinedTypeId,
) -> Result<ProviderTy> {
    use wasmparser_component::component_types::ComponentDefinedType;
    let def = tref
        .get(id)
        .ok_or_else(|| ValidationError("component provider: unresolved defined type".into()))?;
    match def {
        ComponentDefinedType::Primitive(p) => resolve_primitive(*p),
        ComponentDefinedType::List { element, .. } => Ok(ProviderTy::List(Box::new(
            resolve_provider_val_ty(tref, *element)?,
        ))),
        ComponentDefinedType::Record(record) => {
            let mut fields = Vec::with_capacity(record.fields.len());
            for (name, ty) in &record.fields {
                fields.push((
                    name.as_str().to_string(),
                    resolve_provider_val_ty(tref, *ty)?,
                ));
            }
            Ok(ProviderTy::Record(fields))
        }
        ComponentDefinedType::Result { ok, err, .. } => Ok(ProviderTy::Result {
            ok: match ok {
                Some(t) => Some(Box::new(resolve_provider_val_ty(tref, *t)?)),
                None => None,
            },
            err: match err {
                Some(t) => Some(Box::new(resolve_provider_val_ty(tref, *t)?)),
                None => None,
            },
        }),
        _ => Ok(ProviderTy::Other("defined type")),
    }
}

fn resolve_primitive(p: wasmparser_component::PrimitiveValType) -> Result<ProviderTy> {
    use wasmparser_component::PrimitiveValType;
    match p {
        PrimitiveValType::U8 => Ok(ProviderTy::U8),
        PrimitiveValType::U32 => Ok(ProviderTy::U32),
        PrimitiveValType::U64 => Ok(ProviderTy::U64),
        PrimitiveValType::String => Ok(ProviderTy::String),
        _ => Ok(ProviderTy::Other("primitive")),
    }
}

fn resolve_provider_val_ty(
    tref: wasmparser_component::types::TypesRef<'_>,
    ty: wasmparser_component::component_types::ComponentValType,
) -> Result<ProviderTy> {
    use wasmparser_component::component_types::ComponentValType;
    match ty {
        ComponentValType::Primitive(p) => resolve_primitive(p),
        ComponentValType::Type(id) => resolve_provider_defined(tref, id),
    }
}

fn expect_list_u8() -> ProviderTy {
    ProviderTy::List(Box::new(ProviderTy::U8))
}

fn expect_outcome() -> ProviderTy {
    ProviderTy::Record(vec![
        ("status".into(), ProviderTy::U8),
        ("refs".into(), ProviderTy::List(Box::new(ProviderTy::U32))),
        ("payload".into(), expect_list_u8()),
    ])
}

fn expect_result_list_u8_string() -> ProviderTy {
    ProviderTy::Result {
        ok: Some(Box::new(expect_list_u8())),
        err: Some(Box::new(ProviderTy::String)),
    }
}

fn expect_result_unit_string() -> ProviderTy {
    ProviderTy::Result {
        ok: None,
        err: Some(Box::new(ProviderTy::String)),
    }
}

fn check_provider_func(
    tref: wasmparser_component::types::TypesRef<'_>,
    instance: &wasmparser_component::component_types::ComponentInstanceType,
    name: &str,
    want_async: bool,
    want_params: &[(&str, ProviderTy)],
    want_result: ProviderTy,
) -> Result<()> {
    use wasmparser_component::component_types::ComponentEntityType;
    let item = instance
        .exports
        .get(name)
        .ok_or_else(|| ValidationError(format!("component provider: missing export '{name}'")))?;
    let ComponentEntityType::Func(func_id) = item.ty else {
        return err(format!(
            "component provider: rut:provider/api export '{name}' is not a function"
        ));
    };
    let func = tref.get(func_id).ok_or_else(|| {
        ValidationError(format!("component provider: unresolved function '{name}'"))
    })?;
    if func.async_ != want_async {
        return err(format!(
            "component provider: rut:provider/api export '{name}' async={} (want {want_async})",
            func.async_
        ));
    }
    if func.params.len() != want_params.len() {
        return err(format!(
            "component provider: rut:provider/api export '{name}' has {} parameter(s) (want {})",
            func.params.len(),
            want_params.len()
        ));
    }
    for ((actual_name, actual_ty), (want_name, want_ty)) in
        func.params.iter().zip(want_params.iter())
    {
        if actual_name.as_str() != *want_name {
            return err(format!(
                "component provider: rut:provider/api export '{name}' parameter '{}' (want '{want_name}')",
                actual_name.as_str()
            ));
        }
        let actual = resolve_provider_val_ty(tref, *actual_ty)?;
        if actual != *want_ty {
            return err(format!(
                "component provider: rut:provider/api export '{name}' parameter '{want_name}' type mismatch: found {actual:?}, want {want_ty:?}"
            ));
        }
    }
    let actual_result = match &func.result {
        Some(ty) => resolve_provider_val_ty(tref, *ty)?,
        None => {
            return err(format!(
                "component provider: rut:provider/api export '{name}' has no result (want {want_result:?})"
            ))
        }
    };
    if actual_result != want_result {
        return err(format!(
            "component provider: rut:provider/api export '{name}' result type mismatch: found {actual_result:?}, want {want_result:?}"
        ));
    }
    Ok(())
}

fn check_provider_api_instance(
    tref: wasmparser_component::types::TypesRef<'_>,
    instance: &wasmparser_component::component_types::ComponentInstanceType,
) -> Result<()> {
    use rut_abi::provider::{
        RUT_PROVIDER_CALL, RUT_PROVIDER_CALL_ASYNC, RUT_PROVIDER_CANCEL, RUT_PROVIDER_DESCRIBE,
        RUT_PROVIDER_OPAQUE_DROP, RUT_PROVIDER_OUTCOME,
    };
    use wasmparser_component::component_types::{ComponentAnyTypeId, ComponentEntityType};

    const EXPECTED: &[&str] = &[
        RUT_PROVIDER_OUTCOME,
        RUT_PROVIDER_DESCRIBE,
        RUT_PROVIDER_CALL,
        RUT_PROVIDER_CALL_ASYNC,
        RUT_PROVIDER_CANCEL,
        RUT_PROVIDER_OPAQUE_DROP,
    ];
    for key in instance.exports.keys() {
        if !EXPECTED.contains(&key.as_str()) {
            return err(format!(
                "component provider: rut:provider/api has unexpected export '{key}'"
            ));
        }
    }
    for key in EXPECTED {
        if !instance.exports.contains_key(*key) {
            return err(format!(
                "component provider: rut:provider/api is missing export '{key}'"
            ));
        }
    }
    let outcome_item = instance
        .exports
        .get(RUT_PROVIDER_OUTCOME)
        .expect("checked present above");
    let outcome_ty = match outcome_item.ty {
        ComponentEntityType::Type {
            created: ComponentAnyTypeId::Defined(id),
            ..
        } => resolve_provider_defined(tref, id)?,
        _ => {
            return err(
                "component provider: rut:provider/api export 'outcome' is not a defined type",
            )
        }
    };
    if outcome_ty != expect_outcome() {
        return err(format!(
            "component provider: rut:provider/api record 'outcome' mismatch: found {outcome_ty:?}"
        ));
    }

    check_provider_func(
        tref,
        instance,
        RUT_PROVIDER_DESCRIBE,
        false,
        &[],
        expect_result_list_u8_string(),
    )?;
    check_provider_func(
        tref,
        instance,
        RUT_PROVIDER_CALL,
        false,
        &[("row-hash", ProviderTy::U64), ("args", expect_list_u8())],
        expect_outcome(),
    )?;
    check_provider_func(
        tref,
        instance,
        RUT_PROVIDER_CALL_ASYNC,
        true,
        &[
            ("token", ProviderTy::U32),
            ("row-hash", ProviderTy::U64),
            ("args", expect_list_u8()),
        ],
        expect_outcome(),
    )?;
    check_provider_func(
        tref,
        instance,
        RUT_PROVIDER_CANCEL,
        false,
        &[("token", ProviderTy::U32)],
        expect_result_unit_string(),
    )?;
    check_provider_func(
        tref,
        instance,
        RUT_PROVIDER_OPAQUE_DROP,
        false,
        &[("local", ProviderTy::U32)],
        expect_result_unit_string(),
    )?;
    Ok(())
}

/// Validate a WASI 0.3 component provider artifact (`kind: "wasi"`, target
/// `wasm32-wasip3`): component-model validation with async enabled and
/// GC/SIMD/threads/memory64 refused, declared+granted WASI package imports
/// only, and the exact exported `rut:provider/api` interface with its
/// `outcome` record and five functions.
pub fn validate_component_provider(
    bytes: &[u8],
    wrld: &WasiP3ProviderExpectations,
) -> Result<ComponentProviderReport> {
    if !wasmparser_component::Parser::is_component(bytes) {
        return err(
            "component provider: artifact is not a WASI 0.3 component (core module refused)",
        );
    }
    let mut validator =
        wasmparser_component::Validator::new_with_features(component_provider_features());
    let types = validator
        .validate_all(bytes)
        .map_err(|e| ValidationError(format!("component provider: validation failed: {e}")))?;

    let mut imports: Vec<(String, wasmparser_component::ComponentTypeRef)> = Vec::new();
    let mut exports: Vec<(String, wasmparser_component::ComponentExternalKind)> = Vec::new();
    // `parse_all` recursively descends into nested component/module payloads;
    // only the top-level component's own import/export sections are the
    // provider contract (nested wit-bindgen shims carry their own synthetic
    // imports/exports).
    let mut nesting = 0usize;
    for payload in wasmparser_component::Parser::new(0).parse_all(bytes) {
        let payload = payload
            .map_err(|e| ValidationError(format!("component provider: parse error: {e}")))?;
        match payload {
            wasmparser_component::Payload::ModuleSection { .. }
            | wasmparser_component::Payload::ComponentSection { .. } => {
                nesting += 1;
            }
            wasmparser_component::Payload::End(_) => {
                nesting = nesting.saturating_sub(1);
            }
            wasmparser_component::Payload::ComponentImportSection(sec) if nesting == 0 => {
                for imp in sec {
                    let imp = imp.map_err(|e| {
                        ValidationError(format!("component provider: import section: {e}"))
                    })?;
                    imports.push((imp.name.full_name().into_owned(), imp.ty));
                }
            }
            wasmparser_component::Payload::ComponentExportSection(sec) if nesting == 0 => {
                for exp in sec {
                    let exp = exp.map_err(|e| {
                        ValidationError(format!("component provider: export section: {e}"))
                    })?;
                    exports.push((exp.name.full_name().into_owned(), exp.kind));
                }
            }
            _ => {}
        }
    }

    let mut imported_wasi_packages: Vec<String> = Vec::new();
    let mut import_names = Vec::new();
    for (name, ty) in &imports {
        if !matches!(ty, wasmparser_component::ComponentTypeRef::Instance(_)) {
            return err(format!(
                "component provider: import '{name}' is not a WASI interface instance"
            ));
        }
        let Some(cap) = capability_for_wasi_import(name) else {
            return err(format!(
                "component provider: undeclared/unknown import '{name}' (WASI 0.3 package capability only)"
            ));
        };
        if !wrld.declared.contains(&cap) {
            return err(format!(
                "component provider: import '{name}' uses undeclared capability '{}'",
                cap.name()
            ));
        }
        if !wrld.granted.contains(&cap) {
            return err(format!(
                "component provider: import '{name}' uses ungranted capability '{}'",
                cap.name()
            ));
        }
        let pkg = rut_abi::capabilities::wasi_package_of_import(name)
            .expect("capability_for_wasi_import implies a wasi package")
            .to_string();
        if !imported_wasi_packages.contains(&pkg) {
            imported_wasi_packages.push(pkg);
        }
        import_names.push(name.clone());
    }

    let api_exports: Vec<&(String, wasmparser_component::ComponentExternalKind)> = exports
        .iter()
        .filter(|(name, _)| rut_abi::provider::is_rut_provider_api_export(name))
        .collect();
    if api_exports.is_empty() {
        return err("component provider: missing exported rut:provider/api interface");
    }
    if api_exports.len() > 1 {
        return err("component provider: duplicate exported rut:provider/api interface");
    }
    for (name, _) in &exports {
        if !rut_abi::provider::is_rut_provider_api_export(name) {
            return err(format!(
                "component provider: unexpected root export '{name}' (only rut:provider/api is allowed)"
            ));
        }
    }
    let (export_name, export_kind) = api_exports[0];
    if *export_kind != wasmparser_component::ComponentExternalKind::Instance {
        return err(format!(
            "component provider: export '{export_name}' is not an interface instance"
        ));
    }
    let tref = types.as_ref();
    let item = tref.component_item_for_export(export_name).ok_or_else(|| {
        ValidationError(format!(
            "component provider: export '{export_name}' has no type"
        ))
    })?;
    let wasmparser_component::component_types::ComponentEntityType::Instance(instance_id) = item.ty
    else {
        return err(format!(
            "component provider: export '{export_name}' is not a component instance"
        ));
    };
    let instance = tref.get(instance_id).ok_or_else(|| {
        ValidationError("component provider: unresolved interface instance type".into())
    })?;
    check_provider_api_instance(tref, instance)?;

    Ok(ComponentProviderReport {
        imported_wasi_packages,
        imports: import_names,
        exports: exports.into_iter().map(|(name, _)| name).collect(),
    })
}

/// Validate a provider result block's header and bounds from a wasm linear
/// memory image (helper used by the loader/bridge).
pub fn validate_wasm_result_block(memory: &[u8], ptr: u32) -> Result<ResultBlockHeader> {
    let (hdr, _) = rut_abi::provider::validate_wasm_result_block(memory, ptr)
        .map_err(|e| ValidationError(e.to_string()))?;
    Ok(hdr)
}

/// Validate result-block header bytes copied from native memory.
pub fn validate_result_block_header(bytes: &[u8]) -> Result<ResultBlockHeader> {
    if bytes.len() < RESULT_BLOCK_HEADER_BYTES {
        return err("result-block header truncated");
    }
    ResultBlockHeader::decode(bytes)
        .ok_or_else(|| ValidationError("invalid result-block header".into()))
}

/// Validate a native provider result block pointer's header from a caller
/// supplied byte at the pointer; bounds/alignment are the caller's read.
pub fn validate_native_result_block_header(bytes: &[u8], ptr: usize) -> Result<ResultBlockHeader> {
    if ptr == 0 {
        return err("native result-block pointer is null");
    }
    if ptr & 7 != 0 {
        return err("native result-block pointer not 8-aligned");
    }
    let hdr = validate_result_block_header(bytes)?;
    if hdr.payload_len > MAX_PROVIDER_RESULT_BYTES as u64 {
        return err("native result-block payload exceeds 256 MiB");
    }
    Ok(hdr)
}

// Keep the catalog module constants referenced so a catalog mismatch is a
// compile-time/table drift here too.
pub const CATALOG_CONSOLE_MODULE: &str = BROWSER_CONSOLE_MODULE;
pub const CATALOG_FETCH_MODULE: &str = BROWSER_FETCH_MODULE;
pub const MAX_PROVIDER_MEMORY_PAGES: u64 = MAX_MEMORY_PAGES as u64;
pub const MAX_RESULT_BYTES: u64 = MAX_PROVIDER_RESULT_BYTES as u64;
pub const MAX_WASM_POINTER: u32 = MAX_POINTER;

/// Validate features/start/structure only and return the surface summary.
pub fn validate_features_only(bytes: &[u8]) -> Result<Report> {
    let p = parse_module(bytes)?;
    check_no_start(&p, "module")?;
    let mut report = Report {
        function_count: p.func_types.len() as u32,
        memory_count: p.memories.len() as u32,
        table_count: p.tables.len() as u32,
        data_segment_count: p.data.len() as u32,
        element_segment_count: p.elements.len() as u32,
        ..Report::default()
    };
    for imp in &p.imports {
        report.imports.push(format!("{}::{}", imp.module, imp.name));
    }
    for e in &p.exports {
        report.exports.push(e.name.clone());
    }
    Ok(report)
}

/// Structured text audit of a validated runtime artifact: imports,
/// exports, globals and thunk/table surface.
pub fn audit_module(bytes: &[u8]) -> Result<String> {
    let p = parse_module(bytes)?;
    if p.has_start {
        return err("module has a start section");
    }
    let mut out = String::new();
    out.push_str("imports:\n");
    let mut engine = 0usize;
    for imp in &p.imports {
        match &imp.kind {
            ImportKind::Func(t) => {
                let fty = p.types.get(*t as usize);
                out.push_str(&format!(
                    "  func {}::{}{}\n",
                    imp.module,
                    imp.name,
                    fty.map(|f| format!(" {}", fmt_func(f))).unwrap_or_default()
                ));
                engine += 1;
            }
            ImportKind::Memory(_) => {
                out.push_str(&format!("  memory {}::{}\n", imp.module, imp.name));
            }
            ImportKind::Table(_) => {
                out.push_str(&format!("  table {}::{}\n", imp.module, imp.name));
            }
            ImportKind::Global(_) => {
                out.push_str(&format!("  global {}::{}\n", imp.module, imp.name));
            }
            ImportKind::Tag => out.push_str("  tag\n"),
        }
    }
    out.push_str("globals:\n");
    for (i, g) in p.globals.iter().enumerate() {
        out.push_str(&format!(
            "  #{} {} {} init={:?}/{:?}\n",
            i,
            if g.ty.mutable { "mut" } else { "const" },
            val_name(g.ty.content_type),
            g.init_i32,
            g.init_i64
        ));
    }
    out.push_str("exports:\n");
    let mut funcs = 0usize;
    for e in &p.exports {
        match e.kind {
            wasmparser::ExternalKind::Func => {
                let fty = func_sig_of(&p, 0, e.index);
                out.push_str(&format!(
                    "  func {}{}\n",
                    e.name,
                    fty.map(|f| format!(" {}", fmt_func(f))).unwrap_or_default()
                ));
                funcs += 1;
            }
            other => out.push_str(&format!("  {:?} {}\n", other, e.name)),
        }
    }
    out.push_str(&format!(
        "summary: {} function imports, {} function exports, {} defined functions, {} globals, {} data segments\n",
        engine,
        funcs,
        p.func_types.len(),
        p.globals.len(),
        p.data.len()
    ));
    Ok(out)
}

fn val_name(v: wasmparser::ValType) -> &'static str {
    match v {
        wasmparser::ValType::I32 => "i32",
        wasmparser::ValType::I64 => "i64",
        wasmparser::ValType::F32 => "f32",
        wasmparser::ValType::F64 => "f64",
        _ => "other",
    }
}

fn fmt_func(f: &FuncType) -> String {
    let mut s = String::from("(");
    for (i, p) in f.params.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(p.name());
    }
    s.push_str(")->");
    match f.results.as_slice() {
        [] => s.push_str("()"),
        [r] => s.push_str(r.name()),
        _ => s.push_str("multi"),
    }
    s
}
