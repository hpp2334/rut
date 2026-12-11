//! The engine's root answer: a raw slot, or the dispatch lane's capture.
//!
//! The loop never decodes its answer through the host `Value` row — it
//! hands the caller the root `Slot` and its declared `TypeId`. When the
//! type is ref-repr the pending reference transfers to the caller, which
//! decodes it and releases it (the retain-once-before-frame-release law).
//! `Captured` is [`Vm::call_fid_ret_slot`]'s lane: the slot landed in
//! `root_ret_slot` instead of being answered.

use crate::heap::Slot;
use rut_core::types::TypeId;

// `pub` (not `pub(crate)`) only because `impl Machine for Vm` names it as
// the trait's `Out` — a private-in-public rejection otherwise. The module
// is private and the `interp` re-export is `pub(crate)`, so the type is
// unnameable outside the crate.
#[derive(Clone, Copy)]
pub enum RootRet {
    /// The root value's slot and its declared return type; the pending
    /// reference (when the type is ref-repr) is the caller's.
    Value { slot: Slot, ty: TypeId },
    /// The raw capture lane stored the slot itself (the caller reads
    /// `root_ret_slot`); no value crosses here.
    Captured,
}
