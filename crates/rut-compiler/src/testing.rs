//! The test facade — the ONE sanctioned test-adjacent src file: free
//! wrappers, re-exports, and feature doors for the integration suites
//! in `tests/`. Compiled only under the `test-internal` feature (the
//! self dev-dependency enables it for this crate's own test targets),
//! so a normal build never compiles the module and no public path to a
//! wrapped door exists. No `#[test]` fns live here — every pin lives
//! in `tests/`.

use rut_ast::lexer::diag::Diag;

use crate::check::ModInputs;
use crate::session::HostRow;

// ---- the host-row lowering — host.rs's `pub(crate)` door ----

/// One unit's host rows — `host::collect` on the document's text:
/// every `Linkage::Host` `FnNode` of the root lowered beside its
/// spanned diagnostics. The suite drives this instead of the internal
/// name.
pub fn host_collect(doc: &rut_ast::Doc, mods: &ModInputs) -> (Vec<HostRow>, Vec<Diag>) {
    crate::host::collect(doc.ast(), doc.text(doc.span()), mods)
}

// ---- the intrinsic table — api.rs's door-(a) flip ----

// The intrinsic lowering table's vocabulary, re-exported as the
// suite's nameable handles (door kind (a)): `Entry` (its `owner`/
// `name` fields included), `ENTRIES`, and `entry` are `pub` in the
// crate-internal `lir → intrinsic → api` chain, so this `pub use` is
// the ONLY public path — without the facade feature no consumer can
// reach the table. All three are prod-alive: the live engine surface
// lowers every intrinsic call through them.
pub use crate::lir::intrinsic::api::{entry, Entry, ENTRIES};

// ---- the scope budget — compiler.rs's in-module feature door (c) ----

// The scope allocator's probe, written beside `alloc_scope` in its own
// module (field privacy is module-scoped — no facade wrapper could
// construct the walk) and re-exported here.
pub use crate::graph::compiler::alloc_scope_probe;
