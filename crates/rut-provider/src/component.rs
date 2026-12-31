//! The WASI 0.3 component provider lane (`wasm32-wasip3`): generated
//! `rut:provider/api` bindings and the row-table dispatch identical to the
//! core lanes.
//!
//! Row types/arity follow the shared SDK grammar (`?T`/`Option<T>` and 0-8
//! arguments). The SDK installs a silent recording panic hook once per wasm
//! instance so default Rust panic output never reaches WASI/browser stderr;
//! unwinding panics are contained as `TrapKind::Panic` failed outcomes. A
//! wasm panic/trap that aborts the component instance is normalized to a
//! failed outcome by the component adapter (`rut-wasmtime`), which recreates
//! the store; the adapter is the reset-recovery authority, not this lane.
//! Handles dropped through `opaque-drop` release through the same
//! [`crate::opaque_drop_local`] path that invokes [`crate::on_opaque_drop`]
//! hooks exactly once.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Poll, Waker};

use crate::{
    call_sync_entry, component_outcome_from_result, describe_payload, encode_outcome,
    opaque_drop_local, panic_result, ComponentOutcome, P3AsyncFuture, RowCallResult, RowEntry,
    RowOutcome, Shape, Trap, TrapKind,
};

#[doc(hidden)]
pub mod bindings {
    wit_bindgen::generate!({
        path: concat!(env!("OUT_DIR"), "/wit"),
        world: "provider",
        pub_export_macro: true,
    });
}

use bindings::exports::rut::provider::api::Outcome;

fn into_bindings(outcome: ComponentOutcome) -> Outcome {
    Outcome {
        status: outcome.status,
        refs: outcome.refs,
        payload: outcome.payload,
    }
}

fn failed_outcome(trap: Trap) -> ComponentOutcome {
    component_outcome_from_result(Shape::nil(), RowCallResult::failed(trap))
}

fn cancelled_outcome() -> ComponentOutcome {
    component_outcome_from_result(Shape::nil(), encode_outcome::<()>(RowOutcome::Cancelled))
}

/// `describe`: the exact descriptor framing from the row table.
pub fn describe_component(
    package: &'static str,
    rows: &'static [RowEntry],
) -> Result<Vec<u8>, String> {
    describe_payload(package, rows).ok_or_else(|| "provider descriptor encoding failed".to_owned())
}

/// `call`: sync rows only, with unwinding panics mapped to FAILED
/// `TrapKind::Panic` outcomes. A wasm panic/trap that aborts the component
/// instance is normalized by the component adapter (reset authority).
pub fn call_component(
    package: &'static str,
    rows: &'static [RowEntry],
    row_hash: u64,
    args: Vec<u8>,
) -> Outcome {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        call_sync_entry(rows, package, row_hash, args)
    }))
    .unwrap_or_else(|_| panic_result());
    let shape = rows
        .iter()
        .find(|row| row.hash(package) == row_hash && !row.is_async)
        .map(|row| (row.ret_shape)())
        .unwrap_or_else(Shape::nil);
    into_bindings(component_outcome_from_result(shape, result))
}

/// A sync row placeholder for the component async dispatch table.
pub fn not_async_row(_token: u32, _args: Vec<u8>) -> P3AsyncFuture {
    Box::pin(async { RowCallResult::failed(Trap::new(TrapKind::Invalid, "row is not async")) })
}

struct ActiveState {
    cancelled: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

impl ActiveState {
    fn new() -> ActiveState {
        ActiveState {
            cancelled: AtomicBool::new(false),
            waker: Mutex::new(None),
        }
    }
}

fn active_map() -> &'static Mutex<std::collections::BTreeMap<u32, Arc<ActiveState>>> {
    static MAP: OnceLock<Mutex<std::collections::BTreeMap<u32, Arc<ActiveState>>>> =
        OnceLock::new();
    MAP.get_or_init(|| Mutex::new(std::collections::BTreeMap::new()))
}

struct ActiveGuard {
    token: u32,
}

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        active_map().lock().unwrap().remove(&self.token);
    }
}

enum CancelOutcome<T> {
    Completed(T),
    Cancelled,
}

