//! `builtin::reflect` runtime rows over static type descriptors and runtime
//! cells.

use alloc::string::String;
use alloc::vec::Vec;

use rut_abi::packet::{PacketHeader, RutPacketStatus};
use rut_abi::shape::{TY_I32, TY_NIL, TY_U32};
use rut_abi::static_data::*;

use super::cells::{self, CellBody, CellKind};
use super::heap;
use super::hostfut::{self, PacketDecode};
use super::state::state;
use super::sys;

fn seal_bits(bits: u64, ty: u32, retain_payload: bool) -> i32 {
    if retain_payload && ty != 0 && cells::type_is_ref(ty) && bits != 0 {
        cells::retain(bits as u32 as i32);
    }
    cells::new_cell(
        0,
        CellKind::Opaque,
        CellBody::Opaque {
            inner_bits: bits,
            inner_ty: ty,
            provider_handle: 0,
        },
    )
}

fn seal_take(bits: u64, ty: u32) -> i32 {
    // payload ownership is transferred to the box (no extra retain)
    cells::new_cell(
        0,
        CellKind::Opaque,
        CellBody::Opaque {
            inner_bits: bits,
            inner_ty: ty,
            provider_handle: 0,
        },
    )
}

fn unbox(handle: i32) -> Option<(u64, u32)> {
    if handle <= 0 {
        return None;
    }
    let ptr = cells::cell_ptr(handle)?;
    match unsafe { &(*ptr).body } {
        CellBody::Opaque {
            inner_bits,
            inner_ty,
            provider_handle,
        } => {
            if *provider_handle != 0 {
                Some((handle as u64, rut_abi::shape::TY_OPAQUE.0))
            } else if matches!(cells::type_kind(*inner_ty), Some(TypeKind::Interface)) {
                // An interface-typed slot holds the concrete payload cell;
                // the effective type is that cell's exact header type.
                let resolved = cells::header(*inner_bits as u32 as i32)
                    .map(|h| h.ty)
                    .unwrap_or(*inner_ty);
                Some((*inner_bits, resolved))
            } else {
                Some((*inner_bits, *inner_ty))
            }
        }
        _ => None,
    }
}

/// Does concrete type `ty`'s declaration name interface type `iface`?
/// The static vtable row for a type lists one entry per declared
/// (type × interface) member, carrying the interface's type id in the
/// entry's `IFACE_SLOT` field; a marker interface has one zero-thunk row.
fn declares_iface(ty: u32, iface: u32) -> bool {
    let st = state();
    if !st.view.present
        || ty >= st.view.vtable_count
        || st.view.vtables_off == 0
        || st.view.vtable_entry_count == 0
        || st.view.vtable_entries_off == 0
    {
        return false;
    }
    let va = st.view.vtables_off + ty * VTABLE_DESC_BYTES as u32;
    let start = sys::read_u32(va + vtable_desc_offset::ENTRY_START as u32);
    let count = sys::read_u32(va + vtable_desc_offset::ENTRY_COUNT as u32);
    let end = start.saturating_add(count);
    if end > st.view.vtable_entry_count {
        return false;
    }
    for idx in start..end {
        sys::fuel_check(1);
        let ea = st.view.vtable_entries_off + idx * VTABLE_ENTRY_BYTES as u32;
        if sys::read_u32(ea + vtable_entry_offset::IFACE_SLOT as u32) == iface {
            return true;
        }
    }
    false
}

fn field_value(handle: i32, idx: u32) -> Option<u64> {
    let ptr = cells::cell_ptr(handle)?;
    match unsafe { &(*ptr).body } {
        CellBody::Record { fields } => fields.get(idx as usize).copied(),
        _ => None,
    }
}

fn set_field_value(handle: i32, idx: u32, bits: u64, field_ty: u32) -> bool {
    let Some(ptr) = cells::cell_ptr(handle) else {
        return false;
    };
    match unsafe { &mut (*ptr).body } {
        CellBody::Record { fields } => {
            if idx as usize >= fields.len() {
                return false;
            }
            let old = fields[idx as usize];
            if cells::type_is_ref(field_ty) && old != 0 {
                cells::release(old as u32 as i32);
            }
            let new_bits = if cells::type_is_ref(field_ty) && bits != 0 {
                cells::retain(bits as u32 as i32);
                bits
            } else {
                bits
            };
            fields[idx as usize] = new_bits;
            true
        }
        _ => false,
    }
}

