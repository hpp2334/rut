//! The `[disposal]` drain: queued `dispose` calls run after a successful
//! root call. Each call receives the pinned cell as `self` and a freshly
//! minted `DisposalContext`; the pin's release afterwards finally frees the
//! cell. A dispose body may itself drop pointers, so the loop drains until
//! the queue stays empty.
//!
//! The context's hidden slot 0 holds a [`DisposeBox`] token — one per
//! `[disposal]` call. The struct carries no public members; the token exists
//! so the context can grow without touching the `[disposal]` member
//! signature.

use rut_ir::types::{TyKind, TypeId};

use crate::engine::{RootRet, Vm};
use crate::heap::{Slot, Trap, TrapKind};

/// The disposal struct's surface spelling — core's `DisposalContext`
/// (the engine mints it per `[disposal]` call).
const DISPOSAL_CONTEXT_TYPE: &str = "DisposalContext";

/// The disposal drain's opaque token: one per `[disposal]` call.
pub(crate) struct DisposeBox;

impl Vm {
    /// Run queued `dispose` calls after a successful root call. A trap from
    /// the main call skips the drain (unwinding semantics are OQ). A trap
    /// from a dispose body releases the answer this drain was carrying
    /// before it propagates.
    pub(super) fn drain_disposal(&mut self, v: RootRet) -> Result<RootRet, Trap> {
        while let Some((obj, fid)) = self.heap.take_pending_dispose() {
            let done = match self.mint_disposal_context() {
                Ok(cx) => {
                    let d = self.run_dispose(fid, obj, cx);
                    self.heap.release(cx);
                    d
                }
                Err(e) => Err(e),
            };
            self.heap.release(obj);
            if let Err(t) = done {
                // the drain dies: the pending answer is the caller's ref
                self.discard_root_ret(v);
                return Err(t);
            }
        }
        Ok(v)
    }

    /// The disposal drain's `DisposalContext`: the intrinsic struct, minted
    /// with its hidden slot 0 holding a fresh [`DisposeBox`] token (the
    /// `builtin::disposal_context()` payload).
    fn mint_disposal_context(&self) -> Result<Slot, Trap> {
        let ty = self.find_class(DISPOSAL_CONTEXT_TYPE)?;
        let token = self.heap.alloc_host_box(DisposeBox, None)?;
        let n = match self.prog.types.kind(ty) {
            TyKind::Struct { fields } if !fields.is_empty() => fields.len(),
            _ => 1,
        };
        let mut fields = vec![Slot::null(); n];
        fields[0] = token;
        match self.heap.alloc_record(ty, fields) {
            Ok(c) => Ok(c),
            Err(e) => {
                self.heap.release(token);
                Err(e)
            }
        }
    }

    /// Find a compiled core struct by its surface name
    /// (`DisposalContext`, `Value`) — the name may carry its module path.
    pub(crate) fn find_class(&self, name: &str) -> Result<TypeId, Trap> {
        crate::image::find_row(&self.prog.types, |t| {
            matches!(t.kind, TyKind::Struct { .. }) && {
                let n = self.prog.interner.name(t.name);
                n == name || n.rsplit("::").next() == Some(name)
            }
        })
        .ok_or_else(|| {
            Trap::new(
                TrapKind::Invalid,
                format!("the program has no `{name}` struct — core must be mounted"),
            )
        })
    }

    /// Call one `dispose` with the dying cell as `self` and the minted cx as
    /// its second argument — the same frame machine, run to completion. The
    /// call ABI's rc law: each argument the signature takes by reference is
    /// retained here and released by the callee's root ret (a trap parks the
    /// frame holding its own refs).
    fn run_dispose(&mut self, fid: u32, obj: Slot, cx: Slot) -> Result<(), Trap> {
        let nregs = self.prog.funcs[fid as usize].regs.len();
        let mut regs = self.take_regs(nregs);
        regs[0] = obj;
        regs[1] = cx;
        for (i, &s) in [obj, cx].iter().enumerate() {
            if self.is_ref(self.param_ty(fid, i)) {
                self.heap.retain(s);
            }
        }
        debug_assert!(
            !self.is_parked(),
            "the disposal drain runs on a quiescent machine"
        );
        let base = self.frames.len();
        self.enter(fid, regs, None);
        match self.run_loop() {
            // the dispose body's root answer is discarded; a ref answer's
            // pending reference is the caller's to release
            Ok(answer) => {
                self.discard_root_ret(answer);
                Ok(())
            }
            Err(t) => {
                self.unwind_to(base);
                Err(t)
            }
        }
    }
}
