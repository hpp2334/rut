//! `rut-vm-threaded` — tail-call threaded dispatch for the rut VM.
//!
//! This is the **only** crate that enables the nightly `become` /
//! `rust-preserve-none` features; everything downstream (notably `rut-vm`)
//! stays free of target cfgs and unstable attributes.
//!
//! The backend is selected by the `rut_threaded` capability cfg emitted by
//! `build.rs` (native x86_64/aarch64 — see the module docs there):
//!
//! - `native` — `become`-threaded handlers: each op ends by replacing its
//!   frame with the next handler's, so dispatch is a tail jump and hot state
//!   stays in registers.
//! - `wasm` — a portable loop over the same [`Machine`] methods, for wasm
//!   and any other target without verified tail calls.
//!
//! **The one-table law.** [`rut_ir::op_table!`] owns the sole list of real
//! ops; the tag constants, [`rut_ir::ops::tag_of`], the [`Machine`] trait's
//! op methods, the native handler table, and the portable match are all
//! generated from it. Every real `Op` has exactly one handler and both
//! backends call the same [`Machine::op_*`](Machine) body, so behavior is
//! identical; only the dispatch shape differs.
//!
//! **No bail path.** There is no slow tag and no match interpreter to fall
//! back to: `run` and the handlers return `Result<M::Out, M::Err>` directly,
//! and unused tag slots panic loudly as `"unknown op tag"`.

#![cfg_attr(rut_threaded, feature(explicit_tail_calls, rust_preserve_none_cc))]
#![cfg_attr(rut_threaded, allow(incomplete_features))]

mod api;
pub use api::*;

pub mod dispatch_bench;

#[cfg(rut_threaded)]
mod native;
#[cfg(rut_threaded)]
pub use native::{build_table, run};

#[cfg(not(rut_threaded))]
mod wasm;
#[cfg(not(rut_threaded))]
pub use wasm::{build_table, run};
