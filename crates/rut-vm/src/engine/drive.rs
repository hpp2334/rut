//! The async driving loop — the engine half of the host loop
//! (`docs/src/reference/async.md`'s model): the ready queue, the virtual
//! clock's timers, the host futures' poll set, and the park lane.
//!
//! [`Vm::drive`] runs one future step; [`Vm::run_ready`] drains the queue
//! and polls host frames to quiescence; [`Vm::run_until_idle`] is the
//! driving protocol an embedder's loop calls under its [`Wait`] policy.

use super::*;

/// The outcome of one drive step: the driven frame either
/// ran to completion (its state field retired to null) or suspended at
/// a checkpoint (a non-null checkpoint singleton).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drive {
    Done,
    Parked,
}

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
    /// Every frame retired — the ready queue, the timers, and the
    /// host poll set are all empty.
    Drained,
    /// Host-parked work remains and the [`Wait::NonBlock`] policy
    /// forbids parking — the embedder yields and re-enters.
    WouldBlock,
}

/// The async driving loop's whole state: the ready queue, the virtual
/// clock's timers, the host futures' poll set, and the park lane (the
/// machine's one wake cell and the epoch the current turn's poll
/// started at). Private to this module — only the driving loop touches
/// the queues.
pub(in crate::engine) struct Sched {
    /// launched/parked frames to (re)drive — plain cell handles, each
    /// queue entry owning one reference (retained on enqueue, released
    /// on pop)
    ready: std::collections::VecDeque<Slot>,
    /// sleep deadlines (the VM's virtual clock) → the frames they wake
    timers: std::collections::BTreeMap<u64, Vec<Slot>>,
    /// the virtual clock (deterministic: hosts advance it explicitly)
    now_ms: u64,
    /// host futures parked on their Completers — the driving loop's
    /// poll set. Each entry owns one reference (as `ready` does); the
    /// poll drives each once per spin, releases on completion, and
    /// keeps pending entries for the next spin.
    host_pending: Vec<Slot>,
    /// the machine's ONE wake cell — the registry's Arc, carried over
    /// by the boot join. Every host future's settle bumps it
    /// (`Completer::complete`/`fail` → `HostWakes::bump`), so a
    /// driving loop parked on it wakes exactly when a settle lands.
    /// One cell per machine, shared by every host future in it.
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
            ready: std::collections::VecDeque::new(),
            timers: std::collections::BTreeMap::new(),
            now_ms: 0,
            host_pending: Vec::new(),
            wakes,
            seen: std::cell::Cell::new(0),
        }
    }

    /// Expire due timers into the ready queue; answer the earliest
    /// remaining deadline (the host loop's next wake). `None` when no
    /// timer is armed.
    fn expire_due(&mut self) -> Option<u64> {
        loop {
            let (&d, _) = self.timers.iter().next()?;
            if d <= self.now_ms {
                if let Some(waiting) = self.timers.remove(&d) {
                    // the timer entry's references transfer to the queue
                    for s in waiting {
                        self.ready.push_back(s);
                    }
                }
            } else {
                return Some(d);
            }
        }
    }
}

impl Vm {
    /// `launch_future`'s engine half: the queue owns one reference from
    /// here on (retained; released when the entry is driven).
    pub fn launch(&mut self, fut: Slot) {
        let d = self.domains();
        d.heap.retain(fut);
        d.sched.ready.push_back(fut);
    }

    /// `LaunchedFutureHandle::abort`'s engine half: flag the task's
    /// cancellation (the weave's cancelled probe reads it), re-enqueue
    /// so the probe at its checkpoint fires the drop path. `false` when
    /// already retired (state null — completed or dropped).
    pub fn cancel(&mut self, task: Slot) -> bool {
        if unsafe { task.r.is_null() } {
            return false;
        }
        let cell = cell_of(task);
        let CellData::Record { fields } = &cell.data else {
            return false;
        };
        let finished = fields
            .borrow()
            .get(rut_ir::async_frame::STATE_FIELD as usize)
            .map(|s| unsafe { s.r.is_null() })
            .unwrap_or(true);
        if finished {
            return false;
        }
        fields.borrow_mut().set(
            rut_ir::async_frame::CANCELLED_FIELD as usize,
            Slot::bool(true),
        );
        self.launch(task);
        true
    }

    /// The sleep future's yield arms its deadline here (engine-assisted
    /// mint; the timer map holds the reference until it fires).
    pub fn arm_timer(&mut self, deadline_ms: u64, fut: Slot) {
        self.heap().retain(fut);
        self.domains()
            .sched
            .timers
            .entry(deadline_ms)
            .or_default()
            .push(fut);
    }