pub fn value_ty(handle: i32) -> u32 {
    match unbox(handle) {
        Some((_, ty)) => ty,
        None => 0,
    }
}

pub fn value_kind(handle: i32) -> i32 {
    match unbox(handle) {
        Some((_, ty)) => match cells::type_kind(ty) {
            Some(k) => k as i32,
            None => -1,
        },
        None => -1,
    }
}

pub fn value_field(handle: i32, i: i32) -> i32 {
    let Some((bits, ty)) = unbox(handle) else {
        return 0;
    };
    if matches!(cells::type_kind(ty), Some(TypeKind::Struct)) {
        if i < 0 {
            return 0;
        }
        let Some(f) = cells::desc_field(ty, i as u32) else {
            return 0;
        };
        if f.flags & field_flag::PUBLIC == 0 {
            return 0;
        }
        let Some(val) = field_value(bits as u32 as i32, i as u32) else {
            return 0;
        };
        return seal_bits(val, f.ty, true);
    }
    0
}

pub fn value_set_field(handle: i32, i: i32, x: i32) -> i32 {
    let (Some((bits, ty)), Some((xbits, xty))) = (unbox(handle), unbox(x)) else {
        return 0;
    };
    if !matches!(cells::type_kind(ty), Some(TypeKind::Struct)) || i < 0 {
        return 0;
    }
    let Some(f) = cells::desc_field(ty, i as u32) else {
        return 0;
    };
    if f.flags & field_flag::PUBLIC == 0 || f.flags & field_flag::CONST != 0 {
        return 0;
    }
    if xty != f.ty {
        return 0;
    }
    if set_field_value(bits as u32 as i32, i as u32, xbits, f.ty) {
        1
    } else {
        0
    }
}

pub fn value_is_nil(handle: i32) -> i32 {
    let Some((bits, ty)) = unbox(handle) else {
        return 1;
    };
    match cells::type_kind(ty) {
        Some(TypeKind::Nil) => 1,
        Some(TypeKind::Optional) => (bits == 0) as i32,
        _ => 0,
    }
}

pub fn value_unwrap(handle: i32) -> i32 {
    let Some((bits, ty)) = unbox(handle) else {
        return 0;
    };
    match cells::type_kind(ty) {
        Some(TypeKind::Optional) => {
            if bits == 0 {
                return 0;
            }
            let elem = cells::desc_elem_ty(ty);
            let Some(ptr) = cells::cell_ptr(bits as u32 as i32) else {
                return 0;
            };
            if let CellBody::Opt { inner_bits, .. } = unsafe { &(*ptr).body } {
                return seal_bits(*inner_bits, elem, true);
            }
            0
        }
        Some(TypeKind::Opaque) => {
            if let Some((inner_bits, inner_ty)) = unbox(bits as u32 as i32) {
                return seal_bits(inner_bits, inner_ty, true);
            }
            0
        }
        _ => 0,
    }
}

pub fn value_enum_member(handle: i32) -> i32 {
    let Some((bits, ty)) = unbox(handle) else {
        return 0;
    };
    if !matches!(cells::type_kind(ty), Some(TypeKind::Enum)) {
        return 0;
    }
    let m = cells::value_enum_member(bits as u32 as i32);
    if m < 0 {
        return 0;
    }
    match cells::desc_member_name(ty, m as u32) {
        Some(name) => cells::str_cell(cells::copy_bytes_charged(name)),
        None => 0,
    }
}

pub fn value_len(handle: i32) -> i32 {
    let Some((bits, ty)) = unbox(handle) else {
        return 0;
    };
    let n = match cells::type_kind(ty) {
        Some(TypeKind::Array) => cells::value_array_len(bits as u32 as i32),
        Some(TypeKind::Map) => cells::value_map_len(bits as u32 as i32),
        _ => return 0,
    };
    seal_bits(n as u64, TY_I32.0, false)
}

