//! The engine's poll door for a boxed Rust future — the host ring
//! implements it (it owns the output's marshal); the engine only polls.
//! Names no host type.

use super::*;
use rut_ir::types::TyKind;
use std::task::{Poll, Waker};

/// The engine's poll door for a boxed Rust future — the host ring
/// implements it (it owns the output's marshal); the engine only
/// polls. Names no host type.
pub(crate) trait Polled: 'static {
    fn poll(&mut self, vm: &mut Vm, declared: TypeId, waker: &Waker) -> Poll<Result<Slot, Trap>>;
}

/// The one concrete payload a host future's box holds — what the
/// engine downcasts the entry's `dyn Any` to.
pub(crate) struct HostFutureBox(pub Box<dyn Polled>);

impl Vm {
    /// Mint the rut future over `polled`: one eager poll, then
    /// settled-or-running. `fut_ty` is the row's `Future<T>`.
    pub(crate) fn alloc_host_future(
        &mut self,
        fut_ty: TypeId,
        polled: Box<dyn Polled>,
    ) -> Result<Slot, Trap> {
        let declared = match self.code().program().types.kind(fut_ty) {
            TyKind::Future { elem } => *elem,
            _ => unreachable!("a host future's declared type is Future<T>"),
        };
        let cell = self.heap().alloc_host_box(HostFutureBox(polled), None)?;
        let first = match self.poll_host_box(cell, declared) {
            Ok(p) => p,
            Err(t) => {
                self.heap().release(cell);
                return Err(t);
            }
        };
        let pending = matches!(first, Poll::Pending);
        let fut = match self.heap().alloc_future(
            fut_ty,
            Slot::null(),
            if pending {
                Some(Source::Host { cell })
            } else {
                None
            },
        ) {
            Ok(f) => f,
            Err(t) => {
                self.heap().release(cell);
                return Err(t);
            }
        };
        {
            let c = cell_of(fut);
            let CellData::Future(fc) = &c.data else {
                unreachable!("the mint is a future cell")
            };
            let mut fc = fc.borrow_mut();
            match first {
                Poll::Ready(Ok(ans)) => {
                    fc.answer = ans;
                    fc.state = FutureState::Settled(Settled::Done);
                }
                Poll::Ready(Err(t)) => {
                    fc.state = FutureState::Settled(Settled::Failed(t));
                }
                Poll::Pending => {
                    fc.state = FutureState::Running(Driver::Source);
                }
            }
        }
        if !pending {
            // the box's mint reference: the answer or failure is already
            // in the future cell, so the handler future drops now
            self.heap().release(cell);
        }
        Ok(fut)
    }

    /// Poll the box behind `cell` once (the drive loop's door).
    pub(in crate::engine) fn poll_host_box(
        &mut self,
        cell: Slot,
        declared: TypeId,
    ) -> Result<Poll<Result<Slot, Trap>>, Trap> {
        let handle = self.heap().opaque_handle(unsafe { cell.r });
        let waker = self.host_waker();
        handle.with_host_mut(|p| {
            p.downcast_mut::<HostFutureBox>()
                .expect("a host future's box")
                .0
                .poll(self, declared, &waker)
        })
    }
}
