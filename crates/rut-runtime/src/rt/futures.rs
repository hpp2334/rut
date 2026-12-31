//! Stackless futures, tasks, the two-level ready queue, timers, races and
//! future-cell lifetime.

use rut_abi::packet::TrapKind;
use rut_abi::runtime::{FutureAwaitStatus, PollStatus};

use super::cells::{self, CellBody, CellKind};
use super::heap::HeapAlloc;
use super::state::{self, enqueue_task, new_task, state, OwnerKind, TaskOwner, WaitReason};
use super::support::{RBox, RVec};
use super::sys;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Settled {
    Done,
    Failed,
    Cancelled,
}

pub enum FutState {
    Cold,
    Running,
    Settled(Settled),
}

pub struct GuestSource {
    pub poll_fn: i32,
    pub release_fn: i32,
    pub state_ptr: i32,
    pub released: bool,
    pub task: Option<u32>,
}

pub enum Source {
    Guest(GuestSource),
    Host {
        host_handle: u32,
    },
    Timer,
    Manual,
    Race {
        children: RVec<i32, HeapAlloc>,
        started: bool,
    },
}

pub struct Waiter {
    pub task: u32,
    pub task_gen: u32,
    pub owner_fut: i32,
}

pub struct FutureInner {
    pub state: FutState,
    pub source: Option<Source>,
    pub elem_ty: u32,
    pub answer_bits: u64,
    pub answer_ty: u32,
    pub trap: i32,
    pub waiters: RVec<Waiter, HeapAlloc>,
    pub race_watchers: RVec<i32, HeapAlloc>,
    pub cancel_requested: bool,
    /// Owning task (id + generation) when minted while a task executed.
    pub owner: Option<TaskOwner>,
}

impl FutureInner {
    pub fn new(
        state: FutState,
        source: Option<Source>,
        elem_ty: u32,
        alloc: HeapAlloc,
    ) -> FutureInner {
        FutureInner {
            state,
            source,
            elem_ty,
            answer_bits: 0,
            answer_ty: 0,
            trap: 0,
            waiters: RVec::new_in(alloc),
            race_watchers: RVec::new_in(alloc),
            cancel_requested: false,
            owner: None,
        }
    }
}

pub fn is_future(handle: i32) -> bool {
    cells::kind_of(handle) == Some(CellKind::Future)
}

pub fn future_mut(handle: i32) -> Option<&'static mut FutureInner> {
    let ptr = cells::cell_ptr(handle)?;
    match unsafe { &mut (*ptr).body } {
        CellBody::Future(inner) => Some(inner),
        _ => None,
    }
}

pub fn new_future(fut_state: FutState, source: Option<Source>, elem_ty: u32) -> i32 {
    let alloc = state().alloc;
    let inner = FutureInner::new(fut_state, source, elem_ty, alloc);
    let handle = cells::new_cell(
        0,
        CellKind::Future,
        CellBody::Future(RBox::new_in(inner, alloc)),
    );
    attach_owner(handle);
    handle
}

fn attach_owner(fut_handle: i32) {
    let st = state();
    let current = st.current_task;
    if current == 0 {
        return;
    }
    let Some(task) = st.tasks.get_mut(&current) else {
        return;
    };
    let generation = task.generation;
    let Some(inner) = future_mut(fut_handle) else {
        return;
    };
    inner.owner = Some(TaskOwner {
        task: current,
        generation,
    });
    if !task.owned_futures.contains(&fut_handle) {
        task.owned_futures.push(fut_handle);
    }
}

fn detach_owner(fut_handle: i32) {
    let Some(inner) = future_mut(fut_handle) else {
        return;
    };
    let Some(owner) = inner.owner.take() else {
        return;
    };
    let st = state();
    if let Some(task) = st.tasks.get_mut(&owner.task) {
        if task.generation == owner.generation {
            task.owned_futures.retain(|&h| h != fut_handle);
        }
    }
}

pub fn future_state(handle: i32) -> Option<Settled> {
    let inner = future_mut(handle)?;
    match inner.state {
        FutState::Settled(s) => Some(s),
        _ => None,
    }
}

fn guest_cleanup_state_no_release(source: &mut GuestSource) {
    if !source.released {
        source.released = true;
        if source.state_ptr != 0 {
            cells::free_state_cell_of_ptr(source.state_ptr);
            source.state_ptr = 0;
        }
        source.release_fn = 0;
    }
}

fn guest_release_state_with_thunk(source: &mut GuestSource) {
    if source.released {
        return;
    }
    source.released = true;
    if source.release_fn != 0 && source.state_ptr != 0 {
        sys::call_thunk1(source.release_fn, source.state_ptr);
        super::faults::escalate_if_fault();
    }
    if source.state_ptr != 0 {
        cells::free_state_cell_of_ptr(source.state_ptr);
        source.state_ptr = 0;
    }
    source.release_fn = 0;
}

// ---- waiting / waking ----

