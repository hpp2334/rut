//! The test facade — the ONE sanctioned test-adjacent src file:
//! re-exports over the crate's `pub(crate)` doors and free wrappers for
//! the integration suites in `tests/`. Compiled only under the
//! `test-internal` feature (the self dev-dependency enables it for this
//! crate's own test targets), so a normal build never compiles the
//! module and no public path to a wrapped door exists. No `#[test]` fns
//! live here — every pin lives in `tests/`.
//!
//! `Session` and `World` stay crate-internal: they are never
//! re-exported; the wrappers below close over them.

use futures::channel::mpsc::UnboundedSender;

use crate::session::Session;

// ---- door kind (a): flip + re-export ----

pub use crate::actor::event_loop::{
    handle, Cmd, DeferTask, Loop, Msg, Reply, Sched, Tx, DEBOUNCE_MS,
};

// ---- door kind (b): facade wrappers ----

/// A bare loop with the given self-address — the event loop's own
/// construction (`Session::boot`, empty schedule) for machinery pins.
pub fn loop_boot(self_tx: UnboundedSender<Msg>) -> Loop {
    Loop {
        session: Session::boot(),
        sched: Sched::default(),
        self_tx,
    }
}

/// Whether the loop's session world holds the document at `uri`.
pub fn loop_world_open(l: &Loop, uri: &str) -> bool {
    l.session.world.open(uri).is_some()
}
