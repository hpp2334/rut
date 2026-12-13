//! Module binary — versioned, deterministic, hash-stable
//! serialization of the linked module. Type ids on the wire are packed
//! `(scope, local)` scalars (the v41 id law): the type table and the
//! exports serialize as scope blocks, and a linked program's ids are
//! the units' own ids.
//!
//! `RUTC` is the compiler/VM VALUE wire — and the wasm handoff. It is
//! never a file artifact and never a `.rutbundle` member: the code is
//! source-only, so this encoding crosses a process or a wasm boundary,
//! it does not ride a package. The Program itself lives in
//! `crate::program`; this module is only the wire.

mod cursor;
mod exports;
mod kind;
mod op_decode;
mod op_encode;
mod program;
mod templates;
#[cfg(test)]
mod tests;
mod version;

pub use self::program::{decode, encode};
pub use self::version::{MAGIC, VERSION};
