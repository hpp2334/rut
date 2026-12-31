//! `rut-abi` — the single, dependency-free home for every cross-boundary
//! rut contract: value shapes, packed packets, trap packets, provider
//! result blocks and fixed ABI v1 tables, the `rut:provider` WIT contract,
//! capability catalog v2, runtime status/symbol tables, static-data
//! schemas, thunk signatures and memory layout.
//!
//! The source tree is grouped into four one-way seams with no new crates:
//! `wire` (shared data encodings and types: hash, sig, shape, packet) is
//! the base; `guest` (layout, static data, thunks), `runtime` (status,
//! exports, intrinsics and value tables) and `provider_abi` (provider
//! contract, capabilities, refs) may use `wire` and themselves only. The
//! `wire`, `guest` and `provider_abi` modules are private; the root
//! re-exports every module and type at its canonical public path.
//!
//! The crate is `no_std` and allocation-free on purpose: every table is a
//! `&'static` slice and every encoder writes into a caller-provided byte
//! slice. The compiler, runtime, provider SDK, host and both engines use
//! these definitions directly — no second copy of a wire table exists.

#![no_std]

#[cfg(feature = "alloc")]
extern crate alloc;

mod guest;
mod provider_abi;
pub mod runtime;
mod wire;

pub use guest::{layout, static_data, thunks};
#[cfg(feature = "alloc")]
pub use provider_abi::refs;
pub use provider_abi::{capabilities, provider};
pub use wire::{hash, packet, shape, sig};

#[cfg(feature = "alloc")]
pub use provider_abi::refs::{
    RutArrayHandle, RutBytesHandle, RutHandleError, RutMapHandle, RutStringHandle,
};

pub use wire::packet::{
    encode_trap_packet, PacketHeader, ProviderResultStatus, ResultBlockHeader, RutPacketStatus,
    TrapFrameRef, TrapKind, TrapPacket, TrapSiteRef,
};

// Packet payload framing keeps scalars shape-tag-free in descriptor field
// order (little-endian widths; strings/bytes len:u32+bytes; option
// present:u8 (0 None, 1 Some) + payload; tuple/record/array len:u32 +
// fields/elements; opaque occurrences consume the next `opaque_refs`
// entry once per occurrence with no payload bytes).
pub use provider_abi::provider::{
    encode_descriptor_header, encode_descriptor_row, host_binding_id, is_binding_field,
    parse_binding_field, row_hash, write_binding_field, ProviderKind, RowSpec,
    RUT_PROVIDER_API_EXPORT, RUT_PROVIDER_API_EXPORT_VERSIONED, RUT_PROVIDER_WIT,
};
pub use wire::shape::{
    LeafId, Node, Shape, TypeId, CROSSING_ELEMS, OPT_ROWS, SHAPE_CAP, TY_BOOLEAN, TY_BYTES, TY_ERR,
    TY_FLOAT32, TY_FLOAT64, TY_INT16, TY_INT32, TY_INT64, TY_INT8, TY_NIL, TY_OPAQUE,
    TY_OPT_BOOLEAN, TY_OPT_BYTES, TY_OPT_FLOAT32, TY_OPT_FLOAT64, TY_OPT_INT16, TY_OPT_INT32,
    TY_OPT_INT64, TY_OPT_INT8, TY_OPT_OPAQUE, TY_OPT_STRING, TY_OPT_UINT16, TY_OPT_UINT32,
    TY_OPT_UINT64, TY_OPT_UINT8, TY_STRING, TY_UINT16, TY_UINT32, TY_UINT64, TY_UINT8,
};
pub use wire::sig::{Sig, Val};
