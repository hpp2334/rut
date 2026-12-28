//! Provider ABI v1: fixed exports, per-target signatures, result-block
//! framing, host API vtable, descriptor rows and shared RowHash /
//! HostBindingId encoding.
//!
//! All strings, statuses and layouts are defined here once; `rut-provider`
//! re-exports them, `rut-wasmcheck` validates the exact wasm export set and
//! `rut-host` normalizes result blocks into [`crate::packet::PacketHeader`].

use crate::hash::{fnv1a64_u32, fnv1a64_u64, hash_bytes, hash_str, mix_pair, FNV_OFFSET_BASIS};
use crate::packet::{ProviderResultStatus, ResultBlockHeader};
use crate::shape::{Shape, TypeId, SHAPE_BYTES_CAP};
use crate::sig::{Sig, Val};

pub use crate::packet::MAX_PROVIDER_RESULT_BYTES;
pub use crate::packet::RESULT_BLOCK_HEADER_BYTES;

/// Provider implementation kind (manifest `kind`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum ProviderKind {
    Wasi,
    Native,
    WebWasm,
    /// In-process Rust host row: a manifest declaration with no artifact.
    Rust,
}

impl ProviderKind {
    pub const fn name(self) -> &'static str {
        match self {
            ProviderKind::Wasi => "wasi",
            ProviderKind::Native => "native",
            ProviderKind::WebWasm => "web-wasm",
            ProviderKind::Rust => "rust",
        }
    }

    pub const fn from_name(name: &str) -> Option<ProviderKind> {
        if str_eq(name, "wasi") {
            Some(ProviderKind::Wasi)
        } else if str_eq(name, "native") {
            Some(ProviderKind::Native)
        } else if str_eq(name, "web-wasm") {
            Some(ProviderKind::WebWasm)
        } else if str_eq(name, "rust") {
            Some(ProviderKind::Rust)
        } else {
            None
        }
    }

    /// Exact target string accepted for this kind. A `rust` row has no
    /// target field and accepts none.
    pub fn accepts_target(self, target: &str) -> bool {
        match self {
            ProviderKind::Wasi => str_eq(target, WASI_TARGET),
            ProviderKind::WebWasm => str_eq(target, WEB_WASM_TARGET),
            ProviderKind::Native => is_canonical_target_triple(target),
            ProviderKind::Rust => false,
        }
    }

    pub const fn artifact_channel(self) -> &'static str {
        match self {
            ProviderKind::Wasi => "host/wasi/wasm32-wasip3",
            ProviderKind::Native => "host/native",
            ProviderKind::WebWasm => "host/web-wasm",
            ProviderKind::Rust => "",
        }
    }
}

/// Exact closed key set of a `kind: "rust"` manifest provider row.
pub const RUST_PROVIDER_ROW_KEYS: &[&str] = &["kind", "abi"];

/// The one ABI version a `kind: "rust"` manifest provider row declares.
pub const RUST_PROVIDER_ABI: u32 = ABI_VERSION;

pub const WASI_TARGET: &str = "wasm32-wasip3";
pub const WEB_WASM_TARGET: &str = "wasm32-unknown-unknown";

// ---- `rut:provider` WASI 0.3 component WIT contract ----

/// The exact `rut:provider` WIT contract shared by the provider SDK, the
/// component validator, and the host component adapter.
pub const RUT_PROVIDER_WIT: &str = include_str!("../wit/rut-provider.wit");

/// The WIT package identifier (`package rut:provider@1.0.0;`).
pub const RUT_PROVIDER_WIT_PACKAGE: &str = "rut:provider@1.0.0";

/// The unversioned package spelling (`rut:provider`).
pub const RUT_PROVIDER_WIT_NAMESPACE_PACKAGE: &str = "rut:provider";

/// The exported interface name (`rut:provider/api`).
pub const RUT_PROVIDER_API_EXPORT: &str = "rut:provider/api";

/// The versioned interface export spelling (`rut:provider/api@1.0.0`).
pub const RUT_PROVIDER_API_EXPORT_VERSIONED: &str = "rut:provider/api@1.0.0";

/// The exported interface's record and function names.
pub const RUT_PROVIDER_OUTCOME: &str = "outcome";
pub const RUT_PROVIDER_DESCRIBE: &str = "describe";
pub const RUT_PROVIDER_CALL: &str = "call";
pub const RUT_PROVIDER_CALL_ASYNC: &str = "call-async";
pub const RUT_PROVIDER_CANCEL: &str = "cancel";
pub const RUT_PROVIDER_OPAQUE_DROP: &str = "opaque-drop";

