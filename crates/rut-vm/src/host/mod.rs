//! The host ring: the embedder ABI. Ring 3 names the rings below it — the
//! engine's machine doors and the heap's storage vocabulary — and never the
//! other way. This phase's residents are the tagged wire type ([`value::Value`]),
//! its slot conversion ([`convert`]), the typed call doors ([`call`]), and the
//! host's typed view over a store entry ([`opaque::Opaque`]); the rest of the
//! ABI moves here in later phases.

pub(crate) mod call;
pub(crate) mod convert;
pub(crate) mod opaque;
mod value;

pub use opaque::Opaque;
pub use value::Value;

#[cfg(test)]
mod tests;
