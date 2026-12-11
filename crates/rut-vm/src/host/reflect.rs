//! The `core::reflect` rows — the linked program's own tables, read
//! through engine host rows. No second table, no registration: every
//! row reads `prog.types`/`prog.interner`/`prog.type_name`/
//! `prog.type_impls`/`prog.ifaces`/`prog.vtables` and the heap. The
//! rows are read-only over rut values (construction mints whole values,
//! the no-zero-value law) and never widen a match: the law is exact —
//! the type id, plus the opt box (`Value::of_opt` is the one mint).

use crate::heap::{cell_of, CellData, KeyKind, KeyRef, KeyVal, OpaqueRef, Slot, Trap, TrapKind};
use crate::host::pkg::HostPkg;
use crate::interp::Vm;
use rut_core::types::{arr_elem_repr, FieldVis, TypeId, TY_NIL, TY_OPAQUE};

/// The kind ordinal a `TyKind` maps to — the order `Kind` spells in
/// `reflect.rut` (`kind_of_code`). `Interface` is type-side only; the
/// value side resolves a seal to the payload cell's exact type first.
fn kind_code(vm: &Vm, t: TypeId) -> i32 {
    use rut_core::types::TyKind;
    let k = vm.prog.types.kind(t);
    match k {
        TyKind::Nil => 0,
        TyKind::Prim(p) => match p {
            rut_core::types::PrimTy::Bool => 1,
            rut_core::types::PrimTy::I8 => 2,
            rut_core::types::PrimTy::I16 => 3,
            rut_core::types::PrimTy::I32 => 4,
            rut_core::types::PrimTy::I64 => 5,
            rut_core::types::PrimTy::U8 => 6,
            rut_core::types::PrimTy::U16 => 7,
            rut_core::types::PrimTy::U32 => 8,
            rut_core::types::PrimTy::U64 => 9,
            rut_core::types::PrimTy::F32 => 10,
            rut_core::types::PrimTy::F64 => 11,
        },
        TyKind::Str => 12,
        TyKind::Bytes => 13,
        TyKind::Opt { .. } => 14,
        TyKind::Array { .. } => 15,
        TyKind::Map { .. } => 16,
        TyKind::Enum { .. } => 17,
        TyKind::Data { .. } => 18,
        TyKind::IfaceObj { .. } => 19,
        TyKind::Fn { .. } => 20,
        TyKind::Opaque | TyKind::Err => 21,
    }
}

/// The box's EFFECTIVE rut value: the payload slot plus the type the
/// read answers — the sealed spelling, resolved through an interface
/// seal to the payload cell's exact type (the same read the interface
/// receiver answers through). `Value` only ever wraps rut values (no
/// adoption: the Host half of the store never enters), so a box with
/// no rut value is the engine's bug, trapped by name.
fn effective_of(vm: &Vm, box_slot: Slot) -> Result<(Slot, TypeId), Trap> {
    let (slot, val_ty) = vm.opaque_rut_value(box_slot).ok_or_else(|| {
        Trap::new(
            TrapKind::Invalid,
            "reflect: the box holds no rut value — `Value` seals rut values only",
        )
    })?;
    let ty = if matches!(
        vm.prog.types.kind(val_ty),
        rut_core::types::TyKind::IfaceObj { .. }
    ) {
        cell_of(slot).ty
    } else {
        val_ty
    };
    Ok((slot, ty))
}

/// Seal a payload slot as a fresh box under `ty`. The entry OWNS the
/// payload's reference: a reference repr is retained here, a raw
/// payload crosses by value.
fn seal_view(vm: &Vm, payload: Slot, ty: TypeId) -> Result<OpaqueRef, Trap> {
    if vm.prog.types.repr_of(ty).is_ref() {
        vm.retain(payload);
    }
    vm.seal_opaque(payload, ty)
}

