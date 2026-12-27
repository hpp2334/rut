//! The async driving loop — the engine half of the host loop
//! (`docs/src/reference/async.md`'s model): the task scheduler's ready
//! queue, the virtual clock's timer futures, and the host futures'
//! poll set. [`Vm::run_ready`] drains the queues and polls host
//! futures to quiescence; [`Vm::run_until_idle`] is the driving
//! protocol an embedder's loop calls under its [`Wait`] policy. The
//! task drive itself lives in [`super::future`].

use super::task::Tasks;
use super::*;

use std::time::Duration;

/// The driving protocol's parking policy ([`Vm::run_until_idle`]):
/// whether the driving thread may park on the machine's wake cell
/// while it waits for host work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// Park on [`HostWakes`] whenever nothing but
    /// settling host futures remains — the native embedder's policy
    /// (the workers settle on other threads; the parked wake is the
    /// protocol's whole point). A host that never settles hangs the
    /// run by law — no wall-clock budget, no hang guard; best-effort
    /// cancellation is the disclosed contract.
    Block,
    /// Never park: answer [`Idle::WouldBlock`] as soon as nothing but
    /// host-parked work remains — the wasm lane's policy (one thread;
    /// a JS host settles inside its own call, so a parked thread could
    /// never wake).
    NonBlock,
}

/// [`Vm::run_until_idle`]'s answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Idle {
    /// Every task retired — the task queue, the timer futures, and
    /// the host poll set are all empty.
    Drained,
    /// Host-parked work remains and the [`Wait::NonBlock`] policy
    /// forbids parking — the embedder yields and re-enters.
    WouldBlock,
}

/// The async driving loop's whole state: the task scheduler's ready
/// queue, the virtual clock's timer futures, and the host futures'
/// poll set. The driving loop and the future lane touch the queues
/// through `Domains`.
pub(in crate::engine) struct Sched {
    /// the virtual clock (deterministic: hosts advance it explicitly)
    pub(in crate::engine) now_ms: u64,
    /// ---- the task scheduler ----
    /// the task table: one parked call stack per task.
    pub(in crate::engine) tasks: Tasks,
    /// tasks whose next step is due (Ready), one slot per live task.
    pub(in crate::engine) task_ready: std::collections::VecDeque<u32>,
    /// timer futures by deadline — one reference each (the `Sleep`
    /// native's arm; the settle or the cancel releases it).
    pub(in crate::engine) future_timers: std::collections::BTreeMap<u64, Vec<Slot>>,
    /// host futures a task waits on — one reference each (the poll
    /// set).
    pub(in crate::engine) future_host_pending: Vec<Slot>,
    /// the task whose stack is the machine's active stack (`Some` for
    /// one task step; the root stack is stowed in the task meanwhile).
    pub(in crate::engine) active: Option<u32>,
    /// the task whose fuel park left its stack ACTIVE (`resume()`
    /// continues it).
    pub(in crate::engine) fuel_parked: Option<u32>,
    /// the machine's ONE wake cell — the registry's Arc, carried over
    /// by the boot join. Every host future's waker wakes it
    /// (`HostWakes::bump`), so a driving loop parked on it wakes exactly
    /// when a host future makes progress. One cell per machine, shared
    /// by every host future in it.
    wakes: HostWakesHandle,
    /// the wake-cell epoch the CURRENT driving turn's poll started at:
    /// `run_until_idle` snapshots it before each `run_ready`, and
    /// `wait_hosts` parks for a settle SINCE it. A settle that lands
    /// between the poll and the park moves the cell past this epoch,
    /// so the park answers at once and the loop re-polls (the
    /// race-free re-check — a park against the post-poll epoch could
    /// hang on work that already landed). Single-threaded machine:
    /// a `Cell`, no sync.
    seen: std::cell::Cell<u64>,
}