pub fn register_waiter(fut_handle: i32, task: u32, task_gen: u32, owner_fut: i32) {
    let Some(inner) = future_mut(fut_handle) else {
        return;
    };
    if inner.waiters.iter().any(|w| w.task == task) {
        return;
    }
    inner.waiters.push(Waiter {
        task,
        task_gen,
        owner_fut,
    });
}

fn wake_waiters(fut_handle: i32) {
    let alloc = state().alloc;
    let Some(inner) = future_mut(fut_handle) else {
        return;
    };
    let mut waiters = RVec::new_in(alloc);
    core::mem::swap(&mut inner.waiters, &mut waiters);
    let st = state();
    for w in waiters {
        sys::fuel_check(1);
        let _owner_fut = w.owner_fut;
        if let Some(t) = st.tasks.get_mut(&w.task) {
            if t.generation != w.task_gen {
                continue;
            }
            t.wait = WaitReason::None;
            if t.running || st.current_task == w.task {
                t.pending_ready = true;
                t.wake_priority = true;
            } else {
                enqueue_task(st, w.task, true);
            }
        }
    }
}

fn notify_race_watchers(child: i32) {
    let alloc = state().alloc;
    let Some(inner) = future_mut(child) else {
        return;
    };
    let mut watchers = RVec::new_in(alloc);
    core::mem::swap(&mut inner.race_watchers, &mut watchers);
    for r in watchers {
        sys::fuel_check(1);
        if is_future(r) {
            race_step(r);
        }
    }
}

pub fn remove_waiter(fut_handle: i32, task: u32) {
    if let Some(inner) = future_mut(fut_handle) {
        inner.waiters.retain(|w| w.task != task);
    }
}

fn remove_race_watcher(child: i32, race: i32) {
    if let Some(inner) = future_mut(child) {
        inner.race_watchers.retain(|&r| r != race);
    }
}

pub fn detach_host_future(host_handle: u32, fut_handle: i32) {
    let st = state();
    if st.host_futures.get(&host_handle) == Some(&fut_handle) {
        st.host_futures.remove(&host_handle);
    }
}

/// Detach a waiter task from its awaited child future. The timer entry and
/// host-future map/cancel/release record belong to the child future cell, not
/// the waiter: a child may have many waiters, so only the child future's own
/// settle/abort/teardown touches its source. Cancelling or dropping one
/// waiter only removes its waiter registration.
fn detach_task_wait(task_id: u32, wait: WaitReason) {
    match wait {
        WaitReason::None => {}
        WaitReason::ChildFuture(c) | WaitReason::Timer(c) => remove_waiter(c, task_id),
        WaitReason::HostFuture { fut, .. } => remove_waiter(fut, task_id),
    }
}

// ---- settle ----

fn settle_terminal(fut_handle: i32, settled: Settled, bits: u64, ty: u32, trap: i32) {
    let Some(inner) = future_mut(fut_handle) else {
        return;
    };
    if !matches!(inner.state, FutState::Running | FutState::Cold) {
        if trap != 0 {
            cells::release(trap);
        } else if ty != 0 && cells::type_is_ref(ty) && bits != 0 {
            cells::release(bits as u32 as i32);
        }
        return;
    }
    inner.state = FutState::Settled(settled);
    match settled {
        Settled::Done => {
            inner.answer_bits = bits;
            inner.answer_ty = ty;
            inner.trap = 0;
        }
        Settled::Failed => {
            inner.trap = trap;
        }
        Settled::Cancelled => {}
    }
    let taken = inner.source.take();
    match taken {
        Some(Source::Guest(g)) => {
            // keep the guest source until complete_poll frees it
            inner.source = Some(Source::Guest(g));
        }
        Some(Source::Timer) => {
            state::detach_timer(state(), fut_handle);
        }
        Some(Source::Host { host_handle }) => {
            detach_host_future(host_handle, fut_handle);
        }
        Some(Source::Race { children, .. }) => {
            // On settle: detach every child watcher, cancel/detach unsettled
            // losers, then drop every child ref; the race source is cleared
            // so cell death/cancel never releases the children a second time.
            for c in children {
                sys::fuel_check(1);
                remove_race_watcher(c, fut_handle);
                let unsettled =
                    future_mut(c).is_some_and(|ci| !matches!(ci.state, FutState::Settled(_)));
                if unsettled {
                    let _ = cancel_future_recursive(c);
                }
                cells::release(c);
            }
        }
        Some(Source::Manual) | None => {}
    }
    wake_waiters(fut_handle);
    notify_race_watchers(fut_handle);
}

// ---- intrinsics ----

pub fn state_alloc(desc: u32) -> i32 {
    cells::alloc_state_cell(desc)
}

pub fn future_mint(poll_fn: i32, release_fn: i32, state_ptr: i32) -> i32 {
    if state_ptr <= 0 {
        cells::raise_fault(TrapKind::Invalid, "future_mint: null state pointer");
        return 0;
    }
    let cell = cells::state_cell_of(state_ptr);
    let Some(h) = cells::header(cell) else {
        cells::raise_fault(TrapKind::Invalid, "future_mint: invalid state cell");
        return 0;
    };
    if h.kind != CellKind::State as u32 {
        cells::raise_fault(TrapKind::Invalid, "future_mint: not a state cell");
        return 0;
    }
    let _ = h.ty;
    let src = GuestSource {
        poll_fn,
        release_fn,
        state_ptr,
        released: false,
        task: None,
    };
    new_future(FutState::Cold, Some(Source::Guest(src)), 0)
}

