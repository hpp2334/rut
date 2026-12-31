//! The compiler's structured core-wasm backend (Act 2A).
//!
//! Typed IR is the only semantic IR. `emit_wasm` places the runtime
//! intrinsic nodes (fuel ticks and async cancel checks) on an emitted copy
//! of the retained typed bodies, walks the private linked tables, builds
//! one guest core wasm module plus its neutral metadata (`Emitted`), and
//! never exposes executable IR.

use rut_abi::shape::Shape;
use rut_ast::lexer::diag::Diag;

use crate::key::Spec;
use crate::session::files::ModuleFileSpan;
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

/// A loud, diagnostic-bearing emission refusal. When the refusal came
/// from a source node, `diag` carries the located `Diag` (file label,
/// span and message) the driver renders through its one renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmitError {
    pub message: String,
    pub diag: Option<Diag>,
}

impl EmitError {
    pub(crate) fn new(msg: impl Into<String>) -> EmitError {
        EmitError {
            message: msg.into(),
            diag: None,
        }
    }
}

impl std::fmt::Display for EmitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for EmitError {}

/// The backend's internal refusal: the public message plus its source
/// site when one exists (the owning package and the filed span).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EmitFault {
    pub(crate) msg: String,
    pub(crate) pkg: Option<Spec>,
    pub(crate) span: Option<ModuleFileSpan>,
}

impl EmitFault {
    pub(crate) fn new(msg: impl Into<String>) -> EmitFault {
        EmitFault {
            msg: msg.into(),
            pkg: None,
            span: None,
        }
    }

    /// Attach a source site only when the fault has none yet (the
    /// innermost node wins).
    pub(crate) fn or_at(mut self, pkg: &Spec, span: ModuleFileSpan) -> EmitFault {
        if self.span.is_none() && !span.is_none() {
            self.pkg = Some(pkg.clone());
            self.span = Some(span);
        }
        self
    }
}

impl From<EmitError> for EmitFault {
    fn from(e: EmitError) -> EmitFault {
        EmitFault::new(e.message)
    }
}

pub(crate) fn emit_wasm(compilation: &Compilation) -> Result<Emitted, EmitError> {
    let Some(linked) = &compilation.linked else {
        return Err(EmitError::new("compile produced no linked program"));
    };
    crate::wasm::emit::emit(compilation, linked).map_err(|f| {
        let diag = match (&f.pkg, f.span) {
            (Some(pkg), Some(span)) if !span.is_none() => {
                Some(compilation.emit_diag(pkg, span, f.msg.clone()))
            }
            _ => None,
        };
        EmitError {
            message: f.msg,
            diag,
        }
    })
}

mod ctx;
mod emit;
mod lower;
mod plan;
