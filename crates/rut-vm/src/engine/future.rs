//! The future lane (the parked-stack law, ring 1): settle, cancel,
//! launch, race — and the task drive step. `settle` is the only way a
//! future settles; a task is one parked call stack that swaps in as
//! the machine's ONE ACTIVE stack.

/// The future payload behind a live slot — the lane's own mint.
pub(in crate::engine) fn fut_cell(
    f: Slot,
) -> &'static std::cell::RefCell<Box<crate::heap::FutureCell>> {
    let cell = cell_of(f);
    let CellData::Future(fc) = &cell.data else {
        unreachable!("the slot is not a future cell (the lane's own mint)")
    };
    fc
}

use super::frame::CallStack;
use super::task::{Park, Task};
use super::*;
use crate::heap::Listener;
use std::task::Poll;

impl Vm {
    /// The element-ref verdict for a `Future<T>` row.
    pub(in crate::engine) fn future_answer_ref(&self, ty: TypeId) -> bool {
        match self.code().program().types.kind(ty) {
            TyKind::Future { elem } => self.is_ref(*elem),
            _ => false,
        }
    }

    /// The element type of a `Future<T>` row.
    pub(in crate::engine) fn future_elem(&self, ty: TypeId) -> TypeId {
        match self.code().program().types.kind(ty) {
            TyKind::Future { elem } => *elem,
            _ => unreachable!("a future row is Future<T>"),
        }
    }

    /// The ONE door a future settles through; tears the source down.
    pub(in crate::engine) fn settle(&mut self, f: Slot, outcome: Settled, val: Slot) {
        debug_assert!(!unsafe { f.r.is_null() }, "settle on a null slot");
        enum Wake {
            Done,
            Failed(Trap),
            Cancelled,
        }
        let wake = match &outcome {
            Settled::Done => Wake::Done,
            Settled::Failed(t) => Wake::Failed(t.clone()),
            Settled::Cancelled => Wake::Cancelled,
        };
        // flip the state and classify the source: a Timer/Host source
        // is consumed here (its payload released / detached below); a
        // Race source STAYS in the cell — A6: the race owns its
        // children until it dies, and collect_ref_children releases
        // them at that death
        enum Torn {
            Timer,
            Host(Slot),
            Race(Vec<Slot>),
            None,
        }
        let (torn, listeners) = {
            let mut fc = fut_cell(f).borrow_mut();
            debug_assert!(
                !matches!(fc.state, FutureState::Settled(_)),
                "double settle"
            );
            if matches!(outcome, Settled::Done) && self.future_answer_ref(cell_of(f).ty) {
                self.heap().retain(val);
            }
            fc.answer = val;
            fc.state = FutureState::Settled(outcome);
            let taken = fc.source.take();
            let torn = match &taken {
                Some(Source::Timer { .. }) => Torn::Timer,
                Some(Source::Host { cell }) => Torn::Host(*cell),
                // A6: the source goes BACK — the children live with the race
                Some(Source::Race { children, .. }) => {
                    fc.source = taken.clone();
                    Torn::Race(children.clone())
                }
                _ => Torn::None,
            };
            (torn, std::mem::take(&mut fc.listeners))
        };
        // tear the source down (timer entry / state cell / poll edge)
        match torn {
            Torn::Timer => self.detach_future_timer(f),
            Torn::Host(cell) => {
                self.heap().release(cell);
                self.detach_host_pending(f);
            }
            Torn::Race(children) => {
                // only the race's listener entries come off the children
                for child in children {
                    self.take_race_listener(child, f);
                }
            }
            Torn::None => {}
        }
        // wake the listeners
        for l in listeners {
            match (l, &wake) {
                (Listener::Task { task, dst, .. }, Wake::Done) => {
                    self.wake_ready(task, Some((f, dst)), None);
                }
                (Listener::Task { task, .. }, Wake::Failed(trap)) => {
                    // the trap re-raises in the waiter
                    self.wake_ready(task, None, Some(trap.clone()));
                }
                (Listener::Task { task, .. }, Wake::Cancelled) => self.cancel_task(task),
                (Listener::Race(r), _) => {
                    self.race_step(r);
                    self.heap().release(r);
                }
            }
        }
    }

    /// Wake a waiting task `Ready` (answer or re-raise); dead skips.
    fn wake_ready(&mut self, task: u32, answer: Option<(Slot, u16)>, reraise: Option<Trap>) {
        if self.domains().sched.tasks.get_mut(task).is_none() {
            return;
        }
        if let Some((f, _)) = answer {
            self.heap().retain(f);
        }
        let d = self.domains();
        let t = d.sched.tasks.get_mut(task).expect("checked above");
        t.park = Park::Ready;
        t.waiting = None;
        t.answer = answer;
        t.reraise = reraise;
        d.sched.task_ready.push_back(task);
    }