fn start_guest_task(fut_handle: i32, owner: OwnerKind, priority: bool) -> u32 {
    let st = state();
    let (poll_fn, state_ptr) = {
        let Some(inner) = future_mut(fut_handle) else {
            return 0;
        };
        match inner.source.as_mut() {
            Some(Source::Guest(g)) => (g.poll_fn, g.state_ptr),
            _ => return 0,
        }
    };
    let id = new_task(st, fut_handle, poll_fn, state_ptr, owner);
    if let Some(inner) = future_mut(fut_handle) {
        if let Some(Source::Guest(g)) = inner.source.as_mut() {
            g.task = Some(id);
        }
        inner.state = FutState::Running;
    }
    if matches!(owner, OwnerKind::Launched | OwnerKind::Root) {
        cells::retain(fut_handle);
    }
    enqueue_task(st, id, priority);
    id
}

pub fn future_await(child: i32) -> i32 {
    if !is_future(child) {
        cells::raise_fault(TrapKind::Invalid, "future_await: invalid future handle");
        return FutureAwaitStatus::Failed as i32;
    }
    let st = state();
    let current = st.current_task;
    let (owner_fut, task_gen) = match st.tasks.get(&current) {
        Some(t) => (t.fut, t.generation),
        None => {
            cells::raise_fault(TrapKind::Invalid, "future_await: no current task");
            return FutureAwaitStatus::Failed as i32;
        }
    };
    if future_cancelled(child) == 1 {
        let _ = cancel_future_recursive(child);
        return FutureAwaitStatus::Cancelled as i32;
    }
    let state_kind = {
        let inner = future_mut(child).expect("validated");
        match inner.state {
            FutState::Settled(Settled::Done) => return FutureAwaitStatus::Ready as i32,
            FutState::Settled(Settled::Failed) => return FutureAwaitStatus::Failed as i32,
            FutState::Settled(Settled::Cancelled) => return FutureAwaitStatus::Cancelled as i32,
            FutState::Cold => 0,
            FutState::Running => 1,
        }
    };
    if state_kind == 0 {
        let is_guest = matches!(
            future_mut(child).and_then(|i| i.source.as_ref()),
            Some(Source::Guest(_))
        );
        let is_race = matches!(
            future_mut(child).and_then(|i| i.source.as_ref()),
            Some(Source::Race { .. })
        );
        if is_guest {
            let _ = start_guest_task(child, OwnerKind::InlineChild, true);
            register_waiter(child, current, task_gen, owner_fut);
            if let Some(t) = st.tasks.get_mut(&current) {
                t.wait = WaitReason::ChildFuture(child);
            }
            return FutureAwaitStatus::ColdStarted as i32;
        }
        if is_race {
            start_race(child);
            if let Some(inner) = future_mut(child) {
                if let FutState::Settled(s) = inner.state {
                    return match s {
                        Settled::Done => FutureAwaitStatus::Ready as i32,
                        Settled::Failed => FutureAwaitStatus::Failed as i32,
                        Settled::Cancelled => FutureAwaitStatus::Cancelled as i32,
                    };
                }
            }
            register_waiter(child, current, task_gen, owner_fut);
            if let Some(t) = st.tasks.get_mut(&current) {
                t.wait = WaitReason::ChildFuture(child);
            }
            return FutureAwaitStatus::Pending as i32;
        }
        return FutureAwaitStatus::Cancelled as i32;
    }
    register_waiter(child, current, task_gen, owner_fut);
    let wait_reason = match future_mut(child).and_then(|i| i.source.as_ref()) {
        Some(Source::Timer) => WaitReason::Timer(child),
        Some(Source::Host { host_handle }) => WaitReason::HostFuture {
            host: *host_handle,
            fut: child,
        },
        _ => WaitReason::ChildFuture(child),
    };
    if let Some(t) = st.tasks.get_mut(&current) {
        t.wait = wait_reason;
    }
    FutureAwaitStatus::Pending as i32
}

fn detach_owned_list(task_id: u32, generation: u32, owned: RVec<i32, HeapAlloc>) {
    for child in owned {
        sys::fuel_check(1);
        if let Some(inner) = future_mut(child) {
            if inner.owner
                == Some(TaskOwner {
                    task: task_id,
                    generation,
                })
            {
                inner.owner = None;
            }
        }
    }
}

fn settle_cancelled_in_place(fut_handle: i32) {
    let Some(inner) = future_mut(fut_handle) else {
        return;
    };
    if matches!(inner.state, FutState::Settled(_)) {
        return;
    }
    inner.cancel_requested = true;
    inner.state = FutState::Settled(Settled::Cancelled);
}

