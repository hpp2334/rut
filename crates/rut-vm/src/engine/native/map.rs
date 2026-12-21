//! The keyed-table `map<K, V>` natives — the five `Table*` crossings the
//! compiler emits for the primitive's members: put/get/has/remove/len.
//! Construction and the `for..of` pair walk are OPS
//! (`Op::MapNew`/`Op::MapEntries` in `engine/threaded/map.rs` — an op carries
//! its type; a native carries values).
//!
//! The map is an ordinary reference cell ([`CellData::Map`]): the static
//! halves come from the map's type id (`MapNew`'s operand carries it), the
//! keys probe the heap's [`MapTable`] with borrowed windows, and values
//! are the compiler's `?V` boxes (`MakeOpt`) stored as cells. Every
//! crossing respects the retain/store and release/replace laws: the table
//! retains what it stores and releases what it displaces or drops, and a
//! get answers a retained handle.
use super::*;
use crate::heap::{KeyKind, KeyRef};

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
            Nat::TablePut => self.nat_table_put(recv, args, dst),
            Nat::TableGet => self.nat_table_get(recv, args, dst),
            Nat::TableHas => self.nat_table_has(recv, args, dst),
            Nat::TableRemove => self.nat_table_remove(recv, args, dst),
            Nat::TableLen => {
                let (_, _, table) = map_parts(self.reg(recv.unwrap()))?;
                set_raw!(self, dst, Slot::int(table.borrow().len() as i64));
                Ok(())
            }
            _ => unreachable!("call_map_nat on a non-table native"),
        }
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
        let (key_ty, _, table) = map_parts(self.reg(recv.unwrap()))?;
        let key = key_ref(*key_ty, self.reg(args[0]));
        // the value arity IS the map's `V` (the gate's `TablePut` row:
        // 1 when `V` is nil, else 2)
        let val = (args.len() > 1).then(|| self.reg(args[1]));
        let newly = table.borrow_mut().put(self.heap(), key, val)?;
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
        let key = key_ref(*key_ty, self.reg(args[0]));
        let stored = table.borrow().get(key)?;
        let Some(d) = dst else {
            return Ok(());
        };
        let old = self.reg(d);
        self.set_reg(
            d,
            match stored {
                Some(v) => {
                    self.heap().retain(v);
                    v
                }
                None => Slot::null(),
            },
        );
        // the register is `?V` (a ref) by construction; gate the release
        // on the static type like `store_result` does
        if self.is_ref(self.regs_ty(d)) {
            self.heap().release(old);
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
        let key = key_ref(*key_ty, self.reg(args[0]));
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
        let key = key_ref(*key_ty, self.reg(args[0]));
        let present = table.borrow_mut().remove(self.heap(), key)?;
        set_raw!(self, dst, Slot::bool(present));
        Ok(())
    }
}

/// The BORROWED probe for a key register: its flavor is the map's static
/// `K` (the gate's key row typed the argument), so the read is typed —
/// bits straight from the word, octets as a window into the cell (no
/// per-probe copy).
pub(crate) fn key_ref(key_ty: TypeId, slot: Slot) -> KeyRef<'static> {
    match KeyKind::of_ty(key_ty) {
        KeyKind::Bits => KeyRef::Bits(unsafe { slot.i } as u64),
        KeyKind::Str => KeyRef::Str(cell_of(slot).as_str()),
        KeyKind::Bytes => {
            let Some(b) = cell_of(slot).bytes_ref() else {
                unreachable!("map: bytes key on a non-bytes value (compiler-guaranteed)")
            };
            KeyRef::Bytes(b)
        }
        // `of_ty` is total over the closed key set — never Unset
        KeyKind::Unset => unreachable!("map: key type has no flavor (compiler-guaranteed)"),
    }
}
