//! rut-ir — the shared semantic vocabulary: the name table ([`sym`]),
//! the [`types`] table, non-executable [`ops`] vocabulary and the `vocab`
//! module's linkage/constant/disposal marker re-exports. Typed IR is the only semantic
//! IR; executable lowering lives in `rut-compiler`'s wasm backend.

pub mod id;
pub mod ops;
pub mod primitives;
pub mod sym;
pub mod types;
mod vocab;

pub use sym::{IdentId, Interner, Name};
pub use types::TypeId;
pub use vocab::{Linkage, MARKER_DISPOSAL};
