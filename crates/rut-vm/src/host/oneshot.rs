//! The one primitive offered to async handlers: [`oneshot`] — a
//! single-value channel whose [`Receiver`] is a Rust `Future`. A
//! worker (or a driving loop) sends from any thread, waking the
//! receiver through its registered [`Waker`]; dropping the sender
//! answers `Err(Canceled)`.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

/// The sender was dropped without sending — the receiver's answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Canceled;

impl std::fmt::Display for Canceled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("oneshot sender dropped")
    }
}

impl std::error::Error for Canceled {}

struct State<T> {
    result: Option<Result<T, Canceled>>,
    waker: Option<Waker>,
    receiver_dropped: bool,
}

struct Shared<T> {
    state: Mutex<State<T>>,
}

/// Create a single-value channel: `send` from any thread, the
/// [`Receiver`] is a future answering `Result<T, Canceled>`.
pub fn oneshot<T>() -> (Sender<T>, Receiver<T>) {
    let shared = Arc::new(Shared {
        state: Mutex::new(State {
            result: None,
            waker: None,
            receiver_dropped: false,
        }),
    });
    (
        Sender {
            shared: Arc::clone(&shared),
            sent: false,
        },
        Receiver { shared },
    )
}

/// The sending half: `send(T) -> Result<(), T>` consumes the sender
/// and wakes the receiver's registered waker. Dropping it without a
/// send answers `Err(Canceled)` to a live receiver.
pub struct Sender<T> {
    shared: Arc<Shared<T>>,
    sent: bool,
}

impl<T> Sender<T> {
    /// Send the value from any thread. A dropped receiver answers
    /// `Err(value)`.
    pub fn send(mut self, value: T) -> Result<(), T> {
        self.sent = true;
        let waker = {
            let mut st = self.shared.state.lock().expect("oneshot state");
            if st.receiver_dropped {
                return Err(value);
            }
            st.result = Some(Ok(value));
            st.waker.take()
        };
        if let Some(w) = waker {
            w.wake();
        }
        Ok(())
    }
}

impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        if self.sent {
            return;
        }
        let waker = {
            let mut st = self.shared.state.lock().expect("oneshot state");
            if st.receiver_dropped || st.result.is_some() {
                None
            } else {
                st.result = Some(Err(Canceled));
                st.waker.take()
            }
        };
        if let Some(w) = waker {
            w.wake();
        }
    }
}

/// The receiving half: a future answering the sent value, or
/// `Err(Canceled)` when the sender dropped first.
pub struct Receiver<T> {
    shared: Arc<Shared<T>>,
}

impl<T> Unpin for Receiver<T> {}

impl<T> Future for Receiver<T> {
    type Output = Result<T, Canceled>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut st = self.shared.state.lock().expect("oneshot state");
        if let Some(res) = st.result.take() {
            return Poll::Ready(res);
        }
        st.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        let mut st = self.shared.state.lock().expect("oneshot state");
        st.receiver_dropped = true;
        st.waker = None;
    }
}
