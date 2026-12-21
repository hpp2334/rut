//! Free helpers: the sequence/sum accessors used by the op bodies (the
//! host `Slot`↔`Value` conversion lives in the host ring,
//! `host::convert`).
use super::*;
use crate::heap::MapTable;
use std::cell::RefCell;

pub(crate) fn seq_get(cell: &crate::heap::CellVal, i: i64) -> Result<Slot, Trap> {
    // the hot path first: a plain array — ONE unsigned compare folds the
    // negative and overflow checks, then a direct element read
    if let CellData::Array { items, .. } = &cell.data {
        let d = items.borrow();
        if (i as u64) < d.blk.len as u64 {
            // covers i < 0 AND i >= len
            return Ok(unsafe { d.read_unchecked(i as usize) });
        }
        return Err(Trap::new(
            TrapKind::IndexOutOfBounds,
            format!("array index {i} out of bounds (len {})", d.blk.len),
        ));
    }
    unreachable!("array op on a non-sequence register (compiler-guaranteed)")
}

pub(super) fn seq_set(
    heap: &Heap,
    cell: &crate::heap::CellVal,
    i: i64,
    v: Slot,
) -> Result<Slot, Trap> {
    let CellData::Array { items, .. } = &cell.data else {
        unreachable!("array op on a non-sequence register (compiler-guaranteed)")
    };
    let len = items.borrow().blk.len;
    if (i as u64) >= len as u64 {
        return Err(Trap::new(
            TrapKind::IndexOutOfBounds,
            format!("array index {i} out of bounds (len {len})"),
        ));
    }
    heap.arr_unshare(cell)?;
    let CellData::Array { items, .. } = &cell.data else {
        unreachable!("array op on a non-sequence register (compiler-guaranteed)")
    };
    let mut d = items.borrow_mut();
    Ok(unsafe { d.write_unchecked(i as usize, v) })
}

// ---- the primitive-optional element store ----------------
//
// A `[?prim]` backing (`ArrKind::Opt`) holds each element as a raw payload
// plus a nil tag — never a cell. The element ops route here by their
// `ElemRepr::OptValue`/`ElemRepr::OptRaw`, so the hot path pays no runtime
// kind check and the generic `seq_get`/`seq_set` never see an opt store
// (debug-asserted in `read_unchecked`/`write_unchecked`). The op bodies call
// these helpers, so element reads and writes share one implementation.
//
// The rc law of the raw store: no element is a handle — writes retain
// nothing and the displaced value is raw bits (nothing released); reads
// mint a fresh opt VALUE (value semantics) whose reference passes to the
// destination register, so the caller releases the displaced dst value but
// does NOT retain the mint.

/// One element access resolved against the backing: the items run and the
/// absolute element index, bounds-checked with one unsigned compare folding
/// negative + overflow (the `seq_get` shape). The register is an array —
/// its shape is the gate's.
fn opt_lookup<'a>(
    cell: &'a CellVal,
    i: i64,
) -> Result<(std::cell::Ref<'a, crate::heap::ArrData>, usize), Trap> {
    let CellData::Array { items, .. } = &cell.data else {
        unreachable!("array op on a non-sequence register (compiler-guaranteed)")
    };
    let d = items.borrow();
    if i as u64 >= d.blk.len as u64 {
        return Err(Trap::new(
            TrapKind::IndexOutOfBounds,
            format!("array index {i} out of bounds (len {})", d.blk.len),
        ));
    }
    Ok((d, i as usize))
}

/// The payload of a PRESENT `?T` slot (L4b — the ONE reader; every
/// other door goes through here): a `Rut` store entry answers its held
/// slot (the `downcast` alias), a one-field record its field 0 (the
/// `MakeOpt` box, the answer lane's mint); a `Host` entry never sits
/// behind a `?T` (`Holds` answers false), so that arm is a
/// violated-fact trap. A borrow: nothing is retained or released.
pub(crate) fn opt_payload(raw: Slot) -> Result<Slot, Trap> {
    if let Some(e) = crate::heap::store::store_entry(raw) {
        return match &e.e {
            crate::heap::store::OpaqueEntry::Rut(r) => Ok(r.slot),
            // unreachable for a `?T` (a host-payload box never downcasts
            // to a rut type) — the violated-fact trap
            crate::heap::store::OpaqueEntry::Host(_) => Err(Trap::new(
                TrapKind::Invalid,
                "optional payload on a host box",
            )),
        };
    }
    // the `?T` box is the one-field record `MakeOpt` mints (the mint
    // law) — the read is total
    Ok(cell_of(raw).record_get(0))
}