pub fn value_at(handle: i32, i: i32) -> i32 {
    let Some((bits, ty)) = unbox(handle) else {
        return 0;
    };
    if !matches!(cells::type_kind(ty), Some(TypeKind::Array)) || i < 0 {
        return 0;
    }
    let arr = bits as u32 as i32;
    let len = cells::value_array_len(arr);
    if i >= len {
        return 0;
    }
    let elem = cells::desc_elem_ty(ty);
    let val = cells::value_array_get(arr, i);
    if val == 0 && matches!(cells::type_kind(elem), Some(TypeKind::Optional)) {
        // A nil optional element is the flat nil view, not a sealed box.
        return 0;
    }
    seal_bits(val, elem, true)
}

pub fn value_entries(handle: i32) -> i32 {
    let Some((bits, ty)) = unbox(handle) else {
        return 0;
    };
    if !matches!(cells::type_kind(ty), Some(TypeKind::Map)) {
        return 0;
    }
    let map = bits as u32 as i32;
    let Some(ptr) = cells::cell_ptr(map) else {
        return 0;
    };
    let (entries, key_ty, val_ty) = match unsafe { &(*ptr).body } {
        CellBody::Map {
            entries,
            key_ty,
            val_ty,
        } => (cells::clone_items_charged(entries), *key_ty, *val_ty),
        _ => return 0,
    };
    let Some((value_ty, pair_ty, arr_ty)) = find_value_pair_array_ty() else {
        return 0;
    };
    let mut pair_handles: Vec<u64> = Vec::with_capacity(entries.len());
    for e in entries {
        sys::fuel_check(1);
        let key_slot: (u64, u32) = match cells::type_kind(key_ty) {
            Some(TypeKind::Str) => {
                let b = cells::str_bytes(e.key as u32 as i32).unwrap_or(&[]);
                let h = cells::str_cell(cells::copy_bytes_charged(b));
                (h as u32 as u64, key_ty)
            }
            Some(TypeKind::Bytes) => {
                let b = cells::bytes_data(e.key as u32 as i32).unwrap_or(&[]);
                let h = cells::bytes_cell(cells::copy_bytes_charged(b));
                (h as u32 as u64, key_ty)
            }
            _ => (e.key, key_ty),
        };
        let (val_bits, vty) = if val_ty == TY_NIL.0 {
            (0u64, TY_NIL.0)
        } else {
            (e.val, val_ty)
        };
        let kbox = seal_take(key_slot.0, key_slot.1);
        let vbox = seal_take(val_bits, vty);
        let ka = cells::new_cell(
            value_ty,
            CellKind::Record,
            CellBody::Record {
                fields: alloc::vec![kbox as u32 as u64],
            },
        );
        let vb = cells::new_cell(
            value_ty,
            CellKind::Record,
            CellBody::Record {
                fields: alloc::vec![vbox as u32 as u64],
            },
        );
        let pair = cells::new_cell(
            pair_ty,
            CellKind::Record,
            CellBody::Record {
                fields: alloc::vec![ka as u32 as u64, vb as u32 as u64],
            },
        );
        pair_handles.push(pair as u32 as u64);
    }
    let arr = cells::new_cell(
        arr_ty,
        CellKind::Array,
        CellBody::Array {
            items: pair_handles,
            elem_ty: pair_ty,
        },
    );
    seal_take(arr as u32 as u64, arr_ty)
}

