//! `rut-abi` — the single, dependency-free home for every cross-boundary
//! rut contract: value shapes, packed packets, trap packets, provider
//! result blocks and fixed ABI v1 tables, the `rut:provider` WIT contract,
//! capability catalog v2, runtime status/symbol tables, static-data
//! schemas, thunk signatures, memory layout and the portable wasm feature
//! allowlist.
//!
//! The crate is `no_std` and allocation-free on purpose: every table is a
//! `&'static` slice and every encoder writes into a caller-provided byte
//! slice. The compiler, runtime, provider SDK, host and both engines use
//! these definitions directly — no second copy of a wire table exists.

#![no_std]

#[cfg(feature = "alloc")]
extern crate alloc;

pub mod capabilities;
pub mod features;
pub mod hash;
pub mod layout;
pub mod packet;
pub mod provider;
#[cfg(feature = "alloc")]
pub mod refs;
pub mod runtime;
pub mod shape;
pub mod sig;
pub mod static_data;
pub mod thunks;

#[cfg(feature = "alloc")]
pub use refs::{RutArrayHandle, RutBytesHandle, RutHandleError, RutMapHandle, RutStrHandle};

pub use packet::{
    encode_trap_packet, PacketHeader, ProviderResultStatus, ResultBlockHeader, RutPacketStatus,
    TrapFrameRef, TrapKind, TrapPacket, TrapSiteRef,
};

// Packet payload framing keeps scalars shape-tag-free in descriptor field
// order (little-endian widths; strings/bytes len:u32+bytes; option
// present:u8 (0 None, 1 Some) + payload; tuple/record/array len:u32 +
// fields/elements; opaque occurrences consume the next `opaque_refs`
// entry once per occurrence with no payload bytes).
pub use provider::{
    encode_descriptor_header, encode_descriptor_row, host_binding_id, is_binding_field,
    parse_binding_field, row_hash, write_binding_field, ProviderKind, RowSpec,
    RUT_PROVIDER_API_EXPORT, RUT_PROVIDER_API_EXPORT_VERSIONED, RUT_PROVIDER_WIT,
};
pub use shape::{
    LeafId, Node, Shape, TypeId, CROSSING_ELEMS, OPT_ROWS, SHAPE_CAP, TY_BOOL, TY_BYTES, TY_ERR,
    TY_F32, TY_F64, TY_I16, TY_I32, TY_I64, TY_I8, TY_NIL, TY_OPAQUE, TY_OPT_BOOL, TY_OPT_BYTES,
    TY_OPT_F32, TY_OPT_F64, TY_OPT_I16, TY_OPT_I32, TY_OPT_I64, TY_OPT_I8, TY_OPT_OPAQUE,
    TY_OPT_STR, TY_OPT_U16, TY_OPT_U32, TY_OPT_U64, TY_OPT_U8, TY_STR, TY_U16, TY_U32, TY_U64,
    TY_U8,
};
pub use sig::{Sig, Val};
