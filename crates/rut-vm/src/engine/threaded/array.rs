//! Threaded array bodies: element reads/writes (plain, fused-field,
//! opt-prim), the array literal/new, and array content compare.
use super::*;
use rut_ir::types::ElemRepr;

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
        match repr {
            // the `[?p]` raw store, value form: decode; non-nil mints a
            // fresh opt VALUE whose reference dst takes over
            ElemRepr::OptValue(_) => {
                let elem = opt_elem_ty(cell);
                let v = opt_elem_get(self.heap(), cell, i, elem)?;
                let old = unsafe { *regs.add(*dst as usize) };
                unsafe { *regs.add(*dst as usize) = v };
                self.heap().release(old); // no retain — the mint's rc is dst's
                Ok(Flow::Next(pc + 1))
            }
            // the `[?p]` raw store, raw form: the RAW payload out, nil tag
            // traps — dst is a prim register, no rc
            ElemRepr::OptRaw(_) => {
                let v = opt_elem_get_load(cell, i)?;
                unsafe { *regs.add(*dst as usize) = v }; // prim dst — no rc
                Ok(Flow::Next(pc + 1))
            }
            // an ordinary backing: the element as a slot of its own repr
            ElemRepr::Plain(r) => {
                let v = seq_get(cell, i)?;
                let old = unsafe { *regs.add(*dst as usize) };
                unsafe { *regs.add(*dst as usize) = v };
                if r.is_ref() {
                    self.heap().retain(v);
                    self.heap().release(old);
                }
                Ok(Flow::Next(pc + 1))
            }
        }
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
        match repr {
            // the `[?p]` raw store, value form: encode; no rc on either side
            ElemRepr::OptValue(_) => {
                opt_elem_set(self.heap(), cell, i, v).map(|_| Flow::Next(pc + 1))
            }
            // the `[?p]` raw store, raw form: store the RAW payload; no rc on
            // either side
            ElemRepr::OptRaw(_) => {
                opt_elem_set_raw(self.heap(), cell, i, v).map(|_| Flow::Next(pc + 1))
            }
            // an ordinary backing: the element as a slot of its own repr
            ElemRepr::Plain(r) => {
                let old = seq_set(self.heap(), cell, i, v)?;
                if r.is_ref() {
                    self.heap().retain(v);
                    self.heap().release(old);
                }
                Ok(Flow::Next(pc + 1))
            }
        }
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
        match repr {
            // the `[?p]` raw store, value form: resolve the backing, decode
            // and mint the fresh opt VALUE whose reference dst takes over
            ElemRepr::OptValue(_) => {
                let arr_cell = f_arr_cell(obj_cell, *field);
                let elem = opt_elem_ty(arr_cell);
                let v = opt_elem_get(self.heap(), arr_cell, i, elem)?;
                let old = unsafe { *regs.add(*dst as usize) };
                unsafe { *regs.add(*dst as usize) = v };
                self.heap().release(old);
                Ok(Flow::Next(pc + 1))
            }
            // the `[?p]` raw store, raw form: the RAW payload out, nil tag
            // traps — dst is a prim register, no rc
            ElemRepr::OptRaw(_) => {
                let arr_cell = f_arr_cell(obj_cell, *field);
                let v = opt_elem_get_load(arr_cell, i)?;
                unsafe { *regs.add(*dst as usize) = v };
                Ok(Flow::Next(pc + 1))
            }
            // an ordinary backing: the element as a slot of its own repr
            ElemRepr::Plain(r) => {
                let arr_cell = f_arr_cell(obj_cell, *field);
                let v = seq_get(arr_cell, i)?;
                let old = unsafe { *regs.add(*dst as usize) };
                unsafe { *regs.add(*dst as usize) = v };
                if r.is_ref() {
                    self.heap().retain(v);
                    self.heap().release(old);
                }
                Ok(Flow::Next(pc + 1))
            }
        }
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
        match repr {
            // the `[?p]` raw store, value form: encode; no rc on either side
            ElemRepr::OptValue(_) => {
                let arr_cell = f_arr_cell(obj_cell, *field);
                opt_elem_set(self.heap(), arr_cell, i, v).map(|_| Flow::Next(pc + 1))
            }
            // the `[?p]` raw store, raw form: store the RAW payload; no rc on
            // either side
            ElemRepr::OptRaw(_) => {
                let arr_cell = f_arr_cell(obj_cell, *field);
                opt_elem_set_raw(self.heap(), arr_cell, i, v).map(|_| Flow::Next(pc + 1))
            }
            // an ordinary backing: the element as a slot of its own repr
            ElemRepr::Plain(r) => {
                let arr_cell = f_arr_cell(obj_cell, *field);
                let old = seq_set(self.heap(), arr_cell, i, v)?;
                if r.is_ref() {
                    self.heap().retain(v);
                    self.heap().release(old);
                }
                Ok(Flow::Next(pc + 1))
            }
        }
    }

    pub(super) unsafe fn t_arrnew(
        &mut self,
        op: &Op,
        regs: *mut Slot,
        pc: u32,
    ) -> Result<Flow<RootRet>, Trap> {
        let Op::ArrNew { dst, ty, len } = op else {
            unreachable_op!("op_arrnew: unexpected op")
        };
        let elem = match self.code().program().types.kind(*ty) {
            TyKind::Array { elem } => *elem,
            TyKind::Bytes => rut_ir::types::TY_U8,
            _ => return Err(Trap::new(TrapKind::Invalid, "arrnew on non-array")),
        };
        let n = unsafe { (*regs.add(*len as usize)).i }.max(0) as usize;
        let c = self
            .heap()
            .alloc_array_filled(elem, n, &self.code().program().types)?;
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = c };
        self.heap().release(old);
        Ok(Flow::Next(pc + 1))
    }

    pub(super) unsafe fn t_arrlit(
        &mut self,
        op: &Op,
        regs: *mut Slot,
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
        let prog = self.code().program_rc();
        let elems = self.cur_argv(&prog, *argv_off, *argc);
        let TyKind::Array { elem } = self.code().program().types.kind(*ty) else {
            unreachable!("ArrLit over a non-array type (compiler-guaranteed)")
        };
        let elem = *elem;
        // Ref-valued elements transfer OWNERSHIP to the array: the block
        // stores bare pointers, while the argv registers' references die
        // with this frame (frame-exit release, or an earlier register
        // reuse) — without the retain the elements are freed under the
        // array and any later element read resolves a recycled slot (the
        // mutation-closure misbind family). `ArrSet` keeps the same law;
        // the release walk's element collection (`collect_ref_children`)
        // drops the array's reference at cell death. Opt-prim stores are
        // never ref-typed, and `alloc_array`'s Opt arm still declines the
        // incoming references.
        if self.is_ref(elem) {
            for &e in elems {
                let v = unsafe { *regs.add(e as usize) };
                self.heap().retain(v);
            }
        }
        let vals: Vec<Slot> = elems
            .iter()
            .map(|&e| unsafe { *regs.add(e as usize) })
            .collect();
        let c = self
            .heap()
            .alloc_array(elem, vals, &self.code().program().types)?;
        let old = unsafe { *regs.add(*dst as usize) };
        unsafe { *regs.add(*dst as usize) = c };
        self.heap().release(old);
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
