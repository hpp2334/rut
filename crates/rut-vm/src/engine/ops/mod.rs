//! Object/array/sum/call op bodies shared by `run_loop` and `step`.
//!
//! One file per op family: `seq` (array element reads/writes/literals),
//! `fields` (record fields, weak, opt/record mint, utf8 decode), and `call`
//! (the call crossings). `mod.rs` keeps the shared prelude the families
//! ride: the sum move, the result store, and the nil guard.
use super::*;

mod call;
mod fields;
mod seq;

impl Vm {
    /// move a sum payload into dst with ref discipline
    pub(in crate::engine) fn move_sum_val(&mut self, dst: Reg, val: Slot, ty: TypeId) {
        let old = self.cursor.cur.regs[dst as usize];
        self.cursor.cur.regs[dst as usize] = val;
        if self.is_ref(ty) {
            self.heap.retain(val);
            self.heap.release(old);
        }
    }

    /// `nil` legality: a null slot reaching a dereference is
    /// the `NilDeref` trap — never a silent read.
    #[inline]
    pub(in crate::engine) fn nil_checked(&self, s: Slot) -> Result<Slot, Trap> {
        if unsafe { s.r.is_null() } {
            return Err(Trap::new(TrapKind::NilDeref, "nil dereference"));
        }
        Ok(s)
    }

    pub(in crate::engine) fn store_result(
        &mut self,
        dst: Option<Reg>,
        v: Slot,
    ) -> Result<(), Trap> {
        if let Some(d) = dst {
            let old = self.cursor.cur.regs[d as usize];
            self.cursor.cur.regs[d as usize] = v;
            // store_result is used for freshly minted cells: the register
            // now owns the mint's single reference; release the old ref if
            // the dst register is ref-typed
            let ty = self.regs_ty(d);
            if self.is_ref(ty) {
                self.heap.release(old);
            }
        } else {
            self.heap.release(v);
        }
        Ok(())
    }
}