    /// Remove `f`'s timer-map entry (the bucket goes when empty).
    fn detach_future_timer(&mut self, f: Slot) {
        let deadline =
            self.sched().future_timers.iter().find_map(|(&d, bucket)| {
                bucket.iter().position(|s| Slot::same_ref(*s, f)).map(|_| d)
            });
        if let Some(d) = deadline {
            let sched = self.domains().sched;
            if let Some(bucket) = sched.future_timers.get_mut(&d) {
                bucket.retain(|s| !Slot::same_ref(*s, f));
            }
            if self
                .sched()
                .future_timers
                .get(&d)
                .is_some_and(|b| b.is_empty())
            {
                self.domains().sched.future_timers.remove(&d);
            }
            // no map borrow is live — the release may cascade
            self.heap().release(f);
        }
    }

    /// Remove `f`'s host-poll entry (releasing the walk's reference).
    pub(in crate::engine) fn detach_host_pending(&mut self, f: Slot) {
        let sched = self.domains().sched;
        let hit = sched
            .future_host_pending
            .iter()
            .position(|s| Slot::same_ref(*s, f));
        if let Some(i) = hit {
            sched.future_host_pending.remove(i);
            self.heap().release(f);
        }
    }

    /// A host future gains a watcher (A1): one retained poll-set
    /// reference, deduped by identity; it leaves at settle/cancel.
    pub(in crate::engine) fn note_host_pending(&mut self, f: Slot) {
        let watched = self
            .sched()
            .future_host_pending
            .iter()
            .any(|s| Slot::same_ref(*s, f));
        if watched {
            return;
        }
        self.heap().retain(f);
        self.domains().sched.future_host_pending.push(f);
    }

    /// Swap the machine's active stack back into `id`'s task slot,
    /// clearing the step state (a resumed fuel park clears here too).
    fn stow_active(&mut self, id: u32) {
        let d = self.domains();
        let task = d.sched.tasks.get_mut(id).expect("live task");
        std::mem::swap(d.stack, &mut task.stack);
        d.sched.active = None;
        d.sched.fuel_parked = None;
    }

    /// Cancel task `id` (A5's order): the active running task is only
    /// FLAGGED (it dies at its next park); otherwise the waiting edge
    /// comes off first, the handed wake goes back, the dead id is
    /// swept, the stack unwinds (its frames' futures hand back as
    /// OWNED references), the task frees, and each handed-back future
    /// settles `Cancelled` — innermost first.
    pub(in crate::engine) fn cancel_task(&mut self, id: u32) {
        if !self.sched().tasks.live(id) {
            return; // the cascade already tore this task down (a stale id)
        }
        if self.sched().active == Some(id) && !self.is_parked() {
            if let Some(t) = self.domains().sched.tasks.get_mut(id) {
                t.cancel_requested = true;
            }
            return;
        }
        // a fuel park kept its stack in the machine
        let on_active = self.sched().active == Some(id);
        // 1. the waiting edge comes off while the parked register owns
        //    the awaited future (Waiting.fut is a non-owning copy)
        let waiting_fut = self
            .domains()
            .sched
            .tasks
            .get_mut(id)
            .and_then(|t| t.waiting.take().map(|w| w.fut));
        if let Some(wf) = waiting_fut {
            self.remove_task_listener(wf, id);
        }
        // 2. a handed wake (a retained slot — `Slot` has no Drop) goes back
        let pending_wake = self
            .domains()
            .sched
            .tasks
            .get_mut(id)
            .and_then(|t| t.answer.take());
        if let Some((wf, _dst)) = pending_wake {
            self.heap().release(wf);
        }
        // 3. the dead id is swept from the ready queue
        self.domains().sched.task_ready.retain(|t| *t != id);
        // 4. the stack unwinds — registers release; the frames'
        //    future slots hand back as OWNED references
        let futs = if on_active {
            let futs = {
                let d = self.domains();
                d.stack.release_all(d.code, d.heap)
            };
            self.stow_active(id); // the root stack returns to the machine
            futs
        } else {
            let d = self.domains();
            let task = d.sched.tasks.get_mut(id).expect("live task");
            task.stack.release_all(d.code, d.heap)
        };
        // 5. free the task (its charge refunds with it)
        self.task_refund(id);
        self.domains().sched.tasks.free(id);
        // 6. settle each handed-back future `Cancelled` (innermost
        //    first), then release it
        for f in futs {
            self.settle(f, Settled::Cancelled, Slot::int(0));
            self.heap().release(f); // the handed-back reference
        }
    }