struct WithCancel<F> {
    inner: F,
    state: Arc<ActiveState>,
}

impl<F: Future + Unpin> Future for WithCancel<F> {
    type Output = CancelOutcome<F::Output>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        *this.state.waker.lock().unwrap() = Some(cx.waker().clone());
        if this.state.cancelled.load(Ordering::SeqCst) {
            return Poll::Ready(CancelOutcome::Cancelled);
        }
        match Pin::new(&mut this.inner).poll(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(out) => {
                if this.state.cancelled.load(Ordering::SeqCst) {
                    Poll::Ready(CancelOutcome::Cancelled)
                } else {
                    Poll::Ready(CancelOutcome::Completed(out))
                }
            }
        }
    }
}

struct PanicToOutcome<F> {
    inner: Pin<Box<F>>,
}

impl<F: Future<Output = ComponentOutcome>> Future for PanicToOutcome<F> {
    type Output = Outcome;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Outcome> {
        let this = self.get_mut();
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            this.inner.as_mut().poll(cx)
        })) {
            Ok(Poll::Pending) => Poll::Pending,
            Ok(Poll::Ready(outcome)) => Poll::Ready(into_bindings(outcome)),
            Err(_) => Poll::Ready(into_bindings(component_outcome_from_result(
                Shape::nil(),
                panic_result(),
            ))),
        }
    }
}

async fn call_async_inner(
    package: &'static str,
    rows: &'static [RowEntry],
    token: u32,
    row_hash: u64,
    args: Vec<u8>,
) -> ComponentOutcome {
    if token == 0 {
        return failed_outcome(Trap::new(TrapKind::Invalid, "invalid async token"));
    }
    let Some(row) = rows.iter().find(|row| row.hash(package) == row_hash) else {
        return failed_outcome(Trap::new(TrapKind::Invalid, "unknown row hash"));
    };
    if !row.is_async {
        return failed_outcome(Trap::new(TrapKind::Invalid, "row is not async"));
    }
    let state = Arc::new(ActiveState::new());
    {
        let mut map = active_map().lock().unwrap();
        if map.contains_key(&token) {
            return failed_outcome(Trap::new(TrapKind::Invalid, "duplicate async token"));
        }
        map.insert(token, state.clone());
    }
    let _guard = ActiveGuard { token };
    if state.cancelled.load(Ordering::SeqCst) {
        return cancelled_outcome();
    }
    let mut waiter = WithCancel {
        inner: (row.call_async_p3)(token, args),
        state,
    };
    let polled = (&mut waiter).await;
    drop(waiter);
    match polled {
        CancelOutcome::Completed(result) => {
            component_outcome_from_result((row.ret_shape)(), result)
        }
        CancelOutcome::Cancelled => cancelled_outcome(),
    }
}

/// `call-async`: decode/await an async row handler and encode its outcome.
/// Panics and decode errors map to FAILED trap outcomes; `cancel(token)`
/// sets the per-token barrier and wakes the suspended task.
pub fn call_async_component(
    package: &'static str,
    rows: &'static [RowEntry],
    token: u32,
    row_hash: u64,
    args: Vec<u8>,
) -> impl Future<Output = Outcome> {
    let inner = call_async_inner(package, rows, token, row_hash, args);
    PanicToOutcome {
        inner: Box::pin(inner),
    }
}

/// `cancel`: idempotent per-token cancellation barrier.
pub fn cancel_component(token: u32) -> Result<(), String> {
    if token == 0 {
        return Ok(());
    }
    let state = active_map().lock().unwrap().get(&token).cloned();
    if let Some(state) = state {
        state.cancelled.store(true, Ordering::SeqCst);
        let waker = state.waker.lock().unwrap().take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }
    Ok(())
}

/// `opaque-drop`: drop one provider-local opaque handle through the shared
/// local drop path (idempotent; `on_opaque_drop` hooks fire once for live
/// handles; unknown/zero ids are silent no-ops).
pub fn opaque_drop_component(local: u32) -> Result<(), String> {
    if local == 0 {
        return Ok(());
    }
    let _ = opaque_drop_local(local);
    Ok(())
}
