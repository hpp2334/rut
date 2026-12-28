//! `rut-runtime` — the no_std core wasm runtime for rut.
//!
//! The Rust core is compiled for `wasm32-unknown-unknown` with the pinned
//! stable flags in `scripts/wasm-flags.env` and merged with `glue.wat`
//! into the committed `artifacts/rut_runtime.wasm`.
//!
//! With the `embed` feature only the `RUNTIME_WASM` byte constant is
//! compiled (embed exposes artifact bytes only and never compiles the
//! no_std core/panic handler); without `embed` the wasm-only runtime core
//! is behind `cfg(target_arch = "wasm32")`.

#![cfg_attr(all(target_arch = "wasm32", not(feature = "embed")), no_std)]

#[cfg(all(target_arch = "wasm32", not(feature = "embed")))]
extern crate alloc;

/// The committed runtime core wasm artifact (feature `embed` gates ONLY
/// this constant; both engines include the same bytes).
#[cfg(feature = "embed")]
pub const RUNTIME_WASM: &[u8] = include_bytes!("../artifacts/rut_runtime.wasm");

#[cfg(all(target_arch = "wasm32", not(test), not(feature = "embed")))]
mod rt;
