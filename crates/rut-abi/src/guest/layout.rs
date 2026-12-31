//! The memory layout below `STATIC_BASE`: runtime stack/data, shadow stack,
//! trap scratch/slot, guest static data and the heap-start/page formulas.
//!
//! All regions are byte offsets in the shared linear memory. The linker
//! script (`crates/rut-runtime/runtime.ld`) pins the Rust core's stack and
//! data into the first two regions; the shadow/trap regions are fixed
//! engine-visible buffers owned by the runtime core.

pub const RUNTIME_STACK_BASE: u32 = 0;
pub const RUNTIME_STACK_BYTES: u32 = 0x80000;
pub const RUNTIME_STACK_TOP: u32 = RUNTIME_STACK_BASE + RUNTIME_STACK_BYTES;

pub const RUNTIME_DATA_BASE: u32 = 0x80000;
pub const RUNTIME_DATA_BYTES: u32 = 0x40000;
pub const RUNTIME_DATA_END: u32 = RUNTIME_DATA_BASE + RUNTIME_DATA_BYTES;

pub const SHADOW_STACK_BASE: u32 = 0xC0000;
pub const SHADOW_FRAME_BYTES: u32 = 16;
pub const SHADOW_STACK_FRAMES: u32 = 1024;
pub const SHADOW_STACK_BYTES: u32 = SHADOW_FRAME_BYTES * SHADOW_STACK_FRAMES;
pub const SHADOW_STACK_END: u32 = SHADOW_STACK_BASE + SHADOW_STACK_BYTES;

pub const TRAP_SCRATCH_BASE: u32 = 0xC4000;
pub const TRAP_SCRATCH_BYTES: u32 = 0x10000;
pub const TRAP_SCRATCH_END: u32 = TRAP_SCRATCH_BASE + TRAP_SCRATCH_BYTES;

pub const TRAP_SLOT_BASE: u32 = 0xD4000;
pub const TRAP_SLOT_BYTES: u32 = 16;
pub const TRAP_SLOT_END: u32 = TRAP_SLOT_BASE + TRAP_SLOT_BYTES;

/// Fixed-slot field offsets (all little-endian u32 inside `TRAP_SLOT_BASE`).
pub const TRAP_SLOT_LEN_OFFSET: u32 = 0;
pub const TRAP_SLOT_SCRATCH_OFFSET: u32 = 4;
pub const TRAP_SLOT_SHADOW_DEPTH_OFFSET: u32 = 8;
pub const TRAP_SLOT_SHADOW_OVERFLOW_OFFSET: u32 = 12;

pub const STATIC_BASE: u32 = 0x400000;

pub const PAGE_SIZE: u32 = 64 * 1024;
pub const MAX_MEMORY_PAGES: u32 = 32768;
pub const MAX_MEMORY_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub const MAX_POINTER: u32 = 0x7FFF_FFFF;
pub const INITIAL_HEAP_BYTES: u64 = 256 * 1024;
/// Reserved null/invalid linear-memory offset.
pub const NULL_OFFSET: u32 = 0;

/// Align `value` up to a power-of-two `align` (saturating at u32::MAX).
pub const fn align_up(value: u32, align: u32) -> u32 {
    if align <= 1 {
        return value;
    }
    let mask = align - 1;
    match value.checked_add(mask) {
        Some(v) => v & !mask,
        None => u32::MAX,
    }
}

/// The heap start given the guest's `static_end`.
pub const fn heap_start(static_end: u32) -> u32 {
    align_up(static_end, 16)
}

/// Initial memory pages: cover runtime regions, static data and the
/// aligned heap start plus the fixed initial heap.
pub const fn initial_pages(static_end: u32) -> u32 {
    let bytes = (heap_start(static_end) as u64).saturating_add(INITIAL_HEAP_BYTES);
    ceil_pages(bytes)
}

/// Round a byte count up to 64 KiB pages, capped at `MAX_MEMORY_PAGES`.
pub const fn ceil_pages(bytes: u64) -> u32 {
    let pages = bytes.saturating_add(PAGE_SIZE as u64 - 1) / PAGE_SIZE as u64;
    if pages > MAX_MEMORY_PAGES as u64 {
        MAX_MEMORY_PAGES
    } else {
        pages as u32
    }
}

/// Maximum memory pages for an optional heap limit. `None` is uncapped
/// (the 2 GiB/32768-page cap); `Some(limit)` clamps the limit at
/// `i64::MAX`, adds the aligned heap start, rounds up and caps at 2 GiB;
/// the result is never below the initial pages.
pub const fn max_pages(static_end: u32, heap_limit_bytes: Option<u64>) -> u32 {
    let init = initial_pages(static_end);
    match heap_limit_bytes {
        None => MAX_MEMORY_PAGES,
        Some(limit) => {
            let capped = if limit > i64::MAX as u64 {
                i64::MAX as u64
            } else {
                limit
            };
            let bytes = (heap_start(static_end) as u64).saturating_add(capped);
            let pages = ceil_pages(bytes);
            if pages < init {
                init
            } else {
                pages
            }
        }
    }
}

/// Clamp the host-side `u64` heap-limit argument to the runtime i64 ABI.
pub const fn clamp_heap_limit_i64(heap_limit_bytes: u64) -> i64 {
    if heap_limit_bytes > i64::MAX as u64 {
        i64::MAX
    } else {
        heap_limit_bytes as i64
    }
}

/// Region table for tests/validators: `(name, base, len)`.
pub const REGIONS: [(&str, u32, u32); 5] = [
    ("runtime_stack", RUNTIME_STACK_BASE, RUNTIME_STACK_BYTES),
    ("runtime_data", RUNTIME_DATA_BASE, RUNTIME_DATA_BYTES),
    ("shadow_stack", SHADOW_STACK_BASE, SHADOW_STACK_BYTES),
    ("trap_scratch", TRAP_SCRATCH_BASE, TRAP_SCRATCH_BYTES),
    ("trap_slot", TRAP_SLOT_BASE, TRAP_SLOT_BYTES),
];
