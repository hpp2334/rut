//! Sequence natives: the heap array's runtime length
//! (`Array<T>.len()` / `bytes_len`), its slice share, and the
//! growable `[T]` push/pop (the one-sequence law).
use super::*;

impl Vm {
    pub(super) fn nat_arr_len(&mut self, recv: Option<Reg>, dst: Option<Reg>) -> Result<(), Trap> {
        let cell = cell_of(self.reg(recv.unwrap()));
        let n = match &cell.data {
            crate::heap::CellData::Array { items, .. } => items.borrow().len() as i64,
            _ => unreachable!("ArrLen on a non-sequence receiver (compiler-guaranteed)"),
        };
        if let Some(d) = dst {
            self.set_reg(d, Slot::int(n));
        }
        Ok(())
    }

    /// `v.slice(from, to)` — an O(1) share of the backing array's block.
    /// recv = the array cell; args = [from, to, live_len]. Bounds are the
    /// caller's LIVE length, not the capacity. The result is an ordinary
    /// array cell whose window is offset into the same block; a write
    /// copies the window out first.
    pub(super) fn nat_arr_slice(
        &mut self,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let slot = self.reg(recv.unwrap());
        let from = unsafe { self.reg(args[0]).i };
        let to = unsafe { self.reg(args[1]).i };
        let live = unsafe { self.reg(args[2]).i };
        if from < 0 || to < from || to > live {
            return Err(Trap::new(
                TrapKind::IndexOutOfBounds,
                format!("slice {from}..{to} out of bounds (len {live})"),
            ));
        }
        let c = self.heap().alloc_arr_slice(slot, from as u32, to as u32)?;
        self.store_result(dst, c)?;
        Ok(())
    }

    /// `a.push(v)` — append + grow (the one-sequence law). recv = the
    /// owning array cell, args = [the element], dst = a dead nil temp.
    /// A ref element is retained by the array; the primitive-optional
    /// store holds raw payload bits and retains nothing. Growth is
    /// reserved (charged) BEFORE the store, so `ArrData::push` never
    /// grows uncharged; a shared block is copied out first.
    pub(super) fn nat_arr_push(
        &mut self,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let slot = self.reg(recv.unwrap());
        let cell = cell_of(slot);
        let (elem, kind, len) = match &cell.data {
            crate::heap::CellData::Array { elem, items } => {
                let d = items.borrow();
                (*elem, d.kind, d.len())
            }
            _ => unreachable!("ArrPush on a non-array receiver (compiler-guaranteed)"),
        };
        let val = self.reg(args[0]);
        let retain = !matches!(kind, crate::heap::ArrKind::Opt(_))
            && self.code().program().types.is_ref(elem);
        if retain {
            self.heap().retain(val);
        }
        if let Err(t) = self.heap().array_reserve(slot, len + 1) {
            if retain {
                self.heap().release(val);
            }
            return Err(t);
        }
        if let crate::heap::CellData::Array { items, .. } = &cell.data {
            items.borrow_mut().push(val, self.heap().blocks());
        }
        // the member answers nil; dst is a dead temp
        self.store_result(dst, Slot::null())?;
        Ok(())
    }

    /// `a.pop()` — remove last; empty traps. recv = the owning array
    /// cell, no args, dst = the removed element. Bounds are checked
    /// first, then a shared block is copied out (`arr_unshare`) before
    /// the pop. A ref element is a TRANSFER to the caller (no retain, no
    /// release of the popped slot); the primitive-optional store mints a
    /// proper `?prim` (its raw payload bits never masquerade as a cell
    /// handle).
    pub(super) fn nat_arr_pop(&mut self, recv: Option<Reg>, dst: Option<Reg>) -> Result<(), Trap> {
        let slot = self.reg(recv.unwrap());
        let cell = cell_of(slot);
        let (elem, kind, items) = match &cell.data {
            crate::heap::CellData::Array { elem, items } => {
                let d = items.borrow();
                (*elem, d.kind, items)
            }
            _ => unreachable!("ArrPop on a non-array receiver (compiler-guaranteed)"),
        };
        let len = items.borrow().len();
        if len == 0 {
            return Err(Trap::new(
                TrapKind::IndexOutOfBounds,
                "pop on an empty array",
            ));
        }
        self.heap().arr_unshare(cell)?;
        if matches!(kind, crate::heap::ArrKind::Opt(_)) {
            let v = opt_elem_get(self.heap(), cell, len as i64 - 1, elem)?;
            items.borrow_mut().pop();
            return self.store_result(dst, v);
        }
        let v = items.borrow_mut().pop().expect("non-empty above");
        self.store_result(dst, v)
    }
}
