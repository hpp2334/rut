//! The keyed-table `map<K, V>` natives — the seven `Table*` crossings the
//! compiler emits for the primitive's members, the record literal, index
//! reads/writes, and the pair walk.
//!
//! The map is an ordinary reference cell ([`CellData::Map`]): the static
//! halves come from the map's type id (`TableNew`'s argv carries it), the
//! keys probe the heap's [`MapTable`] with borrowed windows, and values
//! are the compiler's `?V` boxes (`MakeOpt`) stored as cells. Every
//! crossing respects the retain/store and release/replace laws: the table
//! retains what it stores and releases what it displaces or drops, and a
//! get answers a retained handle.
use super::*;
use crate::heap::{KeyKind, KeyRef, KeyVal, MapTable};
use std::cell::RefCell;

/// Write a raw (non-reference) answer into a register, when the lowering
/// asked for one.
macro_rules! set_raw {
    ($vm:expr, $dst:expr, $v:expr) => {
        if let Some(d) = $dst {
            $vm.set_reg(d, $v);
        }
    };
}

impl Vm {
    pub(super) fn call_map_nat(
        &mut self,
        nat: Nat,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        match nat {
            Nat::TableNew => self.nat_table_new(args, dst),
            Nat::TablePut => self.nat_table_put(recv, args, dst),
            Nat::TableGet => self.nat_table_get(recv, args, dst),
            Nat::TableHas => self.nat_table_has(recv, args, dst),
            Nat::TableRemove => self.nat_table_remove(recv, args, dst),
            Nat::TableLen => {
                let (_, _, table) = map_parts(self.reg(recv.unwrap()))?;
                set_raw!(self, dst, Slot::int(table.borrow().len() as i64));
                Ok(())
            }
            Nat::TableEntries => self.nat_table_entries(recv, args, dst),
            _ => unreachable!("call_map_nat on a non-table native"),
        }
    }

    /// `map<K, V>::new()` / `with_capacity(cap)` — argv `[cap, ty]`.
    /// The map type id names `K`/`V`; `V = nil` is the unit map.
    pub(crate) fn nat_table_new(&mut self, args: &[Reg], dst: Option<Reg>) -> Result<(), Trap> {
        let cap = unsafe { self.reg(args[0]).i }.clamp(0, i32::MAX as i64) as i32;
        let ty = TypeId::from_bits(unsafe { self.reg(args[1]).i } as u32);
        let (key, val) = match self.prog.types.kind(ty) {
            TyKind::Map { key, val } => (*key, *val),
            _ => {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    format!("map::new: type #{ty} is not a map type"),
                ))
            }
        };
        let val_ty = (val != rut_ir::types::TY_NIL).then_some(val);
        let c = self.heap.alloc_map(ty, key, val_ty, cap)?;
        self.store_result(dst, c)
    }

    /// `put(k)` / `put(k, v)` — argv `[key]` (unit) or `[key, val_box]`.
    /// The table retains the box it stores, releasing any displaced one;
    /// `dst` answers `newly`.
    pub(crate) fn nat_table_put(
        &mut self,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let (key_ty, val_ty, table) = map_parts(self.reg(recv.unwrap()))?;
        let key = key_ref(*key_ty, self.reg(args[0]))?;
        if val_ty.is_some() != (args.len() > 1) {
            return Err(Trap::new(
                TrapKind::Invalid,
                "map::put: the value arity disagrees with the map's value type",
            ));
        }
        let val = (args.len() > 1).then(|| self.reg(args[1]));
        let newly = table.borrow_mut().put(&self.heap, key, val)?;
        set_raw!(self, dst, Slot::bool(newly));
        Ok(())
    }

    /// `get(k)` — the stored `?V` box, null on a miss. The answer is a
    /// retained handle (the aliasing law rides the box).
    pub(crate) fn nat_table_get(
        &mut self,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let (key_ty, _, table) = map_parts(self.reg(recv.unwrap()))?;
        let key = key_ref(*key_ty, self.reg(args[0]))?;
        let stored = table.borrow().get(key)?;
        let Some(d) = dst else {
            return Ok(());
        };
        let old = self.reg(d);
        self.set_reg(
            d,
            match stored {
                Some(v) => {
                    self.heap.retain(v);
                    v
                }
                None => Slot::null(),
            },
        );
        // the register is `?V` (a ref) by construction; gate the release
        // on the static type like `store_result` does
        if self.is_ref(self.regs_ty(d)) {
            self.heap.release(old);
        }
        Ok(())
    }

    /// `has(k)`.
    pub(crate) fn nat_table_has(
        &mut self,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let (key_ty, _, table) = map_parts(self.reg(recv.unwrap()))?;
        let key = key_ref(*key_ty, self.reg(args[0]))?;
        let has = table.borrow().has(key)?;
        set_raw!(self, dst, Slot::bool(has));
        Ok(())
    }

    /// `remove(k)` — the stored box releases through the heap; `dst`
    /// answers whether the key was present.
    pub(crate) fn nat_table_remove(
        &mut self,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let (key_ty, _, table) = map_parts(self.reg(recv.unwrap()))?;
        let key = key_ref(*key_ty, self.reg(args[0]))?;
        let present = table.borrow_mut().remove(&self.heap, key)?;
        set_raw!(self, dst, Slot::bool(present));
        Ok(())
    }

    /// `TableEntries` — the `for..of` pair snapshot: argv `[tuple_ty]`,
    /// dst a fresh `[(K, V)]` array in birth order. One `(K, V)` record
    /// per live entry; a fresh key cell per entry (no stored key cell
    /// exists to hand out) and the stored box's field 0 as `V`.
    pub(crate) fn nat_table_entries(
        &mut self,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let tuple_ty = TypeId::from_bits(unsafe { self.reg(args[0]).i } as u32);
        let (key_ty, val_ty, table) = map_parts(self.reg(recv.unwrap()))?;
        let snapshot = table.borrow().iter_snapshot();
        let mut records = Vec::with_capacity(snapshot.len());
        for (key, val) in snapshot {
            let key_slot = match key {
                KeyVal::Bits(word) if *key_ty == rut_ir::types::TY_BOOL => Slot::bool(word != 0),
                KeyVal::Bits(word) => Slot::int(word as i64),
                KeyVal::Str(s) => self.heap.alloc_str(s)?,
                KeyVal::Bytes(b) => self.heap.alloc_bytes(b)?,
            };
            let val_slot = match (val_ty, val) {
                (Some(vty), Some(box_slot)) => {
                    let payload = opt_payload(box_slot);
                    if self.prog.types.is_ref(*vty) && !unsafe { payload.r }.is_null() {
                        self.heap.retain(payload);
                    }
                    payload
                }
                _ => Slot::null(),
            };
            records.push(self.heap.alloc_record(tuple_ty, vec![key_slot, val_slot])?);
        }
        let arr = self.heap.alloc_array(tuple_ty, records, &self.prog.types)?;
        self.store_result(dst, arr)
    }
}