fn wake_cancelled(fut_handle: i32) {
    wake_waiters(fut_handle);
    notify_race_watchers(fut_handle);
}

fn cancel_task_owned(task_id: u32, generation: u32) {
    let alloc = state().alloc;
    let owned = {
        let st = state();
        let Some(t) = st.tasks.get_mut(&task_id) else {
            return;
        };
        if t.generation != generation {
            return;
        }
        let mut snap = RVec::new_in(alloc);
        core::mem::swap(&mut t.owned_futures, &mut snap);
        snap
    };
    for child in owned {
        sys::fuel_check(1);
        if let Some(inner) = future_mut(child) {
            if inner.owner
                == Some(TaskOwner {
                    task: task_id,
                    generation,
                })
            {
                inner.owner = None;
            }
        }
        if !is_future(child) {
            continue;
        }
        let settled = future_mut(child).is_some_and(|i| matches!(i.state, FutState::Settled(_)));
        if !settled {
            let _ = cancel_future_recursive(child);
        }
    }
}

fn cancel_task_inner(task_id: u32) -> bool {
    let st = state();
    let (generation, fut_handle, started, running, current, wait_kind, owner_kind) = {
        let Some(t) = st.tasks.get_mut(&task_id) else {
            return false;
        };
        if t.cancel_requested {
            return false;
        }
        t.cancel_requested = true;
        (
            t.generation,
            t.fut,
            t.started,
            t.running,
            st.current_task == task_id,
            t.wait,
            t.owner,
        )
    };
    if is_future(fut_handle) {
        if let Some(inner) = future_mut(fut_handle) {
            if !matches!(inner.state, FutState::Settled(_)) {
                inner.cancel_requested = true;
            }
        }
    }
    cancel_task_owned(task_id, generation);
    if !started {
        let removed = st.tasks.remove(&task_id);
        if let Some(task) = removed {
            detach_owned_list(task_id, generation, task.owned_futures);
        }
        st.ready_priority.retain(|t| *t != task_id);
        st.ready_fifo.retain(|t| *t != task_id);
        if st.current_task == task_id {
            st.current_task = 0;
        }
        if is_future(fut_handle) {
            let taken = future_mut(fut_handle).and_then(|i| i.source.take());
            if let Some(Source::Guest(mut g)) = taken {
                guest_release_state_with_thunk(&mut g);
            }
            settle_cancelled_in_place(fut_handle);
            wake_cancelled(fut_handle);
            if matches!(owner_kind, OwnerKind::Launched | OwnerKind::Root) {
                cells::release(fut_handle);
            }
        }
        return true;
    }
    if !matches!(wait_kind, WaitReason::None) {
        if let Some(t) = st.tasks.get_mut(&task_id) {
            t.wait = WaitReason::None;
        }
        detach_task_wait(task_id, wait_kind);
    }
    if running || current {
        if let Some(t) = st.tasks.get_mut(&task_id) {
            t.pending_ready = true;
            t.wake_priority = true;
        }
    } else {
        enqueue_task(st, task_id, true);
    }
    if is_future(fut_handle) {
        settle_cancelled_in_place(fut_handle);
        wake_cancelled(fut_handle);
    }
    true
}

#[derive(Clone, Copy)]
enum CancelSrc {
    Guest(Option<u32>),
    Host,
    Timer,
    Manual,
    Race,
    None,
}

fn do_cancel_future(fut_handle: i32) {
    if !is_future(fut_handle) {
        return;
    }
    let src = match future_mut(fut_handle) {
        Some(inner) => {
            if matches!(inner.state, FutState::Settled(_)) {
                return;
            }
            match inner.source.as_ref() {
                Some(Source::Guest(g)) => CancelSrc::Guest(g.task),
                Some(Source::Host { .. }) => CancelSrc::Host,
                Some(Source::Timer) => CancelSrc::Timer,
                Some(Source::Manual) => CancelSrc::Manual,
                Some(Source::Race { .. }) => CancelSrc::Race,
                None => CancelSrc::None,
            }
        }
        None => return,
    };
    match src {
        CancelSrc::Guest(Some(task_id)) if state().tasks.contains_key(&task_id) => {
            let _ = cancel_task_inner(task_id);
            settle_cancelled_in_place(fut_handle);
            wake_cancelled(fut_handle);
        }
        CancelSrc::Guest(_) => {
            let taken = future_mut(fut_handle).and_then(|i| i.source.take());
            if let Some(Source::Guest(mut g)) = taken {
                guest_release_state_with_thunk(&mut g);
            }
            settle_cancelled_in_place(fut_handle);
            wake_cancelled(fut_handle);
        }
        CancelSrc::Timer => {
            settle_cancelled_in_place(fut_handle);
            let _ = future_mut(fut_handle).and_then(|i| i.source.take());
            state::detach_timer(state(), fut_handle);
            wake_cancelled(fut_handle);
        }
        CancelSrc::Host => {
            settle_cancelled_in_place(fut_handle);
            let taken = future_mut(fut_handle).and_then(|i| i.source.take());
            if let Some(Source::Host { host_handle }) = taken {
                let _ = sys::host_future_cancel_hook(host_handle as i32);
                sys::host_future_release_hook(host_handle as i32);
                detach_host_future(host_handle, fut_handle);
            }
            wake_cancelled(fut_handle);
        }
        CancelSrc::Race => {
            settle_cancelled_in_place(fut_handle);
            let taken = future_mut(fut_handle).and_then(|i| i.source.take());
            if let Some(Source::Race { children, .. }) = taken {
                for c in children {
                    sys::fuel_check(1);
                    remove_race_watcher(c, fut_handle);
                    let _ = cancel_future_recursive(c);
                    cells::release(c);
                }
            }
            wake_cancelled(fut_handle);
        }
        CancelSrc::Manual | CancelSrc::None => {
            settle_cancelled_in_place(fut_handle);
            let _ = future_mut(fut_handle).and_then(|i| i.source.take());
            wake_cancelled(fut_handle);
        }
    }
}