fn find_value_pair_array_ty() -> Option<(u32, u32, u32)> {
    let st = state();
    if !st.view.present {
        return None;
    }
    // find struct named "Value" with one field (or any one-field type)
    let mut value_ty = None;
    let mut i = 0u32;
    while i < st.view.type_count {
        sys::fuel_check(1);
        let Some(a) = st.view.type_addr(i) else {
            i += 1;
            continue;
        };
        let kind = sys::read_u32(a + type_desc_offset::KIND as u32);
        if kind == TypeKind::Struct as u32 && cells::desc_field_count(i) == 1 {
            let off = sys::read_u32(a + type_desc_offset::NAME_OFF as u32);
            let len = sys::read_u32(a + type_desc_offset::NAME_LEN as u32);
            if st.view.name_bytes(off, len) == b"Value" {
                value_ty = Some(i);
                break;
            }
        }
        i += 1;
    }
    let value_ty = value_ty?;
    // pair tuple row: struct with two fields both value_ty
    let mut pair_ty = None;
    let mut i = 0u32;
    while i < st.view.type_count {
        sys::fuel_check(1);
        let Some(a) = st.view.type_addr(i) else {
            i += 1;
            continue;
        };
        if sys::read_u32(a + type_desc_offset::KIND as u32) == TypeKind::Struct as u32
            && cells::desc_field_count(i) == 2
        {
            let f0 = cells::desc_field(i, 0).map(|f| f.ty);
            let f1 = cells::desc_field(i, 1).map(|f| f.ty);
            if f0 == Some(value_ty) && f1 == Some(value_ty) {
                pair_ty = Some(i);
                break;
            }
        }
        i += 1;
    }
    let pair_ty = pair_ty?;
    let mut arr_ty = None;
    let mut i = 0u32;
    while i < st.view.type_count {
        sys::fuel_check(1);
        let Some(a) = st.view.type_addr(i) else {
            i += 1;
            continue;
        };
        if sys::read_u32(a + type_desc_offset::KIND as u32) == TypeKind::Array as u32
            && cells::desc_elem_ty(i) == pair_ty
        {
            arr_ty = Some(i);
            break;
        }
        i += 1;
    }
    Some((value_ty, pair_ty, arr_ty?))
}

pub fn value_get(handle: i32, want: u32) -> i32 {
    let Some((bits, eff)) = unbox(handle) else {
        return 0;
    };
    let hit = if matches!(cells::type_kind(want), Some(TypeKind::Interface)) {
        declares_iface(eff, want)
    } else {
        eff == want
    };
    if !hit {
        return 0;
    }
    seal_bits(bits, want, true)
}

fn value_array_views(handle: i32) -> Option<Vec<(u64, u32)>> {
    let (bits, ty) = unbox(handle)?;
    if !matches!(cells::type_kind(ty), Some(TypeKind::Array)) {
        return None;
    }
    let arr = bits as u32 as i32;
    let items = cells::iter_array_elems(arr)?;
    let mut out = Vec::with_capacity(items.len());
    for it in items {
        sys::fuel_check(1);
        let rec = it as u32 as i32;
        let h = field_value(rec, 0)? as u32 as i32;
        out.push(unbox(h)?);
    }
    Some(out)
}

pub fn reflect_build(t: u32, fields_opaque: i32) -> i32 {
    if !matches!(cells::type_kind(t), Some(TypeKind::Struct)) {
        return 0;
    }
    let Some(views) = value_array_views(fields_opaque) else {
        return 0;
    };
    let count = cells::desc_field_count(t) as usize;
    if views.len() != count {
        return 0;
    }
    let mut slots = Vec::with_capacity(count);
    for (i, (bits, ty)) in views.into_iter().enumerate() {
        sys::fuel_check(1);
        let Some(f) = cells::desc_field(t, i as u32) else {
            release_slots(&slots, t);
            return 0;
        };
        if f.flags & field_flag::PUBLIC == 0 || ty != f.ty {
            release_slots(&slots, t);
            return 0;
        }
        let own = if cells::type_is_ref(f.ty) && bits != 0 {
            cells::retain(bits as u32 as i32);
            bits
        } else {
            bits
        };
        slots.push(own);
    }
    let record = cells::new_cell(t, CellKind::Record, CellBody::Record { fields: slots });
    seal_take(record as u32 as u64, t)
}

fn release_slots(slots: &[u64], ty: u32) {
    for (i, v) in slots.iter().enumerate() {
        sys::fuel_check(1);
        let fty = cells::desc_field(ty, i as u32).map(|f| f.ty).unwrap_or(0);
        if cells::type_is_ref(fty) && *v != 0 {
            cells::release(*v as u32 as i32);
        }
    }
}

