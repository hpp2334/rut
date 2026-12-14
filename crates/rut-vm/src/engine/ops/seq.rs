//! Array op bodies: element get/set (plain, fused-field, opt-prim), and the
//! array literal. Shared by `step` and the threaded fast path.
use super::*;

impl Vm {
    /// `ArrGet` — the fast path calls this directly, so it must stay small
    /// and inlinable.
    #[inline(always)]
    pub(in crate::engine) fn op_arr_get(
        &mut self,
        dst: Reg,
        arr: Reg,
        idx: Reg,
        repr: Repr,
    ) -> Result<(), Trap> {
        let i = unsafe { self.cursor.cur.regs[idx as usize].i };
        let cell = cell_of(self.cursor.cur.regs[arr as usize]);
        // the primitive-optional store: decode the raw
        // element; non-nil mints a fresh opt VALUE whose reference passes
        // to dst — release the displaced value, retain nothing.
        if let Repr::OptPrim(_) = repr {
            let Some(elem) = opt_elem_ty(cell) else {
                return Err(Trap::new(TrapKind::Invalid, "element get on non-sequence"));
            };
            let v = opt_elem_get(&self.heap, cell, i, elem)?;
            return self.store_dst_ref(dst, v, true);
        }
        // the deref-folded load form: the RAW payload out, nil tag traps
        if let Repr::OptPrimLoad(_) = repr {
            let v = opt_elem_get_load(cell, i)?;
            // dst is a prim register (the payload's own type) — no rc
            self.cursor.cur.regs[dst as usize] = v;
            return Ok(());
        }
        let v = seq_get(cell, i)?;
        let old = self.cursor.cur.regs[dst as usize];
        self.cursor.cur.regs[dst as usize] = v;
        if repr.is_ref() {
            self.heap.retain(v);
            self.heap.release(old);
        }
        Ok(())
    }

    /// Store `v` into a ref-typed dst register. `owned = true` marks a value
    /// whose reference the dst TAKES OVER (the fresh opt mint) — only the
    /// displaced value releases; `owned = false` retains first (the shared
    /// handle law).
    #[inline(always)]
    fn store_dst_ref(&mut self, dst: Reg, v: Slot, owned: bool) -> Result<(), Trap> {
        let old = self.cursor.cur.regs[dst as usize];
        self.cursor.cur.regs[dst as usize] = v;
        if !owned {
            self.heap.retain(v);
        }
        self.heap.release(old);
        Ok(())
    }

    /// `ArrSet` — shared by `step` and the `run_loop` fast path.
    #[inline(always)]
    pub(in crate::engine) fn op_arr_set(
        &mut self,
        arr: Reg,
        idx: Reg,
        val: Reg,
        repr: Repr,
    ) -> Result<(), Trap> {
        let i = unsafe { self.cursor.cur.regs[idx as usize].i };
        let cell = cell_of(self.cursor.cur.regs[arr as usize]);
        let v = self.cursor.cur.regs[val as usize];
        // the primitive-optional store: encode into the raw element; no rc
        // on either side (the displaced element is raw bits)
        if let Repr::OptPrim(_) = repr {
            return opt_elem_set(cell, i, v);
        }
        if let Repr::OptPrimRaw(_) = repr {
            return opt_elem_set_raw(cell, i, v);
        }
        let old = match window_sets(cell, i, v) {
            Some(r) => r?,
            None => seq_set(cell, i, v)?,
        };
        if repr.is_ref() {
            self.heap.retain(v);
            self.heap.release(old);
        }
        Ok(())
    }

