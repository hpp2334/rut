//! Field and box op bodies: record get/set, the retired weak ops, the
//! opt/record mints, and the strict utf8 decode. Shared by `step` and the
//! threaded fast path.
use super::*;

impl Vm {
    /// The rut-visible type of a value slot: a rut-value
    /// box answers its payload's runtime type, a host payload box the box
    /// itself (TY_OPAQUE — `opaque::downcast<T>` answers `nil` for every
    /// rut T), anything else its cell's own type. Store entries (the P2
    /// repr) read through the tag; cells fall through.
    pub(in crate::engine) fn effective_ty(&self, s: Slot) -> TypeId {
        if let Some(e) = crate::heap::store::store_entry(s) {
            return match &e.e {
                crate::heap::store::OpaqueEntry::Host(_) => rut_ir::types::TY_OPAQUE,
                crate::heap::store::OpaqueEntry::Rut(r) => r.val_ty,
            };
        }
        cell_of(s).ty
    }

    /// The TidOf/downcast law: a host payload box has no rut runtime type
    /// — report the sentinel so `downcast<T>` compares false for every T
    /// and yields None — never a trap.
    pub(crate) fn tid_ty(&self, s: Slot) -> TypeId {
        if let Some(e) = crate::heap::store::store_entry(s) {
            if let crate::heap::store::OpaqueEntry::Host(_) = &e.e {
                return rut_ir::types::HOST_BOX_TID;
            }
        }
        self.effective_ty(s)
    }

    /// `GetF` — shared by `step` and the `run_loop` fast path.
    #[inline(always)]
    pub(in crate::engine) fn op_getf(
        &mut self,
        dst: Reg,
        obj: Reg,
        field: u32,
        repr: Repr,
    ) -> Result<(), Trap> {
        let raw = self.nil_checked(self.cursor.cur.regs[obj as usize])?;
        // the downcast ALIAS handoff (refval-round2): the `?T`
        // result IS the opaque box, so the nullable deref (field 0) reads
        // the box's payload slot at the payload's own repr — a store slot
        // at P2, so the tag routes BEFORE any cell deref. Cell-repr
        // payloads retain their handle below — mutation through the read
        // hits the source cell; prim payloads read the bits copied at
        // construction.
        if crate::heap::store::is_entry(raw) {
            let entry = crate::heap::store::store_entry(raw).unwrap();
            let v = match (&entry.e, field) {
                (crate::heap::store::OpaqueEntry::Rut(r), 0) => r.slot,
                _ => return Err(Trap::new(TrapKind::Invalid, "field on non-record")),
            };
            let old = self.cursor.cur.regs[dst as usize];
            self.cursor.cur.regs[dst as usize] = v;
            if repr.is_ref() {
                self.heap.retain(v);
                self.heap.release(old);
            }
            return Ok(());
        }
        let cell = cell_of(raw);
        let v = match &cell.data {
            CellData::Record { fields } => fields
                .borrow()
                .get(field as usize)
                .ok_or_else(|| Trap::new(TrapKind::Invalid, "field index out of range"))?,
            _ => return Err(Trap::new(TrapKind::Invalid, "field on non-record")),
        };
        let old = self.cursor.cur.regs[dst as usize];
        self.cursor.cur.regs[dst as usize] = v;
        if repr.is_ref() {
            self.heap.retain(v);
            self.heap.release(old);
        }
        Ok(())
    }

    /// `SetF` — shared by `step` and the `run_loop` fast path.
    #[inline(always)]
    pub(in crate::engine) fn op_setf(
        &mut self,
        obj: Reg,
        field: u32,
        val: Reg,
        repr: Repr,
    ) -> Result<(), Trap> {
        let raw = self.nil_checked(self.cursor.cur.regs[obj as usize])?;
        // a store slot is never a record (defensive, the same trap the
        // old box cells hit) — check the tag BEFORE any cell deref
        if crate::heap::store::is_entry(raw) {
            return Err(Trap::new(TrapKind::Invalid, "field-set on non-record"));
        }
        let cell = cell_of(raw);
        let v = self.cursor.cur.regs[val as usize];
        let old = if let CellData::Record { fields } = &cell.data {
            fields
                .borrow_mut()
                .set(field as usize, v)
                .ok_or_else(|| Trap::new(TrapKind::Invalid, "field index out of range"))?
        } else {
            return Err(Trap::new(TrapKind::Invalid, "field-set on non-record"));
        };
        if repr.is_ref() {
            self.heap.retain(v);
            self.heap.release(old);
        }
        Ok(())
    }

