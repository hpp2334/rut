//! Static-data schema: type metadata, names, fields, enum members, vtables,
//! trace metadata, const-string pool and the fixed cell header shared by
//! static immortal `str` cells and runtime cells.
//!
//! The guest compiler emits its static pool starting at `STATIC_BASE`;
//! `rut_runtime_init(static_end, heap_limit)` receives the end of that
//! pool. Every pointer/offset field below is an absolute linear-memory
//! byte offset (0 = absent/empty) so the no_std runtime reads it directly
//! without relocation.

use crate::layout::STATIC_BASE;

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
    /// has a guest `[disposal]` body (disposal_fn_idx nonzero)
    pub const DISPOSAL: u32 = 1 << 3;
    /// has a guest release thunk (release_fn_idx nonzero)
    pub const RELEASE: u32 = 1 << 4;
}

pub const TYPE_DESC_BYTES: usize = 64;
/// Field offsets of the 64-byte `TypeDesc`.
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
    pub const DISPOSAL_FN_IDX: usize = 56;
    pub const RELEASE_FN_IDX: usize = 60;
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
/// `str` cells. Static cells live in `[STATIC_BASE, static_end)` with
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
    /// cell is pinned while its disposal body is queued/running
    pub const DISPOSAL_ARMED: u32 = 1 << 1;
    /// opaque cell's provider handle is owned by this cell (drop on release)
    pub const OWNS_OPAQUE_HANDLE: u32 = 1 << 2;
}

/// Header validation for bytes at/covering the static header.
pub fn validate_static_header(bytes: &[u8], static_end: u32) -> Result<(), &'static str> {
    if bytes.len() < STATIC_DATA_HEADER_BYTES {
        return Err("static header truncated");
    }
    let magic = u32(bytes, header_offset::MAGIC)?;
    let version = u32(bytes, header_offset::VERSION)?;
    if magic != STATIC_DATA_MAGIC || version != STATIC_DATA_VERSION {
        return Err("bad static-data magic/version");
    }
    let in_static = |off: u32, len: u32| -> Result<(), &'static str> {
        if len == 0 {
            return if off == 0 || off >= STATIC_BASE && off <= static_end {
                Ok(())
            } else {
                Err("zero-length table offset outside static data")
            };
        }
        let end = off.checked_add(len).ok_or("static table range overflow")?;
        if off < STATIC_BASE || end > static_end {
            return Err("static table outside static data");
        }
        Ok(())
    };
    let check_table = |count_off: usize,
                       off_off: usize,
                       stride: usize,
                       name: &'static str|
     -> Result<(u32, u32), &'static str> {
        let count = u32(bytes, count_off)?;
        let off = u32(bytes, off_off)?;
        let len = count
            .checked_mul(stride as u32)
            .ok_or("static table count overflow")?;
        in_static(off, len).map_err(|_| name)?;
        if count > 0 && off < STATIC_BASE {
            return Err(name);
        }
        Ok((count, off))
    };
    let (type_count, types_off) = check_table(
        header_offset::TYPE_COUNT,
        header_offset::TYPES_OFF,
        TYPE_DESC_BYTES,
        "type table outside static data",
    )?;
    let (field_count, fields_off) = check_table(
        header_offset::FIELD_COUNT,
        header_offset::FIELDS_OFF,
        FIELD_DESC_BYTES,
        "field table outside static data",
    )?;
    let (member_count, members_off) = check_table(
        header_offset::MEMBER_COUNT,
        header_offset::MEMBERS_OFF,
        MEMBER_DESC_BYTES,
        "member table outside static data",
    )?;
    let (name_len, names_off) = check_table(
        header_offset::NAME_BYTES_LEN,
        header_offset::NAMES_OFF,
        1,
        "name pool outside static data",
    )?;
    let (vt_count, vt_off) = check_table(
        header_offset::VTABLE_COUNT,
        header_offset::VTABLES_OFF,
        VTABLE_DESC_BYTES,
        "vtable table outside static data",
    )?;
    let (vt_entry_count, vt_entries_off) = check_table(
        header_offset::VTABLE_ENTRY_COUNT,
        header_offset::VTABLE_ENTRIES_OFF,
        VTABLE_ENTRY_BYTES,
        "vtable entry table outside static data",
    )?;
    let (fn_count, fn_off) = check_table(
        header_offset::TRACE_FN_COUNT,
        header_offset::TRACE_FNS_OFF,
        TRACE_FN_DESC_BYTES,
        "trace fn table outside static data",
    )?;
    let (site_count, site_off) = check_table(
        header_offset::TRACE_SITE_COUNT,
        header_offset::TRACE_SITES_OFF,
        TRACE_SITE_DESC_BYTES,
        "trace site table outside static data",
    )?;
    let (sp_len, sp_off) = check_table(
        header_offset::STR_POOL_LEN,
        header_offset::STR_POOL_OFF,
        1,
        "str pool outside static data",
    )?;
    let _ = (
        type_count,
        types_off,
        field_count,
        fields_off,
        member_count,
        members_off,
        vt_count,
        vt_off,
        vt_entry_count,
        vt_entries_off,
        fn_count,
        fn_off,
        site_count,
        site_off,
        sp_len,
        sp_off,
    );
    // Program name is stored as an absolute address into the name pool.
    let prog_len = u32(bytes, header_offset::PROGRAM_NAME_LEN)?;
    let prog_off = u32(bytes, header_offset::PROGRAM_NAME_OFF)?;
    if prog_len > 0 {
        if name_len == 0 {
            return Err("program name without a name pool");
        }
        let prog_end = prog_off
            .checked_add(prog_len)
            .ok_or("program name overflow")?;
        let names_end = names_off + name_len;
        if prog_off < names_off || prog_end > names_end {
            return Err("program name outside name pool");
        }
    } else if prog_off != 0 && !(prog_off >= STATIC_BASE && prog_off <= static_end) {
        return Err("program name offset outside static data");
    }
    Ok(())
}