/// True when `name` is the `rut:provider/api` interface export spelling
/// (either the bare interface name or the exact package-versioned form).
pub fn is_rut_provider_api_export(name: &str) -> bool {
    str_eq(name, RUT_PROVIDER_API_EXPORT) || str_eq(name, RUT_PROVIDER_API_EXPORT_VERSIONED)
}

/// Canonical rustc target-triple spelling: lowercase ascii/digits/_/-,
/// 2..=4 hyphen-separated non-empty segments, no slash/dot/whitespace.
pub fn is_canonical_target_triple(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() < 3 || bytes.len() > 64 {
        return false;
    }
    let mut segments = 1usize;
    let mut seg_len = 0usize;
    for &b in bytes {
        if b == b'-' {
            if seg_len == 0 {
                return false;
            }
            segments += 1;
            seg_len = 0;
        } else if b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' {
            seg_len += 1;
        } else {
            return false;
        }
    }
    if seg_len == 0 {
        return false;
    }
    (2..=4).contains(&segments)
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

// ---- fixed symbol / import / export names ----

pub const PROVIDER_API_MODULE: &str = "rut:provider_api";
pub const WAKE_IMPORT: &str = "wake";
pub const MEMORY_EXPORT: &str = "memory";

pub const EXPORT_ABI_V1: &str = "rut_host_abi_v1";
pub const EXPORT_INIT_V1: &str = "rut_host_init_v1";
pub const EXPORT_RESET_V1: &str = "rut_host_reset_v1";
pub const EXPORT_ALLOC_V1: &str = "rut_host_alloc_v1";
pub const EXPORT_FREE_V1: &str = "rut_host_free_v1";
pub const EXPORT_RESULT_FREE_V1: &str = "rut_host_result_free_v1";
pub const EXPORT_DESCRIBE_V1: &str = "rut_host_describe_v1";
pub const EXPORT_CALL_V1: &str = "rut_host_call_v1";
pub const EXPORT_CALL_ASYNC_V1: &str = "rut_host_call_async_v1";
pub const EXPORT_POLL_ASYNC_V1: &str = "rut_host_poll_async_v1";
pub const EXPORT_CANCEL_ASYNC_V1: &str = "rut_host_cancel_async_v1";
pub const EXPORT_OPAQUE_DROP_V1: &str = "rut_host_opaque_drop_v1";

pub const ABI_VERSION: u32 = 1;

/// Provider-local opaque handle (`u32`); 0 is the null placeholder.
pub type LocalOpaque = u32;
pub const LOCAL_OPAQUE_NULL: LocalOpaque = 0;

/// The native host vtable passed to `rut_host_init_v1` on native target.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RutHostApiV1 {
    pub version: u32,
    pub userdata: *mut core::ffi::c_void,
    pub wake: extern "C" fn(*mut core::ffi::c_void, u32) -> i32,
}

unsafe impl Send for RutHostApiV1 {}
unsafe impl Sync for RutHostApiV1 {}

/// Per-target provider export signature entry.
#[derive(Clone, Copy, Debug)]
pub struct ProviderExport {
    pub name: &'static str,
    /// Exact wasm core signature (`None` for exports not present in wasm?
    /// all v1 exports are present in wasm).
    pub wasm: Sig,
    /// Native exact `extern "C"` signature spelling (pinned by tests).
    pub native: &'static str,
}

/// Typed native `extern "C"` signatures pinned for provider exports on
/// native targets (the exact out-param forms beside the wasm signatures).
pub mod native_abi {
    use super::RutHostApiV1;

    pub type AbiV1 = unsafe extern "C" fn() -> u32;
    pub type InitV1 = unsafe extern "C" fn(api: *const RutHostApiV1) -> i32;
    pub type ResetV1 = unsafe extern "C" fn() -> i32;
    pub type AllocV1 = unsafe extern "C" fn(len: usize) -> *mut u8;
    pub type FreeV1 = unsafe extern "C" fn(ptr: *mut u8, len: usize) -> i32;
    pub type ResultFreeV1 = unsafe extern "C" fn(ptr: *mut u8) -> i32;
    pub type DescribeV1 = unsafe extern "C" fn(out_block: *mut *mut u8) -> i32;
    pub type CallV1 = unsafe extern "C" fn(
        row_hash: u64,
        args_ptr: *const u8,
        args_len: usize,
        out_block: *mut *mut u8,
    ) -> i32;
    pub type CallAsyncV1 = unsafe extern "C" fn(
        row_hash: u64,
        args_ptr: *const u8,
        args_len: usize,
        fut_id: u32,
    ) -> i32;
    pub type PollAsyncV1 = unsafe extern "C" fn(fut_id: u32, out_block: *mut *mut u8) -> i32;
    pub type CancelAsyncV1 = unsafe extern "C" fn(fut_id: u32) -> i32;
    pub type OpaqueDropV1 = unsafe extern "C" fn(local: u32) -> i32;
}

