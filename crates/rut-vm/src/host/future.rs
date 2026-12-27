//! The host future's embedder side: the adapter's [`HostFuture`]
//! payload and the [`register_async!`](crate::register_async) sugar.
//!
//! The contract is one `async` handler per operation: the handler
//! answers a Rust `Future<Output = Result<T, Trap>>` and the engine is
//! its executor — the adapter mints the rut `Future<T>` eagerly (one
//! poll at the mint: born settled or running), and the drive loop polls
//! the boxed future while it is watched. `Err` traps at the await;
//! cancellation is a drop of the box, which drops the Rust future and
//! runs its `Drop`s. A worker learns of a dropped receiver through
//! [`oneshot`](crate::oneshot)'s `Sender::send` answering `Err`.

use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use rut_ir::types::TypeId;

use crate::engine::{Polled, Vm};
use crate::heap::{Slot, Trap};
use crate::host::ret::Answer;

/// The boxed handler future a host async row answers: it owns the
/// `Pin<Box<Fut>>` and marshals the answer onto the heap on the VM
/// thread when the engine polls it to `Ready`.
pub(crate) struct HostFuture<Fut, T> {
    fut: Pin<Box<Fut>>,
    _marker: PhantomData<fn() -> T>,
}

impl<Fut, T> HostFuture<Fut, T> {
    pub(crate) fn new(fut: Fut) -> HostFuture<Fut, T> {
        HostFuture {
            fut: Box::pin(fut),
            _marker: PhantomData,
        }
    }
}

impl<Fut, T> Polled for HostFuture<Fut, T>
where
    Fut: Future<Output = Result<T, Trap>> + 'static,
    T: Answer + 'static,
{
    fn poll(&mut self, vm: &mut Vm, declared: TypeId, waker: &Waker) -> Poll<Result<Slot, Trap>> {
        let mut cx = Context::from_waker(waker);
        match self.fut.as_mut().poll(&mut cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Ok(t)) => Poll::Ready(t.into_slot(vm, declared)),
            Poll::Ready(Err(t)) => Poll::Ready(Err(t)),
        }
    }
}

/// The raw async registration sugar — one `async` handler per host
/// row, bound to an explicit dense `HostBindingId` expression:
///
/// ```ignore
/// rut_vm::register_async!(hosts, id, (String,) -> Vec<u8>,
///     |url: String| async move {
///         let data = fetch(url).await;
///         Ok(data)
///     });
/// ```
///
/// The handler takes the row's owned crossing parameters (no `&mut Vm`
/// — a future cannot re-enter the machine) and answers a Rust
/// `Future<Output = Result<T, Trap>>`; `?` works inside the future,
/// and an `Err` traps at the await. The engine polls the boxed future
/// once eagerly at the mint and then while the rut future is watched.
#[macro_export]
macro_rules! register_async {
    ($hosts:expr, $id:expr, ($($t:ty),* $(,)?) -> $ret:ty, $handler:expr $(,)?) => {
        $hosts.register_async::<_, ($($t,)*), $ret, _>($id, $handler)
    };
}