/// The map cell's static halves and its table — the receiver every
/// crossing shares. A non-map or nil receiver is an engine bug, trapped
/// by name.
type MapParts = (
    &'static TypeId,
    &'static Option<TypeId>,
    &'static RefCell<Box<MapTable>>,
);

fn map_parts(slot: Slot) -> Result<MapParts, Trap> {
    if unsafe { slot.r }.is_null() {
        return Err(Trap::new(TrapKind::NilDeref, "map operation on nil"));
    }
    match &cell_of(slot).data {
        CellData::Map {
            key_ty,
            val_ty,
            table,
        } => Ok((key_ty, val_ty, table)),
        _ => Err(Trap::new(TrapKind::Invalid, "map operation on a non-map")),
    }
}

/// The BORROWED probe for a key register: its flavor is the map's static
/// `K`, so the read is typed — bits straight from the word, octets as a
/// window into the cell (no per-probe copy).
pub(crate) fn key_ref(key_ty: TypeId, slot: Slot) -> Result<KeyRef<'static>, Trap> {
    match KeyKind::of_ty(key_ty)? {
        KeyKind::Bits => Ok(KeyRef::Bits(unsafe { slot.i } as u64)),
        KeyKind::Str => {
            let c = cell_of(slot);
            if !matches!(&c.data, CellData::Str(_) | CellData::StrView { .. }) {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    "map: str key on a non-str value",
                ));
            }
            Ok(KeyRef::Str(c.as_str()))
        }
        KeyKind::Bytes => match cell_of(slot).bytes_ref() {
            Some(b) => Ok(KeyRef::Bytes(b)),
            None => Err(Trap::new(
                TrapKind::Invalid,
                "map: bytes key on a non-bytes value",
            )),
        },
        KeyKind::Unset => Err(Trap::new(TrapKind::Invalid, "map: key type has no flavor")),
    }
}

/// A stored `?V` box's field 0 — the `V` payload the pair walk hands out.
fn opt_payload(box_slot: Slot) -> Slot {
    match &cell_of(box_slot).data {
        CellData::Record { fields } => fields.borrow().get(0).unwrap_or(Slot::null()),
        _ => Slot::null(),
    }
}