impl Sched {
    /// The one constructor — the machine's one wake cell (the
    /// registry's Arc, carried over by the boot join).
    pub(in crate::engine) fn new(wakes: HostWakesHandle) -> Sched {
        Sched {
            now_ms: 0,
            tasks: super::task::Tasks::new(),
            task_ready: std::collections::VecDeque::new(),
            future_timers: std::collections::BTreeMap::new(),
            future_host_pending: Vec::new(),
            active: None,
            fuel_parked: None,
            wakes,
            seen: std::cell::Cell::new(0),
        }
    }
}

impl Vm {
    /// The virtual clock (deterministic tests: hosts advance it; the
    /// sleep native arms deadlines against it).
    pub fn now_ms(&self) -> u64 {
        self.sched().now_ms
    }
    /// Advance/reset the virtual clock. `next_deadline` answers the
    /// earliest timer deadline; the host sets the clock to it (or
    /// sleeps wall-time and sets the wall value).
    pub fn set_now(&mut self, t_ms: u64) {
        self.domains().sched.now_ms = t_ms;
    }

    /// The machine's ONE wake cell (a clone of the Arc the boot join
    /// carried over from the registry) — every host future's waker is
    /// derived from it, and the driving loop's park lane (`wait_hosts`,
    /// ridden by `run_until_idle`) waits on it. Every wake bumps the
    /// generation; a waiter that parked before it wakes.
    pub fn host_wakes(&self) -> HostWakesHandle {
        self.sched().wakes.clone()
    }

    /// The machine's one host-future waker — `Waker::from` the wake cell.
    pub(crate) fn host_waker(&self) -> std::task::Waker {
        std::task::Waker::from(self.host_wakes())
    }

    /// Expire due timer futures — each expired one settles
    /// `Done(nil)` and the expiry releases the map's reference —
    /// answering the earliest remaining deadline (the host loop's
    /// next wake).
    pub fn next_deadline(&mut self) -> Option<u64> {
        while let Some((&d, _)) = self.sched().future_timers.iter().next() {
            if d > self.sched().now_ms {
                break;
            }
            let slots = self
                .domains()
                .sched
                .future_timers
                .remove(&d)
                .unwrap_or_default();
            for f in slots {
                self.settle(f, Settled::Done, Slot::int(0));
                self.heap().release(f); // the map entry's reference
            }
        }
        self.sched().future_timers.keys().next().copied()
    }

    /// Tasks and futures not yet retired — the task queue, the timer
    /// futures, the host poll set, plus a fuel-parked task; a hung
    /// worker keeps this above zero.
    pub fn pending_tasks(&self) -> usize {
        let sched = self.sched();
        sched.task_ready.len()
            + sched.future_timers.values().map(|v| v.len()).sum::<usize>()
            + sched.future_host_pending.len()
            + usize::from(sched.fuel_parked.is_some())
    }

    /// The re-entrancy guard: a task step in progress — the loop's
    /// doors refuse. A host body may still `vm.call(..)` back into the
    /// machine (it nests on the active stack); it may not drive.
    pub(crate) fn guard_reentry(&self) -> Result<(), Trap> {
        if self.sched().active.is_some() && !self.is_parked() {
            return Err(Trap::new(
                TrapKind::Invalid,
                "the driving loop is already running — a host body may not re-enter it",
            ));
        }
        Ok(())
    }

    /// Drain the task queue, then poll the host futures, then drain
    /// again — until a spin produces no completion (the poll wakes
    /// awaiters into the task queue; one pass settles a completed
    /// host future end to end). Every entry's reference is released
    /// exactly once.
    pub fn run_ready(&mut self) -> Result<usize, Trap> {
        self.guard_reentry()?;
        let mut n = self.drain_tasks()?;
        while self.poll_future_hosts()? {
            n += self.drain_tasks()?;
        }
        Ok(n)
    }

    /// Park until a host future settles (or `timeout` fires) — answers
    /// whether the wake fired. Only from the driving thread, and only
    /// while the machine is quiescent (between polls — `run_until_idle`
    /// is the only caller): the workers touch only their futures' shared
    /// state and this cell, so a parked driver cannot race the heap.
    /// The park's epoch is the snapshot the driving turn took BEFORE
    /// its poll (`sched.seen`): a settle that landed between the poll
    /// and this park already moved the cell past it, so the door
    /// answers `true` at once. Spurious wakeups re-poll regardless.
    pub(crate) fn wait_hosts(&self, timeout: Option<Duration>) -> bool {
        let sched = self.sched();
        sched.wakes.wait_since_for(sched.seen.get(), timeout)
    }

