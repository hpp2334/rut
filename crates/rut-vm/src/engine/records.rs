//! The engine-half record API the host set's bodies ride: record/opt/enum
//! allocation and field access, the erasure box doors, and the async
//! lane's `Future`/`RunContext` mints.
//!
//! The host set's bodies receive `&mut Vm` — launch, abort, and sleep
//! live behind that crossing, so the frame-cell surgery they perform goes
//! through these focused helpers.

use super::*;

impl Vm {
    /// Allocate a zeroed record of an in-table type; the slot owns one
    /// reference. The sleep future's mint is the intended caller.
    pub fn alloc_zeroed_record(&self, ty: TypeId, n: usize) -> Result<Slot, Trap> {
        self.heap.alloc_record_zeroed(ty, n)
    }

    /// Box `raw` as the `?opt_ty` one-slot cell; the slot owns one
    /// reference (the payload's own is the caller's to mind — the
    /// select composite's `?T` answer fields are the intended caller,
    /// and they retain through `set_record_field`).
    pub fn alloc_opt_value(&self, opt_ty: TypeId, raw: Slot) -> Result<Slot, Trap> {
        self.heap.alloc_opt_value(opt_ty, raw)
    }

    /// The checkpoint enum's immortal member singleton (the engine
    /// half's state writes answer with the minted cell, per the survey).
    pub fn enum_member_slot(&self, ty: TypeId, member: u32) -> Result<Slot, Trap> {
        self.heap.enum_member(ty, member)
    }

    /// Read a record field; `None` on a non-record or out of range.
    pub fn record_field(&self, cell: Slot, i: usize) -> Option<Slot> {
        if unsafe { cell.r.is_null() } {
            return None;
        }
        match &cell_of(cell).data {
            CellData::Record { fields } => fields.borrow().get(i),
            _ => None,
        }
    }

    /// Write a record field with the full rc law (retain the new value,
    /// release the old when the field is ref-repr). No-op on a
    /// non-record or out of range.
    pub fn set_record_field(&self, cell: Slot, i: usize, v: Slot) {
        if unsafe { cell.r.is_null() } {
            return;
        }
        let cell = cell_of(cell);
        let CellData::Record { fields } = &cell.data else {
            return;
        };
        let old = match fields.borrow_mut().set(i, v) {
            Some(o) => o,
            None => return,
        };
        let is_ref = match self.prog.types.kind(cell.ty) {
            // record cells (SetF/GetF field repr): a frame's field ops
            // ride the same repr law
            TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => fields
                .get(i)
                .map(|f| self.prog.types.repr_of(f.ty).is_ref())
                .unwrap_or(false),
            _ => false,
        };
        if is_ref {
            self.heap.retain(v);
            self.heap.release(old);
        }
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
        let boxed = self.heap.alloc_opaque(val, val_ty)?;
        Ok(self.heap.opaque_handle_take(unsafe { boxed.r }))
    }

    /// The raw engine frame behind a core `Future<T>` struct cell: field 0
    /// (`h`) is the erasure box the engine minted over the frame. The
    /// struct's private layout is the engine's to read; users cannot.
    pub fn future_frame(&self, fut: Slot) -> Result<Slot, Trap> {
        if unsafe { fut.r.is_null() } {
            return Err(Trap::new(TrapKind::NilDeref, "a nil `Future` has no frame"));
        }
        let h = self.record_field(fut, 0).ok_or_else(|| {
            Trap::new(
                TrapKind::Invalid,
                "the `Future` struct has no `h` frame field",
            )
        })?;
        if unsafe { h.r.is_null() } {
            return Err(Trap::new(
                TrapKind::Invalid,
                "the `Future` struct's hidden slot is nil — no frame was sealed",
            ));
        }
        self.opaque_rut_value(h)
            .map(|(frame, _ty)| frame)
            .ok_or_else(|| {
                Trap::new(
                    TrapKind::Invalid,
                    "the `Future` struct's hidden slot holds no frame box",
                )
            })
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
        let n = match self.prog.types.kind(future_ty) {
            TyKind::Struct { fields } if !fields.is_empty() => fields.len(),
            _ => {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    format!(
                        "`{}` is not the core `Future` struct",
                        self.prog.type_name(future_ty)
                    ),
                ))
            }
        };
        let h = self
            .heap
            .alloc_opaque(frame, frame_ty)
            // the frame's mint reference would otherwise leak
            .inspect_err(|_| self.heap.release(frame))?;
        let mut fields = vec![Slot::null(); n];
        fields[0] = h;
        let inst = match self.heap.alloc_record(future_ty, fields) {
            Ok(c) => c,
            Err(e) => {
                self.heap.release(h);
                return Err(e);
            }
        };
        self.seal_opaque(inst, future_ty)
    }

    /// The per-drive `RunContext`: the intrinsic struct, minted with its
    /// hidden slot 0 holding the erasure box over the frame edge.
    pub(super) fn mint_run_context(
        &self,
        cx_ty: TypeId,
        frame: Slot,
        frame_ty: TypeId,
    ) -> Result<Slot, Trap> {
        self.heap.retain(frame);
        let h = match self.heap.alloc_opaque(frame, frame_ty) {
            Ok(h) => h,
            Err(e) => {
                self.heap.release(frame);
                return Err(e);
            }
        };
        let n = match self.prog.types.kind(cx_ty) {
            TyKind::Struct { fields } if !fields.is_empty() => fields.len(),
            _ => 1,
        };
        let mut fields = vec![Slot::null(); n];
        fields[0] = h;
        match self.heap.alloc_record(cx_ty, fields) {
            Ok(c) => Ok(c),
            Err(e) => {
                self.heap.release(h);
                Err(e)
            }
        }
    }

    /// The host's mint of a RUT seal box over a payload slot —
    /// [`Heap::alloc_opaque`] through the crate wall (the `heap` field is
    /// crate-private): a host lane mints one fresh box per yield. `ty`
    /// is the payload's OWN type id — the box's `val_ty`, the
    /// exact check `opaque::downcast<T>` runs — and the payload slot's
    /// ownership moves into the box (the entry's release walks it).
    pub fn alloc_opaque_box(&mut self, payload: Slot, ty: TypeId) -> Result<Slot, Trap> {
        self.heap.alloc_opaque(payload, ty)
    }
}
