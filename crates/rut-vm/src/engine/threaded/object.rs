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
        // its payload slot (mirror of the step-dispatch op_getf). A store
        // slot at P2 — the tag routes BEFORE any cell deref.
        if crate::heap::store::is_entry(s) {
            let entry = crate::heap::store::store_entry(s).unwrap();
            let v = match (&entry.e, field) {
                (crate::heap::store::OpaqueEntry::Rut(r), 0) => r.slot,
                _ => return Err(Trap::new(TrapKind::Invalid, "getf on non-record")),
            };
            let old = unsafe { *regs.add(*dst as usize) };
            unsafe { *regs.add(*dst as usize) = v };
            if repr.is_ref() {
                self.heap.retain(v);
                self.heap.release(old);
            }
            return Ok(Flow::Next(pc + 1));
        }
        let cell = cell_of(s);
        let v = match &cell.data {
            CellData::Record { fields } => fields
                .borrow()
                .get(*field as usize)
                .ok_or_else(|| Trap::new(TrapKind::Invalid, "field index out of range"))?,
            _ => return Err(Trap::new(TrapKind::Invalid, "getf on non-record")),
        };
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = v };
        if repr.is_ref() {
            self.heap.retain(v);
            self.heap.release(old);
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
        // a store slot is never a record (defensive, the same trap the old
        // box cells hit) — check the tag BEFORE any cell deref
        if crate::heap::store::is_entry(raw) {
            return Err(Trap::new(TrapKind::Invalid, "setf on non-record"));
        }
        let cell = cell_of(raw);
        let v = unsafe { *regs.add(*val as usize) };
        let old = match &cell.data {
            CellData::Record { fields } => fields
                .borrow_mut()
                .set(*field as usize, v)
                .ok_or_else(|| Trap::new(TrapKind::Invalid, "field index out of range"))?,
            _ => return Err(Trap::new(TrapKind::Invalid, "setf on non-record")),
        };
        if repr.is_ref() {
            self.heap.retain(v);
            self.heap.release(old);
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
        let prog = Rc::clone(&self.prog);
        let table = &prog.funcs[self.top_rut().func as usize].labels
            [*table_off as usize..*table_off as usize + *count as usize];
        let raw = unsafe { *regs.add(*idx as usize) };
        // null names no member: the default arm
        let m = if unsafe { raw.r.is_null() } {
            u32::MAX as usize
        } else {
            cell_of(raw).as_enum_member().unwrap_or(u32::MAX) as usize
        };
        Ok(Flow::Next(table.get(m).copied().unwrap_or(*default)))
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
        // the threaded twin of step.rs's NewCell arm — a frame is a
        // record cell, zeroed exactly like a struct
        let n = match self.prog.types.kind(*ty) {
            TyKind::Struct { fields } | TyKind::AsyncFrame { fields, .. } => fields.len(),
            _ => 0,
        };
        let c = self.heap.alloc_record_zeroed(*ty, n)?;
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = c };
        self.heap.release(old);
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_makerecord(
        &mut self,
        op: &Op,
        _regs: *mut Slot,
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
        self.op_make_record(*dst, *ty, *argv_off, *argc)?;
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
        let v = self
            .heap
            .own(unsafe { *regs.add(*src as usize) }, *ty, &self.prog.types)?;
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = v };
        if self.is_ref(*ty) {
            self.heap.release(old);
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
        let c = self.heap.enum_member(*ty, *member)?;
        self.heap.retain(c);
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = c };
        self.heap.release(old);
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_tidof(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::TidOf { dst, obj } = op else {
            unreachable_op!("op_tidof: unexpected op")
        };
        // host payload boxes report the sentinel — see the step.rs TidOf
        let ty = self.tid_ty(unsafe { *regs.add(*obj as usize) });
        unsafe { *regs.add(*dst as usize) = Slot::int(ty.as_bits() as i64) };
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
                    self.prog.type_name(val_ty),
                    self.prog.type_name(*ty)
                ),
            ));
        }
        self.move_sum_val(*dst, val, *ty);
        Ok(Flow::Next(pc + 1))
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
            self.heap.retain(v);
        }
        let c = self.heap.alloc_opaque(v, *ty)?;
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = c };
        self.heap.release(old);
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
        let prog = Rc::clone(&self.prog);
        let captures = self.cur_argv(&prog, *argv_off, *argc);
        let caps: Vec<Slot> = captures
            .iter()
            .map(|&c| unsafe { *regs.add(c as usize) })
            .collect();
        let nparams = self.prog.funcs[*func as usize].params.len();
        let cap_tys: Vec<TypeId> = (nparams - caps.len()..nparams)
            .map(|i| self.param_ty(*func, i))
            .collect();
        for (&c, &t) in caps.iter().zip(cap_tys.iter()) {
            if self.is_ref(t) {
                self.heap.retain(c);
            }
        }
        let c = self.heap.alloc_closure(*func, caps)?;
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = c };
        self.heap.release(old);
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
