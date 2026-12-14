//! The frame machine: the ONE `frames: Vec<Frame>` stack with the active
//! frame at `last()`, the register-file pool, entry, the two run doors,
//! and the one `Ret` body.
//!
//! Rut frames and host crossings share the stack: every host dispatch
//! pushes a `Frame::Host` for the body's duration, so a nested rut call
//! stacks directly above the crossing and the stack IS the whole call
//! story (traces walk it; re-entrancy never stashes a cursor). `do_ret`
//! releases the returning frame's reference-typed registers (the
//! destructors), transfers the pending root reference once, and either
//! lands the value in the caller's dst or answers it as the root result.

use super::*;

/// One rut frame position — the machine's own execution state: the
/// function id, the resume pc, the register file, and the caller's dst.
#[derive(Default)]
pub(super) struct RutFrame {
    pub(super) func: u32,
    pub(super) pc: u32,
    pub(super) regs: Vec<Slot>,
    pub(super) ret_dst: Option<Reg>,
}

/// One frame on the unified call stack: a rut frame (the machine runs
/// ops in it) or a host crossing (a dispatch into embedder code, pushed
/// for the body's duration — rut frames called from the body stack
/// above it).
pub(super) enum Frame {
    Rut(RutFrame),
    Host { func: u32 },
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

    // ---- the active-frame accessors (the stack top is a rut frame
    // whenever ops execute; a host frame never does) ----

    /// The active rut frame — the stack top.
    #[inline(always)]
    pub(super) fn top_rut(&self) -> &RutFrame {
        match self.frames.last() {
            Some(Frame::Rut(f)) => f,
            _ => unreachable!("ops execute only over a rut frame"),
        }
    }

    /// The active rut frame, mutably.
    #[inline(always)]
    pub(super) fn top_rut_mut(&mut self) -> &mut RutFrame {
        match self.frames.last_mut() {
            Some(Frame::Rut(f)) => f,
            _ => unreachable!("ops execute only over a rut frame"),
        }
    }

    /// Read the active frame's register `r`.
    #[inline(always)]
    pub(super) fn reg(&self, r: Reg) -> Slot {
        self.top_rut().regs[r as usize]
    }

    /// Write the active frame's register `r`.
    #[inline(always)]
    pub(super) fn set_reg(&mut self, r: Reg, v: Slot) {
        self.top_rut_mut().regs[r as usize] = v;
    }

    /// Replace the active frame's register `r`, answering the old slot
    /// (the release-on-replace sites' shape).
    #[inline(always)]
    pub(super) fn swap_reg(&mut self, r: Reg, v: Slot) -> Slot {
        std::mem::replace(&mut self.top_rut_mut().regs[r as usize], v)
    }

    /// Enter a rut frame — one push. The caller's frame (if any) stays
    /// on the stack below; `do_ret` restores it.
    pub(super) fn enter(&mut self, func: u32, regs: Vec<Slot>, ret_dst: Option<Reg>) {
        self.frames.push(Frame::Rut(RutFrame {
            func,
            pc: 0,
            regs,
            ret_dst,
        }));
    }

    /// Execute `Ret`: returns the root answer if no caller frame takes
    /// the value — the stack emptied, or the frame below is a host
    /// crossing (the nested run's host caller receives it).
    pub(super) fn do_ret(&mut self, val: Slot) -> Option<RootRet> {
        let Some(Frame::Rut(f)) = self.frames.pop() else {
            unreachable!("Ret pops a rut frame — a host frame never executes ops");
        };
        let ret_ty = self.prog.funcs[f.func as usize].ret;
        let is_ref = self.is_ref(ret_ty);
        // retain ONCE for the pending transfer to the caller — the frame
        // release below drops the callee register's own reference
        if is_ref {
            self.heap.retain(val);
        }
        // release the returning frame's registers (destructors)
        let regs = f.regs;
        for &i in &self.image.ref_regs[f.func as usize] {
            self.heap.release(regs[i as usize]);
        }
        self.put_regs(regs);
        match self.frames.last_mut() {
            Some(Frame::Rut(caller)) => {
                if let Some(d) = f.ret_dst {
                    // the dst register takes ownership of the pending ref
                    let old = caller.regs[d as usize];
                    caller.regs[d as usize] = val;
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
            // the caller owns the pending reference (the caller-release
            // law): decode nothing here
            None | Some(Frame::Host { .. }) => Some(RootRet {
                slot: val,
                ty: ret_ty,
            }),
        }
    }

    /// Pop and release every frame above `base`. Rut frames release
    /// their ref-typed registers and return the register file to the
    /// pool; host frames carry no state.
    pub(super) fn unwind_to(&mut self, base: usize) {
        while self.frames.len() > base {
            match self.frames.pop() {
                Some(Frame::Rut(f)) => {
                    let regs = f.regs;
                    for &i in &self.image.ref_regs[f.func as usize] {
                        self.heap.release(regs[i as usize]);
                    }
                    self.put_regs(regs);
                }
                Some(Frame::Host { .. }) => {}
                None => break,
            }
        }
    }

    /// The one root-run door: run `func` to its root `Ret` — on a clean
    /// stack (a fresh call), or stacked directly above the `Frame::Host`
    /// crossing of the host body that called back into rut (re-entrancy:
    /// no cursor stash — the nested frames sit above the crossing, and a
    /// propagated nested trap unwinds only down to it, keeping the outer
    /// parked run resumable; resuming re-runs the host fn from its op,
    /// the standing host-fn-trap rule). A stack still holding a rut
    /// frame (an abandoned parked run) is superseded: a fresh root call
    /// owns the machine. Queued `dispose` calls drain before the answer.
    /// The answer follows [`RootRet`]: a ref answer's pending reference
    /// is the caller's.
    pub(super) fn run_root(&mut self, func: u32, regs: Vec<Slot>) -> Result<RootRet, Trap> {
        if matches!(self.frames.last(), Some(Frame::Rut(_))) {
            self.unwind_to(0);
        }
        let base = self.frames.len();
        self.enter(func, regs, None);
        match self.run_loop() {
            Ok(v) => self.drain_disposal(v),
            Err(t) => {
                // a fuel park on a clean stack keeps the frame parked
                // for resume(); every other trap unwinds — including a
                // nested trap, which unwinds only the frames above the
                // host crossing that entered this run
                if base > 0 || t.kind != TrapKind::OutOfFuel {
                    self.unwind_to(base);
                }
                Err(t)
            }
        }
    }

    /// Whether a rut run is parked mid-frame (the resume door's shape:
    /// the frame stack holds a live rut frame).
    pub fn is_parked(&self) -> bool {
        matches!(self.frames.last(), Some(Frame::Rut(_)))
    }
}
