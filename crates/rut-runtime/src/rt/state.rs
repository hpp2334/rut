//! The runtime's single mutable state capsule: static-data view, fault
//! slot, task table, ready queues, timers, host-future map, disposal
//! queue and weak-reference lists.

use alloc::boxed::Box;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec::Vec;
use core::ptr;

use rut_abi::layout::*;

use super::heap;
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
}

pub struct TimerEntry {
    pub deadline: u64,
    pub seq: u64,
    pub fut: i32,
}

pub struct RuntimeState {
    pub view: sys::StaticView,
    pub fault: i32,
    pub tasks: BTreeMap<u32, Task>,
    pub next_task_id: u32,
    pub next_task_gen: u32,
    pub current_task: u32,
    pub ready_priority: VecDeque<u32>,
    pub ready_fifo: VecDeque<u32>,
    pub timers: Vec<TimerEntry>,
    pub next_timer_seq: u64,
    pub now_ms: u64,
    pub host_futures: BTreeMap<u32, i32>,
    pub disposal_queue: Vec<i32>,
    pub draining: bool,
    pub weak_lists: BTreeMap<i32, Vec<i32>>,
}

static mut STATE: *mut RuntimeState = ptr::null_mut();

pub fn state() -> &'static mut RuntimeState {
    let p = unsafe { STATE };
    if p.is_null() {
        sys::terminal_fault_kind(rut_abi::packet::TrapKind::Panic);
    }
    unsafe { &mut *p }
}

pub fn init(static_end: u32, heap_limit_bytes: i64) {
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
    heap::init(heap_start(static_end), limit);
    let view = sys::StaticView::load(static_end);
    let st = Box::new(RuntimeState {
        view,
        fault: 0,
        tasks: BTreeMap::new(),
        next_task_id: 1,
        next_task_gen: 1,
        current_task: 0,
        ready_priority: VecDeque::new(),
        ready_fifo: VecDeque::new(),
        timers: Vec::new(),
        next_timer_seq: 1,
        now_ms: 0,
        host_futures: BTreeMap::new(),
        disposal_queue: Vec::new(),
        draining: false,
        weak_lists: BTreeMap::new(),
    });
    unsafe {
        STATE = Box::into_raw(st);
    }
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
    let mut keys: Vec<i32> = Vec::with_capacity(st.weak_lists.len());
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
