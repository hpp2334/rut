//! Threaded array bodies: element reads/writes (plain, fused-field,
//! opt-prim), the array literal/new, and array content compare.
use super::*;

impl Vm {
    pub(super) unsafe fn t_arr_get(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::ArrGet {
            dst,
            arr,
            idx,
            repr,
        } = op
        else {
            unreachable_op!("op_arr_get: unexpected op")
        };
        let i = unsafe { (*regs.add(*idx as usize)).i };
        let cell = cell_of(unsafe { *regs.add(*arr as usize) });
        // the primitive-optional store: decode; non-nil mints
        // a fresh opt VALUE whose reference dst takes over
        if let Repr::OptPrim(_) = repr {
            let Some(elem) = opt_elem_ty(cell) else {
                return Err(Trap::new(TrapKind::Invalid, "element get on non-sequence"));
            };
            let v = opt_elem_get(&self.heap, cell, i, elem)?;
            let old = unsafe { *regs.add(*dst as usize) };
            unsafe { *regs.add(*dst as usize) = v };
            self.heap.release(old); // no retain — the mint's rc is dst's
            return Ok(Flow::Next(pc + 1));
        }
        if let Repr::OptPrimLoad(_) = repr {
            let v = opt_elem_get_load(cell, i)?;
            unsafe { *regs.add(*dst as usize) = v }; // prim dst — no rc
            return Ok(Flow::Next(pc + 1));
        }
        let v = seq_get(cell, i)?;
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = v };
        if repr.is_ref() {
            self.heap.retain(v);
            self.heap.release(old);
        }
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_arr_set(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::ArrSet {
            arr,
            idx,
            val,
            repr,
        } = op
        else {
            unreachable_op!("op_arr_set: unexpected op")
        };
        let i = unsafe { (*regs.add(*idx as usize)).i };
        let cell = cell_of(unsafe { *regs.add(*arr as usize) });
        let v = unsafe { *regs.add(*val as usize) };
        // the primitive-optional store: encode; no rc on either side
        if let Repr::OptPrim(_) = repr {
            return opt_elem_set(cell, i, v).map(|_| Flow::Next(pc + 1));
        }
        if let Repr::OptPrimRaw(_) = repr {
            return opt_elem_set_raw(cell, i, v).map(|_| Flow::Next(pc + 1));
        }
        let old = match window_sets(cell, i, v) {
            Some(r) => r?,
            None => seq_set(cell, i, v)?,
        };
        if repr.is_ref() {
            self.heap.retain(v);
            self.heap.release(old);
        }
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_arr_get_f(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::ArrGetF {
            dst,
            obj,
            field,
            idx,
            repr,
        } = op
        else {
            unreachable_op!("op_arr_get_f: unexpected op")
        };
        let i = unsafe { (*regs.add(*idx as usize)).i };
        let obj_cell = cell_of(unsafe { *regs.add(*obj as usize) });
        // the primitive-optional store: resolve the backing, decode/mint
        if let Repr::OptPrim(_) = repr {
            let arr_cell = f_arr_cell(obj_cell, *field)?;
            let Some(elem) = opt_elem_ty(arr_cell) else {
                return Err(Trap::new(TrapKind::Invalid, "element get on non-sequence"));
            };
            let v = opt_elem_get(&self.heap, arr_cell, i, elem)?;
            let old = unsafe { *regs.add(*dst as usize) };
            unsafe { *regs.add(*dst as usize) = v };
            self.heap.release(old);
            return Ok(Flow::Next(pc + 1));
        }
        if let Repr::OptPrimLoad(_) = repr {
            let arr_cell = f_arr_cell(obj_cell, *field)?;
            let v = opt_elem_get_load(arr_cell, i)?;
            unsafe { *regs.add(*dst as usize) = v };
            return Ok(Flow::Next(pc + 1));
        }
        let v = match &obj_cell.data {
            // the common case: a record field — read its array
            CellData::Record { fields } => {
                let arr = fields
                    .borrow()
                    .get(*field as usize)
                    .ok_or_else(|| Trap::new(TrapKind::Invalid, "field index out of range"))?;
                seq_get(cell_of(arr), i)?
            }
            // a window obj: an ELEMENT read through the window —
            // parent[off + i], bounds vs the window
            CellData::ArrView { .. } => seq_get(obj_cell, i)?,
            _ => {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    "field-array get on non-record",
                ))
            }
        };
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = v };
        if repr.is_ref() {
            self.heap.retain(v);
            self.heap.release(old);
        }
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_arr_set_f(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::ArrSetF {
            obj,
            field,
            idx,
            val,
            repr,
        } = op
        else {
            unreachable_op!("op_arr_set_f: unexpected op")
        };
        let i = unsafe { (*regs.add(*idx as usize)).i };
        let v = unsafe { *regs.add(*val as usize) };
        let obj_cell = cell_of(unsafe { *regs.add(*obj as usize) });
        // the primitive-optional store: encode; no rc on either side
        if let Repr::OptPrim(_) = repr {
            let arr_cell = f_arr_cell(obj_cell, *field)?;
            return opt_elem_set(arr_cell, i, v).map(|_| Flow::Next(pc + 1));
        }
        if let Repr::OptPrimRaw(_) = repr {
            let arr_cell = f_arr_cell(obj_cell, *field)?;
            return opt_elem_set_raw(arr_cell, i, v).map(|_| Flow::Next(pc + 1));
        }
        let old = match &obj_cell.data {
            // the common case: a record field — write its array
            CellData::Record { fields } => {
                let arr = fields
                    .borrow()
                    .get(*field as usize)
                    .ok_or_else(|| Trap::new(TrapKind::Invalid, "field index out of range"))?;
                seq_set(cell_of(arr), i, v)?
            }
            // a window obj: an ELEMENT write through the window —
            // parent[off + i], bounds vs the window
            CellData::ArrView { .. } => seq_set(obj_cell, i, v)?,
            _ => {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    "field-array set on non-record",
                ))
            }
        };
        if repr.is_ref() {
            self.heap.retain(v);
            self.heap.release(old);
        }
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_arrnew(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::ArrNew { dst, ty, len, repr } = op else {
            unreachable_op!("op_arrnew: unexpected op")
        };
        let elem = match self.prog.types.kind(*ty) {
            TyKind::Array { elem } => *elem,
            TyKind::Bytes => rut_core::types::TY_U8,
            _ => return Err(Trap::new(TrapKind::Invalid, "arrnew on non-array")),
        };
        let n = unsafe { (*regs.add(*len as usize)).i }.max(0) as usize;
        let c =
            self.heap
                .alloc_array_filled(elem, n, default_slot_repr(*repr), &self.prog.types)?;
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = c };
        self.heap.release(old);
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_arrlit(
        &mut self,
        op: &Op,
        _regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::ArrLit {
            dst,
            ty,
            argv_off,
            argc,
        } = op
        else {
            unreachable_op!("op_arrlit: unexpected op")
        };
        self.op_arr_lit(*dst, *ty, *argv_off, *argc)?;
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_arraycmp(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::ArrayCmp { eq, dst, a, b } = op else {
            unreachable_op!("op_arraycmp: unexpected op")
        };
        let same = cell_of(unsafe { *regs.add(*a as usize) })
            .array_eq(cell_of(unsafe { *regs.add(*b as usize) }));
        unsafe { *regs.add(*dst as usize) = Slot::bool(same == *eq) };
        Ok(Flow::Next(pc + 1))
    }
}
