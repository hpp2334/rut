//! The future cell's payload (the parked-stack law, ring 0 — bytes and
//! death; this file names no `Program`, no `Vm`): one heap cell
//! (`CellData::Future`) in one of three states — cold (a body thunk and
//! its captured arguments, or an unstarted race), running (its own task,
//! or a source: a timer, a host row family, a manual resolver, a race),
//! settled (`Done` — the answer lives in the cell; `Failed` — a trap
//! waiting to re-raise; `Cancelled`).

use super::slot::Slot;
use super::trap::Trap;

/// The payload of a `CellData::Future` cell. The cell's `ty` is its
/// `Future<T>` row; the element's ref verdict decides how `answer`
/// releases (the release plan's `future_answer_ref`).
pub struct FutureCell {
    pub state: FutureState,
    /// while [`FutureState::Cold`] and a body future: the thunk — a
    /// `CellData::Closure` cell `{ func, captures }`; null otherwise.
    /// The future owns the thunk's reference.
    pub body: Slot,
    /// the source a non-body future waits on; `None` for a body future.
    /// The race's children slots are the future's own references.
    pub source: Option<Source>,
    /// [`Settled::Done`]: the answer (reference-charged iff the element
    /// is ref-repr — the settle retains it for this lane).
    pub answer: Slot,
    /// the tasks parked on this future and the races it settles.
    /// Consumed by the settle — the settle owns the vec afterwards.
    pub listeners: Vec<Listener>,
}

#[derive(Clone)]
pub enum FutureState {
    Cold,
    Running(Driver),
    Settled(Settled),
}

/// What drives a running future: exactly one — its own task, or the
/// source it waits on.
#[derive(Clone)]
pub enum Driver {
    Task(u32),
    Source,
}

#[derive(Clone)]
pub enum Settled {
    Done,
    Failed(Trap),
    Cancelled,
}

/// The engine knows five sources: a rut body (no source at all), a
/// timer, a host row family, a manual resolver, and a race.
#[derive(Clone)]
pub enum Source {
    /// the clock lane: the future settles `Done(nil)` when the virtual
    /// clock passes `deadline`. The timer map holds one reference.
    Timer { deadline: u64 },
    /// a host async fn's row family: `cell` is the state box the
    /// `__start` row answered (the future owns its reference); the
    /// three func ids are the `__yield` / `__take` / `__cancel` rows.
    Host {
        cell: Slot,
        poll: u32,
        take: u32,
        cancel: u32,
    },
    /// the manual resolver: `CompleterResolve` settles it.
    Manual,
    /// first-ready over a cohort: the winner's index is the answer; the
    /// losers cancel. Each child slot is the race's own reference;
    /// `started` flips when the launch drives it.
    Race { children: Vec<Slot>, started: bool },
}

/// Who learns when this future settles: a parked task (its await's
/// answer register) or a race the future is a member of. The awaited
/// register's own parked state already holds the future slot — the
/// listener carries only what the wake reads (the one-record law).
pub enum Listener {
    Task { task: u32, dst: u16 },
    Race(Slot),
}