    /// The driving protocol, engine-owned — the one loop a host loop
    /// needs (`docs/src/reference/async.md`'s model): drain the task
    /// queue and poll the host futures to quiescence
    /// ([`Vm::run_ready`]), then, per turn —
    ///
    /// - a pending deadline: under [`Wait::Block`], park on the wake
    ///   cell bounded by it when host work shares the wait; either way,
    ///   jump the virtual clock to the deadline (`set_now` — the
    ///   deterministic fast-forward; `next_deadline` expires the due
    ///   timers as a side effect). `Wait::NonBlock` skips the park (it
    ///   never parks — the wasm lane) and lets the clock lane run;
    /// - no deadline: one probe drain ([`Vm::run_ready`]) first — the
    ///   expiry above may have JUST settled fired timer futures and
    ///   woken their awaiters, and a forever park there would hang
    ///   them. A driven round loops; a quiet round means only
    ///   host-parked work remains — under [`Wait::Block`], park until
    ///   a host future settles — forever, by law (the disclosed
    ///   best-effort-cancellation contract) — under [`Wait::NonBlock`],
    ///   answer [`Idle::WouldBlock`] (the embedder yields and
    ///   re-enters).
    ///
    /// until nothing is pending ([`Idle::Drained`]). The first trap
    /// propagates (`Err`) — other tasks may stay pending; the
    /// embedder exits.
    pub fn run_until_idle(&mut self, wait: Wait) -> Result<Idle, Trap> {
        loop {
            // the turn's epoch: every settle from here on — during the
            // poll or in the park lane — moves the cell past it, so
            // the park below can never miss one (the pre-poll
            // snapshot is the race-free re-check's whole trick)
            {
                let sched = self.sched();
                sched.seen.set(sched.wakes.generation());
            }
            self.run_ready()?;
            if self.pending_tasks() == 0 {
                return Ok(Idle::Drained);
            }
            match self.next_deadline() {
                Some(d) => {
                    // either-first, Block only: the park is bounded by
                    // the deadline (the condvar wakes on a settle; the
                    // timeout path just runs the clock out). The
                    // host-parked read is internal — the poll set's
                    // size is the loop's business, not a public door.
                    let has_host_pending = !self.sched().future_host_pending.is_empty();
                    if wait == Wait::Block && has_host_pending {
                        let wait_ms = d.saturating_sub(self.sched().now_ms);
                        self.wait_hosts(Some(Duration::from_millis(wait_ms)));
                    }
                    self.set_now(d);
                }
                None => {
                    // the expiry may have JUST settled fired timer
                    // futures (next_deadline's side effect) — one
                    // probe round answers which, BOTH policies: a
                    // driven round loops (the clock lane continues —
                    // the woken tasks get their drain; a forever park
                    // here would hang them, the wake cell moves on
                    // host settles only), a quiet round means only
                    // host parks remain — Block parks until a settle
                    // (the wait-forever law), NonBlock answers
                    // WouldBlock (the verdict's honest shape — the
                    // consumer's "one probe round", folded into the
                    // door)
                    if self.run_ready()? == 0 {
                        match wait {
                            Wait::Block => {
                                self.wait_hosts(None);
                            }
                            Wait::NonBlock => return Ok(Idle::WouldBlock),
                        }
                    }
                }
            }
        }
    }

    /// The task queue's drain: one drive step per due task (a
    /// cancelled task's stale id skips).
    pub(crate) fn drain_tasks(&mut self) -> Result<usize, Trap> {
        let mut n = 0;
        while let Some(id) = self.domains().sched.task_ready.pop_front() {
            if !self.sched().tasks.live(id) {
                continue; // a cancelled task's stale id (its wake was released)
            }
            self.drive_task(id)?;
            n += 1;
        }
        Ok(n)
    }
}
