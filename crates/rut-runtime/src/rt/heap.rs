//! The runtime heap: one linear-memory allocator over `heap_start..`
//! with live/peak accounting, the heap byte limit, memory growth up to
//! the engine memory maximum and tagged raw allocations for temp/packet
//! buffers.

use alloc::alloc::{GlobalAlloc, Layout};
use core::ptr;

use rut_abi::layout::{align_up, MAX_POINTER};
use rut_abi::packet::RUT_PKT_MAGIC;
use rut_abi::static_data::CELL_HEADER_BYTES;

use super::sys;

pub const BLOCK_HEADER_BYTES: u32 = 16;
const BLOCK_MAGIC: u32 = 0x424C_4B48; // "BLKH"
const BLOCK_FREE_MAGIC: u32 = 0x46524545; // "FREE"
pub const KIND_GENERIC: u32 = 0;
pub const KIND_TEMP: u32 = 1;
pub const KIND_PACKET: u32 = 2;
pub const KIND_STATE: u32 = 3;

#[repr(C)]
struct HeapMeta {
    base: u32,
    bump: u32,
    free_head: u32,
    limit: Option<u64>,
    used: u64,
    peak: u64,
    ready: bool,
}

static mut HEAP: HeapMeta = HeapMeta {
    base: 0,
    bump: 0,
    free_head: 0,
    limit: None,
    used: 0,
    peak: 0,
    ready: false,
};

#[repr(C)]
struct BlockHdr {
    size: u32,
    magic: u32,
    kind: u32,
    next: u32,
}

impl BlockHdr {
    fn read(addr: u32) -> BlockHdr {
        unsafe { ptr::read_unaligned(addr as *const BlockHdr) }
    }
    fn write(addr: u32, h: BlockHdr) {
        unsafe { ptr::write_unaligned(addr as *mut BlockHdr, h) };
    }
}

fn meta() -> *mut HeapMeta {
    ptr::addr_of_mut!(HEAP)
}

pub fn init(base: u32, limit: Option<u64>) {
    let base = align_up(base, 16);
    let m = meta();
    unsafe {
        (*m).base = base;
        (*m).bump = base;
        (*m).free_head = 0;
        (*m).limit = limit;
        (*m).used = 0;
        (*m).peak = 0;
        (*m).ready = true;
    }
}

pub fn used() -> u64 {
    unsafe { (*meta()).used }
}
pub fn peak() -> u64 {
    unsafe { (*meta()).peak }
}

fn align16(v: u32) -> u32 {
    match v.checked_add(15) {
        Some(x) => x & !15,
        None => u32::MAX,
    }
}

fn oom(terminal: bool) -> *mut u8 {
    if terminal {
        sys::terminal_fault_kind(rut_abi::packet::TrapKind::OutOfMemory);
    }
    ptr::null_mut()
}

unsafe fn grow_memory_for(end: u32, terminal: bool) -> bool {
    let cur = sys::memory_bytes();
    if end <= cur {
        return true;
    }
    if end > 0x8000_0000 {
        let _ = terminal;
        return false;
    }
    let need_pages = (end - cur).div_ceil(65536);
    let got = core::arch::wasm32::memory_grow(0, need_pages as usize);
    got != usize::MAX
}

fn alloc_block(size: u32, kind: u32, terminal: bool) -> *mut u8 {
    let m = meta();
    unsafe {
        if !(*m).ready {
            return oom(terminal);
        }
        let payload = size.max(1);
        let Some(need0) = payload.checked_add(BLOCK_HEADER_BYTES) else {
            return oom(terminal);
        };
        let need = align16(need0);
        if need == u32::MAX {
            return oom(terminal);
        }
        let limit = (*m).limit;
        if let Some(l) = limit {
            if (*m).used.saturating_add(need as u64) > l {
                return oom(terminal);
            }
        }
        // First-fit over the free list.
        let mut prev = 0u32;
        let mut cur = (*m).free_head;
        while cur != 0 {
            sys::fuel_check(1);
            let h = BlockHdr::read(cur);
            if h.magic != BLOCK_FREE_MAGIC || h.size < need {
                prev = cur;
                cur = h.next;
                continue;
            }
            let next = h.next;
            if prev == 0 {
                (*m).free_head = next;
            } else {
                let mut ph = BlockHdr::read(prev);
                ph.next = next;
                BlockHdr::write(prev, ph);
            }
            // Split tail if large enough.
            let rem = h.size - need;
            if rem >= 32 {
                let tail = cur + need;
                BlockHdr::write(
                    tail,
                    BlockHdr {
                        size: rem,
                        magic: BLOCK_FREE_MAGIC,
                        kind: 0,
                        next: (*m).free_head,
                    },
                );
                (*m).free_head = tail;
                BlockHdr::write(
                    cur,
                    BlockHdr {
                        size: need,
                        magic: BLOCK_MAGIC,
                        kind,
                        next: 0,
                    },
                );
            } else {
                BlockHdr::write(
                    cur,
                    BlockHdr {
                        size: h.size,
                        magic: BLOCK_MAGIC,
                        kind,
                        next: 0,
                    },
                );
                (*m).used = (*m).used.saturating_add(h.size as u64);
                if (*m).used > (*m).peak {
                    (*m).peak = (*m).used;
                }
                return (cur + BLOCK_HEADER_BYTES) as *mut u8;
            }
            (*m).used = (*m).used.saturating_add(need as u64);
            if (*m).used > (*m).peak {
                (*m).peak = (*m).used;
            }
            return (cur + BLOCK_HEADER_BYTES) as *mut u8;
        }
        // Bump allocation.
        let start = (*m).bump;
        let Some(end) = start.checked_add(need) else {
            return oom(terminal);
        };
        if end > 0x8000_0000 {
            return oom(terminal);
        }
        if !grow_memory_for(end, terminal) {
            return oom(terminal);
        }
        BlockHdr::write(
            start,
            BlockHdr {
                size: need,
                magic: BLOCK_MAGIC,
                kind,
                next: 0,
            },
        );
        (*m).bump = end;
        (*m).used = (*m).used.saturating_add(need as u64);
        if (*m).used > (*m).peak {
            (*m).peak = (*m).used;
        }
        (start + BLOCK_HEADER_BYTES) as *mut u8
    }
}