pub fn reflect_array(t: u32, elems_opaque: i32) -> i32 {
    if !matches!(cells::type_kind(t), Some(TypeKind::Array)) {
        return 0;
    }
    let elem = cells::desc_elem_ty(t);
    let Some(views) = value_array_views(elems_opaque) else {
        return 0;
    };
    let mut slots = Vec::with_capacity(views.len());
    for (bits, ty) in views {
        sys::fuel_check(1);
        if ty != elem {
            for s in &slots {
                if cells::type_is_ref(elem) && *s != 0 {
                    cells::release(*s as u32 as i32);
                }
            }
            return 0;
        }
        let own = if cells::type_is_ref(elem) && bits != 0 {
            cells::retain(bits as u32 as i32);
            bits
        } else {
            bits
        };
        slots.push(own);
    }
    let arr = cells::new_cell(
        t,
        CellKind::Array,
        CellBody::Array {
            items: slots,
            elem_ty: elem,
        },
    );
    seal_take(arr as u32 as u64, t)
}

pub fn reflect_map(t: u32, pairs_opaque: i32) -> i32 {
    if !matches!(cells::type_kind(t), Some(TypeKind::Map)) {
        return 0;
    }
    let key_ty = cells::desc_key_ty(t);
    let val_ty = cells::desc_val_ty(t);
    let Some((bits, ty)) = unbox(pairs_opaque) else {
        return 0;
    };
    if !matches!(cells::type_kind(ty), Some(TypeKind::Array)) {
        return 0;
    }
    let items = match cells::iter_array_elems(bits as u32 as i32) {
        Some(v) => v,
        None => return 0,
    };
    let map = cells::new_cell(
        t,
        CellKind::Map,
        CellBody::Map {
            entries: Vec::new(),
            key_ty,
            val_ty,
        },
    );
    for item in items {
        sys::fuel_check(1);
        let pair = item as u32 as i32;
        let Some(kv) = field_value(pair, 0) else {
            cells::release(map);
            return 0;
        };
        let Some(vv) = field_value(pair, 1) else {
            cells::release(map);
            return 0;
        };
        let Some(kh) = field_value(kv as u32 as i32, 0) else {
            cells::release(map);
            return 0;
        };
        let Some(vh) = field_value(vv as u32 as i32, 0) else {
            cells::release(map);
            return 0;
        };
        let Some((kbits, kty)) = unbox(kh as u32 as i32) else {
            cells::release(map);
            return 0;
        };
        let Some((vbits, vty)) = unbox(vh as u32 as i32) else {
            cells::release(map);
            return 0;
        };
        if kty != key_ty {
            cells::release(map);
            return 0;
        }
        let kown = if cells::type_is_ref(key_ty) && kbits != 0 {
            cells::retain(kbits as u32 as i32);
            kbits
        } else {
            kbits
        };
        let vown = if val_ty == TY_NIL.0 {
            if vty != TY_NIL.0 {
                if cells::type_is_ref(key_ty) && kown != 0 {
                    cells::release(kown as u32 as i32);
                }
                cells::release(map);
                return 0;
            }
            0
        } else {
            if vty != val_ty {
                if cells::type_is_ref(key_ty) && kown != 0 {
                    cells::release(kown as u32 as i32);
                }
                cells::release(map);
                return 0;
            }
            if cells::type_is_ref(val_ty) && vbits != 0 {
                cells::retain(vbits as u32 as i32);
                vbits
            } else {
                vbits
            }
        };
        // put into map using internal helper via cells::value_map_put; that
        // takes ownership of kown/vown and releases displaced values.
        let _ = cells::value_map_put(map, kown, vown);
    }
    seal_take(map as u32 as u64, t)
}

pub fn reflect_enum_member(t: u32, i: i32) -> i32 {
    if !matches!(cells::type_kind(t), Some(TypeKind::Enum)) || i < 0 {
        return 0;
    }
    if i as u32 >= cells::desc_member_count(t) {
        return 0;
    }
    let e = cells::new_cell(t, CellKind::Enum, CellBody::Enum { member: i as u32 });
    seal_take(e as u32 as u64, t)
}

