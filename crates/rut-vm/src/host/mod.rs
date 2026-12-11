//! The host ring: the embedder ABI. Ring 3 names the rings below it — the
//! engine's machine doors and the heap's storage vocabulary — and never the
//! other way. This phase's single resident is the host's typed view over a
//! store entry ([`opaque::Opaque`]); the rest of the ABI moves here in later
//! phases.

pub(crate) mod opaque;
pub use opaque::Opaque;

#[cfg(test)]
mod tests;
