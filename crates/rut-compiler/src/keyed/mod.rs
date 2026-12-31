//! The keyed vocabulary: the key algebra shared across the compiler.

mod data;
mod intrinsic;
mod key;
pub(crate) mod label;

pub(crate) use data::*;
pub(crate) use intrinsic::*;
pub(crate) use key::*;
pub(crate) use label::*;