pub fn reflect_opt(t: u32, has: i32, inner: i32) -> i32 {
    if !matches!(cells::type_kind(t), Some(TypeKind::Optional)) {
        return 0;
    }
    let elem = cells::desc_elem_ty(t);
    if has == 0 {
        return seal_bits(0, t, false);
    }
    let Some((bits, ty)) = unbox(inner) else {
        return 0;
    };
    if ty != elem {
        return 0;
    }
    let inner_bits = if cells::type_is_ref(elem) && bits != 0 {
        cells::retain(bits as u32 as i32);
        bits
    } else {
        bits
    };
    let opt = cells::new_cell(
        t,
        CellKind::Opt,
        CellBody::Opt {
            inner_bits,
            inner_ty: elem,
        },
    );
    seal_take(opt as u32 as u64, t)
}

pub fn reflect_type_kind(t: u32) -> i32 {
    match cells::type_kind(t) {
        Some(k) => k as i32,
        None => -1,
    }
}

pub fn reflect_type_name(t: u32) -> i32 {
    let s = cells::type_name(t);
    cells::str_from_text(&s)
}

pub fn reflect_type_field_count(t: u32) -> i32 {
    if matches!(
        cells::type_kind(t),
        Some(TypeKind::Struct)
            | Some(TypeKind::Optional)
            | Some(TypeKind::Array)
            | Some(TypeKind::Map)
    ) {
        // struct fields are the only field table; other shapes count 0
        if matches!(cells::type_kind(t), Some(TypeKind::Struct)) {
            return cells::desc_field_count(t) as i32;
        }
    }
    0
}

pub fn reflect_type_field_name(t: u32, i: i32) -> i32 {
    if i < 0 || !matches!(cells::type_kind(t), Some(TypeKind::Struct)) {
        return cells::str_from_text("");
    }
    let name = cells::desc_field(t, i as u32)
        .map(|f| {
            let st = state();
            let b = st.view.name_bytes(f.name_off, f.name_len);
            String::from_utf8_lossy(b).into_owned()
        })
        .unwrap_or_default();
    cells::str_from_text(&name)
}

pub fn reflect_type_field_type(t: u32, i: i32) -> i32 {
    if i < 0 || !matches!(cells::type_kind(t), Some(TypeKind::Struct)) {
        return 0;
    }
    let Some(f) = cells::desc_field(t, i as u32) else {
        return 0;
    };
    seal_bits(f.ty as u64, TY_U32.0, false)
}

pub fn reflect_type_field_visible(t: u32, i: i32) -> i32 {
    if i < 0 || !matches!(cells::type_kind(t), Some(TypeKind::Struct)) {
        return 0;
    }
    cells::desc_field(t, i as u32)
        .map(|f| {
            if f.flags & field_flag::PUBLIC != 0 {
                1
            } else {
                0
            }
        })
        .unwrap_or(0)
}

pub fn reflect_type_member_count(t: u32) -> i32 {
    if matches!(cells::type_kind(t), Some(TypeKind::Enum)) {
        cells::desc_member_count(t) as i32
    } else {
        0
    }
}

pub fn reflect_type_member_name(t: u32, i: i32) -> i32 {
    if i < 0 || !matches!(cells::type_kind(t), Some(TypeKind::Enum)) {
        return cells::str_from_text("");
    }
    let name = cells::desc_member_name(t, i as u32)
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .unwrap_or_default();
    cells::str_from_text(&name)
}

pub fn reflect_type_elem(t: u32) -> i32 {
    let elem = match cells::type_kind(t) {
        Some(TypeKind::Optional) | Some(TypeKind::Array) => cells::desc_elem_ty(t),
        _ => return 0,
    };
    seal_bits(elem as u64, TY_U32.0, false)
}

pub fn reflect_type_key_type(t: u32) -> i32 {
    if !matches!(cells::type_kind(t), Some(TypeKind::Map)) {
        return 0;
    }
    seal_bits(cells::desc_key_ty(t) as u64, TY_U32.0, false)
}

pub fn reflect_type_val_type(t: u32) -> i32 {
    if !matches!(cells::type_kind(t), Some(TypeKind::Map)) {
        return 0;
    }
    seal_bits(cells::desc_val_ty(t) as u64, TY_U32.0, false)
}

