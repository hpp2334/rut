//! The task capsule (the parked-stack law, ring 1): a task is ONE
//! parked call stack plus its park reason. Suspending stops the stack
//! and keeps it — no frame ever copies its state anywhere to survive a
//! park — and resuming swaps it back in as the machine's active stack.
//!
//! Private fields, doors only (the capsule law). [`Tasks`] is the
//! slot-map: ids are `u32`, a freed slot goes to the free list, a stale
//! id reads as no task (the cancelled cascade's guard).

use super::frame::CallStack;
use super::*;

/// One parked task: its stack (the parked frames), why it is parked,
/// and the wake the task will read when it next runs.
pub(in crate::engine) struct Task {
    /// the parked stack — swapped into the machine's active slot for
    /// the task's step, stowed back here at the park.
    pub(in crate::engine) stack: CallStack,
    /// why the task is not running: due to run (`Ready`), out of fuel
    /// mid-step (its stack stays ACTIVE — the machine's — until it
    /// resumes or dies), or waiting on a future.
    pub(in crate::engine) park: Park,
    /// while [`Park::Waiting`]: the future the task parked on (a
    /// borrow — the future's listener entry and the task's own parked
    /// registers keep it alive) and the await's register pair.
    pub(in crate::engine) waiting: Option<Waiting>,
    /// the wake: the settled future (owns one reference until the task
    /// runs — [`Vm::drive_task`] releases it) and the await's dst.
    pub(in crate::engine) answer: Option<(Slot, u16)>,
    /// the wake with a failure: the settled future failed and the trap
    /// re-raises in this waiter.
    pub(in crate::engine) reraise: Option<Trap>,
    /// a cancel requested while the task was running: the task dies at
    /// its next park (law 7 — a task can only be cancelled while
    /// parked, or it is flagged and dies there).
    pub(in crate::engine) cancel_requested: bool,
    /// the parked-stack charge the task currently holds (0 = none).
    /// Set at every park — the charged byte count is measured from the
    /// parked stack itself — and cleared at every refund (the task
    /// next runs, dies, or is destroyed).
    pub(in crate::engine) charged_bytes: u64,
}

/// What a waiting task parked on: the future (a borrow — the future's
/// listener entry and the task's own parked registers keep it alive).
/// The await's register pair rides the listener entry; the parked
/// register already states the fut_reg fact (the one-record law).
pub(in crate::engine) struct Waiting {
    pub(in crate::engine) fut: Slot,
}

pub(in crate::engine) enum Park {
    /// due to run — sitting in `Sched::task_ready`.
    Ready,
    /// parked by the fuel budget mid-step: the task's stack STAYS the
    /// machine's active stack until `resume()` continues it or the task
    /// dies.
    Fuel,
    /// parked on a future's settle.
    Waiting,
}

/// The task table: slot-map + free list. `None` is a dead slot — a
/// stale id (a cancelled cascade racing a reuse) reads as no task.
pub(in crate::engine) struct Tasks {
    slots: Vec<Option<Task>>,
    free: Vec<u32>,
}

impl Task {
    /// A fresh task over `stack`: Ready, uncharged, no wake pending.
    pub(in crate::engine) fn new(stack: CallStack) -> Task {
        Task {
            stack,
            park: Park::Ready,
            waiting: None,
            answer: None,
            reraise: None,
            cancel_requested: false,
            charged_bytes: 0,
        }
    }
}

impl crate::engine::vm::Vm {
    /// Deliver a wake's answer into `dst` (retained iff the element is
    /// ref-repr, the displaced value released); the wake's own
    /// reference to the future goes back.
    pub(in crate::engine) fn store_task_answer(&mut self, f: Slot, dst: u16) {
        let (ans, answer_ref) = (
            crate::engine::future::fut_cell(f).borrow().answer,
            self.future_answer_ref(cell_of(f).ty),
        );
        if answer_ref {
            self.heap().retain(ans);
        }
        let old = self.swap_reg(dst, ans);
        if self.is_ref(self.regs_ty(dst)) {
            self.heap().release(old);
        }
        self.heap().release(f);
    }
}

impl Tasks {
    pub(in crate::engine) fn new() -> Tasks {
        Tasks {
            slots: Vec::new(),
            free: Vec::new(),
        }
    }

    /// Allocate a task id (free list first).
    pub(in crate::engine) fn alloc(&mut self, task: Task) -> u32 {
        match self.free.pop() {
            Some(id) => {
                self.slots[id as usize] = Some(task);
                id
            }
            None => {
                let id = self.slots.len() as u32;
                self.slots.push(Some(task));
                id
            }
        }
    }

    /// The task at `id` — `None` for a dead slot (a stale id).
    pub(in crate::engine) fn get(&self, id: u32) -> Option<&Task> {
        self.slots.get(id as usize).and_then(|t| t.as_ref())
    }

    pub(in crate::engine) fn get_mut(&mut self, id: u32) -> Option<&mut Task> {
        self.slots.get_mut(id as usize).and_then(|t| t.as_mut())
    }

    /// Is `id` a live task?
    pub(in crate::engine) fn live(&self, id: u32) -> bool {
        self.get(id).is_some()
    }

    /// Free `id`: drop the task (its stack, its held answer reference),
    /// recycle the slot.
    pub(in crate::engine) fn free(&mut self, id: u32) {
        if let Some(slot) = self.slots.get_mut(id as usize) {
            if slot.take().is_some() {
                self.free.push(id);
            }
        }
    }
}
