//! The frame machine: the ONE `frames: Vec<Frame>` stack with the active
//! frame at `last()`, the ONE operand stack every frame's window slices,
//! entry, the two run doors, and the one `Ret` body.
//!
//! The one-stack law: the machine owns ONE stack. A frame owns no storage
//! — it is a window on that stack: a rut frame is `{ func, pc, base,
//! ret_dst }` whose register `r` is `stack[base + r]`; a host crossing
//! records the top it was entered at. Every frame is entered at the entry
//! sp and every pop returns the stack to it. No register file is
//! allocated, pooled, or carried per call.
//!
//! Stack invariant: `stack.len() == entry_sp()` whenever a frame is
//! entered or a crossing opens; `stack.len() == base + nregs` whenever a
//! rut frame is the top.
//!
//! Rut frames and host crossings share the stack: every host dispatch
//! pushes a `Frame::Host` for the body's duration, so a nested rut call
//! stacks directly above the crossing and the stack IS the whole call
//! story (traces walk it; re-entrancy never stashes a cursor). `do_ret`
//! releases the returning frame's reference-typed registers (the
//! destructors), transfers the pending root reference once, and either
//! lands the value in the caller's dst or answers it as the root result.

use super::code::Code;
use super::*;

/// One rut frame position — the machine's own execution state: the
/// function id, the resume pc, the window's base on the ONE stack, and the
/// caller's dst. Register `r` of this frame is `stack[base + r]`.
#[derive(Clone, Copy)]
pub struct RutFrame {
    pub func: u32,
    pub pc: u32,
    pub base: u32,
    pub ret_dst: Option<Reg>,
}

/// One frame on the unified call stack: a rut frame (the machine runs
/// ops in it) or a host crossing (a dispatch into embedder code, pushed
/// for the body's duration — rut frames called from the body stack
/// above it). `sp` is the stack top the crossing was entered at — the
/// length a pop restores when this frame is the survivor.
pub enum Frame {
    Rut(RutFrame),
    Host { func: u32, sp: u32 },
}

/// The one call stack capsule: the frame records and the register-window
/// stack. Both vectors are private; every transition and read crosses a
/// door on this type.
pub(in crate::engine) struct CallStack {
    frames: Vec<Frame>,
    stack: Vec<Slot>,
}

impl CallStack {
    pub(in crate::engine) fn new() -> CallStack {
        CallStack {
            frames: Vec::new(),
            stack: Vec::new(),
        }
    }

    /// The frame records, outermost first (the active frame is `last()`).
    pub(in crate::engine) fn frames(&self) -> &[Frame] {
        &self.frames
    }

    /// The number of live frames.
    pub(in crate::engine) fn depth(&self) -> usize {
        self.frames.len()
    }

    /// The stack's current length.
    pub(in crate::engine) fn stack_len(&self) -> usize {
        self.stack.len()
    }

    /// The stack's base pointer.
    pub(in crate::engine) fn stack_ptr(&mut self) -> *mut Slot {
        self.stack.as_mut_ptr()
    }

    /// The active frame's register window base pointer (`stack[base..]`).
    pub(in crate::engine) fn window_ptr(&mut self, base: usize) -> *mut Slot {
        // SAFETY: `base` is the active frame's window start inside the
        // stack (its end is the stack top by the invariant).
        unsafe { self.stack_ptr().add(base) }
    }

    /// Push a host-crossing frame at the current stack top.
    pub(in crate::engine) fn push_host(&mut self, func: u32) {
        self.frames.push(Frame::Host {
            func,
            sp: self.stack_len() as u32,
        });
    }

    /// Pop the host-crossing frame, debug-asserting it is the row we
    /// entered for.
    pub(in crate::engine) fn pop_host(&mut self, func: u32) {
        let popped = self.frames.pop();
        debug_assert!(
            matches!(popped, Some(Frame::Host { func: f, .. }) if f == func),
            "the host crossing's frame is the stack top"
        );
    }