fn encode_arg(desc: u32, bits: u64, refs: &mut Vec<u32>, out: &mut Vec<u8>) -> Option<()> {
    let kind = cells::type_kind(desc)?;
    match kind {
        TypeKind::Nil => {}
        TypeKind::Bool => out.push(if bits != 0 { 1 } else { 0 }),
        TypeKind::I8 | TypeKind::U8 => out.push(bits as u8),
        TypeKind::I16 | TypeKind::U16 => out.extend_from_slice(&(bits as u16).to_le_bytes()),
        TypeKind::I32 | TypeKind::U32 | TypeKind::F32 => {
            out.extend_from_slice(&(bits as u32).to_le_bytes())
        }
        TypeKind::I64 | TypeKind::U64 | TypeKind::F64 => out.extend_from_slice(&bits.to_le_bytes()),
        TypeKind::Str => {
            let b = cells::str_bytes(bits as u32 as i32)?;
            out.extend_from_slice(&(b.len() as u32).to_le_bytes());
            cells::extend_bytes_charged(out, b);
        }
        TypeKind::Bytes => {
            let b = cells::bytes_data(bits as u32 as i32)?;
            out.extend_from_slice(&(b.len() as u32).to_le_bytes());
            cells::extend_bytes_charged(out, b);
        }
        TypeKind::Opaque => {
            let handle = bits as u32 as i32;
            let h = if handle > 0 && cells::kind_of(handle) == Some(CellKind::Opaque) {
                match cells::cell_ptr(handle).and_then(|p| match unsafe { &(*p).body } {
                    CellBody::Opaque {
                        provider_handle, ..
                    } => Some(*provider_handle),
                    _ => None,
                }) {
                    Some(provider) if provider != 0 => provider,
                    _ => bits as u32,
                }
            } else {
                bits as u32
            };
            refs.push(h);
        }
        TypeKind::Optional => {
            if bits == 0 {
                out.push(0);
            } else {
                let ptr = cells::cell_ptr(bits as u32 as i32)?;
                let (inner_bits, inner_ty) = match unsafe { &(*ptr).body } {
                    CellBody::Opt {
                        inner_bits,
                        inner_ty,
                    } => (*inner_bits, *inner_ty),
                    _ => return None,
                };
                let elem = if inner_ty != 0 {
                    inner_ty
                } else {
                    cells::desc_elem_ty(desc)
                };
                out.push(1);
                encode_arg(elem, inner_bits, refs, out)?;
            }
        }
        TypeKind::Struct => {
            let ptr = cells::cell_ptr(bits as u32 as i32)?;
            let fields = match unsafe { &(*ptr).body } {
                CellBody::Record { fields } => cells::clone_items_charged(fields),
                _ => return None,
            };
            let count = cells::desc_field_count(desc);
            if fields.len() != count as usize {
                return None;
            }
            out.extend_from_slice(&count.to_le_bytes());
            for (i, v) in fields.iter().enumerate() {
                sys::fuel_check(1);
                let f = cells::desc_field(desc, i as u32)?;
                encode_arg(f.ty, *v, refs, out)?;
            }
        }
        TypeKind::Array => {
            let items = cells::iter_array_elems(bits as u32 as i32)?;
            let elem = cells::desc_elem_ty(desc);
            out.extend_from_slice(&(items.len() as u32).to_le_bytes());
            for v in items {
                sys::fuel_check(1);
                encode_arg(elem, v, refs, out)?;
            }
        }
        _ => return None,
    }
    Some(())
}

/// Stage the boxed `[Value]` arguments into one normalized packet
/// (`PacketHeader` status OK + opaque_refs + shape payload encoded with the
/// same value grammar as host-row packets).
fn dispatch_args_packet(args: i32) -> Option<Vec<u8>> {
    let views = value_array_views(args)?;
    let mut refs = Vec::new();
    let mut payload = Vec::new();
    for (bits, ty) in views {
        sys::fuel_check(1);
        encode_arg(ty, bits, &mut refs, &mut payload)?;
    }
    let payload_len = u32::try_from(payload.len()).ok()?;
    let ref_count = u32::try_from(refs.len()).ok()?;
    let hdr = PacketHeader::new(RutPacketStatus::Ok, payload_len, ref_count);
    let mut packet = alloc::vec![0u8; 24 + refs.len() * 4 + payload.len()];
    hdr.encode(&mut packet)?;
    for (i, r) in refs.iter().enumerate() {
        sys::fuel_check(1);
        packet[24 + i * 4..24 + i * 4 + 4].copy_from_slice(&r.to_le_bytes());
    }
    let base = 24 + refs.len() * 4;
    cells::copy_slice_charged(&mut packet[base..], &payload);
    Some(packet)
}