    /// `WeakNew` — the retired compiler-lowered construction. `Weak::new`
    /// now lowers through the intrinsic table (`builtin::weak_new` over the
    /// `opaque(v)` seal); the op is unreachable vocabulary retained only
    /// until the op table drops it.
    #[inline(always)]
    pub(in crate::engine) fn op_weak_new(
        &mut self,
        _dst: Reg,
        _src: Reg,
        _ty: TypeId,
    ) -> Result<(), Trap> {
        Err(Trap::new(
            TrapKind::Invalid,
            "the weak ops are gone — `Weak::new` calls `builtin::weak_new`",
        ))
    }

    /// `WeakUpgrade` — the retired compiler-lowered member. `Weak::upgrade`
    /// lowers to `builtin::weak_upgrade` through the intrinsic table; the op
    /// is unreachable vocabulary retained only until the op table drops
    /// it.
    #[inline(always)]
    pub(in crate::engine) fn op_weak_upgrade(
        &mut self,
        _recv: Reg,
        _dst: Reg,
        _ty: TypeId,
    ) -> Result<(), Trap> {
        Err(Trap::new(
            TrapKind::Invalid,
            "the weak ops are gone — `Weak::upgrade` calls `builtin::weak_upgrade`",
        ))
    }

    /// `MakeOpt` — box `v` into a fresh one-slot cell (the
    /// `T → ?T` coercion). The box ALIASES `v`'s cell — sharing, never a
    /// copy; primitives/`nil` copy the bits. `ty` is the nullable's own
    /// type.
    #[inline(always)]
    pub(in crate::engine) fn op_make_opt(
        &mut self,
        dst: Reg,
        src: Reg,
        ty: TypeId,
    ) -> Result<(), Trap> {
        let raw = self.cursor.cur.regs[src as usize];
        let elem = match self.prog.types.kind(ty) {
            TyKind::Opt { elem } => *elem,
            _ => unreachable!("MakeOpt on a non-nullable type"),
        };
        // the box aliases the payload's cell: a cell-repr
        // element (or an `fn` value, whose slot is the closure cell)
        // retains the handle — a window box references its window too
        //. Primitives/`nil` copy the bits.
        let is_fn = matches!(self.prog.types.kind(elem), TyKind::Fn { .. });
        let is_cell_repr = self.prog.types.repr_of(elem).is_ref() || is_fn;
        let raw_null = unsafe { raw.r.is_null() };
        let v = if !is_cell_repr || raw_null {
            raw
        } else {
            self.heap.retain(raw);
            raw
        };
        let c = self.heap.alloc_record_zeroed(ty, 1)?;
        if let CellData::Record { fields } = &cell_of(c).data {
            fields.borrow_mut().set(0, v);
        }
        let old = self.cursor.cur.regs[dst as usize];
        self.cursor.cur.regs[dst as usize] = c;
        if self.is_ref(ty) {
            self.heap.release(old);
        }
        Ok(())
    }

    /// `MakeRecord` — fused record literal (one alloc, all fields written).
    #[inline(always)]
    pub(in crate::engine) fn op_make_record(
        &mut self,
        dst: Reg,
        ty: TypeId,
        argv_off: u32,
        argc: u16,
    ) -> Result<(), Trap> {
        let prog = Rc::clone(&self.prog);
        let vals = self.cur_argv(&prog, argv_off, argc);
        let c = self.heap.alloc_record_zeroed(ty, vals.len())?;
        if let CellData::Record { fields } = &cell_of(c).data {
            let mut fb = fields.borrow_mut();
            for &i in &self.image.data_ref_fields[ty.scope_id() as usize][ty.local_id() as usize] {
                let v = self.cursor.cur.regs[vals[i as usize] as usize];
                self.heap.retain(v);
            }
            for (i, &vre) in vals.iter().enumerate() {
                fb.set(i, self.cursor.cur.regs[vre as usize]);
            }
        }
        let old = self.cursor.cur.regs[dst as usize];
        self.cursor.cur.regs[dst as usize] = c;
        self.heap.release(old);
        Ok(())
    }

