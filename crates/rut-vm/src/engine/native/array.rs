//! Sequence natives: the heap array's runtime length
//! (`Array<T>.len()` / `bytes_len`), its in-place window, and the
//! growable `[T]` push/pop (the one-sequence law).
use super::*;

impl Vm {
    pub(super) fn nat_arr_len(&mut self, recv: Option<Reg>, dst: Option<Reg>) -> Result<(), Trap> {
        let cell = cell_of(self.reg(recv.unwrap()));
        let n = match &cell.data {
            crate::heap::CellData::Array { items, .. } => items.borrow().len() as i64,
            // a window answers its own length (the view read-through:
            // `w.len()` is the window's, not the parent's — the same
            // law the scalar-field intercept serves array windows)
            crate::heap::CellData::ArrView { len, .. } => *len as i64,
            _ => return Err(Trap::new(TrapKind::Invalid, "len on non-sequence")),
        };
        if let Some(d) = dst {
            self.cursor.cur.regs[d as usize] = Slot::int(n);
        }
        Ok(())
    }

    /// `v.slice(from, to)` — an O(1) window over the backing array
    ///. recv = the backing array cell (or a box/window to
    /// flatten); args = [from, to, live_len]. Bounds are the caller's
    /// LIVE length, not the capacity. The result is an `ArrView` cell —
    /// the caller boxes it as `?[T]`.
    pub(super) fn nat_arr_slice(
        &mut self,
        recv: Option<Reg>,
        args: &[Reg],
        dst: Option<Reg>,
    ) -> Result<(), Trap> {
        let mut parent = self.reg(recv.unwrap());
        let from = unsafe { self.reg(args[0]).i };
        let to = unsafe { self.reg(args[1]).i };
        let mut live = unsafe { self.reg(args[2]).i };
        let mut base: u32 = 0;
        // flatten windows onto the root backing array (view-of-view)
        let root = loop {
            let c = cell_of(parent);
            match &c.data {
                crate::heap::CellData::ArrView {
                    parent: p,
                    off,
                    len,
                } => {
                    base += *off;
                    live = *len as i64;
                    parent = *p;
                }
                crate::heap::CellData::Array { .. } => break parent,
                _ => return Err(Trap::new(TrapKind::Invalid, "slice on non-sequence")),
            }
        };
        if from < 0 || to < from || to > live {
            return Err(Trap::new(
                TrapKind::IndexOutOfBounds,
                format!("slice {from}..{to} out of bounds (len {live})"),
            ));
        }
        let c = self
            .heap
            .alloc_arr_view(root, base + from as u32, (to - from) as u32)?;
        self.store_result(dst, c)?;
        Ok(())
    }

    /// `a.push(v)` — append + grow (the one-sequence law). recv = the
    /// owning array cell, args = [the element], dst = a dead nil temp.
    /// A ref element is retained by the array; the primitive-optional
    /// store holds raw payload bits and retains nothing. Growth is
    /// reserved (charged, `cell.bytes` kept in sync) BEFORE the store,
    /// so `ArrData::push` never grows uncharged.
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
            crate::heap::CellData::ArrView { .. } => {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    "an array view is fixed-length — copy the elements out to grow or shrink",
                ))
            }
            _ => return Err(Trap::new(TrapKind::Invalid, "push on non-sequence")),
        };
        let val = self.reg(args[0]);
        let retain = !matches!(kind, crate::heap::ArrKind::Opt(_)) && self.prog.types.is_ref(elem);
        if retain {
            self.heap.retain(val);
        }
        if let Err(t) = self.heap.array_reserve(slot, len + 1) {
            if retain {
                self.heap.release(val);
            }
            return Err(t);
        }
        if let crate::heap::CellData::Array { items, .. } = &cell.data {
            items.borrow_mut().push(val, self.heap.blocks());
        }
        // the member answers nil; dst is a dead temp
        self.store_result(dst, Slot::null())?;
        Ok(())
    }

    /// `a.pop()` — remove last; empty traps. recv = the owning array
    /// cell, no args, dst = the removed element. A ref element is a
    /// TRANSFER to the caller (no retain, no release of the popped
    /// slot); the primitive-optional store mints a proper `?prim` (its
    /// raw payload bits never masquerade as a cell handle).
    pub(super) fn nat_arr_pop(&mut self, recv: Option<Reg>, dst: Option<Reg>) -> Result<(), Trap> {
        let slot = self.reg(recv.unwrap());
        let cell = cell_of(slot);
        let (elem, kind, len) = match &cell.data {
            crate::heap::CellData::Array { elem, items } => {
                let d = items.borrow();
                (*elem, d.kind, d.len())
            }
            crate::heap::CellData::ArrView { .. } => {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    "an array view is fixed-length — copy the elements out to grow or shrink",
                ))
            }
            _ => return Err(Trap::new(TrapKind::Invalid, "pop on non-sequence")),
        };
        if len == 0 {
            return Err(Trap::new(
                TrapKind::IndexOutOfBounds,
                "pop on an empty array",
            ));
        }
        if matches!(kind, crate::heap::ArrKind::Opt(_)) {
            let v = opt_elem_get(&self.heap, cell, len as i64 - 1, elem)?;
            if let crate::heap::CellData::Array { items, .. } = &cell.data {
                items.borrow_mut().pop();
            }
            return self.store_result(dst, v);
        }
        let v = match &cell.data {
            crate::heap::CellData::Array { items, .. } => {
                items.borrow_mut().pop().expect("non-empty above")
            }
            _ => unreachable!(),
        };
        self.store_result(dst, v)
    }
}
