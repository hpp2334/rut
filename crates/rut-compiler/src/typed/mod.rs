//! The typed intermediate representation: typed, keyed, op-free (K7).
//! Its emitted-copy placement pass inserts the runtime intrinsic nodes
//! (`FuelTick`, `CancelCheck`) before wasm codegen.

pub(crate) mod captures;
mod ir;
pub(crate) mod placement;

pub(crate) use ir::*;
