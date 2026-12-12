//! The engine frame-cell convention — the ONE layout law the
//! compiler's weave (`rut-compiler`) and the driving loop (`rut-vm`) share.
//!
//! An async fn compiles into a hidden `TyKind::AsyncFrame` frame row
//! whose record cell carries the coroutine state in FIXED fields;
//! every body local is cell-backed behind them. The kind IS the
//! family — no consumer classifies, excludes, or dispatches on the
//! row's name: the `#`-names below are the engine's IDENTITY
//! vocabulary only (minting, the link-time text join, std's `find_ty`
//! discovery, and display), unspellable in rut source so the
//! namespace stays engine-reserved. The cx (`RunContext`) is an
//! engine-minted one-field `TyKind::Struct` record over the frame
//! edge; the checkpoint enum is a per-fn `TyKind::Enum` whose member
//! index IS the resume state — the frame's state field holds the
//! member's immortal singleton slot, `Op::BrTable` dispatches on it,
//! and the DONE / retired sentinel is the null slot (so "already
//! finished" and "dropped at its checkpoint" are the same retirement,
//! and a re-drive of a retired frame answers at the brtable's default
//! arm).

/// Field 0 — the checkpoint state: an enum-member singleton of the fn's
/// checkpoint enum while live/parked, null once completed or dropped.
pub const STATE_FIELD: u32 = 0;
/// Field 1 — the task's cancellation flag (`cx.cancelled()` reads it;
/// `abort`/`cancel` writes it engine-side).
pub const CANCELLED_FIELD: u32 = 1;
/// Field 2 — the awaiter edge: while THIS frame parks on a future, the
/// AWAITED frame's field holds this frame's slot, so the driving loop
/// can re-enqueue the awaiter when the awaited frame completes. Null
/// otherwise (set only on the park path — the invariant the loop's
/// completion enqueue reads).
pub const AWAITER_FIELD: u32 = 2;
/// Field 3 — this frame's own park edge: the future THIS frame is
/// parked on, kept so the resume arm can clear the awaited frame's
/// awaiter edge (the one-directional pair never forms a cycle). The
/// await expansion spills the future here BEFORE the probe (the park
/// probe may fall straight through on an already-done future), so the
/// resume arm can always recover the edge — and read the answer below.
pub const PENDING_FIELD: u32 = 3;
/// The core `Future<T>` struct's private field index: `h`, the erasure
/// box over the engine frame. The compiler mints the struct and reads
/// this field in `await`; users cannot.
pub const FUTURE_H_FIELD: u32 = 0;
/// Field 4 — the ANSWER lane: a completing frame stores its value here
/// BEFORE retiring the state field (the awaiting frame's resume arm
/// reads it after the completion wake). A cancelled/dropped frame
/// never stores one — its awaiter takes the drop path, never the
/// answer read. `return` in an async body and every completion path
/// (including the host wrapper's `__take` marshal) write this field.
pub const ANSWER_FIELD: u32 = 4;
/// First body-local field. Parameters first (call-site written), then
/// bindings in declaration order — every local is cell-backed uniformly.
pub const LOCALS_BASE: u32 = 5;

/// The cx record's name — the surface spelling `RunContext` resolves to
/// it in type position, and the driving loop finds it by this name to
/// mint the per-drive cx.
pub const RUN_CONTEXT_TYPE: &str = "RunContext";

/// The well-known symbol for the engine-minted cx type (`RunContext`) —
/// the cross-unit singleton's name (the linkable-structs phase: a
/// linked pkg's surface cx params re-spell to the importing unit's
/// minted row).
pub const RUN_CONTEXT_TYPE_SYM: &str = RUN_CONTEXT_TYPE;
/// The cx record's single field: the frame edge.
pub const RUN_CONTEXT_FRAME_FIELD: &str = "frame";