    /// The entry sp: where the next frame's window starts and where a pop
    /// returns the stack to — the window end of the rut frame below, the
    /// top the crossing below was entered at, or 0.
    pub(super) fn entry_sp(&self, code: &Code) -> usize {
        match self.frames.last() {
            Some(Frame::Rut(f)) => f.base as usize + code.regs_len(f.func),
            Some(Frame::Host { sp, .. }) => *sp as usize,
            None => 0,
        }
    }

    // ---- the active-frame accessors (the stack top is a rut frame
    // whenever ops execute; a host frame never does) ----

    /// The active rut frame — the stack top.
    #[inline(always)]
    pub(in crate::engine) fn top_rut(&self) -> &RutFrame {
        match self.frames.last() {
            Some(Frame::Rut(f)) => f,
            _ => unreachable!("ops execute only over a rut frame"),
        }
    }

    /// The active rut frame, mutably.
    #[inline(always)]
    pub(in crate::engine) fn top_rut_mut(&mut self) -> &mut RutFrame {
        match self.frames.last_mut() {
            Some(Frame::Rut(f)) => f,
            _ => unreachable!("ops execute only over a rut frame"),
        }
    }

    /// Read the active frame's register `r`.
    #[inline(always)]
    pub(in crate::engine) fn reg(&self, r: Reg) -> Slot {
        let base = self.top_rut().base as usize;
        self.stack[base + r as usize]
    }

    /// Write the active frame's register `r`.
    #[inline(always)]
    pub(in crate::engine) fn set_reg(&mut self, r: Reg, v: Slot) {
        let at = self.top_rut().base as usize + r as usize;
        self.stack[at] = v;
    }

    /// Replace the active frame's register `r`, answering the old slot
    /// (the release-on-replace sites' shape).
    #[inline(always)]
    pub(in crate::engine) fn swap_reg(&mut self, r: Reg, v: Slot) -> Slot {
        let at = self.top_rut().base as usize + r as usize;
        std::mem::replace(&mut self.stack[at], v)
    }

    /// The op's operand span, sliced from the CURRENT function's pool —
    /// ops address their argument lists by `(off, argc)`.
    #[inline(always)]
    pub(in crate::engine) fn cur_argv<'p>(
        &self,
        prog: &'p Program,
        off: u32,
        argc: u16,
    ) -> &'p [Reg] {
        &prog.funcs[self.top_rut().func as usize].argv[off as usize..off as usize + argc as usize]
    }

    /// Whether a rut run is parked mid-frame (the resume door's shape:
    /// the frame stack holds a live rut frame).
    pub(in crate::engine) fn is_parked(&self) -> bool {
        matches!(self.frames.last(), Some(Frame::Rut(_)))
    }

    /// Enter a rut frame — one push. The window lands at the entry sp,
    /// zero-filled (the release-on-unwind law reads every ref-typed register
    /// of a torn frame); `args` are the CALLER's registers, copied into the
    /// callee's parameter slots `[0..args.len())`. Never retains — the call
    /// ABI's per-ref-param retain is the caller's (a root entry passes `&[]`).
    pub(in crate::engine) fn enter(
        &mut self,
        code: &Code,
        func: u32,
        args: &[Reg],
        ret_dst: Option<Reg>,
    ) {
        let base = self.entry_sp(code);
        debug_assert_eq!(self.stack.len(), base, "the stack sits at the entry sp");
        self.stack.resize(base + code.regs_len(func), Slot::int(0));
        for (i, &a) in args.iter().enumerate() {
            let src = self.top_rut().base as usize + a as usize;
            let v = self.stack[src];
            self.stack[base + i] = v;
        }
        self.frames.push(Frame::Rut(RutFrame {
            func,
            pc: 0,
            base: base as u32,
            ret_dst,
        }));
    }

    /// Execute `Ret`: returns the root answer if no caller frame takes
    /// the value — the stack emptied, or the frame below is a host
    /// crossing (the nested run's host caller receives it).
    pub(in crate::engine) fn do_ret(
        &mut self,
        code: &Code,
        heap: &Heap,
        val: Slot,
    ) -> Option<RootRet> {
        let Some(Frame::Rut(f)) = self.frames.pop() else {
            unreachable!("Ret pops a rut frame — a host frame never executes ops");
        };
        let ret_ty = code.ret_ty(f.func);
        let is_ref = code.is_ref(ret_ty);
        // retain ONCE for the pending transfer to the caller — the frame
        // release below drops the callee register's own reference
        if is_ref {
            heap.retain(val);
        }
        // release the returning frame's registers (destructors)
        for &i in code.ref_regs(f.func) {
            heap.release(self.stack[f.base as usize + i as usize]);
        }
        self.stack.truncate(self.entry_sp(code));
        let caller = match self.frames.last() {
            Some(Frame::Rut(caller)) => Some(caller),
            None | Some(Frame::Host { .. }) => None,
        };
        if let Some(caller) = caller {
            if let Some(d) = f.ret_dst {
                // the dst register takes ownership of the pending ref
                let at = caller.base as usize + d as usize;
                let old = self.stack[at];
                self.stack[at] = val;
                let dty = code.reg_ty(caller.func, d);
                if code.is_ref(dty) {
                    heap.release(old);
                }
            } else if is_ref {
                // value discarded — consume the pending ref
                heap.release(val);
            }
            None
        } else {
            // the caller owns the pending reference (the caller-release
            // law): decode nothing here
            Some(RootRet {
                slot: val,
                ty: ret_ty,
            })
        }
    }

    /// Pop and release every frame above `base`. Rut frames release
    /// their ref-typed registers; then ONE truncate returns the stack to
    /// the entry sp. Host frames carry no state.
    pub(super) fn unwind_to(&mut self, code: &Code, heap: &Heap, base: usize) {
        while self.frames.len() > base {
            match self.frames.pop() {
                Some(Frame::Rut(f)) => {
                    for &i in code.ref_regs(f.func) {
                        heap.release(self.stack[f.base as usize + i as usize]);
                    }
                }
                Some(Frame::Host { .. }) => {}
                None => break,
            }
        }
        self.stack.truncate(self.entry_sp(code));
    }
}

