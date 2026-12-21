//! The engine-half record API the host set's bodies ride: record/opt/enum
//! allocation and field access, the erasure box doors, and the async
//! lane's `Future` mint.
//!
//! The host set's bodies receive `&mut Vm` — launch, abort, and sleep
//! live behind that crossing, so the frame-cell surgery they perform goes
//! through these focused helpers.

use super::*;

impl Vm {
    /// Allocate a zeroed record of an in-table type; the slot owns one
    /// reference. The sleep future's mint is the intended caller.
    pub fn alloc_zeroed_record(&self, ty: TypeId, n: usize) -> Result<Slot, Trap> {
        self.heap().alloc_record_zeroed(ty, n)
    }

    /// Box `raw` as the `?opt_ty` one-slot cell; the slot owns one
    /// reference (the payload's own is the caller's to mind — the
    /// select composite's `?T` answer fields are the intended caller,
    /// and they retain through `set_record_field`).
    pub fn alloc_opt_value(&self, opt_ty: TypeId, raw: Slot) -> Result<Slot, Trap> {
        self.heap().alloc_opt_value(opt_ty, raw)
    }

    /// The checkpoint enum's immortal member singleton (the engine
    /// half's state writes answer with the minted cell, per the survey).
    pub fn enum_member_slot(&self, ty: TypeId, member: u32) -> Result<Slot, Trap> {
        self.heap().enum_member(ty, member)
    }

    /// Read a record field. Panics on a null slot, a non-record cell, or
    /// an out-of-range index — the door answers for a record: the
    /// callers hold the shape fact (an engine-minted frame, a declared
    /// host type) or validate it first (the reflect rows).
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
            // record cells (SetF/GetF field repr): a frame's field ops
            // ride the same repr law; the field index is in range (the
            // mint sizes the cell from this very type row)
            TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => {
                self.code().program().types.repr_of(fields[i].ty).is_ref()
            }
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
    /// (the async lane's `__sleep` mint): the entry OWNS `val`'s
    /// reference, and the returned owning handle carries the box's own
    /// reference straight to the host-fn return path
    /// (`Ret::into_slot` transfers it — the mint→crossing ownership
    /// law, `opaque_handle_take`). `val_ty` is what `downcast<T>`
    /// compares against on the rut side.
    pub fn seal_opaque(&self, val: Slot, val_ty: TypeId) -> Result<OpaqueRef, Trap> {
        let boxed = self.heap().alloc_opaque(val, val_ty)?;
        Ok(self.heap().opaque_handle_take(unsafe { boxed.r }))
    }

    /// The raw engine frame behind a core `Future<T>` struct cell: field 0
    /// (`h`) is the erasure box the engine minted over the frame. The
    /// struct's private layout is the engine's to read; users cannot.
    ///
    /// The door answers for the engine-minted `Future` shape and panics
    /// otherwise: the struct is `mint_future`'s own product (the callers
    /// — the std async rows, the tests — pass a script-held instance or
    /// recover it from the engine's own seal), so every check below is a
    /// mint fact in the trusted form.
    pub fn future_frame(&self, fut: Slot) -> Slot {
        let h = self.record_field(fut, rut_ir::async_frame::FUTURE_H_FIELD as usize);
        match self.opaque_rut_value(h) {
            Some((frame, _ty)) => frame,
            None => unreachable!(
                "future_frame: `h` is the engine-minted frame box, not a host payload (mint law)"
            ),
        }
    }

    /// Mint one core `Future<T>` struct cell over a freshly minted frame:
    /// the struct's hidden slot 0 takes the frame's erasure box, and the
    /// struct cell is sealed under `future_ty` for the rut-side
    /// `opaque(f)` crossing. The frame's mint reference moves into the
    /// box (the caller passes a fresh frame).
    pub fn mint_future(
        &self,
        frame: Slot,
        frame_ty: TypeId,
        future_ty: TypeId,
    ) -> Result<OpaqueRef, Trap> {
        let n = match self.code().program().types.kind(future_ty) {
            TyKind::Struct { fields } if !fields.is_empty() => fields.len(),
            _ => {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    format!(
                        "`{}` is not the core `Future` struct",
                        self.code().program().type_name(future_ty)
                    ),
                ))
            }
        };
        let h = self
            .heap()
            .alloc_opaque(frame, frame_ty)
            // the frame's mint reference would otherwise leak
            .inspect_err(|_| self.heap().release(frame))?;
        let mut fields = vec![Slot::null(); n];
        fields[0] = h;
        let inst = match self.heap().alloc_record(future_ty, fields) {
            Ok(c) => c,
            Err(e) => {
                self.heap().release(h);
                return Err(e);
            }
        };
        self.seal_opaque(inst, future_ty)
    }
}
