//! The runtime's single mutable state capsule: static-data view, fault
//! slot, pinned heap/allocator, task table, ready queues, timers, host-future
//! map, disposal queue and weak-reference lists.

use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use core::ptr;
use core::sync::atomic::{AtomicBool, Ordering};

use rut_abi::layout::*;
use rut_abi::packet::TrapKind;

use super::heap::{Heap, HeapAlloc};
use super::support::{RQueue, RSortedMap, RVec};
use super::{cells, sys};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OwnerKind {
    #[allow(dead_code)] // ABI task owner kind reserved for root async offers
    Root,
    Launched,
    InlineChild,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WaitReason {
    None,
    /// Waiting on a timer child future (the child handle is kept so cancel/
    /// teardown detaches its timer entry and waiter registration).
    Timer(i32),
    /// Waiting on a host-backed child future: its engine handle and child
    /// future handle (so cancel/teardown detaches the host-future map/cancel
    /// and removes the waiter).
    HostFuture {
        host: u32,
        fut: i32,
    },
    ChildFuture(i32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TaskOwner {
    pub task: u32,
    pub generation: u32,
}

pub struct Task {
    pub generation: u32,
    pub fut: i32,
    pub poll_fn: i32,
    pub state_ptr: i32,
    pub owner: OwnerKind,
    pub cancel_requested: bool,
    pub started: bool,
    pub running: bool,
    pub ready_enqueued: bool,
    pub pending_ready: bool,
    pub wake_priority: bool,
    pub wait: WaitReason,
    pub owned_futures: RVec<i32, HeapAlloc>,
}

pub struct TimerEntry {
    pub deadline: u64,
    pub seq: u64,
    pub fut: i32,
}

/// The runtime trap-site register: the last expression guard site the
/// compiler installed (module path, span and resolved line/col).
#[derive(Clone, Copy)]
pub struct TrapSiteState {
    pub present: bool,
    pub module: &'static [u8],
    pub span_start: u32,
    pub span_end: u32,
    pub line: u32,
    pub col: u32,
}

impl TrapSiteState {
    pub const fn empty() -> TrapSiteState {
        TrapSiteState {
            present: false,
            module: b"",
            span_start: 0,
            span_end: 0,
            line: 0,
            col: 0,
        }
    }
}

pub struct RuntimeState {
    pub heap: Heap,
    pub alloc: HeapAlloc,
    pub view: sys::StaticView,
    pub fault: i32,
    pub trap_site: TrapSiteState,
    pub tasks: RSortedMap<u32, Task>,
    pub next_task_id: u32,
    pub next_task_gen: u32,
    pub current_task: u32,
    pub ready_priority: RQueue<u32>,
    pub ready_fifo: RQueue<u32>,
    pub timers: RVec<TimerEntry>,
    pub next_timer_seq: u64,
    pub now_ms: u64,
    pub host_futures: RSortedMap<u32, i32>,
    pub disposal_queue: RVec<i32>,
    pub draining: bool,
    pub weak_lists: RSortedMap<i32, RVec<i32>>,
}

struct StateCell(UnsafeCell<MaybeUninit<RuntimeState>>);

// The rut language is single-threaded: one guest thread of control owns the
// pinned runtime state for the whole session lifetime.
unsafe impl Sync for StateCell {}

static STATE: StateCell = StateCell(UnsafeCell::new(MaybeUninit::uninit()));
static STATE_READY: AtomicBool = AtomicBool::new(false);

pub fn state() -> &'static mut RuntimeState {
    if !STATE_READY.load(Ordering::Relaxed) {
        sys::terminal_fault_kind(TrapKind::Panic);
    }
    unsafe { &mut *(STATE.0.get() as *mut RuntimeState) }
}

pub fn init(static_end: u32, heap_limit_bytes: i64) {
    STATE_READY.store(false, Ordering::Relaxed);
    sys::set_static_end(static_end);
    // Reset fixed trap scratch/slot and shadow header (no unwound pops).
    for off in 0..TRAP_SLOT_BYTES {
        sys::write_u32(TRAP_SLOT_BASE + off, 0);
    }
    let limit = if heap_limit_bytes > 0 {
        Some(heap_limit_bytes as u64)
    } else {
        None
    };
    let ptr = STATE.0.get() as *mut RuntimeState;
    unsafe {
        let alloc = Heap::init_in_place(
            ptr::addr_of_mut!((*ptr).heap),
            heap_start(static_end),
            limit,
        );
        let view = sys::StaticView::load(static_end);
        ptr::write(ptr::addr_of_mut!((*ptr).view), view);
        ptr::write(ptr::addr_of_mut!((*ptr).fault), 0);
        ptr::write(ptr::addr_of_mut!((*ptr).trap_site), TrapSiteState::empty());
        ptr::write(ptr::addr_of_mut!((*ptr).alloc), alloc);
        ptr::write(ptr::addr_of_mut!((*ptr).tasks), RSortedMap::new_in(alloc));
        ptr::write(ptr::addr_of_mut!((*ptr).next_task_id), 1);
        ptr::write(ptr::addr_of_mut!((*ptr).next_task_gen), 1);
        ptr::write(ptr::addr_of_mut!((*ptr).current_task), 0);
        ptr::write(
            ptr::addr_of_mut!((*ptr).ready_priority),
            RQueue::new_in(alloc),
        );
        ptr::write(ptr::addr_of_mut!((*ptr).ready_fifo), RQueue::new_in(alloc));
        ptr::write(ptr::addr_of_mut!((*ptr).timers), RVec::new_in(alloc));
        ptr::write(ptr::addr_of_mut!((*ptr).next_timer_seq), 1);
        ptr::write(ptr::addr_of_mut!((*ptr).now_ms), 0);
        ptr::write(
            ptr::addr_of_mut!((*ptr).host_futures),
            RSortedMap::new_in(alloc),
        );
        ptr::write(
            ptr::addr_of_mut!((*ptr).disposal_queue),
            RVec::new_in(alloc),
        );
        ptr::write(ptr::addr_of_mut!((*ptr).draining), false);
        ptr::write(
            ptr::addr_of_mut!((*ptr).weak_lists),
            RSortedMap::new_in(alloc),
        );
    }
    STATE_READY.store(true, Ordering::Relaxed);
}

pub fn new_task(
    st: &mut RuntimeState,
    fut: i32,
    poll_fn: i32,
    state_ptr: i32,
    owner: OwnerKind,
) -> u32 {
    let id = st.next_task_id;
    st.next_task_id = st.next_task_id.wrapping_add(1).max(1);
    let generation = st.next_task_gen;
    st.next_task_gen = st.next_task_gen.wrapping_add(1).max(1);
    let owned_futures = RVec::new_in(st.alloc);
    let task = Task {
        generation,
        fut,
        poll_fn,
        state_ptr,
        owner,
        cancel_requested: false,
        started: false,
        running: false,
        ready_enqueued: false,
        pending_ready: false,
        wake_priority: false,
        wait: WaitReason::None,
        owned_futures,
    };
    st.tasks.insert(id, task);
    id
}

pub fn enqueue_task(st: &mut RuntimeState, id: u32, priority: bool) {
    let Some(t) = st.tasks.get_mut(&id) else {
        return;
    };
    if t.ready_enqueued || t.running {
        // A wake while polling sets the pending-ready generation bit.
        if t.running {
            t.pending_ready = true;
            t.wake_priority |= priority;
        }
        return;
    }
    t.ready_enqueued = true;
    t.wake_priority = priority;
    if priority {
        st.ready_priority.push_back(id);
    } else {
        st.ready_fifo.push_back(id);
    }
}

pub fn pop_ready(st: &mut RuntimeState) -> u32 {
    loop {
        sys::fuel_check(1);
        let id = if let Some(id) = st.ready_priority.pop_front() {
            id
        } else if let Some(id) = st.ready_fifo.pop_front() {
            id
        } else {
            return 0;
        };
        let Some(t) = st.tasks.get_mut(&id) else {
            continue;
        };
        if !t.ready_enqueued {
            continue;
        }
        t.ready_enqueued = false;
        t.running = true;
        t.started = true;
        st.current_task = id;
        return id;
    }
}

pub fn detach_timer(st: &mut RuntimeState, fut: i32) -> bool {
    let mut removed = false;
    let mut i = 0usize;
    while i < st.timers.len() {
        sys::fuel_check(1);
        if st.timers[i].fut == fut {
            st.timers.remove(i);
            removed = true;
        } else {
            i += 1;
        }
    }
    removed
}

pub fn insert_timer(st: &mut RuntimeState, deadline: u64, fut: i32) {
    let seq = st.next_timer_seq;
    st.next_timer_seq = st.next_timer_seq.wrapping_add(1);
    st.timers.push(TimerEntry { deadline, seq, fut });
    st.timers.sort_by(|a, b| {
        sys::fuel_check(1);
        a.deadline.cmp(&b.deadline).then(a.seq.cmp(&b.seq))
    });
}

pub fn remove_weak_ref(st: &mut RuntimeState, weak_handle: i32) {
    let mut keys: RVec<i32> = RVec::with_capacity_in(st.weak_lists.len(), st.alloc);
    for k in st.weak_lists.keys() {
        sys::fuel_check(1);
        keys.push(*k);
    }
    for k in keys {
        sys::fuel_check(1);
        if let Some(list) = st.weak_lists.get_mut(&k) {
            list.retain(|&h| h != weak_handle);
            if list.is_empty() {
                st.weak_lists.remove(&k);
            }
        }
    }
}

pub fn null_weaks(st: &mut RuntimeState, referent: i32) {
    if let Some(list) = st.weak_lists.remove(&referent) {
        for w in list {
            sys::fuel_check(1);
            cells::weak_clear_referent(w);
        }
    }
}