    /// Remove `id`'s listener entry from `fut`.
    fn remove_task_listener(&mut self, fut: Slot, id: u32) {
        let mut fc = fut_cell(fut).borrow_mut();
        let hit = fc
            .listeners
            .iter()
            .position(|l| matches!(l, Listener::Task { task, .. } if *task == id));
        if let Some(i) = hit {
            fc.listeners.remove(i);
        }
    }

    /// Fail task `id`: its stack unwinds and each future it carried
    /// settles `Failed` — its waiters wake to re-raise.
    pub(in crate::engine) fn fail_task(&mut self, id: u32, trap: &Trap) {
        let futs = {
            let d = self.domains();
            d.stack.frame_futures()
        };
        {
            let d = self.domains();
            d.stack.unwind_to(d.code, d.heap, 0);
        }
        if self.sched().active == Some(id) {
            self.stow_active(id);
            if self.sched().fuel_parked == Some(id) {
                self.domains().sched.fuel_parked = None;
            }
        }
        self.task_refund(id);
        self.domains().sched.tasks.free(id);
        for f in futs {
            self.settle(f, Settled::Failed(trap.clone()), Slot::int(0));
            self.heap().release(f); // the frame's own reference
        }
    }

    /// Cancel a future: `true` iff unsettled. A task-driven future
    /// cancels its task; a source future settles `Cancelled`.
    pub(in crate::engine) fn cancel_future(&mut self, f: Slot) -> Result<bool, Trap> {
        enum Verdict {
            Settled,
            Task(u32),
            Source,
        }
        let verdict = {
            let fc = fut_cell(f).borrow();
            match &fc.state {
                FutureState::Settled(_) => Verdict::Settled,
                FutureState::Running(Driver::Task(id)) => Verdict::Task(*id),
                _ => Verdict::Source,
            }
        };
        match verdict {
            Verdict::Settled => Ok(false),
            Verdict::Task(id) => {
                self.cancel_task(id);
                Ok(true)
            }
            Verdict::Source => {
                if let Some(children) = self.race_children(f) {
                    for child in children {
                        self.cancel_future(child)?;
                    }
                }
                // a child's cancel cascade may have settled this race
                // already — the settle is one-per-future by law. A host
                // future's settle releases its box, which drops the Rust
                // handler future — cancellation is a drop.
                if !matches!(fut_cell(f).borrow().state, FutureState::Settled(_)) {
                    self.settle(f, Settled::Cancelled, Slot::int(0));
                }
                Ok(true)
            }
        }
    }

    /// A cold body future gets its task: the thunk is read out, the
    /// task stack entered over the captures.
    pub(in crate::engine) fn launch_body(&mut self, f: Slot) -> Result<(), Trap> {
        let thunk = {
            let mut fc = fut_cell(f).borrow_mut();
            debug_assert!(
                !unsafe { fc.body.r.is_null() },
                "launch on a body-less future"
            );

            std::mem::replace(&mut fc.body, Slot::null())
        };
        let (func, captures) = match &cell_of(thunk).data {
            CellData::Closure { func, captures } => (*func, captures.clone()),
            _ => unreachable!("the future's body is a closure cell (MakeFuture's mint)"),
        };
        let id = {
            let d = self.domains();
            let mut stack = CallStack::new();
            d.heap.retain(f);
            stack.enter_slots(d.code, d.heap, func, &captures, None, f);
            d.sched.tasks.alloc(Task::new(stack))
        };
        fut_cell(f).borrow_mut().state = FutureState::Running(Driver::Task(id));
        self.domains().sched.task_ready.push_back(id);
        self.heap().release(thunk); // the stack's registers hold the captures now
        Ok(())
    }

    /// Refund the task's parked-stack charge if it holds one.
    pub(in crate::engine) fn task_refund(&mut self, id: u32) {
        let charged = self
            .domains()
            .sched
            .tasks
            .get_mut(id)
            .map(|t| t.charged_bytes);
        if let Some(bytes @ 1..) = charged {
            self.heap().refund(bytes);
            if let Some(t) = self.domains().sched.tasks.get_mut(id) {
                t.charged_bytes = 0;
            }
        }
    }

    /// Charge the parked stack: measured from the ACTIVE stack before
    /// the stow, so the refund subtracts what went in. The bookkeeping
    /// follows a SUCCESSFUL charge — a refused charge (`OutOfMemory`)
    /// leaves `charged_bytes` at zero, so no later refund subtracts
    /// bytes never charged.
    fn task_charge_active(&mut self, id: u32) -> Result<(), Trap> {
        let bytes = {
            let d = self.domains();
            d.stack.bytes()
        };
        self.heap().charge(bytes)?;
        if let Some(t) = self.domains().sched.tasks.get_mut(id) {
            t.charged_bytes = bytes;
        }
        Ok(())
    }

