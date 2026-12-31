//! Low-level runtime bridge: imported engine/glue symbols, fuel globals,
//! fixed shadow/trap memory, static-data readers and terminal traps.

use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering};

static STATIC_END_CELL: AtomicU32 = AtomicU32::new(0);

pub fn set_static_end(v: u32) {
    STATIC_END_CELL.store(v, Ordering::Relaxed);
}
pub fn static_end() -> u32 {
    STATIC_END_CELL.load(Ordering::Relaxed)
}

use rut_abi::layout::*;
use rut_abi::packet::{encode_trap_packet, TrapFrameRef, TrapKind, TrapSiteRef, MAX_TRAP_FRAMES};
use rut_abi::static_data::*;

#[link(wasm_import_module = "rut:glue")]
extern "C" {
    #[link_name = "__rut_fuel_get"]
    fn glue_fuel_get() -> i64;
    #[link_name = "__rut_fuel_set"]
    fn glue_fuel_set(v: i64);
    #[link_name = "__rut_fuel_used_get"]
    fn glue_fuel_used_get() -> i64;
    #[link_name = "__rut_fuel_used_set"]
    fn glue_fuel_used_set(v: i64);
    #[link_name = "__rut_call_thunk1"]
    fn __rut_call_thunk1(idx: i32, arg: i32);
    #[link_name = "__rut_call_iface"]
    fn __rut_call_iface(idx: i32, args_ptr: i32, args_len: i32) -> i32;
    #[link_name = "__rut_fuel_exhausted"]
    fn glue_fuel_exhausted();
}

#[link(wasm_import_module = "rut:engine")]
extern "C" {
    #[link_name = "fatal_trap"]
    fn fatal_trap(kind: i32);
    #[link_name = "opaque_retain"]
    fn opaque_retain(handle: i32) -> i32;
    #[link_name = "opaque_drop"]
    fn opaque_drop(handle: i32) -> i32;
    #[link_name = "host_future_cancel"]
    fn host_future_cancel(handle: i32) -> i32;
    #[link_name = "host_future_status"]
    fn host_future_status(handle: i32) -> i32;
    #[link_name = "host_future_len"]
    fn host_future_len(handle: i32) -> i64;
    #[link_name = "host_future_read"]
    fn host_future_read(handle: i32, dst: i32, len: i32) -> i32;
    #[link_name = "host_future_release"]
    fn host_future_release(handle: i32);
    #[link_name = "host_result_status"]
    fn host_result_status(token: i32) -> i32;
    #[link_name = "host_result_len"]
    fn host_result_len(token: i32) -> i64;
    #[link_name = "host_result_read"]
    fn host_result_read(token: i32, dst: i32, len: i32) -> i32;
    #[link_name = "host_result_release"]
    fn host_result_release(token: i32);
}

pub fn fuel_check(cost: i64) {
    unsafe {
        let fuel = glue_fuel_get();
        if fuel < 0 {
            sat_add_used(cost);
        } else if fuel < cost {
            fuel_exhausted();
        } else {
            glue_fuel_set(fuel - cost);
            sat_add_used(cost);
        }
    }
}

/// Encode the terminal OutOfFuel packet from the last known site/frames,
/// then signal the engine hook and trap.
fn fuel_exhausted() -> ! {
    write_terminal_packet(TrapKind::OutOfFuel, b"out of fuel");
    unsafe {
        glue_fuel_exhausted();
    }
    core::arch::wasm32::unreachable();
}

/// The runtime entry guest fuel ticks import: writes the terminal packet
/// before the engine hook so ordinary `--fuel` exhaustion carries its site
/// and frames.
#[no_mangle]
pub extern "C" fn rut_runtime_fuel_exhausted() {
    fuel_exhausted();
}

unsafe fn sat_add_used(cost: i64) {
    let u = glue_fuel_used_get();
    let next = u.wrapping_add(cost);
    let fixed = if next < 0 { i64::MAX } else { next };
    glue_fuel_used_set(fixed);
}

