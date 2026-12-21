//! Threaded object bodies: record fields, cell/record/enum mints, the ref
//! tests, boxes, closures, and the panic/branch-table ops.
use super::*;

impl Vm {
    pub(super) unsafe fn t_getf(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::GetF {
            dst,
            obj,
            field,
            repr,
        } = op
        else {
            unreachable_op!("op_getf: unexpected op")
        };
        let s = unsafe { *regs.add(*obj as usize) };
        if unsafe { s.r.is_null() } {
            return Err(Trap::new(TrapKind::NilDeref, "nil dereference"));
        }
        // the downcast ALIAS handoff (refval-round2): the `?T`
        // result IS the opaque box — the nullable deref (field 0) reads
        // its payload through the ONE reader (`opt_payload`, L4b; the
        // Rut entry answers its held slot — the alias). A store
        // slot at P2 — the tag routes BEFORE any cell deref.
        if crate::heap::store::is_entry(s) {
            // the compiler guarantees the field is the payload slot (0);
            // the ONE reader answers a Rut entry's held slot
            let v = opt_payload(s)?;
            let old = unsafe { *regs.add(*dst as usize) };
            unsafe { *regs.add(*dst as usize) = v };
            if repr.is_ref() {
                self.heap().retain(v);
                self.heap().release(old);
            }
            return Ok(Flow::Next(pc + 1));
        }
        let cell = cell_of(s);
        let CellData::Record { fields } = &cell.data else {
            unreachable!("GetF: obj is a record (compiler-guaranteed)")
        };
        let v = fields
            .borrow()
            .get(*field as usize)
            .ok_or_else(|| Trap::new(TrapKind::Invalid, "field index out of range"))?;
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = v };
        if repr.is_ref() {
            self.heap().retain(v);
            self.heap().release(old);
        }
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_setf(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::SetF {
            obj,
            field,
            val,
            repr,
        } = op
        else {
            unreachable_op!("op_setf: unexpected op")
        };
        let raw = unsafe { *regs.add(*obj as usize) };
        if unsafe { raw.r.is_null() } {
            return Err(Trap::new(TrapKind::NilDeref, "nil dereference"));
        }
        let cell = cell_of(raw);
        let v = unsafe { *regs.add(*val as usize) };
        let CellData::Record { fields } = &cell.data else {
            unreachable!("SetF: obj is a record (compiler-guaranteed)")
        };
        let old = fields
            .borrow_mut()
            .set(*field as usize, v)
            .ok_or_else(|| Trap::new(TrapKind::Invalid, "field index out of range"))?;
        if repr.is_ref() {
            self.heap().retain(v);
            self.heap().release(old);
        }
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_refeq(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::RefEq { eq, dst, a, b } = op else {
            unreachable_op!("op_refeq: unexpected op")
        };
        let v = Slot::same_ref(unsafe { *regs.add(*a as usize) }, unsafe {
            *regs.add(*b as usize)
        }) == *eq;
        unsafe { *regs.add(*dst as usize) = Slot::bool(v) };
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_optcmp(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::OptCmp { eq, dst, a, b, law } = op else {
            unreachable_op!("op_optcmp: unexpected op")
        };
        let x = unsafe { *regs.add(*a as usize) };
        let y = unsafe { *regs.add(*b as usize) };
        let v = self.opt_cmp(x, y, *law)?;
        unsafe { *regs.add(*dst as usize) = Slot::bool(v == *eq) };
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_brtable(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        _pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::BrTable {
            idx,
            table_off,
            count,
            default,
        } = op
        else {
            unreachable_op!("op_brtable: unexpected op")
        };
        let prog = self.code().program_rc();
        let table = &prog.funcs[self.top_rut().func as usize].labels
            [*table_off as usize..*table_off as usize + *count as usize];
        let raw = unsafe { *regs.add(*idx as usize) };
        // null names no member: the default arm (the async weave retires
        // a frame by nulling its state field — a re-drive lands here)
        Ok(Flow::Next(if unsafe { raw.r.is_null() } {
            *default
        } else {
            let Some(member) = cell_of(raw).as_enum_member() else {
                unreachable!("BrTable: the register is the checkpoint enum (compiler-guaranteed)")
            };
            table[member as usize]
        }))
    }

    pub(super) unsafe fn t_newcell(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::NewCell { dst, ty } = op else {
            unreachable_op!("op_newcell: unexpected op")
        };
        // a frame is a record cell, zeroed exactly like a struct
        let (TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. }) =
            self.code().program().types.kind(*ty)
        else {
            unreachable!("NewCell over a non-record type (compiler-guaranteed)")
        };
        let c = self.heap().alloc_record_zeroed(*ty, fields.len())?;
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = c };
        self.heap().release(old);
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_makerecord(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::MakeRecord {
            dst,
            ty,
            argv_off,
            argc,
        } = op
        else {
            unreachable_op!("op_makerecord: unexpected op")
        };
        let prog = self.code().program_rc();
        let vals = self.cur_argv(&prog, *argv_off, *argc);
        let c = self.heap().alloc_record_zeroed(*ty, vals.len())?;
        if let CellData::Record { fields } = &cell_of(c).data {
            let mut fb = fields.borrow_mut();
            for &i in self.code().data_ref_fields(*ty) {
                let v = unsafe { *regs.add(vals[i as usize] as usize) };
                self.heap().retain(v);
            }
            for (i, &vre) in vals.iter().enumerate() {
                let v = unsafe { *regs.add(vre as usize) };
                fb.set(i, v);
            }
        }
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = c };
        self.heap().release(old);
        Ok(Flow::Next(pc + 1))
    }

    /// `MakeOpt` — box `v` into a fresh one-slot cell (the `T → ?T`
    /// coercion). The box ALIASES `v`'s cell — sharing, never a copy;
    /// primitives/`nil` copy the bits. `ty` is the nullable's own type.
    #[inline(always)]
    pub(crate) unsafe fn t_makeopt(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::MakeOpt { dst, src, ty } = op else {
            unreachable_op!("op_makeopt: unexpected op")
        };
        let raw = unsafe { *regs.add(*src as usize) };
        let elem = match self.code().program().types.kind(*ty) {
            TyKind::Opt { elem } => *elem,
            _ => unreachable!("MakeOpt on a non-nullable type"),
        };
        // the box aliases the payload's cell: a cell-repr
        // element (or an `fn` value, whose slot is the closure cell)
        // retains the handle — a window box references its window too
        //. Primitives/`nil` copy the bits.
        let is_fn = matches!(self.code().program().types.kind(elem), TyKind::Fn { .. });
        let is_cell_repr = self.code().program().types.repr_of(elem).is_ref() || is_fn;
        let raw_null = unsafe { raw.r.is_null() };
        let v = if !is_cell_repr || raw_null {
            raw
        } else {
            self.heap().retain(raw);
            raw
        };
        let c = self.heap().alloc_record_zeroed(*ty, 1)?;
        if let CellData::Record { fields } = &cell_of(c).data {
            fields.borrow_mut().set(0, v);
        }
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = c };
        if self.is_ref(*ty) {
            self.heap().release(old);
        }
        Ok(Flow::Next(pc + 1))
    }

