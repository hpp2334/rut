//! The keyed vocabulary: the key algebra shared across the compiler.

mod data;
mod key;
pub(crate) mod label;
mod native;

pub(crate) use data::*;
pub(crate) use key::*;
pub(crate) use label::*;
pub(crate) use native::*;
