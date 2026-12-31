//! Core provider ABI validation schema: the fixed provider export table,
//! the `rut:provider/api` interface-export predicate and result-block
//! header checks.

use rut_abi::layout::MAX_POINTER;
use rut_abi::packet::{ResultBlockHeader, MAX_PROVIDER_RESULT_BYTES, RESULT_BLOCK_HEADER_BYTES};
use rut_abi::provider::{
    EXPORT_ABI_V1, EXPORT_ALLOC_V1, EXPORT_CALL_ASYNC_V1, EXPORT_CALL_V1, EXPORT_CANCEL_ASYNC_V1,
    EXPORT_DESCRIBE_V1, EXPORT_FREE_V1, EXPORT_INIT_V1, EXPORT_OPAQUE_DROP_V1,
    EXPORT_POLL_ASYNC_V1, EXPORT_RESET_V1, EXPORT_RESULT_FREE_V1, RUT_PROVIDER_API_EXPORT,
    RUT_PROVIDER_API_EXPORT_VERSIONED,
};
use rut_abi::sig::{Sig, Val};

use crate::{Result, ValidationError};

/// True when `name` is the `rut:provider/api` interface export spelling
/// (either the bare interface name or the exact package-versioned form).
pub fn is_rut_provider_api_export(name: &str) -> bool {
    str_eq(name, RUT_PROVIDER_API_EXPORT) || str_eq(name, RUT_PROVIDER_API_EXPORT_VERSIONED)
}

const fn str_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut i = 0;
    while i < ab.len() {
        if ab[i] != bb[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// Provider export signature entry (core wasm ABI v1).
#[derive(Clone, Copy, Debug)]
pub struct ProviderExport {
    pub name: &'static str,
    /// Exact core wasm signature.
    pub wasm: Sig,
}

const S_VOID_I32: Sig = Sig::new(&[], Some(Val::I32));
const S_I32_I32: Sig = Sig::new(&[Val::I32], Some(Val::I32));
const S_I32X2_I32: Sig = Sig::new(&[Val::I32, Val::I32], Some(Val::I32));
const S_I64_I32X2_I32: Sig = Sig::new(&[Val::I64, Val::I32, Val::I32], Some(Val::I32));
const S_I64_I32X3_I32: Sig = Sig::new(&[Val::I64, Val::I32, Val::I32, Val::I32], Some(Val::I32));

/// Exact fixed provider exports v1 (core wasm ABI v1 forms).
pub const PROVIDER_EXPORTS: &[ProviderExport] = &[
    ProviderExport {
        name: EXPORT_ABI_V1,
        wasm: S_VOID_I32,
    },
    ProviderExport {
        name: EXPORT_INIT_V1,
        wasm: S_VOID_I32,
    },
    ProviderExport {
        name: EXPORT_RESET_V1,
        wasm: S_VOID_I32,
    },
    ProviderExport {
        name: EXPORT_ALLOC_V1,
        wasm: S_I32_I32,
    },
    ProviderExport {
        name: EXPORT_FREE_V1,
        wasm: S_I32X2_I32,
    },
    ProviderExport {
        name: EXPORT_RESULT_FREE_V1,
        wasm: S_I32_I32,
    },
    ProviderExport {
        name: EXPORT_DESCRIBE_V1,
        wasm: S_VOID_I32,
    },
    ProviderExport {
        name: EXPORT_CALL_V1,
        wasm: S_I64_I32X2_I32,
    },
    ProviderExport {
        name: EXPORT_CALL_ASYNC_V1,
        wasm: S_I64_I32X3_I32,
    },
    ProviderExport {
        name: EXPORT_POLL_ASYNC_V1,
        wasm: S_I32_I32,
    },
    ProviderExport {
        name: EXPORT_CANCEL_ASYNC_V1,
        wasm: S_I32_I32,
    },
    ProviderExport {
        name: EXPORT_OPAQUE_DROP_V1,
        wasm: S_I32_I32,
    },
];

/// Find a fixed provider export by name.
pub fn provider_export(name: &str) -> Option<&'static ProviderExport> {
    PROVIDER_EXPORTS.iter().find(|e| str_eq(e.name, name))
}

/// Validate a wasm provider result-block pointer against a linear-memory
/// byte length and read its 16-byte header. Enforces: nonzero, positive
/// i32 (< 2 GiB), 8-aligned, >= 16, in bounds, reserved 0, status valid,
/// payload_len <= 256 MiB and payload within memory.
pub fn validate_wasm_result_block(memory: &[u8], ptr: u32) -> Result<ResultBlockHeader> {
    let check = || -> std::result::Result<ResultBlockHeader, &'static str> {
        if ptr == 0 {
            return Err("null result-block pointer");
        }
        if ptr > MAX_POINTER {
            return Err("result-block pointer outside positive i32 range");
        }
        if ptr & 7 != 0 {
            return Err("result-block pointer not 8-aligned");
        }
        let p = ptr as usize;
        let header_end = p
            .checked_add(RESULT_BLOCK_HEADER_BYTES)
            .ok_or("result-block pointer overflow")?;
        if header_end > memory.len() {
            return Err("result-block header out of memory bounds");
        }
        let hdr = ResultBlockHeader::decode(&memory[p..header_end])
            .ok_or("invalid result-block header")?;
        if hdr.payload_len > MAX_PROVIDER_RESULT_BYTES as u64 {
            return Err("result-block payload exceeds 256 MiB cap");
        }
        let total = hdr.total_len().ok_or("result-block length overflow")?;
        let end = p.checked_add(total).ok_or("result-block end overflow")?;
        if end > memory.len() {
            return Err("result-block payload out of memory bounds");
        }
        Ok(hdr)
    };
    check().map_err(|e| ValidationError(e.to_string()))
}