/// `ArrGet{OptValue}` — decode element `i`, minting a fresh opt value
/// for non-nil (the mint's rc=1 IS the destination's reference).
#[inline]
pub(crate) fn opt_elem_get(
    heap: &Heap,
    cell: &CellVal,
    i: i64,
    elem: TypeId,
) -> Result<Slot, Trap> {
    let (d, at) = opt_lookup(cell, i)?;
    match d.opt_raw(at) {
        Some(raw) => heap.alloc_opt_value(elem, raw),
        None => Ok(Slot::null()),
    }
}

/// `ArrGet{OptRaw}` — the RAW payload;
/// a nil tag is the `NilDeref` trap, exactly the `ArrGet + GetF{0}` pair's
/// behavior minus the mint.
#[inline]
pub(super) fn opt_elem_get_load(cell: &CellVal, i: i64) -> Result<Slot, Trap> {
    let (d, at) = opt_lookup(cell, i)?;
    match d.opt_raw(at) {
        Some(raw) => Ok(raw),
        None => Err(Trap::new(TrapKind::NilDeref, "nil dereference")),
    }
}

/// `ArrSet{OptValue}` — encode a proper `?prim` value (cell or null)
/// into the store. Nothing retained; the displaced element is raw bits.
/// Bounds check first, then the unshare gate, then the write.
#[inline]
pub(super) fn opt_elem_set(heap: &Heap, cell: &CellVal, i: i64, v: Slot) -> Result<(), Trap> {
    let (d, _) = opt_lookup(cell, i)?;
    drop(d);
    heap.arr_unshare(cell)?;
    let (mut d, at) = opt_lookup_mut(cell, i)?;
    d.write_opt(at, v);
    Ok(())
}

/// `ArrSet{OptRaw}` — store the RAW
/// payload, some-tag implied. Nothing retained; nothing released.
#[inline]
pub(super) fn opt_elem_set_raw(heap: &Heap, cell: &CellVal, i: i64, raw: Slot) -> Result<(), Trap> {
    let (d, _) = opt_lookup(cell, i)?;
    drop(d);
    heap.arr_unshare(cell)?;
    let (mut d, at) = opt_lookup_mut(cell, i)?;
    d.write_opt_raw(at, raw);
    Ok(())
}

/// The write-side resolver: the items run (exclusively borrowed) plus the
/// absolute element index — same bounds as [`opt_lookup`].
fn opt_lookup_mut<'a>(
    cell: &'a CellVal,
    i: i64,
) -> Result<(std::cell::RefMut<'a, crate::heap::ArrData>, usize), Trap> {
    let CellData::Array { items, .. } = &cell.data else {
        unreachable!("array op on a non-sequence register (compiler-guaranteed)")
    };
    let d = items.borrow_mut();
    if i as u64 >= d.blk.len as u64 {
        return Err(Trap::new(
            TrapKind::IndexOutOfBounds,
            format!("array index {i} out of bounds (len {})", d.blk.len),
        ));
    }
    Ok((d, i as usize))
}

/// The elem TypeId of the opt-prim backing an element op targets. The
/// mint needs the `?p` type id to build the fresh opt value.
pub(super) fn opt_elem_ty(cell: &CellVal) -> TypeId {
    let CellData::Array { elem, .. } = &cell.data else {
        unreachable!("array op on a non-sequence register (compiler-guaranteed)")
    };
    *elem
}

/// The backing-array cell of a fused field-array access: the record's
/// array field at `field` (the gate range-checks the index against the
/// register's record kind).
pub(super) fn f_arr_cell(obj_cell: &CellVal, field: u32) -> &CellVal {
    let CellData::Record { fields } = &obj_cell.data else {
        unreachable!("field-array op on a non-record register (compiler-guaranteed)")
    };
    cell_of(fields.borrow().as_slice()[field as usize])
}

/// The map cell's static halves and its table — the receiver every map
/// crossing shares. A nil receiver is a script fault (the semantic
/// trap); a non-map is a miscompile (the gate's map rows typed the
/// register), so it never reaches here.
type MapParts = (
    &'static TypeId,
    &'static Option<TypeId>,
    &'static RefCell<Box<MapTable>>,
);

pub(super) fn map_parts(slot: Slot) -> Result<MapParts, Trap> {
    if unsafe { slot.r }.is_null() {
        return Err(Trap::new(TrapKind::NilDeref, "map operation on nil"));
    }
    let CellData::Map {
        key_ty,
        val_ty,
        table,
    } = &cell_of(slot).data
    else {
        unreachable!("map operation on a non-map receiver (compiler-guaranteed)")
    };
    Ok((key_ty, val_ty, table))
}
