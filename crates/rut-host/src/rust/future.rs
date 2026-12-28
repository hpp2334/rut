//! Rust async row futures: poll/wake/cancel outcome vocabulary and the
//! panic-confined invocation boundary the driver calls.

use std::sync::Arc;

use crate::{HostValue, Trap};

use super::{confine, panic_trap};

/// The engine wake callback handed to [`RustFuture::poll`]: clone/store it to
/// signal later readiness (never re-enters the guest synchronously).
pub type RustWake = Arc<dyn Fn() + Send + Sync>;

/// One async Rust row's future record.
pub trait RustFuture: Send + 'static {
    /// Poll once. `wake` is the engine's wake callback (clone/store it to
    /// signal later readiness); `Pending { wakeable: true }` declares this
    /// record has a live wake source; `Pending { wakeable: false }` with no
    /// other source is Unwakeable (terminal trap request).
    fn poll(&mut self, wake: &RustWake) -> RustPoll;

    /// Cancel/drop barrier: stop work, release resources; idempotent.
    fn cancel(&mut self);
}

/// The outcome of one [`RustFuture::poll`] step.
#[derive(Debug)]
pub enum RustPoll {
    Pending { wakeable: bool },
    Ready(Result<HostValue, Trap>),
    Cancelled,
}

/// Poll a Rust future with panic confinement: a panic in `poll` becomes a
/// failed ready result carrying `TrapKind::Panic` instead of unwinding.
pub fn poll_future(fut: &mut dyn RustFuture, wake: &RustWake) -> RustPoll {
    match confine(|| fut.poll(wake)) {
        Ok(poll) => poll,
        Err(detail) => RustPoll::Ready(Err(panic_trap("rust provider future poll", detail))),
    }
}

/// Cancel a Rust future with panic confinement: a panic in `cancel` becomes
/// `Err(Trap { kind: Panic, .. })`.
pub fn cancel_future(fut: &mut dyn RustFuture) -> Result<(), Trap> {
    match confine(|| fut.cancel()) {
        Ok(()) => Ok(()),
        Err(detail) => Err(panic_trap("rust provider future cancel", detail)),
    }
}
