//! Async lowering (D18): await, async blocks and host async calls.

#[path = "await.rs"]
mod await_lower;
mod block;
mod host;
