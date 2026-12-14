//! The frame machine: the one `Frame` shape, the `Cursor` it lives in,
//! the register-file pool, entry, the two run doors, and the one `Ret`
//! body.
//!
//! `do_ret` releases the returning frame's reference-typed registers (the
//! destructors), transfers the pending root reference once, and either
//! lands the value in the caller's dst or answers it as the root result.

use super::*;

/// One frame position — the only shape a frame takes. A saved frame on
/// the call stack and the active frame are both this record.
#[derive(Default)]
pub(super) struct Frame {
    pub(super) func: u32,
    pub(super) pc: u32,
    pub(super) regs: Vec<Slot>,
    pub(super) ret_dst: Option<Reg>,
}

/// The frame machine's whole state, in one value: the saved frames, the
/// active frame, and whether one is active. A nested run stashes all of
/// it with `mem::take` and puts all of it back.
#[derive(Default)]
pub(super) struct Cursor {
    pub(super) frames: Vec<Frame>,
    pub(super) cur: Frame,
    pub(super) running: bool,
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
        if self.cursor.running {
            self.cursor
                .frames
                .push(std::mem::take(&mut self.cursor.cur));
        }
        self.cursor.cur = Frame {
            func,
            pc: 0,
            regs,
            ret_dst,
        };
        self.cursor.running = true;
    }

    /// Execute `Ret`: returns the root answer if this was the root frame.
    pub(super) fn do_ret(&mut self, val: Slot) -> Option<RootRet> {
        let ret_ty = self.prog.funcs[self.cursor.cur.func as usize].ret;
        let func = self.cursor.cur.func;
        let dst = self.cursor.cur.ret_dst;
        let is_ref = self.is_ref(ret_ty);
        // retain ONCE for the pending transfer to the caller — the frame
        // release below drops the callee register's own reference
        if is_ref {
            self.heap.retain(val);
        }
        // release the active frame's registers (destructors)
        let regs = std::mem::take(&mut self.cursor.cur.regs);
        for &i in &self.image.ref_regs[func as usize] {
            self.heap.release(regs[i as usize]);
        }
        self.put_regs(regs);
        match self.cursor.frames.pop() {
            Some(f) => {
                self.cursor.cur = f;
                if let Some(d) = dst {
                    // the dst register takes ownership of the pending ref
                    let old = self.cursor.cur.regs[d as usize];
                    self.cursor.cur.regs[d as usize] = val;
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
                self.cursor.running = false;
                // the caller owns the pending reference (the caller-
                // release law): decode nothing here
                Some(RootRet::Value {
                    slot: val,
                    ty: ret_ty,
                })
            }
        }
    }

    /// Enter and run to the root `Ret` — on an IDLE machine only (the
    /// caller's guarantee: `cursor.running` is false).
    pub(super) fn run_idle(&mut self, func: u32, regs: Vec<Slot>) -> Result<RootRet, Trap> {
        self.enter(func, regs, None);
        self.run_loop()
    }

    /// The one nested-entry door: run `func` to its root `Ret` on a clean
    /// frame stack. A running machine hands its whole cursor over and gets
    /// it back whether the callee returns or traps — a propagated nested
    /// trap keeps the outer frame resumable (resuming re-runs the host fn
    /// from its op). Queued `dispose` calls drain before the restore. The
    /// answer follows `RootRet`: a ref answer's pending reference is the
    /// caller's.
    pub(super) fn run_to_root(&mut self, func: u32, regs: Vec<Slot>) -> Result<RootRet, Trap> {
        if !self.cursor.running {
            let r = self.run_idle(func, regs);
            return self.drain_disposal(r);
        }
        let outer = std::mem::take(&mut self.cursor);
        let r = self.run_idle(func, regs);
        let r = self.drain_disposal(r);
        self.cursor = outer;
        r
    }

    pub fn is_running(&self) -> bool {
        self.cursor.running
    }
}