pub fn reflect_dispatch(t: u32, iface: u32, m: i32, args: i32) -> i32 {
    // Validate the declarations and resolve the vtable thunk through the
    // header's explicit vtable-entry table; the uniform interface adapter
    // receives a normalized packed-args packet and returns a packet ptr.
    if m < 0 {
        return 0;
    }
    let st = state();
    if !st.view.present || t >= st.view.type_count || iface >= st.view.type_count {
        return 0;
    }
    let vt_index = t;
    if vt_index >= st.view.vtable_count
        || st.view.vtables_off == 0
        || st.view.vtable_entry_count == 0
        || st.view.vtable_entries_off == 0
    {
        return 0;
    }
    let va = st.view.vtables_off + vt_index * VTABLE_DESC_BYTES as u32;
    let entry_start = sys::read_u32(va + vtable_desc_offset::ENTRY_START as u32);
    let entry_count = sys::read_u32(va + vtable_desc_offset::ENTRY_COUNT as u32);
    let end = entry_start.saturating_add(entry_count);
    if end > st.view.vtable_entry_count {
        return 0;
    }
    // The type's row lists the members of every interface it declares.
    // Find the m-th entry belonging to the requested interface.
    let mut seen = 0i32;
    let mut entry = None;
    for idx in entry_start..end {
        sys::fuel_check(1);
        let cand = st.view.vtable_entries_off + idx * VTABLE_ENTRY_BYTES as u32;
        if sys::read_u32(cand + vtable_entry_offset::IFACE_SLOT as u32) == iface {
            if seen == m {
                entry = Some(cand);
                break;
            }
            seen += 1;
        }
    }
    let Some(ea) = entry else {
        return 0;
    };
    let thunk = sys::read_u32(ea + vtable_entry_offset::THUNK_IDX as u32);
    if thunk == THUNK_INDEX_NONE {
        return 0;
    }
    let ret_ty = sys::read_u32(ea + vtable_entry_offset::RET_TY as u32);
    let Some(packet) = dispatch_args_packet(args) else {
        return 0;
    };
    let Some(ptr) = heap::try_alloc(packet.len() as u32, heap::KIND_TEMP) else {
        sys::terminal_fault_kind(rut_abi::packet::TrapKind::OutOfMemory);
    };
    sys::write_bytes(ptr as u32, &packet);
    let out = sys::call_iface(thunk as i32, ptr, packet.len() as i32);
    let _ = heap::temp_free(ptr);
    super::faults::escalate_if_fault();
    if out == 0 {
        return 0;
    }
    match hostfut::decode_owned_packet(out, ret_ty) {
        PacketDecode::Ok(d) => {
            let ty = if ret_ty != 0 { ret_ty } else { d.ty };
            seal_take(d.bits, ty)
        }
        PacketDecode::Failed(trap) => {
            super::faults::fault_raise(trap);
            0
        }
        PacketDecode::Cancelled => {
            let trap = cells::raise_fault(
                rut_abi::packet::TrapKind::Cancelled,
                "interface dispatch cancelled",
            );
            super::faults::fault_raise(trap);
            0
        }
        PacketDecode::Malformed => {
            cells::raise_fault(
                rut_abi::packet::TrapKind::InvalidPacket,
                "reflect dispatch: malformed packet",
            );
            0
        }
        PacketDecode::Oom => sys::terminal_fault_kind(rut_abi::packet::TrapKind::OutOfMemory),
    }
}

pub fn reflect_type_of(desc: i32) -> i32 {
    desc
}

pub fn reflect_is_same_type(a: i32, b: i32) -> i32 {
    if a == b {
        1
    } else {
        0
    }
}