    /// One task step: stow a fuel-parked predecessor, swap the task's
    /// stack in, deliver the wake, run — then charge, free, or park.
    pub(in crate::engine) fn drive_task(&mut self, id: u32) -> Result<(), Trap> {
        self.abandon_fuel_parked();
        debug_assert!(self.sched().active.is_none(), "one drive step at a time");
        self.task_refund(id);
        {
            let d = self.domains();
            let task = d.sched.tasks.get_mut(id).expect("live task");
            std::mem::swap(d.stack, &mut task.stack);
            d.sched.active = Some(id);
        }
        let (wake, reraise) = {
            let d = self.domains();
            let t = d.sched.tasks.get_mut(id).expect("live task");
            (t.answer.take(), t.reraise.take())
        };
        if let Some((f, dst)) = wake {
            self.store_task_answer(f, dst);
        }
        // a re-raised trap FAILS the task — never the fuel arm: the
        // wake lands right after a park (`is_parked()` is true), and a
        // fuel re-park here would lose the re-raise (A8)
        if let Some(t) = reraise {
            self.fail_task(id, &t);
            return Err(t);
        }
        let outcome = self.run_loop();
        self.end_step(id, outcome)
    }

    /// The step's epilogue: free, charge, park on fuel, or fail; the
    /// disposal drain runs either way.
    pub(in crate::engine) fn end_step(
        &mut self,
        id: u32,
        outcome: Result<Step, Trap>,
    ) -> Result<(), Trap> {
        match outcome {
            Ok(Step::Ret(root)) => {
                // the answer's ref belongs to the future (the settle
                // retained it) — the root answer is discarded
                self.discard_root_ret(root);
                self.stow_active(id);
                self.task_refund(id);
                self.domains().sched.tasks.free(id);
                self.drain_disposal_unit()
            }
            Ok(Step::Parked) => {
                // the charge measures the parked stack BEFORE the stow
                let charged = self.task_charge_active(id);
                self.stow_active(id);
                charged?;
                self.drain_disposal_unit()
            }
            Ok(Step::Cancelled) => self.drain_disposal_unit(), // the op tore the task down
            Err(t) if t.kind == TrapKind::OutOfFuel && self.is_parked() => {
                if let Some(task) = self.domains().sched.tasks.get_mut(id) {
                    task.park = Park::Fuel;
                }
                let charged = self.task_charge_active(id);
                self.domains().sched.fuel_parked = Some(id);
                charged?; // the stack STAYS active
                Err(t)
            }
            Err(t) => {
                self.fail_task(id, &t);
                Err(t)
            }
        }
    }

    /// A4: an abandoned fuel park is a cancellation — the next drive
    /// step cancels the fuel-parked task through `cancel_task` (its
    /// future settles `Cancelled`, its charge refunds). `resume()` is
    /// the one door that continues a fuel park.
    pub(in crate::engine) fn abandon_fuel_parked(&mut self) {
        let Some(t) = self.sched().fuel_parked else {
            return;
        };
        self.domains().sched.fuel_parked = None; // the park is abandoned
        self.cancel_task(t);
    }

    /// One poll spin over the host futures: poll each box once; a ready
    /// one leaves the set and settles the future. Answers whether any
    /// completed.
    pub(in crate::engine) fn poll_future_hosts(&mut self) -> Result<bool, Trap> {
        let mut completed = false;
        let mut i = 0usize;
        while i < self.sched().future_host_pending.len() {
            let f = self.sched().future_host_pending[i];
            let cell = match &fut_cell(f).borrow().source {
                Some(Source::Host { cell }) => *cell,
                _ => unreachable!("the poll set holds host futures only"),
            };
            let declared = self.future_elem(cell_of(f).ty);
            match self.poll_host_box(cell, declared)? {
                Poll::Pending => {
                    i += 1;
                    continue;
                }
                Poll::Ready(Ok(ans)) => {
                    self.domains().sched.future_host_pending.remove(i);
                    completed = true;
                    self.settle(f, Settled::Done, ans);
                    if self.future_answer_ref(cell_of(f).ty) {
                        // the marshal's pending ref went into the answer lane via
                        // the settle's retain — this one goes back
                        self.heap().release(ans);
                    }
                }
                Poll::Ready(Err(t)) => {
                    self.domains().sched.future_host_pending.remove(i);
                    completed = true;
                    self.settle(f, Settled::Failed(t), Slot::int(0));
                }
            }
            // the walk's reference releases AFTER the settle: for an
            // awaiter-less future it is the last one, and the settle
            // needs its cell alive.
            self.heap().release(f);
        }
        Ok(completed)
    }
}
