//! The dep domain: the closure walk, `rut.lock`'s pins, and the global
//! dep store — one home per law.
//!
//! - [`walk`] is the ONE traversal of a project's manifests;
//!   run/pack's `UrlDepClosure` snapshot and install's resolver are two
//!   visitors over it, never walks of their own.
//! - [`pins`] is the ONE `rut.lock` reader; callers keep their own
//!   policy over the answer (capture, treat as empty, propagate).
//! - [`store`] is the ONE dep-store handle ([`store::depot`]) plus the
//!   publish / install-first gate / eviction lanes the commands share.
//!
//! Everything here answers `Result<_, String>` — the commands own the
//! streams and the exit codes.

pub(crate) mod pins;
pub(crate) mod store;
pub(crate) mod walk;