pub fn fatal_trap_kind(kind: TrapKind) -> ! {
    unsafe {
        fatal_trap(kind.as_u32() as i32);
    }
    core::arch::wasm32::unreachable();
}

pub fn terminal_fault_kind(kind: TrapKind) -> ! {
    fatal_trap_kind(kind)
}

pub fn opaque_retain_hook(handle: i32) -> i32 {
    if handle <= 0 {
        return -1;
    }
    unsafe { opaque_retain(handle) }
}

pub fn opaque_drop_hook(handle: i32) -> i32 {
    if handle <= 0 {
        return -1;
    }
    unsafe { opaque_drop(handle) }
}

pub fn host_future_cancel_hook(handle: i32) -> i32 {
    unsafe { host_future_cancel(handle) }
}
pub fn host_future_status_hook(handle: i32) -> i32 {
    unsafe { host_future_status(handle) }
}
pub fn host_future_len_hook(handle: i32) -> i64 {
    unsafe { host_future_len(handle) }
}
pub fn host_future_read_hook(handle: i32, dst: i32, len: i32) -> i32 {
    unsafe { host_future_read(handle, dst, len) }
}
pub fn host_future_release_hook(handle: i32) {
    unsafe { host_future_release(handle) }
}
pub fn host_result_status_hook(token: i32) -> i32 {
    unsafe { host_result_status(token) }
}
pub fn host_result_len_hook(token: i32) -> i64 {
    unsafe { host_result_len(token) }
}
pub fn host_result_read_hook(token: i32, dst: i32, len: i32) -> i32 {
    unsafe { host_result_read(token, dst, len) }
}
pub fn host_result_release_hook(token: i32) {
    unsafe { host_result_release(token) }
}

pub fn call_thunk1(idx: i32, arg: i32) {
    if idx <= 0 {
        return;
    }
    unsafe { __rut_call_thunk1(idx, arg) }
}

pub fn call_iface(idx: i32, args_ptr: i32, args_len: i32) -> i32 {
    if idx <= 0 {
        return 0;
    }
    unsafe { __rut_call_iface(idx, args_ptr, args_len) }
}

// ---- raw memory helpers (wasm little-endian linear memory) ----

pub fn memory_bytes() -> u32 {
    (core::arch::wasm32::memory_size(0) as u32).saturating_mul(PAGE_SIZE)
}

pub fn read_u32(addr: u32) -> u32 {
    unsafe { ptr::read_unaligned(addr as *const u32) }
}

pub fn write_u32(addr: u32, v: u32) {
    unsafe { ptr::write_unaligned(addr as *mut u32, v) }
}

pub fn write_bytes(dst: u32, src: &[u8]) {
    if src.is_empty() {
        return;
    }
    unsafe {
        ptr::copy_nonoverlapping(src.as_ptr(), dst as *mut u8, src.len());
    }
}

pub fn read_bytes(addr: u32, len: u32) -> &'static [u8] {
    if len == 0 {
        return &[];
    }
    unsafe { core::slice::from_raw_parts(addr as *const u8, len as usize) }
}

pub fn guest_slice(ptr: u32, len: u32) -> Option<&'static [u8]> {
    if len == 0 {
        return Some(&[]);
    }
    if ptr == 0 || ptr > MAX_POINTER {
        return None;
    }
    let end = ptr.checked_add(len)?;
    if end > memory_bytes() || end > 0x8000_0000 {
        return None;
    }
    Some(unsafe { core::slice::from_raw_parts(ptr as *const u8, len as usize) })
}

// ---- fixed trap slot / scratch / shadow stack ----

pub fn trap_slot_read(off: u32) -> u32 {
    read_u32(TRAP_SLOT_BASE + off)
}
pub fn trap_slot_write(off: u32, v: u32) {
    write_u32(TRAP_SLOT_BASE + off, v)
}