fn cancel_future_recursive(fut_handle: i32) -> bool {
    if !is_future(fut_handle) {
        return false;
    }
    let (settled, already) = match future_mut(fut_handle) {
        Some(inner) => (
            matches!(inner.state, FutState::Settled(_)),
            inner.cancel_requested,
        ),
        None => return false,
    };
    if settled || already {
        return false;
    }
    if let Some(inner) = future_mut(fut_handle) {
        inner.cancel_requested = true;
    }
    do_cancel_future(fut_handle);
    true
}

pub fn future_cancelled(fut_handle: i32) -> i32 {
    if !is_future(fut_handle) {
        return -1;
    }
    let inner = future_mut(fut_handle).expect("validated");
    if inner.cancel_requested || matches!(inner.state, FutState::Settled(Settled::Cancelled)) {
        1
    } else {
        0
    }
}

fn task_answering(fut_handle: i32) -> bool {
    let st = state();
    if let Some(inner) = future_mut(fut_handle) {
        if let Some(Source::Guest(g)) = inner.source.as_ref() {
            if let Some(id) = g.task {
                if st.tasks.get(&id).is_some_and(|t| t.fut == fut_handle) {
                    return true;
                }
            }
        }
    }
    let current = st.current_task;
    current != 0 && st.tasks.get(&current).is_some_and(|t| t.fut == fut_handle)
}

pub fn future_resolve(fut_handle: i32, bits: u64, ty: u32) {
    if !is_future(fut_handle) {
        if ty != 0 && cells::type_is_ref(ty) && bits != 0 {
            cells::release(bits as u32 as i32);
        }
        return;
    }
    let will_settle = future_mut(fut_handle)
        .is_some_and(|i| matches!(i.state, FutState::Running | FutState::Cold));
    let answer_fut = bits as u32 as i32;
    if will_settle
        && cells::kind_of(answer_fut) == Some(CellKind::Future)
        && task_answering(fut_handle)
    {
        // The task's settled answer transfers ownership to the answer
        // consumer: not an owned child of the task.
        detach_owner(answer_fut);
    }
    settle_terminal(fut_handle, Settled::Done, bits, ty, 0);
}

pub fn future_reject(fut_handle: i32, trap: i32, _ty: u32) {
    if !is_future(fut_handle) {
        if trap != 0 {
            cells::release(trap);
        }
        return;
    }
    settle_terminal(fut_handle, Settled::Failed, 0, 0, trap);
}

pub fn future_cancel(fut_handle: i32) {
    let _ = cancel_future_recursive(fut_handle);
}

pub fn future_take(fut_handle: i32, desc: u32) -> u64 {
    let Some(inner) = future_mut(fut_handle) else {
        return 0;
    };
    if !matches!(inner.state, FutState::Settled(Settled::Done)) {
        return 0;
    }
    let bits = inner.answer_bits;
    let ty = if desc != 0 { desc } else { inner.answer_ty };
    if ty != 0 && cells::type_is_ref(ty) && bits != 0 {
        cells::clone_bits(bits, ty)
    } else {
        bits
    }
}

pub fn future_raise(fut_handle: i32) -> i32 {
    let Some(inner) = future_mut(fut_handle) else {
        return 0;
    };
    if !matches!(inner.state, FutState::Settled(Settled::Failed)) {
        return 0;
    }
    let t = inner.trap;
    if t != 0 {
        cells::retain(t);
        t
    } else {
        0
    }
}

pub fn release_state(release_fn: i32, state_ptr: i32) {
    if release_fn > 0 && state_ptr > 0 {
        sys::call_thunk1(release_fn, state_ptr);
        super::faults::escalate_if_fault();
    }
}

// ---- launchers ----