    /// `DecodeUtf8` — `decode_utf8(b) -> (?str, ?str)`: the STRICT
    /// decode with an error channel. Success is `(Some str, nil)`;
    /// failure is `(nil, "invalid UTF-8 at octet {i}")` where i is the
    /// 0-based index of the first offending octet (`valid_up_to`) —
    /// exactly one leg non-nil, never both, never neither. `ty` is the
    /// tuple's own id; the legs are its `?str` fields, minted the way
    /// the `MakeOpt`/`MakeRecord` runtime halves do — a Some leg is the
    /// opt box, a nil leg is the bare NULL slot (a true nil, the
    /// `WeakUpgrade` law, never a box containing nil).
    pub(in crate::engine) fn op_decode_utf8(
        &mut self,
        dst: Reg,
        src: Reg,
        ty: TypeId,
    ) -> Result<(), Trap> {
        // the bytes read-through: an owned u8 array or a window over one
        // (the view read-through law — the same shape `is_bytes_cell`
        // checks beside the bytes natives)
        use crate::heap::ArrKind;
        let cell = cell_of(self.reg(src));
        let bytes_ok = match &cell.data {
            CellData::Array { items, .. } => items.borrow().kind == ArrKind::U8,
            CellData::ArrView { parent, .. } => match &cell_of(*parent).data {
                CellData::Array { items, .. } => items.borrow().kind == ArrKind::U8,
                _ => false,
            },
            _ => false,
        };
        if !bytes_ok {
            return Err(Trap::new(TrapKind::Invalid, "decode on non-bytes"));
        }
        let bytes = cell.bytes_copy();
        // the two legs' `?str` ids — the tuple's own field types
        let (leg0, leg1) = match self.prog.types.kind(ty) {
            TyKind::Struct { fields } if fields.len() == 2 => (fields[0].ty, fields[1].ty),
            _ => return Err(Trap::new(TrapKind::Invalid, "decode on a non-pair type")),
        };
        let (str_leg, err_leg) = match String::from_utf8(bytes) {
            Ok(s) => {
                let sv = self.heap.alloc_str(s)?;
                self.heap.retain(sv); // the opt box's field handle
                let ok = self.heap.alloc_opt_value(leg0, sv)?;
                self.heap.release(sv); // the creator handle goes
                (Some(ok), None)
            }
            Err(e) => {
                let msg = format!("invalid UTF-8 at octet {}", e.utf8_error().valid_up_to());
                let ev = self.heap.alloc_str(msg)?;
                self.heap.retain(ev); // the opt box's field handle
                let err = self.heap.alloc_opt_value(leg1, ev)?;
                self.heap.release(ev); // the creator handle goes
                (None, Some(err))
            }
        };
        let tuple = self.heap.alloc_record_zeroed(ty, 2)?;
        if let CellData::Record { fields } = &cell_of(tuple).data {
            let mut fb = fields.borrow_mut();
            match (str_leg, err_leg) {
                // the leg cell's creator handle transfers to the tuple's
                // field: retain (the field's own reference), store, drop
                // the mint handle
                (Some(ok), None) => {
                    self.heap.retain(ok);
                    fb.set(0, ok);
                    self.heap.release(ok);
                    fb.set(1, Slot::null());
                }
                (None, Some(err)) => {
                    fb.set(0, Slot::null());
                    self.heap.retain(err);
                    fb.set(1, err);
                    self.heap.release(err);
                }
                _ => unreachable!("exactly one leg is non-nil"),
            }
        }
        let old = self.cursor.cur.regs[dst as usize];
        self.cursor.cur.regs[dst as usize] = tuple;
        self.heap.release(old);
        Ok(())
    }
}