pub fn terminal_scratch_store(packet: &[u8]) {
    let len = packet.len().min(TRAP_SCRATCH_BYTES as usize);
    write_bytes(TRAP_SCRATCH_BASE, &packet[..len]);
    trap_slot_write(TRAP_SLOT_LEN_OFFSET, len as u32);
    trap_slot_write(
        TRAP_SLOT_SCRATCH_OFFSET,
        if len > 0 { TRAP_SCRATCH_BASE } else { 0 },
    );
}

pub fn terminal_take() -> u32 {
    let len = trap_slot_read(TRAP_SLOT_LEN_OFFSET);
    if len == 0 {
        0
    } else {
        trap_slot_read(TRAP_SLOT_SCRATCH_OFFSET)
    }
}

pub fn terminal_len() -> u32 {
    trap_slot_read(TRAP_SLOT_LEN_OFFSET)
}

// shadow stack fixed frames: each 16 bytes { fn_id:u32, call_site_id:u32, 8 pad }
pub fn shadow_depth() -> u32 {
    trap_slot_read(TRAP_SLOT_SHADOW_DEPTH_OFFSET)
}
pub fn shadow_set_depth(d: u32) {
    trap_slot_write(TRAP_SLOT_SHADOW_DEPTH_OFFSET, d)
}

pub fn trace_push(fn_id: u32) {
    let d = shadow_depth();
    if d >= SHADOW_STACK_FRAMES {
        trap_slot_write(TRAP_SLOT_SHADOW_OVERFLOW_OFFSET, 1);
        write_terminal_packet(
            TrapKind::ShadowStackOverflow,
            b"terminal fault ShadowStackOverflow",
        );
        fatal_trap_kind(TrapKind::ShadowStackOverflow);
    }
    let at = SHADOW_STACK_BASE + d * SHADOW_FRAME_BYTES;
    write_u32(at, fn_id);
    write_u32(at + 4, 0);
    write_u32(at + 8, 0);
    write_u32(at + 12, 0);
    shadow_set_depth(d + 1);
}

pub fn trace_site(call_site_id: u32) {
    let d = shadow_depth();
    if d == 0 {
        return;
    }
    let at = SHADOW_STACK_BASE + (d - 1) * SHADOW_FRAME_BYTES;
    write_u32(at + 4, call_site_id);
}

pub fn trace_pop() {
    let d = shadow_depth();
    if d > 0 {
        shadow_set_depth(d - 1);
    }
}

use super::heap::HeapAlloc;
use super::support::RVec;

/// Snapshot shadow frames innermost-first as `(fn_id, call_site_id)`.
pub fn shadow_frames(alloc: HeapAlloc) -> RVec<(u32, u32)> {
    let d = shadow_depth();
    let mut out = RVec::with_capacity_in(d as usize, alloc);
    let mut i = d;
    while i > 0 {
        fuel_check(1);
        i -= 1;
        let at = SHADOW_STACK_BASE + i * SHADOW_FRAME_BYTES;
        out.push((read_u32(at), read_u32(at + 4)));
    }
    out
}

