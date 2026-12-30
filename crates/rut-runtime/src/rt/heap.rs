//! The runtime heap: one explicit pinned `Heap` over the linear-memory heap
//! region, backed by an audited `dlmalloc` instance with a custom region /
//! growth / limit adapter, plus the explicit `HeapAlloc` `Allocator` handle
//! handed to every runtime container. Every allocation failure is a direct
//! terminal `OutOfMemory` trap.

use aa::{Allocator, Layout};
use allocator_api2::alloc as aa;
use core::cell::UnsafeCell;
use core::ptr::{self, NonNull};
use dlmalloc::Dlmalloc;

use rut_abi::layout::{align_up, MAX_MEMORY_BYTES, MAX_POINTER, PAGE_SIZE};
use rut_abi::packet::RUT_PKT_MAGIC;
use rut_abi::static_data::CELL_HEADER_BYTES;

use super::state::state;
use super::sys;

pub const HEADER_BYTES: usize = core::mem::size_of::<AllocHeader>();
const HEADER_MAGIC: u32 = 0x5254_4844; // "RTHD"

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u32)]
pub enum AllocKind {
    Generic = 0,
    Temp = 1,
    Packet = 2,
    State = 3,
}

impl AllocKind {
    fn from_code(code: u32) -> AllocKind {
        match code {
            1 => AllocKind::Temp,
            2 => AllocKind::Packet,
            3 => AllocKind::State,
            _ => AllocKind::Generic,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AllocHeader {
    magic: u32,
    kind: u32,
    payload_size: u32,
    payload_align: u32,
    base: u32,
    raw_size: u32,
    raw_align: u32,
    reserved: u32,
    charged: u64,
}

#[derive(Clone, Copy)]
struct HeapStats {
    used: u64,
    peak: u64,
}

struct RegionState {
    cursor: u32,
    cap_end: u64,
    limit: Option<u64>,
}

struct RegionSystem {
    region: *mut RegionState,
}

// `dlmalloc::Allocator` requires `Send`; the rut language and its runtime
// are strictly single-threaded (one guest thread of control), and the
// pinned `Heap` never moves, so no concurrent access can occur.
unsafe impl Send for RegionSystem {}

unsafe impl dlmalloc::Allocator for RegionSystem {
    fn alloc(&self, size: usize) -> (*mut u8, usize, u32) {
        if size == 0 {
            return (ptr::null_mut(), 0, 0);
        }
        let region = unsafe { &mut *self.region };
        let size64 = match (size as u64).checked_add(15) {
            Some(v) => v & !15u64,
            None => return (ptr::null_mut(), 0, 0),
        };
        let start = (region.cursor as u64 + 15) & !15u64;
        let end = match start.checked_add(size64) {
            Some(end) => end,
            None => return (ptr::null_mut(), 0, 0),
        };
        if end > region.cap_end || end > MAX_MEMORY_BYTES || end > MAX_POINTER as u64 + 1 {
            return (ptr::null_mut(), 0, 0);
        }
        let cur_bytes = sys::memory_bytes() as u64;
        if end > cur_bytes {
            let need_pages = (end - cur_bytes).div_ceil(PAGE_SIZE as u64);
            if need_pages > u32::MAX as u64 {
                return (ptr::null_mut(), 0, 0);
            }
            let prev = core::arch::wasm32::memory_grow(0, need_pages as usize);
            if prev == usize::MAX {
                return (ptr::null_mut(), 0, 0);
            }
            let grown = (prev as u64 + need_pages).saturating_mul(PAGE_SIZE as u64);
            if grown < end {
                return (ptr::null_mut(), 0, 0);
            }
        }
        region.cursor = end as u32;
        (start as *mut u8, size64 as usize, 0)
    }

    fn remap(&self, _ptr: *mut u8, _oldsize: usize, _newsize: usize, _can_move: bool) -> *mut u8 {
        ptr::null_mut()
    }

    fn free_part(&self, _ptr: *mut u8, _oldsize: usize, _newsize: usize) -> bool {
        false
    }

    fn free(&self, _ptr: *mut u8, _size: usize) -> bool {
        false
    }

    fn can_release_part(&self, _flags: u32) -> bool {
        false
    }

    fn allocates_zeros(&self) -> bool {
        false
    }

    fn page_size(&self) -> usize {
        PAGE_SIZE as usize
    }
}

pub struct Heap {
    region: UnsafeCell<RegionState>,
    backend: UnsafeCell<Dlmalloc<RegionSystem>>,
    stats: UnsafeCell<HeapStats>,
}

#[derive(Clone, Copy)]
pub struct HeapAlloc {
    heap: *mut Heap,
}

pub fn oom() -> ! {
    sys::terminal_fault_kind(rut_abi::packet::TrapKind::OutOfMemory)
}

fn align_up_usize(value: usize, align: usize) -> Option<usize> {
    let mask = align - 1;
    value.checked_add(mask).map(|v| v & !mask)
}

fn align_up_u64(value: u64, align: u64) -> Option<u64> {
    let mask = align - 1;
    value.checked_add(mask).map(|v| v & !mask)
}

impl Heap {
    pub fn init_in_place(place: *mut Heap, base: u32, limit: Option<u64>) -> HeapAlloc {
        let base = align_up(base, 16);
        let cap_end = match limit {
            Some(limit) => (base as u64)
                .saturating_add(limit)
                .min(MAX_MEMORY_BYTES)
                .min(MAX_POINTER as u64 + 1),
            None => MAX_MEMORY_BYTES.min(MAX_POINTER as u64 + 1),
        };
        unsafe {
            let region_ptr = UnsafeCell::raw_get(ptr::addr_of_mut!((*place).region));
            ptr::write(
                region_ptr,
                RegionState {
                    cursor: base,
                    cap_end,
                    limit,
                },
            );
            let system = RegionSystem { region: region_ptr };
            ptr::write(
                ptr::addr_of_mut!((*place).backend),
                UnsafeCell::new(Dlmalloc::new_with_allocator(system)),
            );
            ptr::write(
                ptr::addr_of_mut!((*place).stats),
                UnsafeCell::new(HeapStats { used: 0, peak: 0 }),
            );
        }
        HeapAlloc { heap: place }
    }

    #[allow(dead_code)] // explicit-allocator door required by the heap law
    pub fn allocator(&self) -> HeapAlloc {
        HeapAlloc {
            heap: self as *const Heap as *mut Heap,
        }
    }

    pub fn used(&self) -> u64 {
        unsafe { (*self.stats.get()).used }
    }

    pub fn peak(&self) -> u64 {
        unsafe { (*self.stats.get()).peak }
    }

    fn check_total(&self, new_used: u64) {
        let limit = unsafe { (*self.region.get()).limit };
        if let Some(limit) = limit {
            if new_used > limit {
                oom();
            }
        }
    }

    fn check_charge(&self, charge: u64) -> u64 {
        let used = self.used();
        let new_used = match used.checked_add(charge) {
            Some(v) => v,
            None => oom(),
        };
        self.check_total(new_used);
        new_used
    }

    fn record_used(&self, new_used: u64) {
        unsafe {
            let stats = &mut *self.stats.get();
            stats.used = new_used;
            if new_used > stats.peak {
                stats.peak = new_used;
            }
        }
    }

    fn write_header(payload: *mut u8, header: &AllocHeader) {
        unsafe {
            ptr::write_unaligned(payload.sub(HEADER_BYTES) as *mut AllocHeader, *header);
        }
    }

    fn read_header(payload: *const u8) -> AllocHeader {
        unsafe { ptr::read_unaligned(payload.sub(HEADER_BYTES) as *const AllocHeader) }
    }

    fn alloc_impl(&self, layout: Layout, kind: AllocKind, zero: bool) -> NonNull<u8> {
        let size = layout.size();
        if size == 0 {
            return unsafe { NonNull::new_unchecked(layout.align() as *mut u8) };
        }
        let align = layout.align();
        let raw_align = align.max(16);
        let header_offset = match align_up_usize(HEADER_BYTES, raw_align) {
            Some(v) => v,
            None => oom(),
        };
        let total = match header_offset.checked_add(size) {
            Some(v) => v,
            None => oom(),
        };
        if total > MAX_POINTER as usize {
            oom();
        }
        let charge = match align_up_u64(total as u64, 16) {
            Some(v) => v,
            None => oom(),
        };
        let new_used = self.check_charge(charge);
        let base = unsafe { (*self.backend.get()).malloc(total, raw_align) };
        if base.is_null() {
            oom();
        }
        let base_addr = match (base as usize).checked_add(header_offset) {
            Some(v) => v,
            None => oom(),
        };
        if base_addr == 0 || base_addr > MAX_POINTER as usize {
            oom();
        }
        let payload = unsafe { base.add(header_offset) };
        let header = AllocHeader {
            magic: HEADER_MAGIC,
            kind: kind as u32,
            payload_size: size as u32,
            payload_align: align as u32,
            base: base as usize as u32,
            raw_size: total as u32,
            raw_align: raw_align as u32,
            reserved: 0,
            charged: charge,
        };
        Self::write_header(payload, &header);
        self.record_used(new_used);
        if zero || kind == AllocKind::State {
            unsafe { ptr::write_bytes(payload, 0, size) };
        }
        unsafe { NonNull::new_unchecked(payload) }
    }

    pub fn alloc(&self, layout: Layout, kind: AllocKind) -> NonNull<u8> {
        self.alloc_impl(layout, kind, false)
    }

    pub fn alloc_zeroed(&self, layout: Layout, kind: AllocKind) -> NonNull<u8> {
        self.alloc_impl(layout, kind, true)
    }

    pub fn dealloc(&self, ptr: NonNull<u8>, layout: Layout) {
        if layout.size() == 0 {
            return;
        }
        let payload = ptr.as_ptr();
        let header = Self::read_header(payload);
        if header.magic != HEADER_MAGIC {
            return;
        }
        let base = header.base as usize as *mut u8;
        let raw_size = header.raw_size as usize;
        let raw_align = header.raw_align as usize;
        // Invalidate the allocation header before the backend can recycle
        // its bytes, so a stale free sees no valid header.
        unsafe {
            ptr::write_unaligned(payload.sub(HEADER_BYTES) as *mut u32, 0);
        }
        unsafe { (*self.backend.get()).free(base, raw_size, raw_align) };
        let new_used = self.used().saturating_sub(header.charged);
        self.record_used(new_used);
    }

    unsafe fn realloc_impl(
        &self,
        ptr: NonNull<u8>,
        old_layout: Layout,
        new_layout: Layout,
    ) -> NonNull<u8> {
        let old_size = old_layout.size();
        let new_size = new_layout.size();
        if old_size == 0 {
            if new_size == 0 {
                return NonNull::new_unchecked(new_layout.align() as *mut u8);
            }
            return self.alloc(new_layout, AllocKind::Generic);
        }
        if new_size == 0 {
            self.dealloc(ptr, old_layout);
            return NonNull::new_unchecked(new_layout.align() as *mut u8);
        }
        let old_payload = ptr.as_ptr();
        let header = Self::read_header(old_payload);
        if header.magic != HEADER_MAGIC {
            oom();
        }
        let base_addr = header.base as usize;
        let old_raw_size = header.raw_size as usize;
        let old_raw_align = header.raw_align as usize;
        let old_charge = header.charged;
        let keep_offset = match (old_payload as usize).checked_sub(base_addr) {
            Some(v) => v,
            None => oom(),
        };
        let old_payload_size = header.payload_size as usize;
        let kind = AllocKind::from_code(header.kind);

        let align = new_layout.align();
        let raw_align = align.max(16);
        let new_header_offset = match align_up_usize(HEADER_BYTES, raw_align) {
            Some(v) => v,
            None => oom(),
        };
        let (new_total, header_offset) = if raw_align <= old_raw_align {
            let total = match keep_offset.checked_add(new_size) {
                Some(v) => v,
                None => oom(),
            };
            (total, keep_offset)
        } else {
            let total = match new_header_offset.checked_add(new_size) {
                Some(v) => v,
                None => oom(),
            };
            (total, new_header_offset)
        };
        if new_total > MAX_POINTER as usize {
            oom();
        }
        let new_charge = match align_up_u64(new_total as u64, 16) {
            Some(v) => v,
            None => oom(),
        };
        let base_used = self.used().saturating_sub(old_charge);
        let new_used = match base_used.checked_add(new_charge) {
            Some(v) => v,
            None => oom(),
        };
        self.check_total(new_used);

        if raw_align <= old_raw_align {
            unsafe {
                ptr::write_unaligned(old_payload.sub(HEADER_BYTES) as *mut u32, 0);
            }
            let moved = (*self.backend.get()).realloc(
                base_addr as *mut u8,
                old_raw_size,
                old_raw_align,
                new_total,
            );
            if moved.is_null() {
                oom();
            }
            let new_base_addr = moved as usize;
            let new_payload_addr = match new_base_addr.checked_add(header_offset) {
                Some(v) => v,
                None => oom(),
            };
            if new_payload_addr > MAX_POINTER as usize {
                oom();
            }
            let new_payload = moved.add(header_offset);
            let new_header = AllocHeader {
                magic: HEADER_MAGIC,
                kind: kind as u32,
                payload_size: new_size as u32,
                payload_align: align as u32,
                base: new_base_addr as u32,
                raw_size: new_total as u32,
                raw_align: old_raw_align as u32,
                reserved: 0,
                charged: new_charge,
            };
            self.record_used(new_used);
            Self::write_header(new_payload, &new_header);
            return NonNull::new_unchecked(new_payload);
        }

        let new_base = (*self.backend.get()).malloc(new_total, raw_align);
        if new_base.is_null() {
            oom();
        }
        let new_base_addr = new_base as usize;
        let new_payload_addr = match new_base_addr.checked_add(header_offset) {
            Some(v) => v,
            None => oom(),
        };
        if new_payload_addr > MAX_POINTER as usize {
            oom();
        }
        let new_payload = new_base.add(header_offset);
        let new_header = AllocHeader {
            magic: HEADER_MAGIC,
            kind: kind as u32,
            payload_size: new_size as u32,
            payload_align: align as u32,
            base: new_base_addr as u32,
            raw_size: new_total as u32,
            raw_align: raw_align as u32,
            reserved: 0,
            charged: new_charge,
        };
        Self::write_header(new_payload, &new_header);
        self.record_used(new_used);
        let copy_len = core::cmp::min(old_payload_size, new_size);
        ptr::copy_nonoverlapping(old_payload, new_payload, copy_len);
        unsafe {
            ptr::write_unaligned(old_payload.sub(HEADER_BYTES) as *mut u32, 0);
        }
        (*self.backend.get()).free(base_addr as *mut u8, old_raw_size, old_raw_align);
        NonNull::new_unchecked(new_payload)
    }

    pub fn realloc(&self, ptr: NonNull<u8>, old_layout: Layout, new_layout: Layout) -> NonNull<u8> {
        unsafe { self.realloc_impl(ptr, old_layout, new_layout) }
    }
}

fn slice_of(ptr: NonNull<u8>, len: usize) -> NonNull<[u8]> {
    let raw = ptr::slice_from_raw_parts_mut(ptr.as_ptr(), len);
    unsafe { NonNull::new_unchecked(raw) }
}

fn dangling_slice(layout: Layout) -> NonNull<[u8]> {
    let raw = ptr::slice_from_raw_parts_mut(layout.align() as *mut u8, 0);
    unsafe { NonNull::new_unchecked(raw) }
}

unsafe impl Allocator for HeapAlloc {
    fn allocate(&self, layout: Layout) -> Result<NonNull<[u8]>, aa::AllocError> {
        if layout.size() == 0 {
            return Ok(dangling_slice(layout));
        }
        let heap = unsafe { &*self.heap };
        let ptr = heap.alloc(layout, AllocKind::Generic);
        Ok(slice_of(ptr, layout.size()))
    }

    fn allocate_zeroed(&self, layout: Layout) -> Result<NonNull<[u8]>, aa::AllocError> {
        if layout.size() == 0 {
            return Ok(dangling_slice(layout));
        }
        let heap = unsafe { &*self.heap };
        let ptr = heap.alloc_zeroed(layout, AllocKind::Generic);
        Ok(slice_of(ptr, layout.size()))
    }

    unsafe fn deallocate(&self, ptr: NonNull<u8>, layout: Layout) {
        if layout.size() == 0 {
            return;
        }
        let heap = &*self.heap;
        heap.dealloc(ptr, layout);
    }

    unsafe fn grow(
        &self,
        ptr: NonNull<u8>,
        old_layout: Layout,
        new_layout: Layout,
    ) -> Result<NonNull<[u8]>, aa::AllocError> {
        if new_layout.size() == 0 {
            self.deallocate(ptr, old_layout);
            return Ok(dangling_slice(new_layout));
        }
        let heap = &*self.heap;
        let new_ptr = heap.realloc(ptr, old_layout, new_layout);
        Ok(slice_of(new_ptr, new_layout.size()))
    }

    unsafe fn shrink(
        &self,
        ptr: NonNull<u8>,
        old_layout: Layout,
        new_layout: Layout,
    ) -> Result<NonNull<[u8]>, aa::AllocError> {
        if new_layout.size() == 0 {
            self.deallocate(ptr, old_layout);
            return Ok(dangling_slice(new_layout));
        }
        let heap = &*self.heap;
        let new_ptr = heap.realloc(ptr, old_layout, new_layout);
        Ok(slice_of(new_ptr, new_layout.size()))
    }
}

// ---- raw tagged-buffer helpers + stats over the pinned state heap ----

pub fn used() -> u64 {
    state().heap.used()
}

pub fn peak() -> u64 {
    state().heap.peak()
}

fn header_of(ptr: i32) -> Option<AllocHeader> {
    if ptr <= HEADER_BYTES as i32 {
        return None;
    }
    let header =
        unsafe { ptr::read_unaligned((ptr as usize - HEADER_BYTES) as *const AllocHeader) };
    if header.magic != HEADER_MAGIC {
        return None;
    }
    Some(header)
}

fn free_header(ptr: i32, header: AllocHeader) {
    let heap = &state().heap;
    let base = header.base as usize as *mut u8;
    let raw_size = header.raw_size as usize;
    let raw_align = header.raw_align as usize;
    unsafe {
        ptr::write_unaligned((ptr as usize - HEADER_BYTES) as *mut u32, 0);
    }
    unsafe { (*heap.backend.get()).free(base, raw_size, raw_align) };
    let new_used = heap.used().saturating_sub(header.charged);
    heap.record_used(new_used);
}

pub fn alloc_raw(size: u32, kind: AllocKind) -> i32 {
    if size == 0 {
        return 0;
    }
    let layout = match Layout::from_size_align(size as usize, 16) {
        Ok(layout) => layout,
        Err(_) => oom(),
    };
    let ptr = state().heap.alloc(layout, kind);
    let addr = ptr.as_ptr() as usize;
    if addr == 0 || addr > MAX_POINTER as usize {
        oom();
    }
    addr as i32
}

pub fn free_if_kind(ptr: i32, kind: AllocKind) -> bool {
    let Some(header) = header_of(ptr) else {
        return false;
    };
    if header.kind != kind as u32 {
        return false;
    }
    free_header(ptr, header);
    true
}

pub fn temp_free(ptr: i32) -> i32 {
    if free_if_kind(ptr, AllocKind::Temp) {
        0
    } else {
        -1
    }
}

pub fn packet_free(ptr: i32) -> i32 {
    let Some(header) = header_of(ptr) else {
        return -1;
    };
    if header.kind != AllocKind::Packet as u32 {
        return -1;
    }
    if sys::read_u32(ptr as u32) != RUT_PKT_MAGIC {
        return -1;
    }
    free_header(ptr, header);
    0
}

/// Allocate a raw zeroed state cell: 32-byte cell header + `data_size`
/// zeroed bytes; returns (cell_ptr, data_ptr) as offsets.
pub fn alloc_state(data_size: u32) -> (u32, u32) {
    let total = match CELL_HEADER_BYTES
        .checked_add(data_size as usize)
        .and_then(|n| u32::try_from(n).ok())
    {
        Some(total) => total,
        None => oom(),
    };
    let layout = match Layout::from_size_align(total as usize, 16) {
        Ok(layout) => layout,
        Err(_) => oom(),
    };
    let ptr = state().heap.alloc_zeroed(layout, AllocKind::State);
    let cell = ptr.as_ptr() as usize as u32;
    (cell, cell + CELL_HEADER_BYTES as u32)
}

/// Free a raw state cell (cell header pointer) with no field walk.
pub fn free_state(cell: u32) {
    let Some(header) = header_of(cell as i32) else {
        return;
    };
    if header.kind != AllocKind::State as u32 {
        return;
    }
    free_header(cell as i32, header);
}
