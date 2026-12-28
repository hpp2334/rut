//! The compiler's structured core-wasm backend (Act 2A).
//!
//! Typed IR is the only semantic IR. `emit_wasm` places the runtime
//! intrinsic nodes (fuel ticks and async cancel checks) on an emitted copy
//! of the retained typed bodies, walks the private linked tables, builds
//! one guest core wasm module plus its neutral metadata (`Emitted`), and
//! never exposes executable IR.

use rut_abi::shape::Shape;

use crate::identity::Spec;
use crate::session::Compilation;

/// One callable offer exported by the guest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfferSig {
    /// callable offer name
    pub name: String,
    /// unique wasm export symbol (linker-assigned)
    pub export_symbol: String,
    pub params: Vec<Shape>,
    pub ret: Shape,
}

/// One host-row demand for an exact package `Spec`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostDemandRow {
    pub package: Spec,
    pub package_name: String,
    pub module_path: String,
    pub leaf: String,
    pub row_hash: u64,
    pub binding_id: u32,
    pub type_params: u32,
    /// includes leading type-id leaves + value params
    pub params: Vec<Shape>,
    /// answer-only inner T (never Shape::future)
    pub ret: Shape,
    pub is_async: bool,
}

/// The compiler→driver artifact.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Emitted {
    /// core wasm guest module
    pub module: Vec<u8>,
    /// end of guest static data, start of heap
    pub static_end: u32,
    /// imported funcref table capacity
    pub table_size: u32,
    pub offers: Vec<OfferSig>,
    pub host_demands: Vec<HostDemandRow>,
}

/// A loud, diagnostic-bearing emission refusal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmitError {
    pub msg: String,
}

impl EmitError {
    pub(crate) fn new(msg: impl Into<String>) -> EmitError {
        EmitError { msg: msg.into() }
    }
}

impl std::fmt::Display for EmitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.msg)
    }
}

impl std::error::Error for EmitError {}

pub(crate) fn emit_wasm(compilation: &Compilation) -> Result<Emitted, EmitError> {
    let Some(linked) = &compilation.linked else {
        return Err(EmitError::new("compile produced no linked program"));
    };
    crate::wasm::emit::emit(compilation, linked)
}

pub(crate) fn dump_of(emitted: &Emitted) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "wasm: {} bytes, static_end={:#x}, table_size={}\n",
        emitted.module.len(),
        emitted.static_end,
        emitted.table_size
    ));
    for offer in &emitted.offers {
        out.push_str(&format!(
            "offer {} -> {} ({} params)\n",
            offer.name,
            offer.export_symbol,
            offer.params.len()
        ));
    }
    for d in &emitted.host_demands {
        out.push_str(&format!(
            "demand {}::{} h{:08x}\n",
            d.package_name, d.leaf, d.binding_id
        ));
    }
    out
}

mod captures;
mod ctx;
mod emit;
mod lower;
mod plan;

/// Map a builtin host-key leaf to its runtime export name.
pub(crate) fn builtin_export(leaf: &str) -> Option<&'static str> {
    let explicit = match leaf {
        "capture_stacktrace" => Some("rut_runtime_stack_trace_capture"),
        "trace_len" => Some("rut_runtime_stack_trace_len"),
        "trace_name" => Some("rut_runtime_stack_trace_name"),
        "trace_line" => Some("rut_runtime_stack_trace_line"),
        "trace_col" => Some("rut_runtime_stack_trace_col"),
        "trace_render" => Some("rut_runtime_stack_trace_render"),
        "weak_new" => Some("rut_runtime_weak_new"),
        "weak_upgrade" => Some("rut_runtime_weak_upgrade"),
        _ => None,
    };
    if let Some(name) = explicit {
        return Some(name);
    }
    for row in rut_abi::runtime::builtins::BUILTINS {
        if row.owner == "builtin" && row.leaf == leaf {
            return Some(row.entry.name);
        }
    }
    None
}