const S_VOID_I32: Sig = Sig::new(&[], Some(Val::I32));
const S_I32_I32: Sig = Sig::new(&[Val::I32], Some(Val::I32));
const S_I32X2_I32: Sig = Sig::new(&[Val::I32, Val::I32], Some(Val::I32));
const S_I64_I32X2_I32: Sig = Sig::new(&[Val::I64, Val::I32, Val::I32], Some(Val::I32));
const S_I64_I32X3_I32: Sig = Sig::new(&[Val::I64, Val::I32, Val::I32, Val::I32], Some(Val::I32));

/// Exact fixed provider exports v1 (wasm forms). Native forms pin the
/// out-param signatures and live beside each entry.
pub const PROVIDER_EXPORTS: &[ProviderExport] = &[
    ProviderExport {
        name: EXPORT_ABI_V1,
        wasm: S_VOID_I32,
        native: "rut_host_abi_v1() -> u32",
    },
    ProviderExport {
        name: EXPORT_INIT_V1,
        wasm: S_VOID_I32,
        native: "rut_host_init_v1(api:*const RutHostApiV1) -> i32",
    },
    ProviderExport {
        name: EXPORT_RESET_V1,
        wasm: S_VOID_I32,
        native: "rut_host_reset_v1() -> i32",
    },
    ProviderExport {
        name: EXPORT_ALLOC_V1,
        wasm: S_I32_I32,
        native: "rut_host_alloc_v1(len:usize) -> *mut u8",
    },
    ProviderExport {
        name: EXPORT_FREE_V1,
        wasm: S_I32X2_I32,
        native: "rut_host_free_v1(ptr:*mut u8, len:usize) -> i32",
    },
    ProviderExport {
        name: EXPORT_RESULT_FREE_V1,
        wasm: S_I32_I32,
        native: "rut_host_result_free_v1(ptr:*mut u8) -> i32",
    },
    ProviderExport {
        name: EXPORT_DESCRIBE_V1,
        wasm: S_VOID_I32,
        native: "rut_host_describe_v1(out_block:*mut *mut u8) -> i32",
    },
    ProviderExport {
        name: EXPORT_CALL_V1,
        wasm: S_I64_I32X2_I32,
        native: "rut_host_call_v1(row_hash:u64, args_ptr:*const u8, args_len:usize, out_block:*mut *mut u8) -> i32",
    },
    ProviderExport {
        name: EXPORT_CALL_ASYNC_V1,
        wasm: S_I64_I32X3_I32,
        native: "rut_host_call_async_v1(row_hash:u64, args_ptr:*const u8, args_len:usize, fut_id:u32) -> i32",
    },
    ProviderExport {
        name: EXPORT_POLL_ASYNC_V1,
        wasm: S_I32_I32,
        native: "rut_host_poll_async_v1(fut_id:u32, out_block:*mut *mut u8) -> i32",
    },
    ProviderExport {
        name: EXPORT_CANCEL_ASYNC_V1,
        wasm: S_I32_I32,
        native: "rut_host_cancel_async_v1(fut_id:u32) -> i32",
    },
    ProviderExport {
        name: EXPORT_OPAQUE_DROP_V1,
        wasm: S_I32_I32,
        native: "rut_host_opaque_drop_v1(local:u32) -> i32",
    },
];

/// Exact wasm import for `rut:provider_api.wake`.
pub const WAKE_WASM_SIG: Sig = Sig::new(&[Val::I32], Some(Val::I32));

/// Find a fixed provider export by name.
pub fn provider_export(name: &str) -> Option<&'static ProviderExport> {
    PROVIDER_EXPORTS.iter().find(|e| str_eq(e.name, name))
}

// ---- result block framing ----