    /// `ArrGetF` — fused `obj.field[idx]`; the field handle is borrowed, not
    /// retained (the owner record keeps the array alive).
    #[inline(always)]
    pub(in crate::engine) fn op_arr_get_f(
        &mut self,
        dst: Reg,
        obj: Reg,
        field: u32,
        idx: Reg,
        repr: Repr,
    ) -> Result<(), Trap> {
        let i = unsafe { self.cursor.cur.regs[idx as usize].i };
        let obj_cell = cell_of(self.cursor.cur.regs[obj as usize]);
        // the primitive-optional store: resolve the backing (the record's
        // array field, or the window itself), then the same decode/mint law
        // as `op_arr_get`
        if let Repr::OptPrim(_) = repr {
            let arr_cell = f_arr_cell(obj_cell, field)?;
            let Some(elem) = opt_elem_ty(arr_cell) else {
                return Err(Trap::new(TrapKind::Invalid, "element get on non-sequence"));
            };
            let v = opt_elem_get(&self.heap, arr_cell, i, elem)?;
            return self.store_dst_ref(dst, v, true);
        }
        if let Repr::OptPrimLoad(_) = repr {
            let arr_cell = f_arr_cell(obj_cell, field)?;
            let v = opt_elem_get_load(arr_cell, i)?;
            self.cursor.cur.regs[dst as usize] = v; // prim dst — no rc
            return Ok(());
        }
        let v = match &obj_cell.data {
            // the common case: a record field — read its array
            CellData::Record { fields } => {
                let arr = fields
                    .borrow()
                    .get(field as usize)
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
        let old = self.cursor.cur.regs[dst as usize];
        self.cursor.cur.regs[dst as usize] = v;
        if repr.is_ref() {
            self.heap.retain(v);
            self.heap.release(old);
        }
        Ok(())
    }

    /// `ArrSetF` — fused `obj.field[idx] = val`; field borrowed.
    #[inline(always)]
    pub(in crate::engine) fn op_arr_set_f(
        &mut self,
        obj: Reg,
        field: u32,
        idx: Reg,
        val: Reg,
        repr: Repr,
    ) -> Result<(), Trap> {
        let i = unsafe { self.cursor.cur.regs[idx as usize].i };
        let v = self.cursor.cur.regs[val as usize];
        let obj_cell = cell_of(self.cursor.cur.regs[obj as usize]);
        // the primitive-optional store: encode; no rc on either side
        if let Repr::OptPrim(_) = repr {
            let arr_cell = f_arr_cell(obj_cell, field)?;
            return opt_elem_set(arr_cell, i, v);
        }
        if let Repr::OptPrimRaw(_) = repr {
            let arr_cell = f_arr_cell(obj_cell, field)?;
            return opt_elem_set_raw(arr_cell, i, v);
        }
        let old = match &obj_cell.data {
            // the common case: a record field — write its array
            CellData::Record { fields } => {
                let arr = fields
                    .borrow()
                    .get(field as usize)
                    .ok_or_else(|| Trap::new(TrapKind::Invalid, "field index out of range"))?;
                seq_set(cell_of(arr), i, v)?
            }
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
        Ok(())
    }

    /// `ArrLit` — shared by `step` and the `run_loop` fast path.
    #[inline(always)]
    pub(in crate::engine) fn op_arr_lit(
        &mut self,
        dst: Reg,
        ty: TypeId,
        argv_off: u32,
        argc: u16,
    ) -> Result<(), Trap> {
        let prog = Rc::clone(&self.prog);
        let elems = self.cur_argv(&prog, argv_off, argc);
        let elem = match self.prog.types.kind(ty) {
            TyKind::Array { elem } => *elem,
            _ => TY_ANY,
        };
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
        if elem != TY_ANY
            && self.image.type_repr[elem.scope_id() as usize][elem.local_id() as usize].is_ref()
        {
            for &e in elems {
                let v = self.cursor.cur.regs[e as usize];
                self.heap.retain(v);
            }
        }
        let vals: Vec<Slot> = elems
            .iter()
            .map(|&e| self.cursor.cur.regs[e as usize])
            .collect();
        let c = self.heap.alloc_array(elem, vals, &self.prog.types)?;
        let old = self.cursor.cur.regs[dst as usize];
        self.cursor.cur.regs[dst as usize] = c;
        self.heap.release(old);
        Ok(())
    }
}
