//! The compiler's structured core-wasm backend (Act 2A).
//!
//! Typed IR is the only semantic IR. `emit_wasm` places the runtime
//! intrinsic nodes (fuel ticks and async cancel checks) on an emitted copy
//! of the retained typed bodies, walks the private linked tables, builds
//! one guest core wasm module plus its neutral metadata (`Emitted`), and
//! never exposes executable IR.

use rut_abi::shape::Shape;

use crate::key::Spec;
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

mod ctx;
mod emit;
mod lower;
mod plan;