/// Validate the complete static-data region `[STATIC_BASE, static_end)`
/// (the caller passes a byte slice starting at `STATIC_BASE`): header,
/// program name, per-type names/field/member/ref-mask ranges, vtable
/// descriptors/entries, trace tables and the const-string pool all stay
/// inside the declared table bounds. All name ranges are UTF-8 checked.
pub fn validate_static_data(data: &[u8], static_end: u32) -> Result<(), &'static str> {
    validate_static_header(data, static_end)?;
    let rel = |off: u32, len: u32| -> Result<&[u8], &'static str> {
        if len == 0 {
            return Ok(&[]);
        }
        let start = off
            .checked_sub(STATIC_BASE)
            .ok_or("offset below STATIC_BASE")? as usize;
        let end = start.checked_add(len as usize).ok_or("range overflow")?;
        data.get(start..end).ok_or("static range outside data")
    };
    let names_len = u32(data, header_offset::NAME_BYTES_LEN)?;
    let names = rel(u32(data, header_offset::NAMES_OFF)?, names_len)?;
    let name_range = |off: u32, len: u32| -> Result<(), &'static str> {
        let end = off.checked_add(len).ok_or("name range overflow")?;
        if end > names_len {
            return Err("name range outside name pool");
        }
        let bytes = names
            .get(off as usize..end as usize)
            .ok_or("name range outside name pool")?;
        if core::str::from_utf8(bytes).is_err() {
            return Err("non-UTF-8 name");
        }
        Ok(())
    };
    let prog_len = u32(data, header_offset::PROGRAM_NAME_LEN)?;
    let prog_off = u32(data, header_offset::PROGRAM_NAME_OFF)?;
    if prog_len > 0 {
        let names_off = u32(data, header_offset::NAMES_OFF)?;
        if prog_off < names_off {
            return Err("program name outside name pool");
        }
        name_range(prog_off - names_off, prog_len)?;
    }
    let type_count = u32(data, header_offset::TYPE_COUNT)?;
    let types_off = u32(data, header_offset::TYPES_OFF)?;
    let field_count = u32(data, header_offset::FIELD_COUNT)?;
    let fields_off = u32(data, header_offset::FIELDS_OFF)?;
    let member_count = u32(data, header_offset::MEMBER_COUNT)?;
    let members_off = u32(data, header_offset::MEMBERS_OFF)?;
    let vt_count = u32(data, header_offset::VTABLE_COUNT)?;
    let vt_off = u32(data, header_offset::VTABLES_OFF)?;
    let vt_entry_count = u32(data, header_offset::VTABLE_ENTRY_COUNT)?;
    let vt_entries_off = u32(data, header_offset::VTABLE_ENTRIES_OFF)?;
    let fn_count = u32(data, header_offset::TRACE_FN_COUNT)?;
    let fn_off = u32(data, header_offset::TRACE_FNS_OFF)?;
    let site_count = u32(data, header_offset::TRACE_SITE_COUNT)?;
    let site_off = u32(data, header_offset::TRACE_SITES_OFF)?;
    let valid_ty = |ty: u32| -> bool { ty == 0 || ty < 30 || ty < type_count };
    for i in 0..type_count {
        let base = rel(
            types_off + i * TYPE_DESC_BYTES as u32,
            TYPE_DESC_BYTES as u32,
        )?;
        let name_off = u32(base, type_desc_offset::NAME_OFF)?;
        let name_len = u32(base, type_desc_offset::NAME_LEN)?;
        name_range(name_off, name_len)?;
        let kind = u32(base, type_desc_offset::KIND)?;
        TypeKind::from_u32(kind).ok_or("unknown type kind")?;
        let field_start = u32(base, type_desc_offset::FIELD_START)?;
        let fields = u32(base, type_desc_offset::FIELD_COUNT)?;
        let member_start = u32(base, type_desc_offset::MEMBER_START)?;
        let members = u32(base, type_desc_offset::MEMBER_COUNT)?;
        if field_start
            .checked_add(fields)
            .is_none_or(|e| e > field_count)
        {
            return Err("type field range outside field table");
        }
        if member_start
            .checked_add(members)
            .is_none_or(|e| e > member_count)
        {
            return Err("type member range outside member table");
        }
        let elem = u32(base, type_desc_offset::ELEM_TY)?;
        let key = u32(base, type_desc_offset::KEY_TY)?;
        let val = u32(base, type_desc_offset::VAL_TY)?;
        if !(valid_ty(elem) && valid_ty(key) && valid_ty(val)) {
            return Err("type references an unknown type id");
        }
        let mask_off = u32(base, type_desc_offset::REF_MASK_OFF)?;
        let mask_words = u32(base, type_desc_offset::REF_MASK_WORDS)?;
        if mask_off != 0 || mask_words != 0 {
            if mask_off < STATIC_BASE || mask_off & 3 != 0 {
                return Err("ref mask offset invalid");
            }
            let mask_len = mask_words.checked_mul(4).ok_or("ref mask overflow")?;
            let end = mask_off.checked_add(mask_len).ok_or("ref mask overflow")?;
            if end > static_end {
                return Err("ref mask outside static data");
            }
            if mask_words == 0 {
                return Err("ref mask offset without words");
            }
            let needed = fields.div_ceil(32);
            if mask_words < needed {
                return Err("ref mask too short for field count");
            }
        }
    }
    for i in 0..field_count {
        let base = rel(
            fields_off + i * FIELD_DESC_BYTES as u32,
            FIELD_DESC_BYTES as u32,
        )?;
        name_range(
            u32(base, field_desc_offset::NAME_OFF)?,
            u32(base, field_desc_offset::NAME_LEN)?,
        )?;
        if !valid_ty(u32(base, field_desc_offset::TY)?) {
            return Err("field type id unknown");
        }
        let fl = u32(base, field_desc_offset::FLAGS)?;
        if fl & !(field_flag::PUBLIC | field_flag::CONST) != 0 {
            return Err("unknown field flag bits");
        }
    }
    for i in 0..member_count {
        let base = rel(
            members_off + i * MEMBER_DESC_BYTES as u32,
            MEMBER_DESC_BYTES as u32,
        )?;
        name_range(
            u32(base, member_desc_offset::NAME_OFF)?,
            u32(base, member_desc_offset::NAME_LEN)?,
        )?;
    }
    for i in 0..vt_count {
        let base = rel(
            vt_off + i * VTABLE_DESC_BYTES as u32,
            VTABLE_DESC_BYTES as u32,
        )?;
        if !valid_ty(u32(base, vtable_desc_offset::IFACE_TY)?) {
            return Err("vtable interface type id unknown");
        }
        let start = u32(base, vtable_desc_offset::ENTRY_START)?;
        let count = u32(base, vtable_desc_offset::ENTRY_COUNT)?;
        if start.checked_add(count).is_none_or(|e| e > vt_entry_count) {
            return Err("vtable entry range outside entry table");
        }
    }
    for i in 0..vt_entry_count {
        let base = rel(
            vt_entries_off + i * VTABLE_ENTRY_BYTES as u32,
            VTABLE_ENTRY_BYTES as u32,
        )?;
        if !valid_ty(u32(base, vtable_entry_offset::RET_TY)?) {
            return Err("vtable entry return type id unknown");
        }
    }
    for i in 0..fn_count {
        let base = rel(
            fn_off + i * TRACE_FN_DESC_BYTES as u32,
            TRACE_FN_DESC_BYTES as u32,
        )?;
        name_range(
            u32(base, trace_fn_offset::NAME_OFF)?,
            u32(base, trace_fn_offset::NAME_LEN)?,
        )?;
        name_range(
            u32(base, trace_fn_offset::MODULE_OFF)?,
            u32(base, trace_fn_offset::MODULE_LEN)?,
        )?;
    }
    for i in 0..site_count {
        let base = rel(
            site_off + i * TRACE_SITE_DESC_BYTES as u32,
            TRACE_SITE_DESC_BYTES as u32,
        )?;
        let fn_id = u32(base, trace_site_offset::FN_ID)?;
        if fn_id >= fn_count {
            return Err("trace site references unknown function");
        }
        let _ = u32(base, trace_site_offset::CALL_SITE)?;
        let _ = i;
    }
    Ok(())
}

fn u32(bytes: &[u8], at: usize) -> Result<u32, &'static str> {
    let s = bytes
        .get(at..at + 4)
        .ok_or("static header read out of bounds")?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}
