//! Value-side reflect rows: the views over a sealed payload — kind, field,
//! at, entries, get, and the nil/unwrap/len/enum reads.
use crate::engine::Vm;
use crate::heap::{cell_of, CellData, KeyVal, OpaqueRef, Slot, Trap, TrapKind};
use rut_ir::types::{FieldVis, TypeId, TY_NIL, TY_OPAQUE};

use super::{effective_of, kind_code, map_parts_of, seal_view};

/// The pair tuple `(Value, Value)`'s row — the `sym::TUPLE` row whose
/// two fields are the `sym::VALUE` row; the element type the
/// `entries`/`of_map` doors spell in `reflect.rut` (`[(Value, Value)]`).
fn value_pair_ty(vm: &Vm) -> Result<TypeId, Trap> {
    let types = &vm.program().types;
    let value_ty = types
        .id_of_name(rut_ir::sym::VALUE)
        .filter(|&t| matches!(types.kind(t), rut_ir::types::TyKind::Struct { .. }));
    crate::image::find_row(types, |t| {
        matches!(&t.kind, rut_ir::types::TyKind::Struct { fields }
            if t.name.id == rut_ir::sym::TUPLE
                && fields.len() == 2
                && fields.iter().all(|f| {
                    Some(f.ty) == value_ty
                        || types
                            .try_type_at(f.ty)
                            .is_some_and(|r| r.name.id == rut_ir::sym::VALUE)
                }))
    })
    .ok_or_else(|| {
        let names: Vec<&str> = vm
            .program()
            .types
            .blocks
            .iter()
            .flatten()
            .flat_map(|b| b.rows.iter())
            .map(|t| t.name.text.as_ref())
            .filter(|n| n.contains("Value"))
            .collect();
        Trap::new(
            TrapKind::Invalid,
            format!(
                "reflect: the program carries no `(Value, Value)` row — core::reflect must be compiled in (Value-named rows: {names:?})"
            ),
        )
    })
}

/// One `Value` record over a freshly sealed box — the view cell the
/// pair halves carry. The record owns its own reference to the box
/// (the handle's ref releases with the handle at the row's end).
fn value_record(vm: &Vm, h: &OpaqueRef) -> Result<Slot, Trap> {
    let types = &vm.program().types;
    let value_ty = types
        .id_of_name(rut_ir::sym::VALUE)
        .filter(|&t| matches!(types.kind(t), rut_ir::types::TyKind::Struct { .. }))
        .ok_or_else(|| {
            Trap::new(
                TrapKind::Invalid,
                "the program has no `Value` struct — core must be mounted",
            )
        })?;
    let s = host_ref(h);
    vm.retain(s);
    vm.heap().alloc_record(value_ty, vec![s])
}

/// The store slot a host-returned `OpaqueRef` handle carries (the
/// handle's reference count is the slot's — a host row that built a
/// value in Rust and hands it back through `Ret` transfers it).
fn host_ref(h: &OpaqueRef) -> Slot {
    Slot { r: h.ptr() }
}