    /// The virtual clock (deterministic tests: hosts advance it; the
    /// sleep future's yield arms deadlines against it).
    pub fn now_ms(&self) -> u64 {
        self.sched().now_ms
    }
    /// Advance/reset the virtual clock. `next_deadline` answers the
    /// earliest sleep deadline; the host sets the clock to it (or
    /// sleeps wall-time and sets the wall value).
    pub fn set_now(&mut self, t_ms: u64) {
        self.domains().sched.now_ms = t_ms;
    }

    /// The machine's ONE wake cell (a clone of the Arc the boot join
    /// carried over from the registry) — the sugars mint every host
    /// future's `Completer` against
    /// it, and the driving loop's park lane (`wait_hosts`, ridden by
    /// `run_until_idle`) waits on it. Every settle bumps the
    /// generation; a waiter that parked before it wakes.
    pub fn host_wakes(&self) -> HostWakesHandle {
        self.sched().wakes.clone()
    }

    /// Expire due timers into the ready queue; answer the earliest
    /// remaining deadline (the host loop's next wake). `None` when no
    /// timer is armed.
    pub fn next_deadline(&mut self) -> Option<u64> {
        self.domains().sched.expire_due()
    }

    /// Frames not yet retired: the ready queue, the armed timers, and
    /// the host futures parked on their Completers — the host loop's
    /// idle test. A worker that never completes keeps this above zero
    /// (the disclosed best-effort cancellation law: the thread runs to
    /// its blocking completion).
    pub fn pending_tasks(&self) -> usize {
        let sched = self.sched();
        sched.ready.len()
            + sched.timers.values().map(|v| v.len()).sum::<usize>()
            + sched.host_pending.len()
    }

    /// Drain the ready queue, then poll the host futures, then drain
    /// again — until a spin produces no completion (the poll wakes
    /// awaiters into the ready queue; one pass settles a completed
    /// host future end to end). Every entry's reference is released
    /// exactly once, here or in the poll set's own walk.
    pub fn run_ready(&mut self) -> Result<usize, Trap> {
        let mut n = self.drain_ready()?;
        while self.poll_hosts()? {
            n += self.drain_ready()?;
        }
        Ok(n)
    }

    /// Park until a host future settles (or `timeout` fires) — answers
    /// whether the wake fired. Only from the driving thread, and only
    /// while the machine is quiescent (between polls — `run_until_idle`
    /// is the only caller): the workers touch only the Completers'
    /// atomics and this cell, so a parked driver cannot race the heap.
    ///
    /// The park's epoch is the snapshot the driving turn took BEFORE
    /// its poll (`sched.seen`), never the generation at park time: a
    /// settle that landed between the poll and this park already moved
    /// the cell past it, so the door answers `true` at once and the
    /// caller re-polls — the immediate-return shape (parking on the
    /// post-poll epoch could hang on work that already landed).
    /// Spurious wakeups are fine — the caller re-polls regardless.
    pub(crate) fn wait_hosts(&self, timeout: Option<Duration>) -> bool {
        let sched = self.sched();
        sched.wakes.wait_since_for(sched.seen.get(), timeout)
    }