pub fn launch(fut_handle: i32) -> i32 {
    if !is_future(fut_handle) {
        return -1;
    }
    let state_kind = {
        let inner = future_mut(fut_handle).expect("validated");
        match inner.state {
            FutState::Cold => 0,
            FutState::Running => 1,
            FutState::Settled(_) => 2,
        }
    };
    match state_kind {
        2 => {
            cells::raise_fault(TrapKind::Invalid, "the future is already driven or settled");
            return 0;
        }
        1 => {
            let inner = future_mut(fut_handle).expect("validated");
            if matches!(inner.source.as_ref(), Some(Source::Guest(_))) {
                cells::raise_fault(TrapKind::Invalid, "the future is already driven or settled");
            }
            return 0;
        }
        _ => {}
    }
    detach_owner(fut_handle);
    let (is_race, is_guest) = {
        let inner = future_mut(fut_handle).expect("validated");
        (
            matches!(inner.source.as_ref(), Some(Source::Race { .. })),
            matches!(inner.source.as_ref(), Some(Source::Guest(_))),
        )
    };
    if is_race {
        start_race(fut_handle);
        return 0;
    }
    if is_guest {
        start_guest_task(fut_handle, OwnerKind::Launched, false);
    }
    0
}

pub fn abort(fut_handle: i32) -> i32 {
    if cancel_future_recursive(fut_handle) {
        1
    } else {
        0
    }
}

pub fn sleep(ms: i64) -> i32 {
    if ms < 0 || ms > u32::MAX as i64 {
        cells::raise_fault(TrapKind::Invalid, "sleep: ms out of uint32 range");
        return 0;
    }
    let add = ms.max(1) as u64;
    let deadline = state().now_ms.saturating_add(add).min(i64::MAX as u64);
    let fut = new_future(FutState::Running, Some(Source::Timer), 0);
    state::insert_timer(state(), deadline, fut);
    fut
}

pub fn race2(a: i32, b: i32) -> i32 {
    let mut children = RVec::with_capacity_in(2, state().alloc);
    children.push(a);
    children.push(b);
    mint_race(children)
}

pub fn race_all(futs_ref: i32) -> i32 {
    let Some(ptr) = cells::cell_ptr(futs_ref) else {
        cells::raise_fault(TrapKind::Invalid, "race_all: invalid array handle");
        return 0;
    };
    let alloc = state().alloc;
    let children: RVec<i32> = match unsafe { &(*ptr).body } {
        CellBody::Array { items, .. } => {
            let mut out = RVec::with_capacity_in(items.len(), alloc);
            for &v in items {
                out.push(v as u32 as i32);
            }
            out
        }
        _ => {
            cells::raise_fault(TrapKind::Invalid, "race_all: not an array");
            return 0;
        }
    };
    if children.is_empty() {
        cells::raise_fault(TrapKind::EmptyRace, "a race with no member has no winner");
        return 0;
    }
    mint_race(children)
}

fn mint_race(children: RVec<i32>) -> i32 {
    let alloc = state().alloc;
    let mut kept = RVec::with_capacity_in(children.len(), alloc);
    for c in children {
        sys::fuel_check(1);
        if !is_future(c) {
            for k in kept {
                cells::release(k);
            }
            cells::raise_fault(TrapKind::Invalid, "race: invalid child future");
            return 0;
        }
        cells::retain(c);
        kept.push(c);
    }
    new_future(
        FutState::Cold,
        Some(Source::Race {
            children: kept,
            started: false,
        }),
        0,
    )
}

pub fn start_race(race: i32) {
    if !is_future(race) {
        return;
    }
    let children: RVec<i32> = {
        let Some(inner) = future_mut(race) else {
            return;
        };
        match inner.source.as_mut() {
            Some(Source::Race { children, started }) => {
                if *started || matches!(inner.state, FutState::Settled(_)) {
                    return;
                }
                *started = true;
                children.clone()
            }
            _ => return,
        }
    };
    for c in children {
        sys::fuel_check(1);
        let (st_kind, is_guest, is_race) = {
            let Some(ci) = future_mut(c) else {
                continue;
            };
            let sk = match ci.state {
                FutState::Cold => 0,
                FutState::Running => 1,
                FutState::Settled(_) => 2,
            };
            let g = matches!(ci.source.as_ref(), Some(Source::Guest(_)));
            let r = matches!(ci.source.as_ref(), Some(Source::Race { .. }));
            (sk, g, r)
        };
        if st_kind == 0 && is_guest {
            start_guest_task(c, OwnerKind::InlineChild, true);
        } else if st_kind == 0 && is_race {
            start_race(c);
        }
        if st_kind != 2 {
            if let Some(ci) = future_mut(c) {
                if !ci.race_watchers.contains(&race) {
                    ci.race_watchers.push(race);
                }
            }
        }
    }
    if let Some(inner) = future_mut(race) {
        if matches!(inner.state, FutState::Cold) {
            inner.state = FutState::Running;
        }
    }
    race_step(race);
}

