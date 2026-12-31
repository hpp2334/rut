//! Static-data schema: type metadata, names, fields, enum members, vtables,
//! trace metadata, const-string pool and the fixed cell header shared by
//! static immortal `string` cells and runtime cells.
//!
//! The guest compiler emits its static pool starting at `STATIC_BASE`;
//! `rut_runtime_init(static_end, heap_limit)` receives the end of that
//! pool. Every pointer/offset field below is an absolute linear-memory
//! byte offset (0 = absent/empty) so the no_std runtime reads it directly
//! without relocation.

use super::layout::STATIC_BASE;

pub const STATIC_DATA_MAGIC: u32 = 0x5255_5453; // "RUTS"
pub const STATIC_DATA_VERSION: u32 = 1;
pub const STATIC_DATA_HEADER_BYTES: usize = 96;

/// Field offsets of the 96-byte `StaticDataHeader`.
pub mod header_offset {
    pub const MAGIC: usize = 0;
    pub const VERSION: usize = 4;
    pub const TYPE_COUNT: usize = 8;
    pub const TYPES_OFF: usize = 12;
    pub const FIELD_COUNT: usize = 16;
    pub const FIELDS_OFF: usize = 20;
    pub const MEMBER_COUNT: usize = 24;
    pub const MEMBERS_OFF: usize = 28;
    pub const NAME_BYTES_LEN: usize = 32;
    pub const NAMES_OFF: usize = 36;
    pub const VTABLE_COUNT: usize = 40;
    pub const VTABLES_OFF: usize = 44;
    pub const TRACE_FN_COUNT: usize = 48;
    pub const TRACE_FNS_OFF: usize = 52;
    pub const TRACE_SITE_COUNT: usize = 56;
    pub const TRACE_SITES_OFF: usize = 60;
    pub const STR_POOL_LEN: usize = 64;
    pub const STR_POOL_OFF: usize = 68;
    pub const FLAGS: usize = 72;
    pub const PROGRAM_NAME_LEN: usize = 76;
    pub const PROGRAM_NAME_OFF: usize = 80;
    pub const VTABLE_ENTRY_COUNT: usize = 84;
    pub const VTABLE_ENTRIES_OFF: usize = 88;
    pub const RESERVED2: usize = 92;
}

/// The static data header's fixed layout constants.
pub const STATIC_DATA_ADDRESS: u32 = STATIC_BASE;

/// Type descriptor kinds — the same ordinals as `builtin::reflect::Kind`.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum TypeKind {
    Nil = 0,
    Bool = 1,
    I8 = 2,
    I16 = 3,
    I32 = 4,
    I64 = 5,
    U8 = 6,
    U16 = 7,
    U32 = 8,
    U64 = 9,
    F32 = 10,
    F64 = 11,
    Str = 12,
    Bytes = 13,
    Optional = 14,
    Array = 15,
    Map = 16,
    Enum = 17,
    Struct = 18,
    Interface = 19,
    Fn = 20,
    Opaque = 21,
    Future = 22,
}

impl TypeKind {
    pub const fn from_u32(v: u32) -> Option<TypeKind> {
        match v {
            0 => Some(TypeKind::Nil),
            1 => Some(TypeKind::Bool),
            2 => Some(TypeKind::I8),
            3 => Some(TypeKind::I16),
            4 => Some(TypeKind::I32),
            5 => Some(TypeKind::I64),
            6 => Some(TypeKind::U8),
            7 => Some(TypeKind::U16),
            8 => Some(TypeKind::U32),
            9 => Some(TypeKind::U64),
            10 => Some(TypeKind::F32),
            11 => Some(TypeKind::F64),
            12 => Some(TypeKind::Str),
            13 => Some(TypeKind::Bytes),
            14 => Some(TypeKind::Optional),
            15 => Some(TypeKind::Array),
            16 => Some(TypeKind::Map),
            17 => Some(TypeKind::Enum),
            18 => Some(TypeKind::Struct),
            19 => Some(TypeKind::Interface),
            20 => Some(TypeKind::Fn),
            21 => Some(TypeKind::Opaque),
            22 => Some(TypeKind::Future),
            _ => None,
        }
    }

    pub const fn is_ref(self) -> bool {
        !matches!(
            self,
            TypeKind::Nil
                | TypeKind::Bool
                | TypeKind::I8
                | TypeKind::I16
                | TypeKind::I32
                | TypeKind::I64
                | TypeKind::U8
                | TypeKind::U16
                | TypeKind::U32
                | TypeKind::U64
                | TypeKind::F32
                | TypeKind::F64
                | TypeKind::Fn
        )
    }

    pub const fn is_prim(self) -> bool {
        matches!(
            self,
            TypeKind::Bool
                | TypeKind::I8
                | TypeKind::I16
                | TypeKind::I32
                | TypeKind::I64
                | TypeKind::U8
                | TypeKind::U16
                | TypeKind::U32
                | TypeKind::U64
                | TypeKind::F32
                | TypeKind::F64
        )
    }
}

pub mod type_flag {
    /// type carries weak-reference semantics / is watched
    pub const WEAK: u32 = 1 << 0;
    /// descriptor is a state record whose field drop is handled by its release thunk
    pub const MANUAL_FIELD_DROP: u32 = 1 << 1;
    /// static/immortal type marker
    pub const STATIC: u32 = 1 << 2;
    /// has a guest release thunk (release_fn_idx nonzero)
    pub const RELEASE: u32 = 1 << 3;
}

