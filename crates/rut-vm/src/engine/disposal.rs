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

use rut_ir::types::TyKind;

use crate::engine::{RootRet, Step, Vm};
use crate::heap::{Slot, Trap, TrapKind};

/// The disposal drain's opaque token: one per `[disposal]` call.
pub(crate) struct DisposeBox;

impl Vm {
    /// The disposal drain's unit shape (a task step's end).
    pub(super) fn drain_disposal_unit(&mut self) -> Result<(), Trap> {
        self.drain_disposal(RootRet {
            slot: Slot::int(0),
            ty: rut_ir::types::TY_NIL,
        })?;
        Ok(())
    }

    /// Run queued `dispose` calls after a successful root call. A trap from
    /// the main call skips the drain (unwinding semantics are OQ). A trap
    /// from a dispose body releases the answer this drain was carrying
    /// before it propagates.
    pub(super) fn drain_disposal(&mut self, v: RootRet) -> Result<RootRet, Trap> {
        while let Some((obj, fid)) = self.heap().take_pending_dispose() {
            let done = match self.mint_disposal_context() {
                Ok(cx) => {
                    let d = self.run_dispose(fid, obj, cx);
                    self.heap().release(cx);
                    d
                }
                Err(e) => Err(e),
            };
            self.heap().release(obj);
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
        let ty = self
            .program()
            .types
            .id_of_name(rut_ir::sym::DISPOSAL_CONTEXT)
            .filter(|&t| matches!(self.code().program().types.kind(t), TyKind::Struct { .. }))
            .ok_or_else(|| {
                Trap::new(
                    TrapKind::Invalid,
                    "the program has no `DisposalContext` struct — core must be mounted",
                )
            })?;
        let token = self.heap().alloc_host_box(DisposeBox, None)?;
        let n = match self.code().program().types.kind(ty) {
            TyKind::Struct { fields } if !fields.is_empty() => fields.len(),
            _ => 1,
        };
        let mut fields = vec![Slot::null(); n];
        fields[0] = token;
        match self.heap().alloc_record(ty, fields) {
            Ok(c) => Ok(c),
            Err(e) => {
                self.heap().release(token);
                Err(e)
            }
        }
    }

    /// Call one `dispose` with the dying cell as `self` and the minted cx as
    /// its second argument — the same frame machine, run to completion. The
    /// call ABI's rc law: each argument the signature takes by reference is
    /// retained here and released by the callee's root ret (a trap parks the
    /// frame holding its own refs).
    fn run_dispose(&mut self, fid: u32, obj: Slot, cx: Slot) -> Result<(), Trap> {
        debug_assert!(
            !self.is_parked(),
            "the disposal drain runs on a quiescent machine"
        );
        let base = self.stack().depth();
        self.enter(fid, &[], None);
        self.set_reg(0, obj);
        self.set_reg(1, cx);
        for (i, &s) in [obj, cx].iter().enumerate() {
            if self.is_ref(self.param_ty(fid, i)) {
                self.heap().retain(s);
            }
        }
        match self.run_loop() {
            // the dispose body's root answer is discarded; a ref answer's
            // pending reference is the caller's to release
            Ok(Step::Ret(answer)) => {
                self.discard_root_ret(answer);
                Ok(())
            }
            Ok(_) => unreachable!("a dispose body cannot park or cancel (Phase 1)"),
            Err(t) => {
                self.unwind_to(base);
                Err(t)
            }
        }
    }
}