/// Encode the last known trap site and active shadow frames into the fixed
/// terminal scratch packet without touching the heap (safe on fuel/stack
/// exhaustion). The engine reads it before the fatal-trap fallback.
fn write_terminal_packet(kind: TrapKind, message: &'static [u8]) {
    let st = super::state::state();
    let view = st.view;
    let ts = st.trap_site;
    let site = if ts.present {
        Some(TrapSiteRef {
            module: ts.module,
            span_start: ts.span_start,
            span_end: ts.span_end,
            line: ts.line,
            column: ts.column,
        })
    } else {
        None
    };
    let d = shadow_depth();
    let depth = d.min(MAX_TRAP_FRAMES as u32);
    let blank = TrapFrameRef {
        module: b"",
        line: 0,
        column: 0,
    };
    let mut frames = [blank; MAX_TRAP_FRAMES];
    let mut i = 0u32;
    while i < depth {
        let at = SHADOW_STACK_BASE + (d - 1 - i) * SHADOW_FRAME_BYTES;
        let fn_id = read_u32(at);
        let call_site = read_u32(at + 4);
        let (line, column) = view.trace_pos_no_fuel(fn_id, call_site);
        frames[i as usize] = TrapFrameRef {
            module: view.trace_module(fn_id),
            line,
            column,
        };
        i += 1;
    }
    let out = unsafe {
        core::slice::from_raw_parts_mut(TRAP_SCRATCH_BASE as *mut u8, TRAP_SCRATCH_BYTES as usize)
    };
    let Some((n, _)) = encode_trap_packet(
        kind.as_u32(),
        site,
        message,
        &frames[..depth as usize],
        d > MAX_TRAP_FRAMES as u32,
        out,
    ) else {
        return;
    };
    trap_slot_write(TRAP_SLOT_LEN_OFFSET, n as u32);
    trap_slot_write(
        TRAP_SLOT_SCRATCH_OFFSET,
        if n > 0 { TRAP_SCRATCH_BASE } else { 0 },
    );
}

// ---- static-data view ----

#[derive(Clone, Copy)]
pub struct StaticView {
    pub present: bool,
    pub type_count: u32,
    pub types_off: u32,
    pub field_count: u32,
    pub fields_off: u32,
    pub member_count: u32,
    pub members_off: u32,
    pub names_off: u32,
    pub names_len: u32,
    pub vtable_count: u32,
    pub vtables_off: u32,
    pub vtable_entry_count: u32,
    pub vtable_entries_off: u32,
    pub trace_fn_count: u32,
    pub trace_fns_off: u32,
    pub trace_site_count: u32,
    pub trace_sites_off: u32,
    pub str_pool_off: u32,
    pub str_pool_len: u32,
    pub program_name_off: u32,
    pub program_name_len: u32,
}

impl StaticView {
    pub const fn empty() -> StaticView {
        StaticView {
            present: false,
            type_count: 0,
            types_off: 0,
            field_count: 0,
            fields_off: 0,
            member_count: 0,
            members_off: 0,
            names_off: 0,
            names_len: 0,
            vtable_count: 0,
            vtables_off: 0,
            vtable_entry_count: 0,
            vtable_entries_off: 0,
            trace_fn_count: 0,
            trace_fns_off: 0,
            trace_site_count: 0,
            trace_sites_off: 0,
            str_pool_off: 0,
            str_pool_len: 0,
            program_name_off: 0,
            program_name_len: 0,
        }
    }

    pub fn load(static_end: u32) -> StaticView {
        if static_end < STATIC_BASE + STATIC_DATA_HEADER_BYTES as u32 {
            return StaticView::empty();
        }
        let base = STATIC_BASE;
        let magic = read_u32(base + header_offset::MAGIC as u32);
        let version = read_u32(base + header_offset::VERSION as u32);
        if magic != STATIC_DATA_MAGIC || version != STATIC_DATA_VERSION {
            return StaticView::empty();
        }
        let v = StaticView {
            present: true,
            type_count: read_u32(base + header_offset::TYPE_COUNT as u32),
            types_off: read_u32(base + header_offset::TYPES_OFF as u32),
            field_count: read_u32(base + header_offset::FIELD_COUNT as u32),
            fields_off: read_u32(base + header_offset::FIELDS_OFF as u32),
            member_count: read_u32(base + header_offset::MEMBER_COUNT as u32),
            members_off: read_u32(base + header_offset::MEMBERS_OFF as u32),
            names_off: read_u32(base + header_offset::NAMES_OFF as u32),
            names_len: read_u32(base + header_offset::NAME_BYTES_LEN as u32),
            vtable_count: read_u32(base + header_offset::VTABLE_COUNT as u32),
            vtables_off: read_u32(base + header_offset::VTABLES_OFF as u32),
            vtable_entry_count: read_u32(base + header_offset::VTABLE_ENTRY_COUNT as u32),
            vtable_entries_off: read_u32(base + header_offset::VTABLE_ENTRIES_OFF as u32),
            trace_fn_count: read_u32(base + header_offset::TRACE_FN_COUNT as u32),
            trace_fns_off: read_u32(base + header_offset::TRACE_FNS_OFF as u32),
            trace_site_count: read_u32(base + header_offset::TRACE_SITE_COUNT as u32),
            trace_sites_off: read_u32(base + header_offset::TRACE_SITES_OFF as u32),
            str_pool_off: read_u32(base + header_offset::STR_POOL_OFF as u32),
            str_pool_len: read_u32(base + header_offset::STR_POOL_LEN as u32),
            program_name_off: read_u32(base + header_offset::PROGRAM_NAME_OFF as u32),
            program_name_len: read_u32(base + header_offset::PROGRAM_NAME_LEN as u32),
        };
        if !v.offsets_ok(static_end) {
            return StaticView::empty();
        }
        v
    }