/// The pair tuple `(Value, Value)`'s row — the element type the
/// `entries`/`of_map` doors spell in `reflect.rut` (`[(Value, Value)]`).
/// The linked program carries the row; a name-miss means core's reflect
/// module was never compiled into this program.
fn value_pair_ty(vm: &Vm) -> Result<TypeId, Trap> {
    vm.prog
        .types
        .types
        .iter()
        .enumerate()
        .find(|(_, t)| matches!(t.kind, rut_core::types::TyKind::Data { .. })
            && vm.prog.interner.name(t.name) == "(Value, Value)")
        .map(|(i, _)| i as TypeId)
        .ok_or_else(|| {
            let names: Vec<&str> = vm
                .prog
                .types
                .types
                .iter()
                .map(|t| vm.prog.interner.name(t.name))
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
    let value_ty = vm.find_class("Value")?;
    let s = host_ref(h);
    vm.retain(s);
    vm.heap.alloc_record(value_ty, vec![s])
}

/// The store slot a host-returned `OpaqueRef` handle carries (the
/// handle's reference count is the slot's — a host row that built a
/// value in Rust and hands it back through `Ret` transfers it).
fn host_ref(h: &OpaqueRef) -> Slot {
    Slot { r: h.ptr() }
}

// ---- value-side readers ----

fn reflect_value_ty_row(vm: &mut Vm, v: OpaqueRef) -> Result<u32, Trap> {
    let (_, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    Ok(ty)
}

fn reflect_value_kind_row(vm: &mut Vm, v: OpaqueRef) -> Result<i32, Trap> {
    let (_, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    Ok(kind_code(vm, ty))
}

/// `field(i)` — the i-th field's sub-view (declaration order; the
/// payload is the field's own slot, never a copy). A non-record, an
/// out-of-range index, or a non-`pub` field answers nil (the pub-face
/// law); a const field is a slot like any other and reads here.
fn reflect_value_field_row(vm: &mut Vm, v: OpaqueRef, i: i32) -> Result<Option<OpaqueRef>, Trap> {
    let (slot, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    let fields = match vm.prog.types.kind(ty) {
        rut_core::types::TyKind::Data { fields } => fields.clone(),
        _ => return Ok(None),
    };
    if i < 0 || i as usize >= fields.len() {
        return Ok(None);
    }
    let f = &fields[i as usize];
    if f.vis != FieldVis::Pub {
        return Ok(None);
    }
    let payload = vm
        .record_field(slot, i as usize)
        .ok_or_else(|| Trap::new(TrapKind::Invalid, "reflect: the record is short a slot"))?;
    Ok(Some(seal_view(vm, payload, f.ty)?))
}

/// `set_field(i, v)` — parent-addressed write. The matching law is
/// exact (the incoming box's type must equal the field's declared
/// type), a non-`pub` field refuses, and a CONST field refuses (the
/// write gate's reflect side — the field_laws absolute gate).
fn reflect_value_set_field_row(
    vm: &mut Vm,
    v: OpaqueRef,
    i: i32,
    x: OpaqueRef,
) -> Result<bool, Trap> {
    let (slot, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    let fields = match vm.prog.types.kind(ty) {
        rut_core::types::TyKind::Data { fields } => fields.clone(),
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

fn reflect_value_is_nil_row(vm: &mut Vm, v: OpaqueRef) -> Result<bool, Trap> {
    let (slot, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    Ok(match vm.prog.types.kind(ty) {
        rut_core::types::TyKind::Nil => true,
        rut_core::types::TyKind::Opt { .. } => unsafe { slot.r }.is_null(),
        _ => false,
    })
}

/// `unwrap` — an Optional's payload (sealed under the elem type) or an
/// Opaque's inner box. A nil optional and every other shape answer nil.
fn reflect_value_unwrap_row(vm: &mut Vm, v: OpaqueRef) -> Result<Option<OpaqueRef>, Trap> {
    let (slot, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    match vm.prog.types.kind(ty).clone() {
        rut_core::types::TyKind::Opt { elem } => {
            if unsafe { slot.r }.is_null() {
                return Ok(None);
            }
            let payload = vm.record_field(slot, 0).ok_or_else(|| {
                Trap::new(TrapKind::Invalid, "reflect: the opt box has no payload")
            })?;
            Ok(Some(seal_view(vm, payload, elem)?))
        }
        rut_core::types::TyKind::Opaque => {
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

fn reflect_value_enum_member_row(vm: &mut Vm, v: OpaqueRef) -> Result<Option<String>, Trap> {
    let (slot, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    let (members, member) = match vm.prog.types.kind(ty) {
        rut_core::types::TyKind::Enum { members } => (members, cell_of(slot).as_enum_member()),
        _ => return Ok(None),
    };
    let Some(member) = member else {
        return Ok(None);
    };
    let Some((name, _)) = members.get(member as usize) else {
        return Ok(None);
    };
    Ok(Some(vm.prog.interner.name(*name).to_string()))
}

/// `len` — an Array/Map's live count; every other shape answers nil.
fn reflect_value_len_row(vm: &mut Vm, v: OpaqueRef) -> Result<Option<OpaqueRef>, Trap> {
    let (slot, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    let n = match vm.prog.types.kind(ty) {
        rut_core::types::TyKind::Array { .. } => match &cell_of(slot).data {
            CellData::Array { items, .. } => items.borrow().len() as i64,
            CellData::ArrView { len, .. } => *len as i64,
            _ => return Ok(None),
        },
        rut_core::types::TyKind::Map { .. } => {
            let (_, _, table) = map_parts_of(vm, slot)?;
            table.borrow().len() as i64
        }
        _ => return Ok(None),
    };
    let boxed = vm.seal_opaque(Slot::int(n), rut_core::types::TY_I32)?;
    Ok(Some(boxed))
}

/// `at(i)` — an array element's sub-view; a non-array or an
/// out-of-range index answers nil. The bounds read comes FIRST (both
/// backings — the plain path's `seq_get` errs, the `[?prim]` mint
/// would trap), so the door's miss is nil on every backing. An opt-prim
/// element decodes through the same mint the element ops use.
fn reflect_value_at_row(vm: &mut Vm, v: OpaqueRef, i: i32) -> Result<Option<OpaqueRef>, Trap> {
    let (slot, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    let elem = match vm.prog.types.kind(ty) {
        rut_core::types::TyKind::Array { elem } => *elem,
        _ => return Ok(None),
    };
    let cell = cell_of(slot);
    let len = match &cell.data {
        CellData::Array { items, .. } => items.borrow().len as i64,
        CellData::ArrView { len, .. } => *len as i64,
        _ => return Ok(None),
    };
    if i < 0 || i as i64 >= len {
        return Ok(None);
    }
    if arr_elem_repr(&vm.prog.types, elem).opt_prim().is_some() {
        // a `[?prim]` backing: the mint answers the box or the flat nil
        let minted = crate::interp::util::opt_elem_get(&vm.heap, cell, i as i64, elem)?;
        if unsafe { minted.r }.is_null() {
            return Ok(None);
        }
        return Ok(Some(vm.seal_opaque(minted, elem)?));
    }
    let item = match crate::interp::util::seq_get(cell, i as i64) {
        Ok(s) => s,
        Err(_) => return Ok(None),
    };
    Ok(Some(seal_view(vm, item, elem)?))
}

/// `entries` — the map's birth-order snapshot as `[(Value, Value)]`,
/// boxed for the caller's downcast. The key half is a fresh cell under
/// the map's `K` (no stored key cell exists to hand out); the value
/// half is the stored `?V` box's own view (a set's half is the nil
/// view). A non-map view answers nil (the read doors' miss is data,
/// never a trap — the kind is read BEFORE the cell, so a primitive
/// payload never reaches the map read).
fn reflect_value_entries_row(vm: &mut Vm, v: OpaqueRef) -> Result<Option<OpaqueRef>, Trap> {
    let (slot, ty) = effective_of(vm, Slot { r: v.ptr() })?;
    if !matches!(vm.prog.types.kind(ty), rut_core::types::TyKind::Map { .. }) {
        return Ok(None);
    }
    let (key_ty, val_ty, table) = map_parts_of(vm, slot)?;
    let pair_ty = value_pair_ty(vm)?;
    let snapshot = table.borrow().iter_snapshot();
    let mut records: Vec<Slot> = Vec::with_capacity(snapshot.len());
    let build = |vm: &mut Vm, records: &mut Vec<Slot>| -> Result<(), Trap> {
        for (key, val) in snapshot {
            // the key half: a fresh cell under the map's `K` (no stored
            // key cell exists to hand out), sealed as the key's view
            let key_slot = match &key {
                KeyVal::Bits(word) if *key_ty == rut_core::types::TY_BOOL => Slot::bool(*word != 0),
                KeyVal::Bits(word) => Slot::int(*word as i64),
                KeyVal::Str(s) => vm.heap.alloc_str(s.clone())?,
                KeyVal::Bytes(b) => vm.heap.alloc_bytes(b.clone())?,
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
                    vm.heap.release(ka);
                    return Err(e);
                }
            };
            match vm.heap.alloc_record(pair_ty, vec![ka, vb]) {
                Ok(p) => records.push(p),
                Err(e) => {
                    vm.heap.release(ka);
                    vm.heap.release(vb);
                    return Err(e);
                }
            }
        }
        Ok(())
    };
    if let Err(e) = build(vm, &mut records) {
        for r in records {
            vm.heap.release(r);
        }
        return Err(e);
    }
    let arr_ty = find_array_of(vm, pair_ty)?;
    // the cell is minted over the ELEMENT type (the pair record), never
    // the array type — the release walk reads the cell's elem field
    let arr = match vm
        .heap
        .alloc_array(pair_ty, records.clone(), &vm.prog.types)
    {
        Ok(a) => a,
        Err(e) => {
            for r in records {
                vm.heap.release(r);
            }
            return Err(e);
        }
    };
    Ok(Some(vm.seal_opaque(arr, arr_ty)?))
}

/// The `[(Value, Value)]` array row over `elem` — found by its SHAPE
/// (one array row per element type in the linked table).
fn find_array_of(vm: &Vm, elem: TypeId) -> Result<TypeId, Trap> {
    vm.prog
        .types
        .types
        .iter()
        .enumerate()
        .find(|(_, t)| matches!(&t.kind, rut_core::types::TyKind::Array { elem: e } if *e == elem))
        .map(|(i, _)| i as TypeId)
        .ok_or_else(|| {
            Trap::new(
                TrapKind::Invalid,
                "reflect: the program carries no `[(Value, Value)]` array row — core::reflect must be compiled in",
            )
        })
}

/// The map cell's static halves and its table — the shared receiver
/// read, spelled locally (the map natives' helper is theirs).
type MapParts = (
    &'static TypeId,
    &'static Option<TypeId>,
    &'static std::cell::RefCell<Box<crate::heap::MapTable>>,
);

fn map_parts_of(_vm: &Vm, slot: Slot) -> Result<MapParts, Trap> {
    if unsafe { slot.r }.is_null() {
        return Err(Trap::new(
            TrapKind::NilDeref,
            "reflect: the map view is nil",
        ));
    }
    match &cell_of(slot).data {
        CellData::Map {
            key_ty,
            val_ty,
            table,
        } => Ok((key_ty, val_ty, table)),
        _ => Err(Trap::new(
            TrapKind::Invalid,
            "reflect: the view is not a map",
        )),
    }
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
fn reflect_value_get_row(vm: &mut Vm, v: OpaqueRef, want: u32) -> Result<Option<OpaqueRef>, Trap> {
    let (slot, eff) = effective_of(vm, Slot { r: v.ptr() })?;
    let hit = match vm.prog.types.kind(want).clone() {
        rut_core::types::TyKind::IfaceObj { iface_id } => {
            // THE IDENTITY LAW'S LAST MILE: the registry's pairs and the
            // values' tags may spell two units' rows for ONE
            // instantiation — different dense ids, identical spellings
            // (the owner's staged copy vs the requester's own
            // declaration). The exact pair answers first; the miss falls
            // back to the LAYOUT LAW (the same law verify's record check
            // and the dispatch's argument gate apply): the pair whose
            // row spells the same name answers — the carried copy's
            // layout IS the declaration's layout.
            let exact = vm.prog.type_impls.binary_search(&(eff, iface_id)).is_ok();
            let hit = if exact {
                true
            } else {
                vm.prog.type_impls.iter().any(|&(r, i)| {
                    i == iface_id
                        && crate::verify::spelling_same(&vm.prog.types, &vm.prog.interner, eff, r)
                })
            };
            hit
        }
        // a CONCRETE want (the decoded payload's `v!.get<T>()`): the
        // payload may spell the home's carried copy while `T` spells the
        // requester's own declaration row — the same two-spelling shape.
        // The layout law decides.
        _ => {
            eff == want
                || crate::verify::spelling_same(&vm.prog.types, &vm.prog.interner, eff, want)
        }
    };
    if !hit {
        return Ok(None);
    }
    Ok(Some(seal_view(vm, slot, want)?))
}

// ---- construction (minted by type id — total, or nil) ----

/// The `[Value]` argument's element views: one (payload, type) per
/// element, each element a `Value` record whose field 0 is the box.
fn value_views(vm: &Vm, box_slot: Slot, what: &str) -> Result<Vec<(Slot, TypeId)>, Trap> {
    let (slot, ty) = effective_of(vm, box_slot)?;
    match vm.prog.types.kind(ty) {
        rut_core::types::TyKind::Array { .. } => {}
        _ => {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!("reflect: {what} takes a boxed `[Value]` array"),
            ))
        }
    }
    let cell = cell_of(slot);
    let n = match &cell.data {
        CellData::Array { items, .. } => items.borrow().len(),
        _ => {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!("reflect: {what} takes a boxed `[Value]` array"),
            ))
        }
    };
    let mut out = Vec::with_capacity(n);
    for i in 0..n as i64 {
        let item = crate::interp::util::seq_get(cell, i)?;
        let h = vm.record_field(item, 0).ok_or_else(|| {
            Trap::new(TrapKind::Invalid, "reflect: the Value view is short a slot")
        })?;
        out.push(effective_of(vm, h)?);
    }
    Ok(out)
}

/// `of_struct(t, fields)` — the total record construction: every field,
/// declaration order, all `pub`, each argument matching the declared
/// field type EXACTLY (const fields included — they are slots).
/// Anything else answers nil.
fn reflect_build_row(vm: &mut Vm, t: u32, fields: OpaqueRef) -> Result<Option<OpaqueRef>, Trap> {
    let decl = match vm.prog.types.kind(t).clone() {
        rut_core::types::TyKind::Data { fields } => fields,
        _ => return Ok(None),
    };
    let args = value_views(vm, Slot { r: fields.ptr() }, "of_struct")?;
    if args.len() != decl.len() {
        return Ok(None);
    }
    let mut slots = Vec::with_capacity(decl.len());
    for (i, f) in decl.iter().enumerate() {
        if f.vis != FieldVis::Pub {
            return Ok(None);
        }
        let (payload, payload_ty) = args[i];
        if payload_ty != f.ty {
            return Ok(None);
        }
        if vm.prog.types.repr_of(f.ty).is_ref() {
            vm.retain(payload);
        }
        slots.push(payload);
    }
    let record = vm.heap.alloc_record(t, slots)?;
    Ok(Some(vm.seal_opaque(record, t)?))
}

/// `of_array(t, elems)` — `t` is `[E]`; every element matches `E`
/// exactly.
fn reflect_array_row(vm: &mut Vm, t: u32, elems: OpaqueRef) -> Result<Option<OpaqueRef>, Trap> {
    let elem = match vm.prog.types.kind(t) {
        rut_core::types::TyKind::Array { elem } => *elem,
        _ => return Ok(None),
    };
    let args = value_views(vm, Slot { r: elems.ptr() }, "of_array")?;
    let mut slots = Vec::with_capacity(args.len());
    for (payload, payload_ty) in args {
        if payload_ty != elem {
            return Ok(None);
        }
        if vm.prog.types.repr_of(elem).is_ref() {
            vm.retain(payload);
        }
        slots.push(payload);
    }
    // the cell is minted over the ELEMENT type (the release walk reads
    // it to decide which slots are handles) — the array type id here
    // would brand every raw payload a cell handle
    let arr = vm.heap.alloc_array(elem, slots, &vm.prog.types)?;
    Ok(Some(vm.seal_opaque(arr, t)?))
}

/// `of_map(t, pairs)` — `t` is `map<K, V>`; keys match `K`, values
/// match `V` (a set's value half is the nil view), `put` semantics —
/// a duplicate key's later pair wins.
fn reflect_map_row(vm: &mut Vm, t: u32, pairs: OpaqueRef) -> Result<Option<OpaqueRef>, Trap> {
    let (key_ty, val_ty) = match vm.prog.types.kind(t) {
        rut_core::types::TyKind::Map { key, val } => {
            (*key, if *val == TY_NIL { None } else { Some(*val) })
        }
        _ => return Ok(None),
    };
    // the pairs arrive as a boxed `[(Value, Value)]` array — the shape
    // is what the door spells, the halves are what the checks gate
    let (slot, ty) = effective_of(vm, Slot { r: pairs.ptr() })?;
    if !matches!(
        vm.prog.types.kind(ty),
        rut_core::types::TyKind::Array { .. }
    ) {
        return Ok(None);
    }
    let cell = cell_of(slot);
    let n = match &cell.data {
        CellData::Array { items, .. } => items.borrow().len(),
        _ => return Ok(None),
    };
    let map = vm.heap.alloc_map(t, key_ty, val_ty, n as i32)?;
    let table = match &cell_of(map).data {
        CellData::Map { table, .. } => table,
        _ => unreachable!("alloc_map builds a map cell"),
    };
    let build = |vm: &mut Vm| -> Result<bool, Trap> {
        for i in 0..n as i64 {
            let pair = crate::interp::util::seq_get(cell, i)?;
            // each half is a `Value` record; the box rides its field 0
            let half = |vm: &Vm, pair: Slot, f: usize| -> Result<Slot, Trap> {
                let value = vm.record_field(pair, f).ok_or_else(|| {
                    Trap::new(TrapKind::Invalid, "reflect: the pair is short a slot")
                })?;
                vm.record_field(value, 0).ok_or_else(|| {
                    Trap::new(TrapKind::Invalid, "reflect: the Value view is short a slot")
                })
            };
            let ka = half(vm, pair, 0)?;
            let vb = half(vm, pair, 1)?;
            let (key_payload, key_from) = effective_of(vm, ka)?;
            if key_from != key_ty {
                // the matching law's refusal: a mismatched half is the
                // nil miss (the law `of_struct`/`of_array`/`set_field`
                // share), never a trap
                return Ok(false);
            }
            let key = key_ref_of(key_ty, key_payload)?;
            // the value half is a view of `V` (a set's half is the nil
            // view): the table stores the compiler's `?V` box, minted
            // here — the one box shape put's law expects
            let stored = match val_ty {
                Some(vty) => {
                    let (payload, payload_ty) = effective_of(vm, vb)?;
                    if payload_ty != vty {
                        // the matching law's refusal — nil, not a trap
                        return Ok(false);
                    }
                    if vm.prog.types.repr_of(vty).is_ref() {
                        vm.retain(payload);
                    }
                    Some(vm.heap.alloc_opt_value(vty, payload)?)
                }
                None => {
                    let (_payload, payload_ty) = effective_of(vm, vb)?;
                    if payload_ty != TY_NIL {
                        // a set takes nil value views — the same refusal
                        return Ok(false);
                    }
                    None
                }
            };
            match table.borrow_mut().put(&vm.heap, key, stored) {
                Ok(_) => {
                    // the mint's creator ref is spent — the table
                    // retained its own
                    if let Some(b) = stored {
                        vm.heap.release(b);
                    }
                }
                Err(e) => {
                    if let Some(b) = stored {
                        vm.heap.release(b);
                    }
                    return Err(e);
                }
            }
        }
        Ok(true)
    };
    if !build(vm)? {
        // a half refused the matching law: the partial map dies, the
        // door answers nil
        vm.heap.release(map);
        return Ok(None);
    }
    Ok(Some(vm.seal_opaque(map, t)?))
}

/// The typed key probe for a slot already known to carry `K`.
fn key_ref_of(key_ty: TypeId, slot: Slot) -> Result<KeyRef<'static>, Trap> {
    match KeyKind::of_ty(key_ty)? {
        KeyKind::Bits => Ok(KeyRef::Bits(unsafe { slot.i } as u64)),
        KeyKind::Str => Ok(KeyRef::Str(cell_of(slot).as_str())),
        KeyKind::Bytes => cell_of(slot)
            .bytes_ref()
            .map(KeyRef::Bytes)
            .ok_or_else(|| Trap::new(TrapKind::Invalid, "reflect: bytes key on a non-bytes value")),
        KeyKind::Unset => Err(Trap::new(
            TrapKind::Invalid,
            "reflect: key type has no flavor",
        )),
    }
}

/// `of_enum_member(t, i)` — the member ORDINAL mints the singleton
/// view; out of range or a non-enum type answers nil.
fn reflect_enum_member_row(vm: &mut Vm, t: u32, i: i32) -> Result<Option<OpaqueRef>, Trap> {
    let n = match vm.prog.types.kind(t) {
        rut_core::types::TyKind::Enum { members } => members.len() as i32,
        _ => return Ok(None),
    };
    if i < 0 || i >= n {
        return Ok(None);
    }
    let slot = vm.enum_member_slot(t, i as u32)?;
    vm.retain(slot);
    Ok(Some(vm.seal_opaque(slot, t)?))
}

/// `of_opt(t, v)` — the `?T` box: the one mint (the payload must match
/// the elem type exactly; `has = false` mints the empty opt — the
/// domain half of the door, always successful; the flat nil IS the
/// empty opt, so the view seals the null slot). A non-opt type
/// answers nil.
fn reflect_opt_row(
    vm: &mut Vm,
    t: u32,
    has: bool,
    inner: OpaqueRef,
) -> Result<Option<OpaqueRef>, Trap> {
    let elem = match vm.prog.types.kind(t).clone() {
        rut_core::types::TyKind::Opt { elem } => elem,
        _ => return Ok(None),
    };
    let slot = if has {
        let (payload, payload_ty) = effective_of(vm, Slot { r: inner.ptr() })?;
        if payload_ty != elem {
            return Ok(None);
        }
        // the opt box takes the payload's reference (its field 0 law)
        if vm.prog.types.repr_of(elem).is_ref() {
            vm.retain(payload);
        }
        vm.alloc_opt_value(t, payload)?
    } else {
        Slot::null()
    };
    Ok(Some(seal_view(vm, slot, t)?))
}

// ---- type-side queries ----

fn reflect_type_kind_row(vm: &mut Vm, t: u32) -> Result<i32, Trap> {
    Ok(kind_code(vm, t))
}

fn reflect_type_name_row(vm: &mut Vm, t: u32) -> Result<String, Trap> {
    Ok(vm.prog.type_name(t).to_string())
}

fn data_fields(vm: &mut Vm, t: u32) -> Option<Vec<rut_core::types::FieldInfo>> {
    match vm.prog.types.kind(t) {
        rut_core::types::TyKind::Data { fields } => Some(fields.clone()),
        _ => None,
    }
}

fn reflect_type_field_count_row(vm: &mut Vm, t: u32) -> Result<i32, Trap> {
    Ok(data_fields(vm, t).map(|f| f.len() as i32).unwrap_or(0))
}

fn reflect_type_field_name_row(vm: &mut Vm, t: u32, i: i32) -> Result<String, Trap> {
    // the out-of-range contract: a negative index (like an index past
    // the end) is the miss — "" — never a clamp to field 0
    if i < 0 {
        return Ok(String::new());
    }
    let Some(fields) = data_fields(vm, t) else {
        return Ok(String::new());
    };
    match fields.get(i as usize) {
        Some(f) => Ok(vm.prog.interner.name(f.name).to_string()),
        None => Ok(String::new()),
    }
}

fn reflect_type_field_type_row(vm: &mut Vm, t: u32, i: i32) -> Result<Option<OpaqueRef>, Trap> {
    // negative (like out of range) is the miss — nil, never field 0
    if i < 0 {
        return Ok(None);
    }
    let Some(fields) = data_fields(vm, t) else {
        return Ok(None);
    };
    match fields.get(i as usize) {
        Some(f) => {
            let boxed = vm.seal_opaque(Slot::int(f.ty as i64), rut_core::types::TY_U32)?;
            Ok(Some(boxed))
        }
        None => Ok(None),
    }
}

fn reflect_type_field_visible_row(vm: &mut Vm, t: u32, i: i32) -> Result<bool, Trap> {
    // negative (like out of range) is the miss — false, never field 0
    if i < 0 {
        return Ok(false);
    }
    let Some(fields) = data_fields(vm, t) else {
        return Ok(false);
    };
    Ok(fields
        .get(i as usize)
        .map(|f| f.vis == FieldVis::Pub)
        .unwrap_or(false))
}

fn enum_members(vm: &mut Vm, t: u32) -> Option<Vec<(rut_core::IdentId, i64)>> {
    match vm.prog.types.kind(t) {
        rut_core::types::TyKind::Enum { members } => Some(members.clone()),
        _ => None,
    }
}

fn reflect_type_member_count_row(vm: &mut Vm, t: u32) -> Result<i32, Trap> {
    Ok(enum_members(vm, t).map(|m| m.len() as i32).unwrap_or(0))
}

fn reflect_type_member_name_row(vm: &mut Vm, t: u32, i: i32) -> Result<String, Trap> {
    // negative (like out of range) is the miss — "", never member 0
    if i < 0 {
        return Ok(String::new());
    }
    let Some(members) = enum_members(vm, t) else {
        return Ok(String::new());
    };
    match members.get(i as usize) {
        Some((name, _)) => Ok(vm.prog.interner.name(*name).to_string()),
        None => Ok(String::new()),
    }
}

fn reflect_type_elem_row(vm: &mut Vm, t: u32) -> Result<Option<OpaqueRef>, Trap> {
    let elem = match vm.prog.types.kind(t) {
        rut_core::types::TyKind::Opt { elem } | rut_core::types::TyKind::Array { elem } => *elem,
        _ => return Ok(None),
    };
    let boxed = vm.seal_opaque(Slot::int(elem as i64), rut_core::types::TY_U32)?;
    Ok(Some(boxed))
}

fn reflect_type_key_type_row(vm: &mut Vm, t: u32) -> Result<Option<OpaqueRef>, Trap> {
    let key = match vm.prog.types.kind(t) {
        rut_core::types::TyKind::Map { key, .. } => *key,
        _ => return Ok(None),
    };
    let boxed = vm.seal_opaque(Slot::int(key as i64), rut_core::types::TY_U32)?;
    Ok(Some(boxed))
}

fn reflect_type_val_type_row(vm: &mut Vm, t: u32) -> Result<Option<OpaqueRef>, Trap> {
    let val = match vm.prog.types.kind(t) {
        rut_core::types::TyKind::Map { val, .. } => *val,
        _ => return Ok(None),
    };
    let boxed = vm.seal_opaque(Slot::int(val as i64), rut_core::types::TY_U32)?;
    Ok(Some(boxed))
}

// ---- dispatch ----

/// `dispatch(t, iface, m, args)` — the interface static method, run
/// INLINE: the engine computes the slot with the compiler's own
/// iface-slot math (`slot_of` — global slots across interfaces
/// continuous), reads `prog.vtables[t]`, and runs the fid on a nested
/// run loop (the call_raw machinery, cursor stashed). `nil` = the
/// undeclared answer (no slot, no row); a DECLARED pair's row is
/// always filled (fill ≡ declaration), so a filled row missing here is
/// the boot gate's business, never a runtime nil. The result seals
/// honestly under the method's declared return type.
fn reflect_dispatch_row(
    vm: &mut Vm,
    t: u32,
    iface: u32,
    m: i32,
    args: OpaqueRef,
) -> Result<Option<OpaqueRef>, Trap> {
    let iface_id = match vm.prog.types.kind(iface).clone() {
        rut_core::types::TyKind::IfaceObj { iface_id } => iface_id,
        _ => {
            return Ok(None);
        }
    };
    // a negative method ordinal is the miss — the undeclared nil, never
    // a dispatch of method 0
    if m < 0 {
        return Ok(None);
    }
    let Some(slot) = vm.prog.slot_of(iface_id, m as u32) else {
        return Ok(None);
    };
    let fid = match vm
        .prog
        .vtables
        .get(t as usize)
        .and_then(|row| row.get(slot as usize))
        .and_then(|f| *f)
    {
        Some(f) => f,
        // THE IDENTITY LAW'S LAST MILE (the decode's half): the target
        // row may spell an owner's carried copy while the fill landed on
        // the requester's own declaration row (the T2b lay skips
        // consumer-local members in the owner's unit). The exact row
        // answers first; the miss falls back to the row whose name
        // spells the same — the carried copy's layout IS the
        // declaration's layout, and the redirected fill's body is the
        // home's own member.
        None => {
            let wanted_name = vm.prog.types.types[t as usize].name;
            let mut found = None;
            for (i, row) in vm.prog.vtables.iter().enumerate() {
                if i == t as usize {
                    continue;
                }
                let spelled = vm
                    .prog
                    .types
                    .types
                    .get(i)
                    .is_some_and(|other| other.name == wanted_name);
                if !spelled {
                    continue;
                }
                if let Some(f) = row.get(slot as usize).and_then(|f| *f) {
                    found = Some(f);
                    break;
                }
            }
            match found {
                Some(f) => f,
                None => return Ok(None),
            }
        }
    };
    if vm.prog.funcs[fid as usize].host_id.is_some() {
        return Err(Trap::new(
            TrapKind::Invalid,
            "reflect: dispatch on an engine-backed member is not a rut body",
        ));
    }
    // the arguments: a boxed `[Value]` array, each element a Value
    // record over the argument's own box
    let views = value_views(vm, Slot { r: args.ptr() }, "dispatch")?;
    let params = vm.prog.funcs[fid as usize].params.clone();
    if views.len() != params.len() {
        return Err(Trap::new(
            TrapKind::Invalid,
            format!(
                "reflect: dispatch arity {} for {} params",
                views.len(),
                params.len()
            ),
        ));
    }
    // the matching law is exact: each argument's type IS the
    // parameter's declared type
    let mut regs = Vec::with_capacity(views.len());
    for (i, (payload, payload_ty)) in views.into_iter().enumerate() {
        // the crossing's type gate is the LAYOUT LAW (the same law
        // verify's record check applies): two units' rows for ONE
        // instantiation carry different dense ids and identical
        // spellings — the call is sound when the spellings agree, and
        // the raw-id equality alone would refuse the toolchain's own
        // carried copies
        if payload_ty != params[i]
            && !crate::verify::spelling_same(
                &vm.prog.types,
                &vm.prog.interner,
                payload_ty,
                params[i],
            )
        {
            return Err(Trap::new(
                TrapKind::Invalid,
                format!(
                    "reflect: dispatch argument {} is `{}`, `{}` expected",
                    i + 1,
                    vm.prog.type_name(payload_ty),
                    vm.prog.type_name(params[i])
                ),
            ));
        }
        if vm.prog.types.repr_of(params[i]).is_ref() {
            vm.retain(payload);
        }
        regs.push(payload);
    }
    let ret = vm.call_fid_ret_slot(fid, regs)?;
    let ret_ty = vm.prog.funcs[fid as usize].ret;
    // the root answer seals DIRECTLY under the method's declared
    // return type — the raw slot, never a decoded round-trip (the
    // honest box; the caller's `Value` view reads it through)
    Ok(Some(vm.seal_opaque(ret, ret_ty)?))
}

/// Build the engine's reflect rows — the `core_host` pkg appends them.
pub(super) fn rows(pkg: &mut HostPkg) {
    crate::pkg_fn!(pkg, "reflect_value_ty", (OpaqueRef,) -> u32, reflect_value_ty_row);
    crate::pkg_fn!(pkg, "reflect_value_kind", (OpaqueRef,) -> i32, reflect_value_kind_row);
    crate::pkg_fn!(
        pkg,
        "reflect_value_field",
        (OpaqueRef, i32) -> Option<OpaqueRef>,
        reflect_value_field_row
    );
    crate::pkg_fn!(
        pkg,
        "reflect_value_set_field",
        (OpaqueRef, i32, OpaqueRef) -> bool,
        reflect_value_set_field_row
    );
    crate::pkg_fn!(pkg, "reflect_value_is_nil", (OpaqueRef,) -> bool, reflect_value_is_nil_row);
    crate::pkg_fn!(
        pkg,
        "reflect_value_unwrap",
        (OpaqueRef,) -> Option<OpaqueRef>,
        reflect_value_unwrap_row
    );
    crate::pkg_fn!(
        pkg,
        "reflect_value_enum_member",
        (OpaqueRef,) -> Option<String>,
        reflect_value_enum_member_row
    );
    crate::pkg_fn!(
        pkg,
        "reflect_value_len",
        (OpaqueRef,) -> Option<OpaqueRef>,
        reflect_value_len_row
    );
    crate::pkg_fn!(
        pkg,
        "reflect_value_at",
        (OpaqueRef, i32) -> Option<OpaqueRef>,
        reflect_value_at_row
    );
    crate::pkg_fn!(
        pkg,
        "reflect_value_entries",
        (OpaqueRef,) -> Option<OpaqueRef>,
        reflect_value_entries_row
    );
    crate::pkg_fn!(
        pkg,
        "reflect_value_get",
        (OpaqueRef, u32) -> Option<OpaqueRef>,
        reflect_value_get_row
    );
    crate::pkg_fn!(
        pkg,
        "reflect_build",
        (u32, OpaqueRef) -> Option<OpaqueRef>,
        reflect_build_row
    );
    crate::pkg_fn!(
        pkg,
        "reflect_array",
        (u32, OpaqueRef) -> Option<OpaqueRef>,
        reflect_array_row
    );
    crate::pkg_fn!(pkg, "reflect_map", (u32, OpaqueRef) -> Option<OpaqueRef>, reflect_map_row);
    crate::pkg_fn!(
        pkg,
        "reflect_enum_member",
        (u32, i32) -> Option<OpaqueRef>,
        reflect_enum_member_row
    );
    crate::pkg_fn!(
        pkg,
        "reflect_opt",
        (u32, bool, OpaqueRef) -> Option<OpaqueRef>,
        reflect_opt_row
    );
    crate::pkg_fn!(pkg, "reflect_type_kind", (u32,) -> i32, reflect_type_kind_row);
    crate::pkg_fn!(pkg, "reflect_type_name", (u32,) -> String, reflect_type_name_row);
    crate::pkg_fn!(pkg, "reflect_type_field_count", (u32,) -> i32, reflect_type_field_count_row);
    crate::pkg_fn!(
        pkg,
        "reflect_type_field_name",
        (u32, i32) -> String,
        reflect_type_field_name_row
    );
    crate::pkg_fn!(
        pkg,
        "reflect_type_field_type",
        (u32, i32) -> Option<OpaqueRef>,
        reflect_type_field_type_row
    );
    crate::pkg_fn!(
        pkg,
        "reflect_type_field_visible",
        (u32, i32) -> bool,
        reflect_type_field_visible_row
    );
    crate::pkg_fn!(pkg, "reflect_type_member_count", (u32,) -> i32, reflect_type_member_count_row);
    crate::pkg_fn!(
        pkg,
        "reflect_type_member_name",
        (u32, i32) -> String,
        reflect_type_member_name_row
    );
    crate::pkg_fn!(pkg, "reflect_type_elem", (u32,) -> Option<OpaqueRef>, reflect_type_elem_row);
    crate::pkg_fn!(
        pkg,
        "reflect_type_key_type",
        (u32,) -> Option<OpaqueRef>,
        reflect_type_key_type_row
    );
    crate::pkg_fn!(
        pkg,
        "reflect_type_val_type",
        (u32,) -> Option<OpaqueRef>,
        reflect_type_val_type_row
    );
    crate::pkg_fn!(
        pkg,
        "reflect_dispatch",
        (u32, u32, i32, OpaqueRef) -> Option<OpaqueRef>,
        reflect_dispatch_row
    );
}