/// Validate a wasm provider result-block pointer against a linear-memory
/// byte length and read its 16-byte header. Enforces: nonzero, positive
/// i32 (< 2 GiB), 8-aligned, >= 16, in bounds, reserved 0, status valid,
/// payload_len <= 256 MiB and payload within memory.
pub fn validate_wasm_result_block(
    memory: &[u8],
    ptr: u32,
) -> Result<(ResultBlockHeader, usize), &'static str> {
    if ptr == 0 {
        return Err("null result-block pointer");
    }
    if ptr > crate::layout::MAX_POINTER {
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
    let hdr =
        ResultBlockHeader::decode(&memory[p..header_end]).ok_or("invalid result-block header")?;
    if hdr.payload_len > MAX_PROVIDER_RESULT_BYTES as u64 {
        return Err("result-block payload exceeds 256 MiB cap");
    }
    let total = hdr.total_len().ok_or("result-block length overflow")?;
    let end = p.checked_add(total).ok_or("result-block end overflow")?;
    if end > memory.len() {
        return Err("result-block payload out of memory bounds");
    }
    Ok((hdr, total))
}

/// Validate a result block from already-copied header+payload bytes.
pub fn validate_result_block_bytes(
    bytes: &[u8],
    payload_avail: usize,
) -> Result<ResultBlockHeader, &'static str> {
    let hdr = ResultBlockHeader::decode(bytes).ok_or("invalid result-block header")?;
    if hdr.payload_len > MAX_PROVIDER_RESULT_BYTES as u64 {
        return Err("result-block payload exceeds 256 MiB cap");
    }
    let total = hdr.total_len().ok_or("result-block length overflow")?;
    if total - RESULT_BLOCK_HEADER_BYTES > payload_avail {
        return Err("result-block payload out of bounds");
    }
    Ok(hdr)
}

// ---- descriptor / RowHash / HostBindingId ----

/// The provider descriptor framing version.
pub const DESCRIPTOR_VERSION: u32 = 1;

/// One host row's spec-independent identity input. `ret` is the
/// answer-only inner T (never `Shape::future`); generic rows prepend one
/// `Shape::elem(TY_U32)` leaf per type parameter in `params`.
#[derive(Clone, Copy, Debug)]
pub struct RowSpec<'a> {
    pub package_name: &'a str,
    pub module_path: &'a str,
    pub leaf: &'a str,
    pub type_params: u32,
    pub params: &'a [Shape],
    pub ret: Shape,
    pub is_async: bool,
}

impl<'a> RowSpec<'a> {
    /// Shared RowHash encoding over the canonical row descriptor. Every
    /// input is length-prefixed and shapes use the one canonical shape
    /// byte encoding; `Spec`/provider bytes never enter.
    pub fn row_hash(&self) -> u64 {
        row_hash(self)
    }
}

/// `RowHash = hash(package_name, module_path, leaf, type_params,
/// params/ret shapes including leading type-id leaves, is_async)`.
pub fn row_hash(spec: &RowSpec<'_>) -> u64 {
    let mut h = FNV_OFFSET_BASIS;
    h = hash_str(h, spec.package_name);
    h = hash_str(h, spec.module_path);
    h = hash_str(h, spec.leaf);
    h = fnv1a64_u32(h, spec.type_params);
    h = fnv1a64_u32(h, spec.params.len() as u32);
    for shape in spec.params {
        let (buf, n) = shape.to_bytes();
        h = hash_bytes(h, &buf[..n]);
    }
    let (rbuf, rn) = spec.ret.to_bytes();
    h = hash_bytes(h, &rbuf[..rn]);
    h = fnv1a64_u32(h, if spec.is_async { 1 } else { 0 });
    h
}

/// `HostBindingId = u32(hash(Spec, RowHash))` truncated. Unique program-wide
/// (the compiler checks collisions); guest import field is `h{:08x}`.
pub fn host_binding_id(package_hash: u64, row_hash: u64) -> u32 {
    let h = fnv1a64_u64(package_hash, row_hash);
    let mixed = mix_pair(h, row_hash);
    mixed as u32
}

/// The canonical guest import field spelling `h{:08x}`; writes 8 lowercase
/// hex digits into `out` and returns the slice.
pub fn write_binding_field(binding_id: u32, out: &mut [u8; 9]) -> &str {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    out[0] = b'h';
    let mut v = binding_id;
    let mut i = 8;
    while i >= 1 {
        out[i] = HEX[(v & 0xf) as usize];
        v >>= 4;
        i -= 1;
    }
    // SAFETY: bytes written are ASCII.
    unsafe { core::str::from_utf8_unchecked(&out[..9]) }
}