    fn offsets_ok(&self, static_end: u32) -> bool {
        let in_static = |off: u32, len: u32| {
            off == 0 && len == 0
                || (off >= STATIC_BASE && off.checked_add(len).is_some_and(|e| e <= static_end))
        };
        in_static(
            self.types_off,
            self.type_count.saturating_mul(TYPE_DESC_BYTES as u32),
        ) && in_static(
            self.fields_off,
            self.field_count.saturating_mul(FIELD_DESC_BYTES as u32),
        ) && in_static(
            self.members_off,
            self.member_count.saturating_mul(MEMBER_DESC_BYTES as u32),
        ) && in_static(self.names_off, self.names_len)
            && in_static(
                self.vtables_off,
                self.vtable_count.saturating_mul(VTABLE_DESC_BYTES as u32),
            )
            && in_static(
                self.vtable_entries_off,
                self.vtable_entry_count
                    .saturating_mul(VTABLE_ENTRY_BYTES as u32),
            )
            && in_static(
                self.trace_fns_off,
                self.trace_fn_count
                    .saturating_mul(TRACE_FN_DESC_BYTES as u32),
            )
            && in_static(
                self.trace_sites_off,
                self.trace_site_count
                    .saturating_mul(TRACE_SITE_DESC_BYTES as u32),
            )
            && in_static(self.str_pool_off, self.str_pool_len)
    }