impl Vm {
    /// Store a freshly minted result into an optional destination register.
    /// The register takes the mint's single reference; a ref-typed dst
    /// releases the displaced value, and a `None` (NOREG) destination
    /// releases the mint itself.
    pub(in crate::engine) fn store_result(
        &mut self,
        dst: Option<Reg>,
        v: Slot,
    ) -> Result<(), Trap> {
        if let Some(d) = dst {
            let old = self.swap_reg(d, v);
            // store_result is used for freshly minted cells: the register
            // now owns the mint's single reference; release the old ref if
            // the dst register is ref-typed
            let ty = self.regs_ty(d);
            if self.is_ref(ty) {
                self.heap().release(old);
            }
        } else {
            self.heap().release(v);
        }
        Ok(())
    }

    /// Enter a rut frame — one push through the CallStack capsule.
    pub(crate) fn enter(&mut self, func: u32, args: &[Reg], ret_dst: Option<Reg>) {
        let d = self.domains();
        let code = d.code;
        d.stack.enter(code, func, args, ret_dst);
    }

    /// Execute `Ret` — the stack transition lives on the CallStack capsule.
    pub(crate) fn do_ret(&mut self, val: Slot) -> Option<RootRet> {
        let d = self.domains();
        let (code, heap) = (d.code, d.heap);
        d.stack.do_ret(code, heap, val)
    }

    /// Pop and release every frame above `base` through the CallStack
    /// capsule.
    pub(super) fn unwind_to(&mut self, base: usize) {
        let d = self.domains();
        let (code, heap) = (d.code, d.heap);
        d.stack.unwind_to(code, heap, base);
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
    pub(super) fn run_root(&mut self, func: u32, params: &[Slot]) -> Result<RootRet, Trap> {
        if self.is_parked() {
            self.unwind_to(0);
        }
        let base = self.frames().len();
        self.enter(func, &[], None);
        for (i, &p) in params.iter().enumerate() {
            self.set_reg(i as Reg, p);
        }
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
        self.stack().is_parked()
    }
}
