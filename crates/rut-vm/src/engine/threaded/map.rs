//! Threaded map bodies: the keyed-table mint and the `for..of` pair
//! snapshot. The type is the operand (an op carries its type; a native
//! carries values) — no map construction or snapshot ever read a type out
//! of a register.
use super::*;
use crate::heap::KeyVal;

impl Vm {
    /// `MapNew` — the table's one heap home: `map<K, V>::new()`,
    /// `with_capacity(cap)`, and the literal. `V = nil` is the unit map.
    #[inline(always)]
    pub(crate) unsafe fn t_mapnew(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<Step>, Trap> {
        let Op::MapNew { dst, ty, cap } = op else {
            unreachable_op!("op_mapnew: unexpected op")
        };
        let TyKind::Map { key, val } = self.code().program().types.kind(*ty) else {
            unreachable!("MapNew: ty is a map (compiler-guaranteed)")
        };
        let cap = unsafe { (*regs.add(*cap as usize)).i }.clamp(0, i32::MAX as i64) as i32;
        let val_ty = (*val != rut_ir::types::TY_NIL).then_some(*val);
        let c = self.heap().alloc_map(*ty, *key, val_ty, cap)?;
        self.store_result_raw(regs, *dst, c);
        Ok(Flow::Next(pc + 1))
    }

    /// `MapEntries` — the `for..of` pair snapshot: `map`'s live entries
    /// as a fresh array of `ty` — the `(K, V)` pair record — in birth
    /// order. One `(K, V)` record per live entry; a fresh key cell per
    /// entry (no stored key cell exists to hand out) and the stored box's
    /// field 0 as `V`.
    pub(crate) unsafe fn t_mapentries(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<Step>, Trap> {
        let Op::MapEntries { dst, map, ty } = op else {
            unreachable_op!("op_mapentries: unexpected op")
        };
        let (key_ty, val_ty, table) = map_parts(unsafe { *regs.add(*map as usize) })?;
        let snapshot = table.borrow().iter_snapshot();
        let mut records = Vec::with_capacity(snapshot.len());
        for (key, val) in snapshot {
            let key_slot = match key {
                KeyVal::Bits(word) if *key_ty == rut_ir::types::TY_BOOL => Slot::bool(word != 0),
                KeyVal::Bits(word) => Slot::int(word as i64),
                KeyVal::Str(s) => self.heap().alloc_str(s)?,
                KeyVal::Bytes(b) => self.heap().alloc_bytes(b)?,
            };
            let val_slot = match (val_ty, val) {
                (Some(vty), Some(box_slot)) => {
                    let payload = opt_payload(box_slot);
                    if self.code().program().types.is_ref(*vty) && !unsafe { payload.r }.is_null() {
                        self.heap().retain(payload);
                    }
                    payload
                }
                _ => Slot::null(),
            };
            records.push(self.heap().alloc_record(*ty, vec![key_slot, val_slot])?);
        }
        let arr = self
            .heap()
            .alloc_array(*ty, records, &self.code().program().types)?;
        self.store_result_raw(regs, *dst, arr);
        Ok(Flow::Next(pc + 1))
    }

    /// Store a freshly minted result through the raw register window: a
    /// `NOREG` destination discards (releases) the mint, otherwise the dst
    /// releases its displaced value when ref-typed.
    pub(super) fn store_result_raw(&mut self, regs: *mut Slot, dst: Reg, v: Slot) {
        if let Some(d) = reg_opt(dst) {
            let old = unsafe { *regs.add(d as usize) };
            unsafe { *regs.add(d as usize) = v };
            let ty = self.regs_ty(d);
            if self.is_ref(ty) {
                self.heap().release(old);
            }
        } else {
            self.heap().release(v);
        }
    }
}

/// A stored `?V` box's field 0 — the `V` payload the pair walk hands out
/// (the box is the one-field record `MakeOpt` mints).
fn opt_payload(box_slot: Slot) -> Slot {
    let CellData::Record { fields } = &cell_of(box_slot).data else {
        unreachable!("opt_payload: the stored ?V box is a record (mint law)")
    };
    fields
        .borrow()
        .get(0)
        .expect("opt_payload: the box's field 0 (mint law)")
}