pub(super) fn reflect_value_ty_row(vm: &mut Vm, v: OpaqueRef) -> Result<u32, Trap> {
    let (_, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    Ok(ty.as_bits())
}

pub(super) fn reflect_value_kind_row(vm: &mut Vm, v: OpaqueRef) -> Result<i32, Trap> {
    let (_, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    Ok(kind_code(vm, ty))
}

/// `field(i)` — the i-th field's sub-view (declaration order; the
/// payload is the field's own slot, never a copy). A non-record, an
/// out-of-range index, or a non-`pub` field answers nil (the pub-face
/// law); a const field is a slot like any other and reads here.
pub(super) fn reflect_value_field_row(
    vm: &mut Vm,
    v: OpaqueRef,
    i: i32,
) -> Result<Option<OpaqueRef>, Trap> {
    let (slot, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    let fields = match vm.program().types.kind(ty) {
        rut_ir::types::TyKind::Struct { fields } => fields.clone(),
        // an async frame is engine machinery — never reflect surface
        rut_ir::types::TyKind::AsyncFrame { .. } => return Ok(None),
        _ => return Ok(None),
    };
    if i < 0 || i as usize >= fields.len() {
        return Ok(None);
    }
    let f = &fields[i as usize];
    if f.vis != FieldVis::Pub {
        return Ok(None);
    }
    // the row validated the record shape and the index above — the
    // door is total over them
    let payload = vm.record_field(slot, i as usize);
    Ok(Some(seal_view(vm, payload, f.ty)?))
}

/// `set_field(i, v)` — parent-addressed write. The matching law is
/// exact (the incoming box's type must equal the field's declared
/// type), a non-`pub` field refuses, and a CONST field refuses (the
/// write gate's reflect side — the field_laws absolute gate).
pub(super) fn reflect_value_set_field_row(
    vm: &mut Vm,
    v: OpaqueRef,
    i: i32,
    x: OpaqueRef,
) -> Result<bool, Trap> {
    let (slot, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    let fields = match vm.program().types.kind(ty) {
        rut_ir::types::TyKind::Struct { fields } => fields.clone(),
        // an async frame is engine machinery — never reflect surface
        rut_ir::types::TyKind::AsyncFrame { .. } => return Ok(false),
        _ => return Ok(false),
    };
    if i < 0 || i as usize >= fields.len() {
        return Ok(false);
    }
    let f = &fields[i as usize];
    if f.vis != FieldVis::Pub || f.is_const {
        return Ok(false);
    }
    let (payload, payload_ty) = effective_of(vm, Slot { r: x.ptr() })?;
    if payload_ty != f.ty {
        return Ok(false);
    }
    vm.set_record_field(slot, i as usize, payload);
    Ok(true)
}

pub(super) fn reflect_value_is_nil_row(vm: &mut Vm, v: OpaqueRef) -> Result<bool, Trap> {
    let (slot, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    Ok(match vm.program().types.kind(ty) {
        rut_ir::types::TyKind::Nil => true,
        rut_ir::types::TyKind::Opt { .. } => unsafe { slot.r }.is_null(),
        _ => false,
    })
}

/// `unwrap` — an Optional's payload (sealed under the elem type) or an
/// Opaque's inner box. A nil optional and every other shape answer nil.
pub(super) fn reflect_value_unwrap_row(
    vm: &mut Vm,
    v: OpaqueRef,
) -> Result<Option<OpaqueRef>, Trap> {
    let (slot, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    match vm.program().types.kind(ty).clone() {
        rut_ir::types::TyKind::Opt { elem } => {
            if unsafe { slot.r }.is_null() {
                return Ok(None);
            }
            // the row validated the opt box above — the door is total
            let payload = vm.record_field(slot, 0);
            Ok(Some(seal_view(vm, payload, elem)?))
        }
        rut_ir::types::TyKind::Opaque => {
            let (inner, _inner_ty) = vm.opaque_rut_value(slot).ok_or_else(|| {
                Trap::new(
                    TrapKind::Invalid,
                    "reflect: the opaque box holds no rut value",
                )
            })?;
            Ok(Some(seal_view(vm, inner, TY_OPAQUE)?))
        }
        _ => Ok(None),
    }
}

pub(super) fn reflect_value_enum_member_row(
    vm: &mut Vm,
    v: OpaqueRef,
) -> Result<Option<String>, Trap> {
    let (slot, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    let (members, member) = match vm.program().types.kind(ty) {
        rut_ir::types::TyKind::Enum { members } => (members, cell_of(slot).as_enum_member()),
        _ => return Ok(None),
    };
    let Some(member) = member else {
        return Ok(None);
    };
    let Some((name, _)) = members.get(member as usize) else {
        return Ok(None);
    };
    Ok(Some(name.text.to_string()))
}

/// `len` — an Array/Map's live count; every other shape answers nil.
pub(super) fn reflect_value_len_row(vm: &mut Vm, v: OpaqueRef) -> Result<Option<OpaqueRef>, Trap> {
    let (slot, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    let n = match vm.program().types.kind(ty) {
        rut_ir::types::TyKind::Array { .. } => match &cell_of(slot).data {
            CellData::Array { items, .. } => items.borrow().len() as i64,
            _ => return Ok(None),
        },
        rut_ir::types::TyKind::Map { .. } => {
            let (_, _, table) = map_parts_of(slot)?;
            table.borrow().len() as i64
        }
        _ => return Ok(None),
    };
    let boxed = vm.seal_opaque(Slot::int(n), rut_ir::types::TY_I32)?;
    Ok(Some(boxed))
}

/// `at(i)` — an array element's sub-view; a non-array or an
/// out-of-range index answers nil. The bounds read comes FIRST (both
/// backings — the plain path's `seq_get` errs, the `[?prim]` mint
/// would trap), so the door's miss is nil on every backing. An opt-prim
/// element decodes through the same mint the element ops use.
pub(super) fn reflect_value_at_row(
    vm: &mut Vm,
    v: OpaqueRef,
    i: i32,
) -> Result<Option<OpaqueRef>, Trap> {
    let (slot, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    let elem = match vm.program().types.kind(ty) {
        rut_ir::types::TyKind::Array { elem } => *elem,
        _ => return Ok(None),
    };
    let cell = cell_of(slot);
    let len = match &cell.data {
        CellData::Array { items, .. } => items.borrow().len() as i64,
        _ => return Ok(None),
    };
    if i < 0 || i as i64 >= len {
        return Ok(None);
    }
    if vm.program().types.elem_of(elem).is_opt() {
        // a `[?prim]` backing: the mint answers the box or the flat nil
        let minted = crate::engine::util::opt_elem_get(vm.heap(), cell, i as i64, elem)?;
        if unsafe { minted.r }.is_null() {
            return Ok(None);
        }
        return Ok(Some(vm.seal_opaque(minted, elem)?));
    }
    let item = crate::engine::util::seq_get(cell, i as i64)?;
    Ok(Some(seal_view(vm, item, elem)?))
}

/// `entries` — the map's birth-order snapshot as `[(Value, Value)]`,
/// boxed for the caller's downcast. The key half is a fresh cell under
/// the map's `K` (no stored key cell exists to hand out); the value
/// half is the stored `?V` box's own view (a set's half is the nil
/// view). A non-map view answers nil (the read doors' miss is data,
/// never a trap — the kind is read BEFORE the cell, so a primitive
/// payload never reaches the map read).
pub(super) fn reflect_value_entries_row(
    vm: &mut Vm,
    v: OpaqueRef,
) -> Result<Option<OpaqueRef>, Trap> {
    let (slot, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    if !matches!(
        vm.program().types.kind(ty),
        rut_ir::types::TyKind::Map { .. }
    ) {
        return Ok(None);
    }
    let (key_ty, val_ty, table) = map_parts_of(slot)?;
    let pair_ty = value_pair_ty(vm)?;
    let snapshot = table.borrow().iter_snapshot();
    let mut records: Vec<Slot> = Vec::with_capacity(snapshot.len());
    let build = |vm: &mut Vm, records: &mut Vec<Slot>| -> Result<(), Trap> {
        for (key, val) in snapshot {
            // the key half: a fresh cell under the map's `K` (no stored
            // key cell exists to hand out), sealed as the key's view
            let key_slot = match &key {
                KeyVal::Bits(word) if *key_ty == rut_ir::types::TY_BOOL => Slot::bool(*word != 0),
                KeyVal::Bits(word) => Slot::int(*word as i64),
                KeyVal::Str(s) => vm.heap().alloc_str(s.clone())?,
                KeyVal::Bytes(b) => vm.heap().alloc_bytes(b.clone())?,
            };
            let kbox = seal_view(vm, key_slot, *key_ty)?;
            // the value half: the stored `?V` box's own payload under
            // `V` — a set's half is the nil view
            let (vslot, vty) = match (val_ty, val) {
                (Some(vty), Some(box_slot)) => (opt_payload_of(box_slot), *vty),
                _ => (Slot::int(0), TY_NIL),
            };
            let vbox = seal_view(vm, vslot, vty)?;
            let ka = match value_record(vm, &kbox) {
                Ok(s) => s,
                Err(e) => {
                    return Err(e);
                }
            };
            let vb = match value_record(vm, &vbox) {
                Ok(s) => s,
                Err(e) => {
                    vm.heap().release(ka);
                    return Err(e);
                }
            };
            match vm.heap().alloc_record(pair_ty, vec![ka, vb]) {
                Ok(p) => records.push(p),
                Err(e) => {
                    vm.heap().release(ka);
                    vm.heap().release(vb);
                    return Err(e);
                }
            }
        }
        Ok(())
    };
    if let Err(e) = build(vm, &mut records) {
        for r in records {
            vm.heap().release(r);
        }
        return Err(e);
    }
    let arr_ty = match find_array_of(vm, pair_ty) {
        Ok(t) => t,
        Err(e) => {
            for r in records {
                vm.heap().release(r);
            }
            return Err(e);
        }
    };
    // the cell is minted over the ELEMENT type (the pair record), never
    // the array type — the release walk reads the cell's elem field.
    // `alloc_array` consumes `records` on every outcome (success or trap),
    // so there is no error-side release loop here.
    let arr = vm
        .heap()
        .alloc_array(pair_ty, records.clone(), &vm.program().types)?;
    Ok(Some(vm.seal_opaque(arr, arr_ty)?))
}

/// The `[(Value, Value)]` array row over `elem` — found by its SHAPE
/// (one array row per element type in the linked table).
fn find_array_of(vm: &Vm, elem: TypeId) -> Result<TypeId, Trap> {
    crate::image::find_row(&vm.program().types, |t| {
        matches!(&t.kind, rut_ir::types::TyKind::Array { elem: e } if *e == elem)
    })
    .ok_or_else(|| {
        Trap::new(
            TrapKind::Invalid,
            "reflect: the program carries no `[(Value, Value)]` array row — core::reflect must be compiled in",
        )
    })
}

/// A stored `?V` box's field 0 — the payload the value view seals.
fn opt_payload_of(box_slot: Slot) -> Slot {
    match &cell_of(box_slot).data {
        CellData::Record { fields } => fields.borrow().get(0).unwrap_or(Slot::null()),
        _ => Slot::null(),
    }
}

/// `get<T>` — the one typed recovery door. A concrete `want` recovers
/// by EFFECTIVE type (identity, through an interface seal, no family
/// widening — an i32 box answers `get<i64>()` nil); an interface
/// `want` widens by DECLARATION (`(effective, iface) ∈ type_impls` —
/// the declared-conformance table's runtime reader beside CallI). A
/// hit re-seals the SAME payload under `want` (the widening is a pure
/// move); a miss is nil.
pub(super) fn reflect_value_get_row(
    vm: &mut Vm,
    v: OpaqueRef,
    want: u32,
) -> Result<Option<OpaqueRef>, Trap> {
    let want = TypeId::from_bits(want);
    let (slot, eff) = effective_of(vm, Slot { r: v.ptr() })?;
    let hit = match vm.program().types.kind(want).clone() {
        rut_ir::types::TyKind::IfaceObj { iface_id, .. } => {
            // THE IDENTITY LAW'S LAST MILE: the registry's pairs and the
            // values' tags may spell two units' rows for ONE
            // instantiation — different dense ids, identical spellings
            // (the owner's staged copy vs the requester's own
            // declaration). The exact pair answers first; the miss falls
            // back to the LAYOUT LAW (the same law verify's record check
            // and the dispatch's argument gate apply): the pair whose
            // row spells the same name answers — the carried copy's
            // layout IS the declaration's layout.
            let exact = vm
                .program()
                .type_impls
                .binary_search(&(eff, iface_id))
                .is_ok();
            let hit = if exact {
                true
            } else {
                vm.program().type_impls.iter().any(|&(r, i)| {
                    i == iface_id && crate::image::spelling_same(&vm.program().types, eff, r)
                })
            };
            hit
        }
        // a CONCRETE want (the decoded payload's `v!.get<T>()`): the
        // payload may spell the home's carried copy while `T` spells the
        // requester's own declaration row — the same two-spelling shape.
        // The layout law decides.
        _ => eff == want || crate::image::spelling_same(&vm.program().types, eff, want),
    };
    if !hit {
        return Ok(None);
    }
    Ok(Some(seal_view(vm, slot, want)?))
}
