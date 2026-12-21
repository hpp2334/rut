//! The async weave — the surface: `mint` lays the frames and keeps the registry, `weave` drives the fn weave, `await`/`block` the call sites, `engine`/`host` the futures, `start` the crossings.
use super::*;
use rut_ir::async_frame as af;
use rut_ir::ops::Op;
use rut_ir::program::{AsyncKind, AsyncRow};

pub(crate) mod r#await;
pub(crate) mod block;
pub(crate) mod engine;
pub(crate) mod host;
mod mint;
pub(crate) mod start;
pub(crate) mod weave;

pub(crate) use mint::{append_frame_field, AsyncMint};