/// The hidden frame type's name prefix (`#frame@<fn>`); `#` is
/// unspellable in rut source, so the namespace is engine-reserved.
pub const FRAME_PREFIX: &str = "#frame@";
/// The checkpoint enum's name prefix (`#ckpt@<fn>`).
pub const CKPT_PREFIX: &str = "#ckpt@";
/// The exported async fn's start wrapper's name prefix
/// (`#start@<fn>`, plan10 phase 3): the OWNER-side materialization of
/// the crossing call shape — declared params into a fresh frame's
/// LOCALS_BASE fields, the s0 checkpoint armed, the frame cell the
/// answer. The surface row's `local` names it (the woven driven half
/// keeps the fn's own fid, reachable only through the frame's yield
/// slot); `#` is unspellable in rut source, so the namespace is
/// engine-reserved.
pub const START_PREFIX: &str = "#start@";
/// The sleep future's reserved frame/ckpt names (no node suffix — the
/// engine-minted body finds them by exactly these names).
pub const SLEEP_FRAME: &str = "#frame@sleep";
pub const SLEEP_CKPT: &str = "#ckpt@sleep";

/// The HOST async fn's reserved frame-type prefix (`#hframe@<fn>`):
/// the weave mints one per `pub host async fn` call target. Distinct
/// from [`FRAME_PREFIX`] so the driving loop can tell the two frames
/// apart by name alone — a host frame's state field holds the host
/// cell (`<name>__start`'s opaque answer, an embedder `Completer`
/// box), not a checkpoint singleton, and it joins the poll set.
pub const HOST_FRAME_PREFIX: &str = "#hframe@";
/// Field 4 — the host future's ANSWER lane (`<name>__take`'s marshaled
/// answer lands here when the frame retires; for a host frame this
/// index is NOT a body local — host frames carry no locals). The same
/// slot every engine frame answers through ([`ANSWER_FIELD`]); the
/// separate name is the host lane's reading of it.
pub const HOST_ANSWER_FIELD: u32 = ANSWER_FIELD;

// ---- the structured-competition frames (the select/completer landing)
// The frame types are minted PER COMPOSITE ANSWER (their answer lane is
// the composite: `Either2<A, B>`, the `(u32, T)` tuple, or the plain
// answer type), so the names carry the answer spelling — the compiler
// mints them from the wrapper's type arguments, and the engine bodies
// re-derive the same text from the children's answer fields. One text,
// one linked type row (names unify at link).

/// The select future's checkpoint enum — shared by every select
/// instantiation (identical two-state shape: fresh, parked).
pub const SELECT_CKPT: &str = "#ckpt@select";
/// The select2 frame's name prefix; the full name is this prefix, the
/// composite answer spelling (`Either2<A, B>`), and `>`.
pub const SELECT2_FRAME_PREFIX: &str = "#frame@select2<";
/// The select-all cohort's checkpoint enum — shared, same shape as
/// [`SELECT_CKPT`].
pub const SELECT_ALL_CKPT: &str = "#ckpt@select_all";
/// The select-all frame's name prefix; the full name is this prefix,
/// the element answer spelling (`T`), and `>`.
pub const SELECT_ALL_FRAME_PREFIX: &str = "#frame@select_all<";
/// The completer future's checkpoint enum — one state (live); a
/// resolved or cancelled completer retires to null.
pub const COMPLETER_CKPT: &str = "#ckpt@completer";
/// The completer frame's name prefix; the full name is this prefix,
/// the answer spelling (`T`), and `>`.
pub const COMPLETER_FRAME_PREFIX: &str = "#frame@completer<";
/// Field 5 — select2's first child frame (the `a` future's cell);
/// select-all's cohort (the sealed `[Future<T>]` array cell).
pub const CHILD_A_FIELD: u32 = LOCALS_BASE;
/// Field 6 — select2's second child frame (the `b` future's cell).
pub const CHILD_B_FIELD: u32 = LOCALS_BASE + 1;