fn dealloc_block(ptr: *mut u8) {
    if ptr.is_null() {
        return;
    }
    let m = meta();
    unsafe {
        let user = ptr as u32;
        if user < BLOCK_HEADER_BYTES {
            return;
        }
        let addr = user - BLOCK_HEADER_BYTES;
        let h = BlockHdr::read(addr);
        if h.magic != BLOCK_MAGIC || h.size < BLOCK_HEADER_BYTES {
            return;
        }
        (*m).used = (*m).used.saturating_sub(h.size as u64);
        BlockHdr::write(
            addr,
            BlockHdr {
                size: h.size,
                magic: BLOCK_FREE_MAGIC,
                kind: 0,
                next: (*m).free_head,
            },
        );
        (*m).free_head = addr;
    }
}

fn header_of(ptr: i32) -> Option<BlockHdr> {
    if ptr <= BLOCK_HEADER_BYTES as i32 {
        return None;
    }
    let addr = ptr as u32 - BLOCK_HEADER_BYTES;
    let h = BlockHdr::read(addr);
    if h.magic != BLOCK_MAGIC || h.size < BLOCK_HEADER_BYTES {
        return None;
    }
    Some(h)
}

pub fn try_alloc(size: u32, kind: u32) -> Option<i32> {
    if size == 0 {
        return None;
    }
    let p = alloc_block(size, kind, false);
    if p.is_null() {
        return None;
    }
    let v = p as u32;
    if v > MAX_POINTER {
        dealloc_block(p);
        return None;
    }
    Some(v as i32)
}

pub fn free_if_kind(ptr: i32, kind: u32) -> bool {
    let Some(h) = header_of(ptr) else {
        return false;
    };
    if h.kind != kind {
        return false;
    }
    dealloc_block(ptr as u32 as *mut u8);
    true
}

/// Allocate a raw zeroed state cell: 32-byte cell header + `data_size`
/// zeroed bytes; returns (cell_ptr, data_ptr) as offsets.
pub fn alloc_state(data_size: u32) -> Option<(u32, u32)> {
    let total = CELL_HEADER_BYTES
        .checked_add(data_size as usize)
        .and_then(|n| u32::try_from(n).ok())?;
    let cell = try_alloc(total, KIND_STATE)?;
    unsafe {
        ptr::write_bytes(cell as u32 as *mut u8, 0, total as usize);
    }
    Some((cell as u32, cell as u32 + CELL_HEADER_BYTES as u32))
}

/// Free a raw state cell (cell header pointer) with no field walk.
pub fn free_state(cell: u32) {
    // state allocation kind is KIND_STATE; free directly
    let Some(_h) = header_of(cell as i32) else {
        return;
    };
    dealloc_block(cell as *mut u8);
}

pub fn packet_free(ptr: i32) -> i32 {
    let Some(h) = header_of(ptr) else {
        return -1;
    };
    if h.kind != KIND_PACKET {
        return -1;
    }
    // Validate the packet magic at the allocation start.
    if sys::read_u32(ptr as u32) != RUT_PKT_MAGIC {
        return -1;
    }
    dealloc_block(ptr as u32 as *mut u8);
    0
}

pub fn temp_free(ptr: i32) -> i32 {
    if free_if_kind(ptr, KIND_TEMP) {
        0
    } else {
        -1
    }
}

struct GlobalAllocator;

unsafe impl GlobalAlloc for GlobalAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let size = layout.size() as u32;
        let align = layout.align();
        let mut p = alloc_block(size, KIND_GENERIC, true);
        // The allocator returns 16-aligned user pointers; Rust layouts
        // used by this crate are <= 16 aligned. Larger alignments are
        // honoured by over-allocating a fresh aligned block when needed.
        if align > 16 && !p.is_null() {
            let user = p as u32;
            let aligned = (user + align as u32 - 1) & !(align as u32 - 1);
            if aligned != user {
                // fall back: allocate a big enough block and bump inside
                // (rare; not used by our types).
                dealloc_block(p);
                let extra = align as u32;
                let big = alloc_block(size + extra, KIND_GENERIC, true);
                let u = big as u32;
                let a = (u + align as u32 - 1) & !(align as u32 - 1);
                p = a as *mut u8;
            }
        }
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, _layout: Layout) {
        dealloc_block(ptr);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new_ptr = self.alloc(Layout::from_size_align_unchecked(new_size, layout.align()));
        if !new_ptr.is_null() {
            let old_size = layout.size().min(new_size);
            ptr::copy_nonoverlapping(ptr, new_ptr, old_size);
            self.dealloc(ptr, layout);
        }
        new_ptr
    }
}

#[global_allocator]
static GLOBAL: GlobalAllocator = GlobalAllocator;