/// True when `field` is exactly `h` + 8 lowercase hex digits.
pub fn is_binding_field(field: &str) -> bool {
    let b = field.as_bytes();
    if b.len() != 9 || b[0] != b'h' {
        return false;
    }
    b[1..]
        .iter()
        .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c))
}

/// Decode an `h{:08x}` import field.
pub fn parse_binding_field(field: &str) -> Option<u32> {
    if !is_binding_field(field) {
        return None;
    }
    let b = field.as_bytes();
    let mut v = 0u32;
    for &c in &b[1..] {
        let d = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'f' => c - b'a' + 10,
            _ => return None,
        };
        v = (v << 4) | d as u32;
    }
    Some(v)
}

/// One descriptor row handed to [`encode_descriptor`].
#[derive(Clone, Copy, Debug)]
pub struct DescriptorRow<'a> {
    pub row_hash: u64,
    pub type_params: u32,
    pub params: &'a [Shape],
    pub ret: Shape,
    pub is_async: bool,
}

/// Plan-named descriptor encoder: writes the complete describe payload
/// header plus every row into `out` and answers the byte length.
pub fn encode_descriptor(
    package_name: &str,
    rows: &[DescriptorRow<'_>],
    out: &mut [u8],
) -> Option<usize> {
    let mut at = encode_descriptor_header(package_name, rows.len() as u32, out)?;
    for row in rows {
        let n = encode_descriptor_row(
            row.row_hash,
            row.type_params,
            row.params,
            row.ret,
            row.is_async,
            &mut out[at..],
        )?;
        at += n;
    }
    Some(at)
}

/// Encode one descriptor row (without the outer header) into `out`:
/// `{row_hash:u64, type_params:u32, params_len:u32, params_shape_bytes,
///   ret_len:u32, ret_shape_bytes, is_async:u8}`. Returns bytes written.
pub fn encode_descriptor_row(
    row_hash: u64,
    type_params: u32,
    params: &[Shape],
    ret: Shape,
    is_async: bool,
    out: &mut [u8],
) -> Option<usize> {
    let mut pbuf = [0u8; SHAPE_BYTES_CAP];
    let mut params_len_total: usize = 0;
    // validate all shapes fit
    for sh in params {
        let (_b, n) = sh.to_bytes();
        params_len_total = params_len_total.checked_add(n)?;
        if n == 0 {
            return None;
        }
    }
    let (rbuf, rn) = ret.to_bytes();
    let fixed: usize = 8 + 4 + 4 + 4 + 4 + 1;
    let total = fixed.checked_add(params_len_total)?.checked_add(rn)?;
    if out.len() < total {
        return None;
    }
    out[0..8].copy_from_slice(&row_hash.to_le_bytes());
    out[8..12].copy_from_slice(&type_params.to_le_bytes());
    out[12..16].copy_from_slice(&(params_len_total as u32).to_le_bytes());
    let mut at = 16usize;
    for sh in params {
        let nbytes = sh.write_bytes(&mut pbuf)?;
        out[at..at + nbytes].copy_from_slice(&pbuf[..nbytes]);
        at += nbytes;
    }
    out[at..at + 4].copy_from_slice(&(rn as u32).to_le_bytes());
    at += 4;
    out[at..at + rn].copy_from_slice(&rbuf[..rn]);
    at += rn;
    out[at] = if is_async { 1 } else { 0 };
    at += 1;
    Some(at)
}

/// Write the descriptor header prefix into `out`:
/// `{version:u32, package_name_len:u32, package_name, row_count:u32}`.
pub fn encode_descriptor_header(
    package_name: &str,
    row_count: u32,
    out: &mut [u8],
) -> Option<usize> {
    let pn = package_name.as_bytes();
    let total = 4 + 4 + pn.len() + 4;
    if out.len() < total {
        return None;
    }
    out[0..4].copy_from_slice(&DESCRIPTOR_VERSION.to_le_bytes());
    out[4..8].copy_from_slice(&(pn.len() as u32).to_le_bytes());
    out[8..8 + pn.len()].copy_from_slice(pn);
    let at = 8 + pn.len();
    out[at..at + 4].copy_from_slice(&row_count.to_le_bytes());
    Some(at + 4)
}

// keep TypeId referenced so the shape leaf-id module stays linked in docs
pub const TYPE_ID_U32: TypeId = crate::shape::TY_U32;

// re-export status type alias used by provider tests
pub type Status = ProviderResultStatus;