pub const TYPE_DESC_BYTES: usize = 60;
/// Field offsets of the 60-byte `TypeDesc`.
pub mod type_desc_offset {
    pub const NAME_OFF: usize = 0;
    pub const NAME_LEN: usize = 4;
    pub const KIND: usize = 8;
    pub const FLAGS: usize = 12;
    pub const FIELD_START: usize = 16;
    pub const FIELD_COUNT: usize = 20;
    pub const MEMBER_START: usize = 24;
    pub const MEMBER_COUNT: usize = 28;
    pub const ELEM_TY: usize = 32;
    pub const KEY_TY: usize = 36;
    pub const VAL_TY: usize = 40;
    pub const LAYOUT_SIZE: usize = 44;
    pub const REF_MASK_OFF: usize = 48;
    pub const REF_MASK_WORDS: usize = 52;
    pub const RELEASE_FN_IDX: usize = 56;
}

/// One field descriptor: 16 bytes.
pub const FIELD_DESC_BYTES: usize = 16;
pub mod field_desc_offset {
    pub const NAME_OFF: usize = 0;
    pub const NAME_LEN: usize = 4;
    pub const TY: usize = 8;
    pub const FLAGS: usize = 12;
}
pub mod field_flag {
    pub const PUBLIC: u32 = 1 << 0;
    pub const CONST: u32 = 1 << 1;
}

/// One enum member descriptor: 16 bytes (name + i64 numeric value).
pub const MEMBER_DESC_BYTES: usize = 16;
pub mod member_desc_offset {
    pub const NAME_OFF: usize = 0;
    pub const NAME_LEN: usize = 4;
    pub const VALUE_LO: usize = 8;
    pub const VALUE_HI: usize = 12;
}

/// One vtable descriptor: 16 bytes.
pub const VTABLE_DESC_BYTES: usize = 16;
pub mod vtable_desc_offset {
    pub const IFACE_TY: usize = 0;
    pub const ENTRY_START: usize = 4;
    pub const ENTRY_COUNT: usize = 8;
    pub const FLAGS: usize = 12;
}
/// One vtable entry: 16 bytes
/// (`iface_slot`, guest funcref-table index, declared return type id,
/// flags). The intersection of all entries is the header's explicit
/// `VTABLE_ENTRY_COUNT`/`VTABLE_ENTRIES_OFF` table.
pub const VTABLE_ENTRY_BYTES: usize = 16;
pub mod vtable_entry_offset {
    pub const IFACE_SLOT: usize = 0;
    pub const THUNK_IDX: usize = 4;
    pub const RET_TY: usize = 8;
    pub const FLAGS: usize = 12;
}
/// Guest funcref-table index 0 is reserved for "none".
pub const THUNK_INDEX_NONE: u32 = 0;

/// One trace function descriptor: 24 bytes.
pub const TRACE_FN_DESC_BYTES: usize = 24;
pub mod trace_fn_offset {
    pub const NAME_OFF: usize = 0;
    pub const NAME_LEN: usize = 4;
    pub const LINE: usize = 8;
    pub const COL: usize = 12;
    pub const MODULE_OFF: usize = 16;
    pub const MODULE_LEN: usize = 20;
}

/// One trace site descriptor: 16 bytes, four full 32-bit fields
/// `(LINE:u32, COL:u32, FN_ID:u32, CALL_SITE:u32)`.
/// `fault_new`'s `trace_meta` is 0 (none) or a 1-based index into this
/// table (entry 0 is addressed as meta 1).
pub const TRACE_SITE_DESC_BYTES: usize = 16;
pub mod trace_site_offset {
    pub const LINE: usize = 0;
    pub const COL: usize = 4;
    pub const FN_ID: usize = 8;
    pub const CALL_SITE: usize = 12;
}

/// Fixed cell header shape shared by runtime cells and static immortal
/// `string` cells. Static cells live in `[STATIC_BASE, static_end)` with
/// `refs = CELL_REFCOUNT_IMMORTAL` and inline data at
/// `cell_ptr + CELL_HEADER_BYTES`.
pub const CELL_MAGIC: u32 = 0x4345_4c4c; // "CELL"
pub const CELL_HEADER_BYTES: usize = 32;
pub const CELL_REFCOUNT_IMMORTAL: u32 = 0xFFFF_FFFF;

pub mod cell_header_offset {
    pub const MAGIC: usize = 0;
    pub const REFS: usize = 4;
    pub const TY: usize = 8;
    pub const KIND: usize = 12;
    pub const FLAGS: usize = 16;
    pub const LEN: usize = 20;
    pub const CAP: usize = 24;
    pub const RESERVED: usize = 28;
}

/// Runtime cell (and static cell) kinds.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CellKind {
    Str = 1,
    Bytes = 2,
    Array = 3,
    Map = 4,
    Record = 5,
    Enum = 6,
    Closure = 7,
    Future = 8,
    Opaque = 9,
    Trap = 10,
    State = 11,
    Trace = 12,
    Weak = 13,
    Opt = 14,
}

impl CellKind {
    pub const fn from_u32(v: u32) -> Option<CellKind> {
        match v {
            1 => Some(CellKind::Str),
            2 => Some(CellKind::Bytes),
            3 => Some(CellKind::Array),
            4 => Some(CellKind::Map),
            5 => Some(CellKind::Record),
            6 => Some(CellKind::Enum),
            7 => Some(CellKind::Closure),
            8 => Some(CellKind::Future),
            9 => Some(CellKind::Opaque),
            10 => Some(CellKind::Trap),
            11 => Some(CellKind::State),
            12 => Some(CellKind::Trace),
            13 => Some(CellKind::Weak),
            14 => Some(CellKind::Opt),
            _ => None,
        }
    }
}

pub mod cell_flag {
    /// state cell whose field drop is handled by its guest release thunk
    pub const MANUAL_FIELD_DROP: u32 = 1 << 0;
    /// opaque cell's provider handle is owned by this cell (drop on release)
    pub const OWNS_OPAQUE_HANDLE: u32 = 1 << 2;
}