pub fn race_step(race: i32) {
    let Some(inner) = future_mut(race) else {
        return;
    };
    if matches!(inner.state, FutState::Settled(_)) {
        return;
    }
    let children = match inner.source.as_ref() {
        Some(Source::Race { children, .. }) => children.clone(),
        _ => return,
    };
    let mut winner: Option<usize> = None;
    let mut failed: Option<i32> = None;
    let mut all_settled = true;
    for (i, &c) in children.iter().enumerate() {
        sys::fuel_check(1);
        let Some(ci) = future_mut(c) else {
            all_settled = false;
            continue;
        };
        match ci.state {
            FutState::Settled(Settled::Done) => {
                winner = Some(i);
                break;
            }
            FutState::Settled(Settled::Failed) => {
                failed = Some(ci.trap);
                break;
            }
            FutState::Settled(Settled::Cancelled) => {}
            FutState::Cold | FutState::Running => all_settled = false,
        }
    }
    if let Some(w) = winner {
        settle_terminal(race, Settled::Done, w as u64, 0, 0);
    } else if let Some(t) = failed {
        if t != 0 {
            cells::retain(t);
        }
        settle_terminal(race, Settled::Failed, 0, 0, t);
    } else if all_settled {
        settle_terminal(race, Settled::Cancelled, 0, 0, 0);
    }
}

pub fn completer() -> i32 {
    new_future(FutState::Running, Some(Source::Manual), 0)
}

pub fn resolve(fut_handle: i32, bits: u64, ty: u32) -> i32 {
    if !is_future(fut_handle) {
        return 0;
    }
    let ok = {
        let Some(inner) = future_mut(fut_handle) else {
            return 0;
        };
        matches!(inner.state, FutState::Running)
            && matches!(inner.source.as_ref(), Some(Source::Manual))
    };
    if !ok {
        return 0;
    }
    let owned = if ty != 0 && cells::type_is_ref(ty) && bits != 0 {
        cells::clone_bits(bits, ty)
    } else {
        bits
    };
    settle_terminal(fut_handle, Settled::Done, owned, ty, 0);
    1
}

// ---- clock / timers ----

pub fn next_deadline() -> i64 {
    let st = state();
    let mut best: Option<u64> = None;
    for t in &st.timers {
        sys::fuel_check(1);
        if future_mut(t.fut).is_some_and(|i| matches!(i.state, FutState::Running | FutState::Cold))
        {
            best = Some(match best {
                Some(b) => b.min(t.deadline),
                None => t.deadline,
            });
        }
    }
    match best {
        Some(d) => d.min(i64::MAX as u64) as i64,
        None => -1,
    }
}

pub fn advance(now_ms: i64) -> i32 {
    if now_ms < 0 {
        cells::raise_fault(TrapKind::Invalid, "advance: negative now_ms");
        return 0;
    }
    let now = now_ms as u64;
    let st = state();
    if now > st.now_ms {
        st.now_ms = now;
    }
    let alloc = st.alloc;
    let mut expired = RVec::new_in(alloc);
    let mut keep = RVec::new_in(alloc);
    let mut old = RVec::new_in(alloc);
    core::mem::swap(&mut st.timers, &mut old);
    for t in old {
        sys::fuel_check(1);
        if t.deadline <= st.now_ms {
            expired.push(t);
        } else {
            keep.push(t);
        }
    }
    st.timers = keep;
    let mut count = 0i32;
    for t in expired {
        sys::fuel_check(1);
        if future_mut(t.fut).is_some_and(|i| matches!(i.state, FutState::Running)) {
            settle_terminal(t.fut, Settled::Done, 0, 0, 0);
            count = count.saturating_add(1);
        }
    }
    count
}

// ---- task table doors ----

pub fn ready() -> i32 {
    let st = state();
    let id = state::pop_ready(st);
    if id == 0 {
        0
    } else {
        id as i32
    }
}

pub fn pending() -> i32 {
    state().tasks.len() as i32
}

pub fn task_poll_fn(task: i32) -> i32 {
    state()
        .tasks
        .get(&(task as u32))
        .map(|t| t.poll_fn)
        .unwrap_or(0)
}

pub fn task_fut(task: i32) -> i32 {
    state()
        .tasks
        .get(&(task as u32))
        .map(|t| t.fut)
        .unwrap_or(0)
}

pub fn task_state_ptr(task: i32) -> i32 {
    state()
        .tasks
        .get(&(task as u32))
        .map(|t| t.state_ptr)
        .unwrap_or(0)
}