    /// The driving protocol, engine-owned — the one loop a host loop
    /// needs (`docs/src/reference/async.md`'s model): drain the ready
    /// queue and poll the host futures to quiescence
    /// ([`Vm::run_ready`]), then, per turn —
    ///
    /// - a pending deadline: under [`Wait::Block`], park on the wake
    ///   cell bounded by it when host work shares the wait
    ///   (`wait_hosts(Some(d - now))` — the settle or the deadline,
    ///   whichever fires first); either way, jump the virtual clock to
    ///   the deadline (`set_now` — the deterministic fast-forward;
    ///   `next_deadline` expires the due timers as a side effect).
    ///   `Wait::NonBlock` skips the park (it never parks — the wasm
    ///   lane: a JS host can only settle OUTSIDE this call, so a park
    ///   there is a pure stall) and lets the clock lane run;
    /// - no deadline: one probe drain ([`Vm::run_ready`]) first — the
    ///   expiry above may have JUST moved fired timers into the ready
    ///   queue, and a forever park there would hang them (the wake
    ///   cell moves on host settles only). A driven round loops (the
    ///   clock lane continues — the expired frames get their drain); a
    ///   quiet round means only host-parked work remains — under
    ///   [`Wait::Block`], park until a host future settles — forever,
    ///   by law (no wall-clock budget, no hang guard; a worker that
    ///   never completes hangs the run, the disclosed
    ///   best-effort-cancellation contract) — under
    ///   [`Wait::NonBlock`], answer [`Idle::WouldBlock`] (host-parked
    ///   work remains and the policy forbids parking — the verdict's
    ///   honest shape; the embedder yields and re-enters).
    ///
    /// until nothing is pending ([`Idle::Drained`]). The first trap
    /// propagates (`Err`) — other frames may stay pending; the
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
                    let has_host_pending = !self.sched().host_pending.is_empty();
                    if wait == Wait::Block && has_host_pending {
                        let wait_ms = d.saturating_sub(self.sched().now_ms);
                        self.wait_hosts(Some(Duration::from_millis(wait_ms)));
                    }
                    self.set_now(d);
                }
                None => {
                    // the expiry may have JUST moved fired timers into
                    // the ready queue (next_deadline's side effect) —
                    // one probe round answers which, BOTH policies: a
                    // driven round loops (the clock lane continues —
                    // the expired frames get their drain; a forever
                    // park here would hang them, the wake cell moves
                    // on host settles only), a quiet round means only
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

    /// One drive step of a future: run its `yield` (`run_root` — the
    /// frame machine's root-run door, stacked above whatever crossing is
    /// running), carrying the frame alone. The answer reads off the
    /// state field: null → [`Drive::Done`] (and a registered awaiter, if
    /// any, re-enqueues), else [`Drive::Parked`].
    pub fn drive(&mut self, fut: Slot) -> Result<Drive, Trap> {
        if unsafe { fut.r.is_null() } {
            return Err(Trap::new(TrapKind::NilDeref, "drive on nil"));
        }
        let ty = cell_of(fut).ty;
        // the frame's yield slot: the image's per-type table (the
        // compiler's `frame_yield_slots` rows, precomputed per scope —
        // one O(1) read), then the vtable row's fill at it
        let fid = self
            .code()
            .yield_slot(ty)
            .map(|slot| {
                // the declared-fill law: the vtable row answers every slot
                let Some(fid) = self.code().program().vtables[ty.scope_id() as usize]
                    [ty.local_id() as usize][slot as usize]
                else {
                    unreachable!("declared-fill law, link.rs:972")
                };
                fid
            })
            .ok_or_else(|| {
                Trap::new(
                    TrapKind::Invalid,
                    format!(
                        "drive: {} is not a future — no `Future::yield` row in its vtable",
                        self.code().program().type_name(ty)
                    ),
                )
            })?;
        if self.code().program().funcs[fid as usize].host.is_some() {
            // the engine-backed thunk: a bodyless FuncCode
            // whose host body implements `Future::yield` — the sleep
            // future's timer dance. Run the crossing through the host
            // lane's door: the crossing borrows the frame (the
            // op_call rc law — retain per ref param, release after).
            // The door itself pushes/pops the crossing's `Frame::Host`,
            // so a nested rut call inside the body stacks above it.
            let params = self.code().program().funcs[fid as usize].params.clone();
            let mut snapshot = [Slot::null(); 2];
            for (i, &s) in [fut].iter().enumerate() {
                let ty = params.get(i).copied().unwrap_or(TypeId::from_bits(0));
                snapshot[i] = s;
                if self.is_ref(ty) {
                    self.heap().retain(s);
                }
            }
            let crossed = self.call_host_entry(fid, &snapshot);
            for (i, &s) in [fut].iter().enumerate() {
                if self.is_ref(params.get(i).copied().unwrap_or(TypeId::from_bits(0))) {
                    self.heap().release(s);
                }
            }
            crossed?;
        } else {
            // the call ABI (op_call_i's law): retain each argument the
            // callee's signature takes by reference; the callee's root
            // ret releases them — drive adds no references of its own
            if self.is_ref(self.param_ty(fid, 0)) {
                self.heap().retain(fut);
            }
            // a trap (including OutOfFuel) parks the frame at pc; the
            // root answer is discarded (a ref value's pending reference
            // is ours)
            let ans = self.run_root(fid, &[fut])?;
            self.discard_root_ret(ans);
        }
        let st = cell_of(fut);
        let _ = st;
        // the outcome is the state field
        let cell = cell_of(fut);
        let CellData::Record { fields } = &cell.data else {
            unreachable!("drive: the future is a frame record (verifier)")
        };
        let state = fields
            .borrow()
            .get(rut_ir::async_frame::STATE_FIELD as usize)
            .unwrap_or(Slot::null());
        if unsafe { state.r.is_null() } {
            // completion wakes the awaiter: re-enqueue (the queue takes
            // its own reference) and clear the edge — one future, one
            // awaiter, set only on the park path
            let awaiter = fields
                .borrow()
                .get(rut_ir::async_frame::AWAITER_FIELD as usize)
                .unwrap_or(Slot::null());
            if unsafe { !awaiter.r.is_null() } {
                // the launch owns its reference BEFORE the edge is
                // cleared: the edge can be the awaiter's last owner, so
                // clearing first would free it mid-wake
                self.launch(awaiter);
                self.set_record_field(
                    fut,
                    rut_ir::async_frame::AWAITER_FIELD as usize,
                    Slot::null(),
                );
            }
            Ok(Drive::Done)
        } else {
            // the park: host-future bookkeeping. A parked HOST future
            // joins the poll set itself (a launch-driven host future is
            // only ever seen here); a woven frame parked on one joins
            // ITS pending edge (the await site parks in compiled code,
            // so the poll set would otherwise never learn of it). The
            // disclosed double-await misuse is absorbed by the dedup.
            self.note_host_park(ty, fut);
            if !matches!(
                self.code().program().types.kind(ty),
                TyKind::AsyncFrame { host: true, .. }
            ) {
                // the pending CHAIN walk: a woven awaiter's own park is
                // compiled ops (the VM only sees THIS frame's park), so
                // a chain of nested awaits hides the host future at its
                // bottom — job parks on outer, outer on inner, inner on
                // the host future. Each intermediate frame's pending
                // edge leads deeper; the walk follows them until it
                // finds the host frame to join (the poll set's whole
                // business). Bounded — a misuse cycle cannot spin it.
                let mut pend = fields
                    .borrow()
                    .get(rut_ir::async_frame::PENDING_FIELD as usize)
                    .unwrap_or(Slot::null());
                let mut guard = 0u32;
                while !unsafe { pend.r.is_null() } && guard < 64 {
                    let pty = cell_of(pend).ty;
                    if matches!(
                        self.code().program().types.kind(pty),
                        TyKind::AsyncFrame { host: true, .. }
                    ) {
                        self.note_host_park(pty, pend);
                        break;
                    }
                    pend = cell_of(pend).record_get(rut_ir::async_frame::PENDING_FIELD);
                    guard += 1;
                }
            }
            Ok(Drive::Parked)
        }
    }

    /// The poll-set insert: one reference, one entry (the dedup makes
    /// a double park on the same future a no-op — the disclosed v1
    /// misuse, not a leak — and keeps the poll spin's own re-walk from
    /// duplicating the entry it is still holding).
    fn note_host_park(&mut self, ty: TypeId, fut: Slot) {
        if !matches!(
            self.code().program().types.kind(ty),
            TyKind::AsyncFrame { host: true, .. }
        ) {
            return;
        }
        if self
            .sched()
            .host_pending
            .iter()
            .any(|s| Slot::same_ref(*s, fut))
        {
            return;
        }
        self.heap().retain(fut);
        self.domains().sched.host_pending.push(fut);
    }

    /// One poll spin over the host-pending set: drive each frame once
    /// (its `Future::yield` vtable fill — the minted wrapper — runs the
    /// cancel probe / the `__yield` resumption probe). Completed frames
    /// leave the set (the entry's reference released); pending frames
    /// stay for the next spin. The walk keeps each entry IN the set
    /// while it drives, so the drive's own re-park note dedups against
    /// it, and an index walk (never `mem::take`) means a propagated
    /// trap — the fail path through `__take` — leaves every reference
    /// exactly where it belongs. Answers whether any frame COMPLETED,
    /// so `run_ready` can drain the woken awaiters in the same pass.
    fn poll_hosts(&mut self) -> Result<bool, Trap> {
        let mut completed = false;
        let mut i = 0usize;
        while i < self.sched().host_pending.len() {
            let fut = self.sched().host_pending[i];
            match self.drive(fut) {
                Ok(Drive::Done) => {
                    self.domains().sched.host_pending.remove(i);
                    self.heap().release(fut);
                    completed = true;
                }
                Ok(Drive::Parked) => i += 1,
                Err(t) => return Err(t),
            }
        }
        Ok(completed)
    }

    /// The ready queue's drain (the `run_ready` body, split so the
    /// host-poll spin can re-drain after a completion wake).
    fn drain_ready(&mut self) -> Result<usize, Trap> {
        let mut n = 0;
        let mut next = self.domains().sched.ready.pop_front();
        while let Some(fut) = next {
            let r = self.drive(fut);
            self.heap().release(fut);
            r?;
            n += 1;
            next = self.domains().sched.ready.pop_front();
        }
        Ok(n)
    }
}
