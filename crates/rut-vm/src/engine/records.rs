//! The engine-half record API the host set's bodies ride: record/opt/enum
//! allocation and field access, and the erasure box doors.
//!
//! The host set's bodies receive `&mut Vm` — the reflect and builtin
//! rows live behind that crossing, so the record-cell surgery they
//! perform goes through these focused helpers.

use super::*;

impl Vm {
    /// Box `raw` as the `?opt_ty` one-slot cell; the slot owns one
    /// reference (the payload's own is the caller's to mind — the
    /// select composite's `?T` answer fields are the intended caller,
    /// and they retain through `set_record_field`).
    pub fn alloc_opt_value(&self, opt_ty: TypeId, raw: Slot) -> Result<Slot, Trap> {
        self.heap().alloc_opt_value(opt_ty, raw)
    }

    /// The enum's immortal member singleton (the engine half's minted
    /// cells, per the survey).
    pub fn enum_member_slot(&self, ty: TypeId, member: u32) -> Result<Slot, Trap> {
        self.heap().enum_member(ty, member)
    }

    /// Read a record field. Panics on a null slot, a non-record cell, or
    /// an out-of-range index — the door answers for a record: the
    /// callers hold the shape fact (a declared host type) or validate it
    /// first (the reflect rows).
    pub fn record_field(&self, cell: Slot, i: usize) -> Slot {
        let CellData::Record { fields } = &self.record_cell(cell, "record_field").data else {
            unreachable!("record_field on a non-record cell (compiler-guaranteed)");
        };
        fields.borrow().as_slice()[i]
    }

    /// Write a record field with the full rc law (retain the new value,
    /// release the old when the field is ref-repr). Panics on a null
    /// slot, a non-record cell, or an out-of-range index (see
    /// `record_field`).
    pub fn set_record_field(&self, cell: Slot, i: usize, v: Slot) {
        let cell = self.record_cell(cell, "set_record_field");
        let CellData::Record { fields } = &cell.data else {
            unreachable!("set_record_field on a non-record cell (compiler-guaranteed)");
        };
        let old = fields
            .borrow_mut()
            .set(i, v)
            .expect("set_record_field: the field index is in range (compiler-guaranteed)");
        let is_ref = match self.code().program().types.kind(cell.ty) {
            // record cells (SetF/GetF field repr): a record's field ops
            // ride the repr law; the field index is in range (the mint
            // sizes the cell from this very type row)
            TyKind::Struct { fields } => self.code().program().types.repr_of(fields[i].ty).is_ref(),
            _ => unreachable!("set_record_field: a record cell rides a record type (mint law)"),
        };
        if is_ref {
            self.heap().retain(v);
            self.heap().release(old);
        }
    }

    /// The cell behind a record door's slot: the door's callers pass a
    /// script-held or engine-minted cell handle, never the zero word —
    /// a null slot is a violated fact and panics (cell_of on it would
    /// read past the arena).
    fn record_cell(&self, cell: Slot, what: &str) -> &crate::heap::CellVal {
        assert!(
            !unsafe { cell.r.is_null() },
            "{what}: the slot is nil — the door answers for a record cell"
        );
        cell_of(cell)
    }

    /// The rut-value box's payload — the erasure box's
    /// engine-half recovery for host bodies (the async lane's `opaque`
    /// crossings): the held slot and its runtime type. `None` when the
    /// slot is not a box holding a rut value — a host-payload box
    /// recovers through `Opaque<T>`, a plain cell is not a box. The
    /// slot is a BORROW of the entry's held value (the entry owns its
    /// reference; a body that keeps it takes its own retain — the
    /// store's law).
    pub fn opaque_rut_value(&self, box_slot: Slot) -> Option<(Slot, TypeId)> {
        let e = crate::heap::store::store_entry(box_slot)?;
        match &e.e {
            crate::heap::store::OpaqueEntry::Rut(r) => Some((r.slot, r.val_ty)),
            crate::heap::store::OpaqueEntry::Host(_) => None,
        }
    }

    /// Seal a freshly minted rut value into the erasure box
    /// (the async lane's host-body mints): the entry OWNS `val`'s
    /// reference, and the returned owning handle carries the box's own
    /// reference straight to the host-fn return path
    /// (`Ret::into_slot` transfers it — the mint→crossing ownership
    /// law, `opaque_handle_take`). `val_ty` is what `downcast<T>`
    /// compares against on the rut side.
    pub fn seal_opaque(&self, val: Slot, val_ty: TypeId) -> Result<OpaqueRef, Trap> {
        let boxed = self.heap().alloc_opaque(val, val_ty)?;
        Ok(self.heap().opaque_handle_take(unsafe { boxed.r }))
    }
}