pub fn complete_poll(task: i32, status: i32) {
    let st = state();
    let id = task as u32;
    if st.current_task == id {
        st.current_task = 0;
    }
    let alloc = st.alloc;
    let (fut_handle, owner, generation, owned) = match st.tasks.get_mut(&id) {
        Some(t) => {
            t.running = false;
            if status == PollStatus::Pending as i32 {
                if t.pending_ready {
                    t.pending_ready = false;
                    let prio = t.wake_priority;
                    enqueue_task(st, id, prio);
                } else if t.cancel_requested {
                    enqueue_task(st, id, true);
                }
                return;
            }
            let mut drained = RVec::new_in(alloc);
            core::mem::swap(&mut t.owned_futures, &mut drained);
            (t.fut, t.owner, t.generation, drained)
        }
        None => return,
    };
    st.tasks.remove(&id);
    detach_owned_list(id, generation, owned);
    if is_future(fut_handle) {
        let settled_kind = future_state(fut_handle);
        if settled_kind.is_none() {
            match status {
                x if x == PollStatus::Done as i32 => {
                    settle_terminal(fut_handle, Settled::Done, 0, 0, 0);
                }
                x if x == PollStatus::Cancelled as i32 => {
                    settle_terminal(fut_handle, Settled::Cancelled, 0, 0, 0);
                }
                x if x == PollStatus::Failed as i32 => {
                    settle_terminal(fut_handle, Settled::Failed, 0, 0, 0);
                }
                _ => {}
            }
        }
        let terminal_trap = if status == PollStatus::Failed as i32 {
            future_raise(fut_handle)
        } else {
            0
        };
        if let Some(inner) = future_mut(fut_handle) {
            if let Some(Source::Guest(g)) = inner.source.as_mut() {
                guest_cleanup_state_no_release(g);
                inner.source = None;
            } else if matches!(inner.source.as_ref(), Some(Source::Guest(_))) {
                inner.source = None;
            }
        }
        let owned = matches!(owner, OwnerKind::Launched | OwnerKind::Root);
        if owned {
            cells::release(fut_handle);
        }
        if owned && status == PollStatus::Failed as i32 {
            // A launched/root task's failure is the driving loop's trap;
            // the future keeps its Failed state for waiters, but the
            // unobserved launched task escalates its trap out of the loop.
            if terminal_trap != 0 {
                super::faults::terminal_trap(terminal_trap);
            } else {
                cells::raise_fault(TrapKind::Invalid, "launched task failed");
                super::faults::escalate_if_fault();
            }
        }
    }
}

pub fn cancel_task(task: i32) -> i32 {
    if cancel_task_inner(task as u32) {
        1
    } else {
        0
    }
}

pub fn cancel_all() -> i32 {
    let st = state();
    let alloc = st.alloc;
    let mut ids: RVec<u32> = RVec::with_capacity_in(st.tasks.len(), alloc);
    for id in st.tasks.keys() {
        ids.push(*id);
    }
    let mut count = 0i32;
    for id in ids {
        sys::fuel_check(1);
        if cancel_task(id as i32) == 1 {
            count = count.saturating_add(1);
        }
    }
    count
}

// ---- future teardown (future cell death) ----

pub fn teardown_future(handle: i32, inner: FutureInner) {
    let FutureInner {
        state: _,
        source,
        elem_ty: _,
        answer_bits,
        answer_ty,
        trap,
        waiters,
        race_watchers,
        cancel_requested: _,
        owner,
    } = inner;
    let st = state();
    if let Some(owner) = owner {
        if let Some(t) = st.tasks.get_mut(&owner.task) {
            if t.generation == owner.generation {
                t.owned_futures.retain(|&h| h != handle);
            }
        }
    }
    // cancel/detach waiters' tasks
    let mut waiter_tasks: RVec<u32> = RVec::with_capacity_in(waiters.len(), st.alloc);
    for w in &waiters {
        sys::fuel_check(1);
        waiter_tasks.push(w.task);
    }
    for wt in waiter_tasks {
        sys::fuel_check(1);
        if st.tasks.contains_key(&wt) {
            let _ = cancel_task(wt as i32);
        }
    }
    // Drop raw race watcher handles (race owns child refs; watchers are raw).
    for r in race_watchers {
        sys::fuel_check(1);
        if is_future(r) {
            remove_race_watcher(handle, r);
        }
    }
    if answer_ty != 0 && cells::type_is_ref(answer_ty) && answer_bits != 0 {
        cells::release(answer_bits as u32 as i32);
    }
    if trap != 0 {
        cells::release(trap);
    }
    match source {
        Some(Source::Guest(mut g)) => {
            if let Some(task_id) = g.task {
                let wait = st.tasks.get(&task_id).map(|t| t.wait);
                if let Some(wait) = wait {
                    detach_task_wait(task_id, wait);
                }
                if let Some(task) = st.tasks.remove(&task_id) {
                    detach_owned_list(task_id, task.generation, task.owned_futures);
                }
                st.ready_priority.retain(|t| {
                    sys::fuel_check(1);
                    *t != task_id
                });
                st.ready_fifo.retain(|t| {
                    sys::fuel_check(1);
                    *t != task_id
                });
                if st.current_task == task_id {
                    st.current_task = 0;
                }
            }
            guest_release_state_with_thunk(&mut g);
        }
        Some(Source::Host { host_handle }) => {
            let _ = sys::host_future_cancel_hook(host_handle as i32);
            sys::host_future_release_hook(host_handle as i32);
            let st = state();
            st.host_futures.retain(|h, f| {
                sys::fuel_check(1);
                *h != host_handle && *f != handle
            });
        }
        Some(Source::Timer) => {
            state::detach_timer(st, handle);
        }
        Some(Source::Race { children, .. }) => {
            for c in children {
                sys::fuel_check(1);
                remove_race_watcher(c, handle);
                let _ = cancel_future_recursive(c);
                cells::release(c);
            }
        }
        Some(Source::Manual) | None => {}
    }
}