    pub fn name_bytes(&self, off: u32, len: u32) -> &'static [u8] {
        if off == 0 && len == 0 {
            return &[];
        }
        read_bytes(self.names_off.saturating_add(off), len)
    }

    pub fn type_addr(&self, desc: u32) -> Option<u32> {
        if self.present && desc < self.type_count && self.types_off != 0 {
            Some(self.types_off + desc * TYPE_DESC_BYTES as u32)
        } else {
            None
        }
    }

    pub fn field_addr(&self, index: u32) -> Option<u32> {
        if self.present && index < self.field_count && self.fields_off != 0 {
            Some(self.fields_off + index * FIELD_DESC_BYTES as u32)
        } else {
            None
        }
    }

    pub fn member_addr(&self, index: u32) -> Option<u32> {
        if self.present && index < self.member_count && self.members_off != 0 {
            Some(self.members_off + index * MEMBER_DESC_BYTES as u32)
        } else {
            None
        }
    }

    pub fn trace_fn_name(&self, fn_id: u32) -> &'static [u8] {
        if !self.present || fn_id >= self.trace_fn_count || self.trace_fns_off == 0 {
            return &[];
        }
        let a = self.trace_fns_off + fn_id * TRACE_FN_DESC_BYTES as u32;
        let off = read_u32(a + trace_fn_offset::NAME_OFF as u32);
        let len = read_u32(a + trace_fn_offset::NAME_LEN as u32);
        self.name_bytes(off, len)
    }

    /// The module path of a trace function (the display file key the
    /// compiler recorded for the body's module).
    pub fn trace_module(&self, fn_id: u32) -> &'static [u8] {
        if !self.present || fn_id >= self.trace_fn_count || self.trace_fns_off == 0 {
            return b"";
        }
        let a = self.trace_fns_off + fn_id * TRACE_FN_DESC_BYTES as u32;
        let off = read_u32(a + trace_fn_offset::MODULE_OFF as u32);
        let len = read_u32(a + trace_fn_offset::MODULE_LEN as u32);
        self.name_bytes(off, len)
    }

    /// Resolve a `(fn_id, call_site_id)` pair to `(line, column)` using the
    /// trace-site table (matching the full 32-bit pair), falling back to
    /// the trace-fn definition position, else `(0, 0)`.
    pub fn trace_pos(&self, fn_id: u32, call_site_id: u32) -> (u32, u32) {
        self.trace_pos_with(fn_id, call_site_id, true)
    }

    /// The same resolution without fuel charging: the terminal-packet path
    /// runs on an exhausted budget, so it must not re-enter `fuel_check`.
    fn trace_pos_no_fuel(&self, fn_id: u32, call_site_id: u32) -> (u32, u32) {
        self.trace_pos_with(fn_id, call_site_id, false)
    }

    fn trace_pos_with(&self, fn_id: u32, call_site_id: u32, charge_fuel: bool) -> (u32, u32) {
        if !self.present {
            return (0, 0);
        }
        if self.trace_sites_off != 0 {
            // Compiler-minted call-site ids are the 1-based table index;
            // resolve them in O(1) without charging a linear scan.
            if call_site_id > 0 && call_site_id <= self.trace_site_count {
                let a = self.trace_sites_off + (call_site_id - 1) * TRACE_SITE_DESC_BYTES as u32;
                if read_u32(a + trace_site_offset::FN_ID as u32) == fn_id
                    && read_u32(a + trace_site_offset::CALL_SITE as u32) == call_site_id
                {
                    return (
                        read_u32(a + trace_site_offset::LINE as u32),
                        read_u32(a + trace_site_offset::COL as u32),
                    );
                }
            }
            let mut i = 0u32;
            while i < self.trace_site_count {
                if charge_fuel {
                    fuel_check(1);
                }
                let a = self.trace_sites_off + i * TRACE_SITE_DESC_BYTES as u32;
                if read_u32(a + trace_site_offset::FN_ID as u32) == fn_id
                    && read_u32(a + trace_site_offset::CALL_SITE as u32) == call_site_id
                {
                    return (
                        read_u32(a + trace_site_offset::LINE as u32),
                        read_u32(a + trace_site_offset::COL as u32),
                    );
                }
                i += 1;
            }
        }
        if self.trace_fns_off != 0 && fn_id < self.trace_fn_count {
            let a = self.trace_fns_off + fn_id * TRACE_FN_DESC_BYTES as u32;
            return (
                read_u32(a + trace_fn_offset::LINE as u32),
                read_u32(a + trace_fn_offset::COL as u32),
            );
        }
        (0, 0)
    }

    /// A trace-site record by table index (for `fault_new` trace_meta):
    /// returns its full `(fn_id, call_site_id)` pair.
    pub fn trace_site_meta(&self, index: u32) -> Option<(u32, u32)> {
        if !self.present || self.trace_sites_off == 0 || index >= self.trace_site_count {
            return None;
        }
        let a = self.trace_sites_off + index * TRACE_SITE_DESC_BYTES as u32;
        Some((
            read_u32(a + trace_site_offset::FN_ID as u32),
            read_u32(a + trace_site_offset::CALL_SITE as u32),
        ))
    }

    pub fn program_name(&self) -> &'static [u8] {
        if self.program_name_len == 0 {
            return b"<program>";
        }
        read_bytes(self.program_name_off, self.program_name_len)
    }
}
