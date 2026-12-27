//! The host ring: the embedder ABI. Ring 3 names the rings below it — the
//! engine's machine doors and the heap's storage vocabulary — and never the
//! other way. Its residents are the tagged wire type ([`value::Value`]), its
//! slot conversion ([`convert`]), the typed boundary ([`ret`], [`args`],
//! [`handler`]), the registry/pkg builders ([`registry`], [`pkg`]), the
//! future lane ([`future`], [`oneshot`]), the typed call doors ([`call`]), the boot
//! door and host join ([`boot`]), the host's typed view over a store entry
//! ([`opaque::Opaque`]), and the engine-owned rows ([`builtin`], [`reflect`]).

pub(crate) mod args;
pub(crate) mod boot;
pub(crate) mod builtin;
pub(crate) mod call;
pub(crate) mod convert;
pub(crate) mod future;
pub(crate) mod handler;
pub(crate) mod oneshot;
pub(crate) mod opaque;
pub(crate) mod pkg;
pub(crate) mod reflect;
pub(crate) mod registry;
pub(crate) mod ret;
mod value;

pub use opaque::{Hosted, Opaque};
pub use value::Value;
