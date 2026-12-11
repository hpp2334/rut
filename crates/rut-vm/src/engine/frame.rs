//! The frame machine: the saved-frame stack, the swappable interpreter
//! cursor, the register-file pool, entry, and the one `Ret` body.
//!
//! `do_ret` releases the returning frame's reference-typed registers (the
//! destructors), transfers the pending root reference once, and either
//! lands the value in the caller's dst or answers it as the root result.

use super::*;

pub(super) struct SavedFrame {
    pub(super) func: u32,
    pub(super) pc: u32,
    pub(super) regs: Vec<Slot>,
    pub(super) ret_dst: Option<Reg>,
}

/// The full interpreter cursor, swappable for a re-entrant `vm.call`
/// (a host fn may call back into rut). The outer frame's
/// registers and frame stack are stashed while the nested call runs on a
/// fresh stack; both Ok and Trap restore the outer cursor exactly, so a
/// propagated nested trap leaves the outer frame resumable.
pub(super) struct InterpCursor {
    pub(super) frames: Vec<SavedFrame>,
    pub(super) func: u32,
    pub(super) pc: u32,
    pub(super) regs: Vec<Slot>,
    pub(super) ret_dst: Option<Reg>,
}

impl Vm {
    /// Take a zeroed register file from the pool (or allocate one).
    pub(super) fn take_regs(&mut self, n: usize) -> Vec<Slot> {
        match self.reg_pool.pop() {
            Some(mut v) => {
                v.resize(n, Slot::int(0));
                v
            }
            None => vec![Slot::int(0); n],
        }
    }

    /// Return a frame's register file to the pool (values are released by
    /// the caller first; slots are plain 8-byte words, so clearing is safe).
    pub(super) fn put_regs(&mut self, mut v: Vec<Slot>) {
        const REG_POOL_MAX: usize = 64;
        if self.reg_pool.len() < REG_POOL_MAX {
            v.clear();
            self.reg_pool.push(v);
        }
    }

    pub(super) fn enter(&mut self, func: u32, regs: Vec<Slot>, ret_dst: Option<Reg>) {
        // save current frame if there is one
        if self.running {
            self.frames.push(SavedFrame {
                func: self.cur_func,
                pc: self.cur_pc,
                regs: std::mem::take(&mut self.cur_regs),
                ret_dst: self.cur_ret_dst,
            });
        }
        self.cur_func = func;
        self.cur_pc = 0;
        self.cur_regs = regs;
        self.cur_ret_dst = ret_dst;
        self.running = true;
    }

    /// Execute `Ret`: returns the root answer if this was the root frame.
    pub(super) fn do_ret(&mut self, val: Slot) -> Option<RootRet> {
        let ret_ty = self.prog.funcs[self.cur_func as usize].ret;
        let func = self.cur_func;
        let dst = self.cur_ret_dst;
        let is_ref = self.is_ref(ret_ty);
        // retain ONCE for the pending transfer to the caller — the frame
        // release below drops the callee register's own reference
        if is_ref {
            self.heap.retain(val);
        }
        // release the active frame's registers (destructors)
        let regs = std::mem::take(&mut self.cur_regs);
        for &i in &self.image.ref_regs[func as usize] {
            self.heap.release(regs[i as usize]);
        }
        self.put_regs(regs);
        match self.frames.pop() {
            Some(f) => {
                self.cur_func = f.func;
                self.cur_pc = f.pc;
                self.cur_regs = f.regs;
                self.cur_ret_dst = f.ret_dst;
                if let Some(d) = dst {
                    // the dst register takes ownership of the pending ref
                    let old = self.cur_regs[d as usize];
                    self.cur_regs[d as usize] = val;
                    let dty = self.regs_ty(d);
                    if self.is_ref(dty) {
                        self.heap.release(old);
                    }
                } else if is_ref {
                    // value discarded — consume the pending ref
                    self.heap.release(val);
                }
                None
            }
            None => {
                self.running = false;
                // the dispatch lane's raw capture: the ret slot
                // transfers as-is (the pending reference rides with
                // it — never released here), and the caller reads it
                // through `root_ret_slot`
                if self.root_ret_raw {
                    self.root_ret_slot = Some(val);
                    return Some(RootRet::Captured);
                }
                // the caller owns the pending reference (the caller-
                // release law): decode nothing here
                Some(RootRet::Value {
                    slot: val,
                    ty: ret_ty,
                })
            }
        }
    }
}
