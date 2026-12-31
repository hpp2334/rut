//! Static-data schema validation: header bounds and complete region checks.

use rut_abi::layout::STATIC_BASE;
use rut_abi::static_data::*;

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
        "string pool outside static data",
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