    /// `DecodeUtf8` — `decode_utf8(b) -> (?str, ?str)`: the STRICT
    /// decode with an error channel. Success is `(Some str, nil)`;
    /// failure is `(nil, "invalid UTF-8 at octet {i}")` where i is the
    /// 0-based index of the first offending octet (`valid_up_to`) —
    /// exactly one leg non-nil, never both, never neither. `ty` is the
    /// tuple's own id; the legs are its `?str` fields, minted the way
    /// the `MakeOpt`/`MakeRecord` runtime halves do — a Some leg is the
    /// opt box, a nil leg is the bare NULL slot (a true nil, the
    /// nil law, never a box containing nil).
    pub(super) unsafe fn t_decodeutf8(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::DecodeUtf8 { dst, src, ty } = op else {
            unreachable_op!("op_decodeutf8: unexpected op")
        };
        // the bytes read-through: the register's static type is the
        // `bytes` spelling — a u8 array cell; the read goes through its
        // window
        let cell = cell_of(unsafe { *regs.add(*src as usize) });
        let bytes = cell.bytes_copy();
        // the two legs' `?str` ids — the tuple's own field types
        let (leg0, leg1) = match self.code().program().types.kind(*ty) {
            TyKind::Struct { fields } if fields.len() == 2 => (fields[0].ty, fields[1].ty),
            _ => unreachable!("decode on a non-pair type (compiler-guaranteed)"),
        };
        let (str_leg, err_leg) = match String::from_utf8(bytes) {
            Ok(s) => {
                let sv = self.heap().alloc_str(s)?;
                self.heap().retain(sv); // the opt box's field handle
                let ok = self.heap().alloc_opt_value(leg0, sv)?;
                self.heap().release(sv); // the creator handle goes
                (Some(ok), None)
            }
            Err(e) => {
                let msg = format!("invalid UTF-8 at octet {}", e.utf8_error().valid_up_to());
                let ev = self.heap().alloc_str(msg)?;
                self.heap().retain(ev); // the opt box's field handle
                let err = self.heap().alloc_opt_value(leg1, ev)?;
                self.heap().release(ev); // the creator handle goes
                (None, Some(err))
            }
        };
        let tuple = self.heap().alloc_record_zeroed(*ty, 2)?;
        if let CellData::Record { fields } = &cell_of(tuple).data {
            let mut fb = fields.borrow_mut();
            match (str_leg, err_leg) {
                // the leg cell's creator handle transfers to the tuple's
                // field: retain (the field's own reference), store, drop
                // the mint handle
                (Some(ok), None) => {
                    self.heap().retain(ok);
                    fb.set(0, ok);
                    self.heap().release(ok);
                    fb.set(1, Slot::null());
                }
                (None, Some(err)) => {
                    fb.set(0, Slot::null());
                    self.heap().retain(err);
                    fb.set(1, err);
                    self.heap().release(err);
                }
                _ => unreachable!("exactly one leg is non-nil"),
            }
        }
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = tuple };
        self.heap().release(old);
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_own(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::Own { dst, src, ty } = op else {
            unreachable_op!("op_own: unexpected op")
        };
        let v = self.heap().own(
            unsafe { *regs.add(*src as usize) },
            *ty,
            &self.code().program().types,
        )?;
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = v };
        if self.is_ref(*ty) {
            self.heap().release(old);
        }
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_enumnew(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::EnumNew { dst, ty, member } = op else {
            unreachable_op!("op_enumnew: unexpected op")
        };
        let c = self.heap().enum_member(*ty, *member)?;
        self.heap().retain(c);
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = c };
        self.heap().release(old);
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_holds(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::Holds { dst, obj, ty } = op else {
            unreachable_op!("op_holds: unexpected op")
        };
        let s = unsafe { *regs.add(*obj as usize) };
        let holds = match crate::heap::store::store_entry(s) {
            None if unsafe { s.r.is_null() } => false, // a nil box holds nothing
            None => unreachable!("Holds: the register holds a box (compiler-guaranteed)"),
            Some(e) => match &e.e {
                crate::heap::store::OpaqueEntry::Rut(r) => r.val_ty == *ty,
                // rut cannot know a host payload's type — the box holds no rut value
                crate::heap::store::OpaqueEntry::Host(_) => false,
            },
        };
        unsafe { *regs.add(*dst as usize) = Slot::bool(holds) };
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_unbox(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::Unbox { dst, box_, ty } = op else {
            unreachable_op!("op_unbox: unexpected op")
        };
        let b = unsafe { *regs.add(*box_ as usize) };
        let rut = crate::heap::store::store_entry(b).and_then(|e| match &e.e {
            crate::heap::store::OpaqueEntry::Rut(r) => Some((r.slot, r.val_ty)),
            crate::heap::store::OpaqueEntry::Host(_) => None,
        });
        let Some((val, val_ty)) = rut else {
            return Err(Trap::new(
                TrapKind::BadUnbox,
                "unbox on a non-box slot — a host-payload box has no rut type to recover",
            ));
        };
        if val_ty != *ty {
            return Err(Trap::new(
                TrapKind::BadUnbox,
                format!(
                    "unbox type mismatch: the box holds `{}`, `{}` was recovered — the erasure's inverse needs the sealed type",
                    self.code().program().type_name(val_ty),
                    self.code().program().type_name(*ty)
                ),
            ));
        }
        self.move_sum_val(regs, *dst, val, *ty);
        Ok(Flow::Next(pc + 1))
    }

    /// move a sum payload into dst with ref discipline, through the raw
    /// register window
    fn move_sum_val(&mut self, regs: *mut Slot, dst: Reg, val: Slot, ty: TypeId) {
        let old = unsafe { *regs.add(dst as usize) };
        unsafe { *regs.add(dst as usize) = val };
        if self.is_ref(ty) {
            self.heap().retain(val);
            self.heap().release(old);
        }
    }

    pub(super) unsafe fn t_box(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::Box { dst, val, ty } = op else {
            unreachable_op!("op_box: unexpected op")
        };
        let v = unsafe { *regs.add(*val as usize) };
        if self.is_ref(*ty) {
            self.heap().retain(v);
        }
        let c = self.heap().alloc_opaque(v, *ty)?;
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = c };
        self.heap().release(old);
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_makeclosure(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::MakeClosure {
            dst,
            func,
            argv_off,
            argc,
        } = op
        else {
            unreachable_op!("op_makeclosure: unexpected op")
        };
        let prog = self.code().program_rc();
        let captures = self.cur_argv(&prog, *argv_off, *argc);
        let caps: Vec<Slot> = captures
            .iter()
            .map(|&c| unsafe { *regs.add(c as usize) })
            .collect();
        let nparams = self.code().program().funcs[*func as usize].params.len();
        let cap_tys: Vec<TypeId> = (nparams - caps.len()..nparams)
            .map(|i| self.param_ty(*func, i))
            .collect();
        for (&c, &t) in caps.iter().zip(cap_tys.iter()) {
            if self.is_ref(t) {
                self.heap().retain(c);
            }
        }
        let c = self.heap().alloc_closure(*func, caps)?;
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = c };
        self.heap().release(old);
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_panic(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        _pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::Panic { msg } = op else {
            unreachable_op!("op_panic: unexpected op")
        };
        let m = cell_of(unsafe { *regs.add(*msg as usize) })
            .as_str()
            .to_string();
        Err(Trap::new(TrapKind::Panic, m))
    }
}
