//! Construction and dispatch reflect rows: build/array/map/enum/opt mints
//! and the interface static-method dispatch door.
use crate::engine::Vm;
use crate::heap::{cell_of, CellData, KeyKind, KeyRef, OpaqueRef, Slot, Trap, TrapKind};
use rut_ir::{
    types::{FieldVis, TypeId, TY_NIL},
    ScopeId,
};

use super::{effective_of, seal_view};

/// The `[Value]` argument's element views: one (payload, type) per
/// element, each element a `Value` record whose field 0 is the box.
fn value_views(vm: &Vm, box_slot: Slot, what: &str) -> Result<Vec<(Slot, TypeId)>, Trap> {
    let (slot, ty) = effective_of(vm, box_slot)?;
    match vm.prog.types.kind(ty) {
        rut_ir::types::TyKind::Array { .. } => {}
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
        let item = crate::engine::util::seq_get(cell, i)?;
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
pub(super) fn reflect_build_row(
    vm: &mut Vm,
    t: u32,
    fields: OpaqueRef,
) -> Result<Option<OpaqueRef>, Trap> {
    let t = TypeId::from_bits(t);
    let decl = match vm.prog.types.kind(t).clone() {
        rut_ir::types::TyKind::Struct { fields } => fields,
        // an async frame is engine machinery — never reflect surface
        rut_ir::types::TyKind::AsyncFrame { .. } => return Ok(None),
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
pub(super) fn reflect_array_row(
    vm: &mut Vm,
    t: u32,
    elems: OpaqueRef,
) -> Result<Option<OpaqueRef>, Trap> {
    let t = TypeId::from_bits(t);
    let elem = match vm.prog.types.kind(t) {
        rut_ir::types::TyKind::Array { elem } => *elem,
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
pub(super) fn reflect_map_row(
    vm: &mut Vm,
    t: u32,
    pairs: OpaqueRef,
) -> Result<Option<OpaqueRef>, Trap> {
    let t = TypeId::from_bits(t);
    let (key_ty, val_ty) = match vm.prog.types.kind(t) {
        rut_ir::types::TyKind::Map { key, val } => {
            (*key, if *val == TY_NIL { None } else { Some(*val) })
        }
        _ => return Ok(None),
    };
    // the pairs arrive as a boxed `[(Value, Value)]` array — the shape
    // is what the door spells, the halves are what the checks gate
    let (slot, ty) = effective_of(vm, Slot { r: pairs.ptr() })?;
    if !matches!(vm.prog.types.kind(ty), rut_ir::types::TyKind::Array { .. }) {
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
            let pair = crate::engine::util::seq_get(cell, i)?;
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
pub(super) fn reflect_enum_member_row(
    vm: &mut Vm,
    t: u32,
    i: i32,
) -> Result<Option<OpaqueRef>, Trap> {
    let t = TypeId::from_bits(t);
    let n = match vm.prog.types.kind(t) {
        rut_ir::types::TyKind::Enum { members } => members.len() as i32,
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
pub(super) fn reflect_opt_row(
    vm: &mut Vm,
    t: u32,
    has: bool,
    inner: OpaqueRef,
) -> Result<Option<OpaqueRef>, Trap> {
    let t = TypeId::from_bits(t);
    let elem = match vm.prog.types.kind(t).clone() {
        rut_ir::types::TyKind::Opt { elem } => elem,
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

/// `dispatch(t, iface, m, args)` — the interface static method, run
/// INLINE: the engine computes the slot with the compiler's own
/// iface-slot math (`slot_of` — global slots across interfaces
/// continuous), reads `prog.vtables[t]`, and runs the fid on a nested
/// run root (the `call_fid_ret_slot` door, stacked above the crossing).
/// `nil` = the
/// undeclared answer (no slot, no row); a DECLARED pair's row is
/// always filled (fill ≡ declaration), so a filled row missing here is
/// the boot gate's business, never a runtime nil. The result seals
/// honestly under the method's declared return type.
pub(super) fn reflect_dispatch_row(
    vm: &mut Vm,
    t: u32,
    iface: u32,
    m: i32,
    args: OpaqueRef,
) -> Result<Option<OpaqueRef>, Trap> {
    let t = TypeId::from_bits(t);
    let iface = TypeId::from_bits(iface);
    let iface_id = match vm.prog.types.kind(iface).clone() {
        rut_ir::types::TyKind::IfaceObj { iface_id } => iface_id,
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
        .get(t.scope_id() as usize)
        .and_then(|rows| rows.get(t.local_id() as usize))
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
            let wanted_name = vm.prog.types.type_at(t).name;
            let mut found = None;
            'scopes: for (s, rows) in vm.prog.vtables.iter().enumerate() {
                for (l, row) in rows.iter().enumerate() {
                    let id = TypeId::pack(s as ScopeId, l as u32);
                    if id == t {
                        continue;
                    }
                    let spelled = vm
                        .prog
                        .types
                        .try_type_at(id)
                        .is_some_and(|other| other.name == wanted_name);
                    if !spelled {
                        continue;
                    }
                    if let Some(f) = row.get(slot as usize).and_then(|f| *f) {
                        found = Some(f);
                        break 'scopes;
                    }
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
        // instantiation carry different (scope, local) pairs and
        // identical spellings — the call is sound when the spellings
        // agree, and the raw-id equality alone would refuse the
        // toolchain's own carried copies
        if payload_ty != params[i]
            && !crate::image::spelling_same(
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
