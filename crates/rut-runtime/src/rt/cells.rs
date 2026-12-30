//! Runtime heap cells and the value/heap/Nat operations.
//!
//! Every dynamic handle is a positive i32 pointer to a `Cell` in the
//! runtime heap; static immortal `str` handles live in `[STATIC_BASE,
//! static_end)` and share the same 32-byte `CellHeader` layout with inline
//! bytes at `handle + CELL_HEADER_BYTES`.

use ca::Layout;
use core::alloc as ca;
use core::ptr;

use rut_abi::layout::STATIC_BASE;
use rut_abi::packet::TrapKind;
use rut_abi::shape::{TY_BYTES, TY_NIL, TY_STR};
pub use rut_abi::static_data::*;

use super::futures::{self, FutureInner};
use super::heap::{self, AllocKind, HeapAlloc};
use super::map::RMap;
use super::state::{self, state};
use super::support::{RBox, RString, RVec};
use super::sys;

/// Fuel chunking for runtime byte copies, scans, equality, and hashing: one
/// `fuel_check` per 64-byte chunk keeps every long operation bounded by the
/// same fuel budget as the rest of the runtime.
const FUEL_CHUNK_BYTES: usize = 64;

pub(crate) fn charge_bytes_scan(len: usize) {
    let mut off = 0usize;
    while off < len {
        sys::fuel_check(1);
        off = off.saturating_add(FUEL_CHUNK_BYTES);
    }
}

pub(crate) fn charge_items(count: usize) {
    for _ in 0..count {
        sys::fuel_check(1);
    }
}

pub(crate) fn clone_items_charged<T: Clone>(items: &[T], alloc: HeapAlloc) -> RVec<T> {
    let mut out = RVec::with_capacity_in(items.len(), alloc);
    for item in items {
        sys::fuel_check(1);
        out.push(item.clone());
    }
    out
}

pub(crate) fn extend_bytes_charged(out: &mut RVec<u8>, src: &[u8]) {
    let mut off = 0usize;
    while off < src.len() {
        let end = core::cmp::min(off.saturating_add(FUEL_CHUNK_BYTES), src.len());
        sys::fuel_check(1);
        out.extend_from_slice(&src[off..end]);
        off = end;
    }
}

pub(crate) fn copy_bytes_charged(src: &[u8], alloc: HeapAlloc) -> RVec<u8> {
    let mut out = RVec::with_capacity_in(src.len(), alloc);
    extend_bytes_charged(&mut out, src);
    out
}

pub(crate) fn copy_slice_charged(dst: &mut [u8], src: &[u8]) {
    let len = core::cmp::min(dst.len(), src.len());
    let mut off = 0usize;
    while off < len {
        let end = core::cmp::min(off.saturating_add(FUEL_CHUNK_BYTES), len);
        sys::fuel_check(1);
        dst[off..end].copy_from_slice(&src[off..end]);
        off = end;
    }
}

pub(crate) fn bytes_equal_charged(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut off = 0usize;
    while off < a.len() {
        let end = core::cmp::min(off.saturating_add(FUEL_CHUNK_BYTES), a.len());
        sys::fuel_check(1);
        if a[off..end] != b[off..end] {
            return false;
        }
        off = end;
    }
    true
}

pub(crate) fn hash_bytes_charged(bytes: &[u8]) -> u64 {
    use rut_abi::hash::{fnv1a64_extend, FNV_OFFSET_BASIS};
    let mut h = FNV_OFFSET_BASIS;
    let mut off = 0usize;
    while off < bytes.len() {
        let end = core::cmp::min(off.saturating_add(FUEL_CHUNK_BYTES), bytes.len());
        sys::fuel_check(1);
        h = fnv1a64_extend(h, &bytes[off..end]);
        off = end;
    }
    h
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CellHeader {
    pub magic: u32,
    pub refs: u32,
    pub ty: u32,
    pub kind: u32,
    pub flags: u32,
    pub len: u32,
    pub cap: u32,
    pub reserved: u32,
}

pub struct TrapInner {
    pub kind: u32,
    pub packet: RVec<u8>,
}

#[derive(Clone, Copy)]
pub struct TraceFrame {
    pub fn_id: u32,
    pub call_site: u32,
}

pub struct WeakInner {
    pub referent: i32,
}

pub enum CellBody {
    Str(RVec<u8>),
    Bytes(RVec<u8>),
    Array {
        items: RVec<u64>,
        elem_ty: u32,
    },
    Map {
        map: RMap,
    },
    Record {
        fields: RVec<u64>,
    },
    Enum {
        member: u32,
    },
    Closure {
        func: u32,
        captures: RVec<u64>,
    },
    Future(RBox<FutureInner>),
    Opaque {
        inner_bits: u64,
        inner_ty: u32,
        provider_handle: u32,
    },
    Trap(RBox<TrapInner>),
    Trace(RVec<TraceFrame>),
    Weak(RBox<WeakInner>),
    Opt {
        inner_bits: u64,
        inner_ty: u32,
    },
}

#[repr(C)]
pub struct Cell {
    pub hdr: CellHeader,
    pub body: CellBody,
}

fn kind_code(k: CellKind) -> u32 {
    k as u32
}

pub fn header(handle: i32) -> Option<CellHeader> {
    if handle <= 0 {
        return None;
    }
    let a = handle as u32;
    let magic = sys::read_u32(a);
    if magic != CELL_MAGIC {
        return None;
    }
    let h = CellHeader {
        magic,
        refs: sys::read_u32(a + 4),
        ty: sys::read_u32(a + 8),
        kind: sys::read_u32(a + 12),
        flags: sys::read_u32(a + 16),
        len: sys::read_u32(a + 20),
        cap: sys::read_u32(a + 24),
        reserved: sys::read_u32(a + 28),
    };
    Some(h)
}

pub fn kind_of(handle: i32) -> Option<CellKind> {
    let h = header(handle)?;
    CellKind::from_u32(h.kind)
}

pub fn is_static(handle: i32) -> bool {
    if handle <= 0 {
        return false;
    }
    let a = handle as u32;
    a >= STATIC_BASE && a < sys::static_end()
}

pub fn cell_ptr(handle: i32) -> Option<*mut Cell> {
    if handle <= 0 || is_static(handle) {
        return None;
    }
    let h = header(handle)?;
    if h.kind == kind_code(CellKind::State) {
        return None;
    }
    Some(handle as u32 as *mut Cell)
}

fn body_of(handle: i32) -> Option<&'static mut CellBody> {
    let p = cell_ptr(handle)?;
    Some(unsafe { &mut (*p).body })
}

fn desc_flag_manual(ty: u32) -> bool {
    let st = state();
    if let Some(a) = st.view.type_addr(ty) {
        let flags = sys::read_u32(a + type_desc_offset::FLAGS as u32);
        flags & type_flag::MANUAL_FIELD_DROP != 0
    } else {
        false
    }
}

pub fn desc_elem_ty(ty: u32) -> u32 {
    let st = state();
    if let Some(a) = st.view.type_addr(ty) {
        return sys::read_u32(a + type_desc_offset::ELEM_TY as u32);
    }
    // boot opt rows 15..=17,19..=29
    match ty {
        15 => TY_STR.0,
        16 => TY_BYTES.0,
        17 => rut_abi::shape::TY_OPAQUE.0,
        19..=29 => ty - 18,
        _ => 0,
    }
}

pub fn desc_key_ty(ty: u32) -> u32 {
    let st = state();
    if let Some(a) = st.view.type_addr(ty) {
        return sys::read_u32(a + type_desc_offset::KEY_TY as u32);
    }
    0
}

pub fn desc_val_ty(ty: u32) -> u32 {
    let st = state();
    if let Some(a) = st.view.type_addr(ty) {
        return sys::read_u32(a + type_desc_offset::VAL_TY as u32);
    }
    0
}

pub fn desc_layout_size(ty: u32, field_count: u32) -> u32 {
    let st = state();
    if let Some(a) = st.view.type_addr(ty) {
        let sz = sys::read_u32(a + type_desc_offset::LAYOUT_SIZE as u32);
        if sz != 0 {
            return sz;
        }
    }
    field_count.saturating_mul(8)
}

pub fn desc_disposal_idx(ty: u32) -> u32 {
    let st = state();
    if let Some(a) = st.view.type_addr(ty) {
        return sys::read_u32(a + type_desc_offset::DISPOSAL_FN_IDX as u32);
    }
    0
}

#[derive(Clone, Copy)]
pub struct FieldDesc {
    pub name_off: u32,
    pub name_len: u32,
    pub ty: u32,
    pub flags: u32,
}

pub fn desc_field_count(ty: u32) -> u32 {
    let st = state();
    if let Some(a) = st.view.type_addr(ty) {
        return sys::read_u32(a + type_desc_offset::FIELD_COUNT as u32);
    }
    0
}

pub fn desc_field(ty: u32, index: u32) -> Option<FieldDesc> {
    let st = state();
    let a = st.view.type_addr(ty)?;
    let start = sys::read_u32(a + type_desc_offset::FIELD_START as u32);
    let count = sys::read_u32(a + type_desc_offset::FIELD_COUNT as u32);
    if index >= count {
        return None;
    }
    let fa = st.view.field_addr(start.checked_add(index)?)?;
    Some(FieldDesc {
        name_off: sys::read_u32(fa + field_desc_offset::NAME_OFF as u32),
        name_len: sys::read_u32(fa + field_desc_offset::NAME_LEN as u32),
        ty: sys::read_u32(fa + field_desc_offset::TY as u32),
        flags: sys::read_u32(fa + field_desc_offset::FLAGS as u32),
    })
}

pub fn desc_member_count(ty: u32) -> u32 {
    let st = state();
    if let Some(a) = st.view.type_addr(ty) {
        return sys::read_u32(a + type_desc_offset::MEMBER_COUNT as u32);
    }
    0
}

pub fn desc_member_name(ty: u32, index: u32) -> Option<&'static [u8]> {
    let st = state();
    let a = st.view.type_addr(ty)?;
    let start = sys::read_u32(a + type_desc_offset::MEMBER_START as u32);
    let count = sys::read_u32(a + type_desc_offset::MEMBER_COUNT as u32);
    if index >= count {
        return None;
    }
    let ma = st.view.member_addr(start.checked_add(index)?)?;
    let off = sys::read_u32(ma + member_desc_offset::NAME_OFF as u32);
    let len = sys::read_u32(ma + member_desc_offset::NAME_LEN as u32);
    Some(st.view.name_bytes(off, len))
}

pub fn type_is_ref(ty: u32) -> bool {
    if ty < 30 {
        // boot rows: Nil(0) and primitives 1..=11 are non-ref; 12+ are ref
        return ty >= 12 && ty != 18;
    }
    let st = state();
    if let Some(a) = st.view.type_addr(ty) {
        let kind = sys::read_u32(a + type_desc_offset::KIND as u32);
        if let Some(k) = TypeKind::from_u32(kind) {
            return k.is_ref();
        }
    }
    true
}

pub fn type_name(ty: u32) -> RString {
    let alloc = state().alloc;
    if ty < 30 {
        let l = rut_abi::shape::LeafId::from_id(rut_abi::shape::TypeId::from_bits(ty));
        if let Some(l) = l {
            return RString::from_str_in(l.name(), alloc);
        }
    }
    let st = state();
    if let Some(a) = st.view.type_addr(ty) {
        let off = sys::read_u32(a + type_desc_offset::NAME_OFF as u32);
        let len = sys::read_u32(a + type_desc_offset::NAME_LEN as u32);
        let b = st.view.name_bytes(off, len);
        return RString::from_utf8_lossy_in(b, alloc);
    }
    RString::new_in(alloc)
}

pub fn type_kind(ty: u32) -> Option<TypeKind> {
    let st = state();
    if let Some(a) = st.view.type_addr(ty) {
        let k = sys::read_u32(a + type_desc_offset::KIND as u32);
        if let Some(t) = TypeKind::from_u32(k) {
            return Some(t);
        }
    }
    // boot fallback
    Some(match ty {
        0 => TypeKind::Nil,
        1 => TypeKind::U8,
        2 => TypeKind::U16,
        3 => TypeKind::U32,
        4 => TypeKind::U64,
        5 => TypeKind::I8,
        6 => TypeKind::I16,
        7 => TypeKind::I32,
        8 => TypeKind::I64,
        9 => TypeKind::F32,
        10 => TypeKind::F64,
        11 => TypeKind::Bool,
        12 => TypeKind::Str,
        13 => TypeKind::Opaque,
        14 => TypeKind::Bytes,
        15..=17 => TypeKind::Optional,
        18 => TypeKind::Opaque,
        19..=29 => TypeKind::Optional,
        _ => return None,
    })
}

pub fn new_cell(ty: u32, kind: CellKind, body: CellBody) -> i32 {
    new_cell_flags(ty, kind, 0, body)
}

pub fn new_cell_flags(ty: u32, kind: CellKind, flags: u32, body: CellBody) -> i32 {
    let header = CellHeader {
        magic: CELL_MAGIC,
        refs: 1,
        ty,
        kind: kind_code(kind),
        flags,
        len: 0,
        cap: 0,
        reserved: 0,
    };
    let layout = unsafe {
        Layout::from_size_align_unchecked(
            core::mem::size_of::<Cell>(),
            core::mem::align_of::<Cell>(),
        )
    };
    let p = state().heap.alloc(layout, AllocKind::Generic);
    let addr = p.as_ptr() as usize;
    if addr == 0 || addr > rut_abi::layout::MAX_POINTER as usize {
        heap::oom();
    }
    unsafe {
        ptr::write(addr as *mut Cell, Cell { hdr: header, body });
    }
    addr as i32
}

pub fn alloc_state_cell(desc: u32) -> i32 {
    let fields = desc_field_count(desc);
    let size = desc_layout_size(desc, fields);
    let (cell, data) = heap::alloc_state(size);
    let _ = desc_flag_manual(desc);
    sys::write_u32(cell + cell_header_offset::MAGIC as u32, CELL_MAGIC);
    sys::write_u32(cell + cell_header_offset::REFS as u32, 1);
    sys::write_u32(cell + cell_header_offset::TY as u32, desc);
    sys::write_u32(
        cell + cell_header_offset::KIND as u32,
        kind_code(CellKind::State),
    );
    let flags = cell_flag::MANUAL_FIELD_DROP;
    sys::write_u32(cell + cell_header_offset::FLAGS as u32, flags);
    sys::write_u32(cell + cell_header_offset::LEN as u32, size);
    sys::write_u32(cell + cell_header_offset::CAP as u32, size);
    sys::write_u32(cell + cell_header_offset::RESERVED as u32, 0);
    data as i32
}

pub fn state_cell_of(state_ptr: i32) -> i32 {
    if state_ptr <= 0 {
        return 0;
    }
    state_ptr.saturating_sub(CELL_HEADER_BYTES as i32).max(0)
}

pub fn free_state_cell_of_ptr(state_ptr: i32) {
    let cell = state_cell_of(state_ptr);
    if cell > 0 {
        heap::free_state(cell as u32);
    }
}

pub fn retain(handle: i32) -> i32 {
    if handle <= 0 || is_static(handle) {
        return handle;
    }
    let Some(ptr) = cell_ptr(handle) else {
        return handle;
    };
    unsafe {
        let refs = (*ptr).hdr.refs;
        if refs != CELL_REFCOUNT_IMMORTAL {
            (*ptr).hdr.refs = refs.saturating_add(1);
        }
    }
    handle
}

pub fn release(handle: i32) {
    if handle <= 0 || is_static(handle) {
        return;
    }
    let Some(h) = header(handle) else {
        return;
    };
    if h.refs == CELL_REFCOUNT_IMMORTAL {
        return;
    }
    if h.kind == kind_code(CellKind::State) {
        // raw state cells are owned by their future; direct release frees raw
        if h.refs > 1 {
            sys::write_u32(handle as u32 + 4, h.refs - 1);
        } else {
            heap::free_state(handle as u32);
        }
        return;
    }
    let Some(ptr) = cell_ptr(handle) else {
        return;
    };
    unsafe {
        if h.refs > 1 {
            (*ptr).hdr.refs = h.refs - 1;
            return;
        }
    }
    // refs == 1 -> death (null weaks before any user code)
    state::null_weaks(state(), handle);
    let disposal_idx = desc_disposal_idx(h.ty);
    if disposal_idx != 0 && h.flags & cell_flag::DISPOSAL_ARMED == 0 {
        unsafe {
            (*ptr).hdr.flags |= cell_flag::DISPOSAL_ARMED;
            (*ptr).hdr.refs = 1;
        }
        state().disposal_queue.push(handle);
        return;
    }
    teardown(handle);
}

pub fn release_armed_after_disposal(handle: i32) {
    let Some(h) = header(handle) else {
        return;
    };
    if h.refs > 1 {
        if let Some(ptr) = cell_ptr(handle) {
            unsafe {
                (*ptr).hdr.refs = h.refs - 1;
            }
        }
    } else {
        teardown(handle);
    }
}

pub fn teardown(handle: i32) {
    let alloc = state().alloc;
    let mut work: RVec<i32, HeapAlloc> = RVec::new_in(alloc);
    work.push(handle);
    while let Some(h_handle) = work.pop() {
        let Some(h) = header(h_handle) else {
            continue;
        };
        if h.kind == kind_code(CellKind::State) {
            heap::free_state(h_handle as u32);
            continue;
        }
        if is_static(h_handle) {
            continue;
        }
        if h.refs == CELL_REFCOUNT_IMMORTAL {
            continue;
        }
        if h.refs > 1 {
            if let Some(ptr) = cell_ptr(h_handle) {
                unsafe {
                    (*ptr).hdr.refs = h.refs - 1;
                }
            }
            continue;
        }
        // refs == 1 -> death (null weaks before any user code)
        state::null_weaks(state(), h_handle);
        let disposal_idx = desc_disposal_idx(h.ty);
        if disposal_idx != 0 && h.flags & cell_flag::DISPOSAL_ARMED == 0 {
            if let Some(ptr) = cell_ptr(h_handle) {
                unsafe {
                    (*ptr).hdr.flags |= cell_flag::DISPOSAL_ARMED;
                    (*ptr).hdr.refs = 1;
                }
            }
            state().disposal_queue.push(h_handle);
            continue;
        }
        let Some(ptr) = cell_ptr(h_handle) else {
            continue;
        };
        if h.kind == kind_code(CellKind::Weak) {
            state::remove_weak_ref(state(), h_handle);
        }
        let body = unsafe { ptr::read(&(*ptr).body) };
        let layout = unsafe {
            Layout::from_size_align_unchecked(
                core::mem::size_of::<Cell>(),
                core::mem::align_of::<Cell>(),
            )
        };
        state().heap.dealloc(
            unsafe { core::ptr::NonNull::new_unchecked(ptr as *mut u8) },
            layout,
        );
        let mark = work.len();
        match body {
            CellBody::Str(_) | CellBody::Bytes(_) | CellBody::Enum { .. } => {}
            CellBody::Array { items, elem_ty } => {
                if type_is_ref(elem_ty) {
                    for bits in items {
                        sys::fuel_check(1);
                        work.push(bits as u32 as i32);
                    }
                }
            }
            CellBody::Map { map } => {
                let key_ty = map.key_ty();
                let val_ty = map.val_ty();
                for e in map.iter() {
                    sys::fuel_check(1);
                    if type_is_ref(key_ty) {
                        work.push(e.key as u32 as i32);
                    }
                    if val_ty != TY_NIL.0 && type_is_ref(val_ty) {
                        work.push(e.val as u32 as i32);
                    }
                }
            }
            CellBody::Record { fields } => {
                let count = fields.len() as u32;
                for i in 0..count {
                    sys::fuel_check(1);
                    let fty = desc_field(h.ty, i).map(|f| f.ty).unwrap_or(0);
                    if type_is_ref(fty) {
                        work.push(fields[i as usize] as u32 as i32);
                    }
                }
            }
            CellBody::Closure { captures, .. } => {
                let count = captures.len() as u32;
                for i in 0..count {
                    sys::fuel_check(1);
                    let fty = desc_field(h.ty, i).map(|f| f.ty).unwrap_or(0);
                    if type_is_ref(fty) {
                        work.push(captures[i as usize] as u32 as i32);
                    }
                }
            }
            CellBody::Future(inner) => {
                futures::teardown_future(h_handle, inner.into_inner());
            }
            CellBody::Opaque {
                inner_bits,
                inner_ty,
                provider_handle,
            } => {
                if provider_handle != 0 {
                    if h.flags & cell_flag::OWNS_OPAQUE_HANDLE != 0 {
                        sys::opaque_drop_hook(provider_handle as i32);
                    }
                } else if inner_ty != 0 && type_is_ref(inner_ty) {
                    work.push(inner_bits as u32 as i32);
                }
            }
            CellBody::Trap(_) | CellBody::Trace(_) | CellBody::Weak(_) => {}
            CellBody::Opt {
                inner_bits,
                inner_ty,
            } => {
                if inner_ty != 0 && type_is_ref(inner_ty) {
                    work.push(inner_bits as u32 as i32);
                }
            }
        }
        // LIFO worklist + reversed child push preserves recursive release
        // order (field/array/map forward order, depth-first).
        work.as_mut_slice()[mark..].reverse();
    }
}

// ---- trap cells ----

pub fn new_trap(kind: u32, packet: RVec<u8>) -> i32 {
    let alloc = state().alloc;
    new_cell(
        0,
        CellKind::Trap,
        CellBody::Trap(RBox::new_in(TrapInner { kind, packet }, alloc)),
    )
}

pub fn trap_kind(handle: i32) -> Option<u32> {
    if kind_of(handle) != Some(CellKind::Trap) {
        return None;
    }
    match body_of(handle)? {
        CellBody::Trap(t) => Some(t.kind),
        _ => None,
    }
}

pub fn trap_packet_bytes(handle: i32) -> Option<&'static [u8]> {
    if kind_of(handle) != Some(CellKind::Trap) {
        return None;
    }
    match body_of(handle)? {
        CellBody::Trap(t) => Some(t.packet.as_slice()),
        _ => None,
    }
}

// ---- strings / bytes accessors ----

pub fn str_bytes(handle: i32) -> Option<&'static [u8]> {
    if handle == 0 {
        return None;
    }
    let h = header(handle)?;
    if !matches!(CellKind::from_u32(h.kind), Some(CellKind::Str)) {
        return None;
    }
    if is_static(handle) {
        let p = handle as u32 + CELL_HEADER_BYTES as u32;
        let len = h.len;
        return Some(sys::read_bytes(p, len));
    }
    match body_of(handle)? {
        CellBody::Str(v) => Some(unsafe { core::slice::from_raw_parts(v.as_ptr(), v.len()) }),
        _ => None,
    }
}

pub fn bytes_data(handle: i32) -> Option<&'static [u8]> {
    if handle == 0 {
        return None;
    }
    let h = header(handle)?;
    if !matches!(CellKind::from_u32(h.kind), Some(CellKind::Bytes)) {
        return None;
    }
    if is_static(handle) {
        let p = handle as u32 + CELL_HEADER_BYTES as u32;
        return Some(sys::read_bytes(p, h.len));
    }
    match body_of(handle)? {
        CellBody::Bytes(v) => Some(unsafe { core::slice::from_raw_parts(v.as_ptr(), v.len()) }),
        _ => None,
    }
}

pub fn str_cell(v: RVec<u8>) -> i32 {
    new_cell(TY_STR.0, CellKind::Str, CellBody::Str(v))
}

pub fn bytes_cell(v: RVec<u8>) -> i32 {
    new_cell(TY_BYTES.0, CellKind::Bytes, CellBody::Bytes(v))
}

pub fn str_from_text(s: &str) -> i32 {
    str_cell(copy_bytes_charged(s.as_bytes(), state().alloc))
}

// ---- faults ----

pub fn raise_fault(kind: TrapKind, msg: &str) -> i32 {
    super::faults::raise_fault(kind, msg)
}

// ---- value operations ----

pub fn clone_bits(bits: u64, ty: u32) -> u64 {
    if ty == 0 || !type_is_ref(ty) {
        return bits;
    }
    let h = bits as u32 as i32;
    if h <= 0 {
        return 0;
    }
    if is_static(h) {
        return bits;
    }
    let Some(ptr) = cell_ptr(h) else {
        return bits;
    };
    let kind = match kind_of(h) {
        Some(k) => k,
        None => return bits,
    };
    match kind {
        CellKind::Str => {
            if let Some(b) = str_bytes(h) {
                return str_cell(copy_bytes_charged(b, state().alloc)) as u32 as u64;
            }
            bits
        }
        CellKind::Bytes => {
            if let Some(b) = bytes_data(h) {
                return bytes_cell(copy_bytes_charged(b, state().alloc)) as u32 as u64;
            }
            bits
        }
        CellKind::Enum => {
            retain(h);
            bits
        }
        CellKind::Future | CellKind::Trap | CellKind::Weak | CellKind::Trace => {
            retain(h);
            bits
        }
        CellKind::Opaque => {
            // host/provider opaque handles share identity; rut erasure boxes
            // clone their inner value semantically
            let (inner_bits, inner_ty, provider) = match unsafe { &(*ptr).body } {
                CellBody::Opaque {
                    inner_bits,
                    inner_ty,
                    provider_handle,
                } => (*inner_bits, *inner_ty, *provider_handle),
                _ => return bits,
            };
            if provider != 0 {
                retain(h);
                return bits;
            }
            if inner_ty == 0 {
                return 0;
            }
            let cloned_inner = clone_bits(inner_bits, inner_ty);
            new_cell(
                h_ty(h),
                CellKind::Opaque,
                CellBody::Opaque {
                    inner_bits: cloned_inner,
                    inner_ty,
                    provider_handle: 0,
                },
            ) as u32 as u64
        }
        CellKind::Opt => {
            let (inner_bits, inner_ty) = match unsafe { &(*ptr).body } {
                CellBody::Opt {
                    inner_bits,
                    inner_ty,
                } => (*inner_bits, *inner_ty),
                _ => return 0,
            };
            let cloned_inner = clone_bits(inner_bits, inner_ty);
            new_cell(
                h_ty(h),
                CellKind::Opt,
                CellBody::Opt {
                    inner_bits: cloned_inner,
                    inner_ty,
                },
            ) as u32 as u64
        }
        CellKind::Array => {
            let alloc = state().alloc;
            let (items, elem_ty) = match unsafe { &(*ptr).body } {
                CellBody::Array { items, elem_ty } => (clone_items_charged(items, alloc), *elem_ty),
                _ => return bits,
            };
            let mut out = RVec::with_capacity_in(items.len(), alloc);
            for v in items {
                sys::fuel_check(1);
                let c = clone_bits(v, elem_ty);
                out.push(c);
            }
            new_cell(
                h_ty(h),
                CellKind::Array,
                CellBody::Array {
                    items: out,
                    elem_ty,
                },
            ) as u32 as u64
        }
        CellKind::Map => {
            let alloc = state().alloc;
            let (snapshot, key_ty, val_ty, len) = match unsafe { &(*ptr).body } {
                CellBody::Map { map } => {
                    let key_ty = map.key_ty();
                    let val_ty = map.val_ty();
                    let mut snapshot = RVec::with_capacity_in(map.len(), alloc);
                    for slot in map.iter() {
                        sys::fuel_check(1);
                        snapshot.push(*slot);
                    }
                    (snapshot, key_ty, val_ty, map.len())
                }
                _ => return bits,
            };
            let mut out = RMap::with_capacity_in(len, alloc, key_ty, val_ty);
            for e in snapshot {
                sys::fuel_check(1);
                let key = clone_bits(e.key, key_ty);
                let val = if val_ty != TY_NIL.0 {
                    clone_bits(e.val, val_ty)
                } else {
                    0
                };
                out.put(key, val);
            }
            new_cell(h_ty(h), CellKind::Map, CellBody::Map { map: out }) as u32 as u64
        }
        CellKind::Record | CellKind::Closure => {
            let ty = h_ty(h);
            let alloc = state().alloc;
            let fields_src = match unsafe { &(*ptr).body } {
                CellBody::Record { fields } => clone_items_charged(fields, alloc),
                CellBody::Closure { captures, .. } => clone_items_charged(captures, alloc),
                _ => return bits,
            };
            let mut out = RVec::with_capacity_in(fields_src.len(), alloc);
            for (i, v) in fields_src.iter().enumerate() {
                sys::fuel_check(1);
                let fty = desc_field(ty, i as u32).map(|f| f.ty).unwrap_or(0);
                out.push(clone_bits(*v, fty));
            }
            let handle = match kind {
                CellKind::Record => {
                    new_cell(ty, CellKind::Record, CellBody::Record { fields: out })
                }
                CellKind::Closure => {
                    let func = match unsafe { &(*ptr).body } {
                        CellBody::Closure { func, .. } => *func,
                        _ => 0,
                    };
                    new_cell(
                        ty,
                        CellKind::Closure,
                        CellBody::Closure {
                            func,
                            captures: out,
                        },
                    )
                }
                _ => unreachable!(),
            };
            handle as u32 as u64
        }
        CellKind::State => {
            retain(h);
            bits
        }
    }
}

fn h_ty(handle: i32) -> u32 {
    header(handle).map(|h| h.ty).unwrap_or(0)
}

// accessors
pub fn str_ptr(handle: i32) -> i32 {
    match str_bytes(handle) {
        Some(b) if !b.is_empty() => b.as_ptr() as i32,
        _ => 0,
    }
}

pub fn str_byte_len(handle: i32) -> i32 {
    str_bytes(handle).map(|b| b.len() as i32).unwrap_or(0)
}

pub fn bytes_ptr(handle: i32) -> i32 {
    match bytes_data(handle) {
        Some(b) if !b.is_empty() => b.as_ptr() as i32,
        _ => 0,
    }
}

pub fn bytes_len(handle: i32) -> i32 {
    bytes_data(handle).map(|b| b.len() as i32).unwrap_or(0)
}

pub fn opt_tag(handle: i32) -> i32 {
    if handle <= 0 {
        0
    } else {
        1
    }
}

pub fn opt_inner(handle: i32) -> u64 {
    if let Some(ptr) = cell_ptr(handle) {
        if let CellBody::Opt { inner_bits, .. } = unsafe { &(*ptr).body } {
            return *inner_bits;
        }
    }
    0
}

pub fn field_get(handle: i32, idx: i32) -> i64 {
    if idx < 0 {
        return 0;
    }
    let Some(ptr) = cell_ptr(handle) else {
        return 0;
    };
    match unsafe { &(*ptr).body } {
        CellBody::Record { fields } => fields.get(idx as usize).copied().unwrap_or(0) as i64,
        CellBody::Closure { captures, .. } => {
            captures.get(idx as usize).copied().unwrap_or(0) as i64
        }
        _ => 0,
    }
}

pub fn opaque_handle(handle: i32) -> i32 {
    if handle == 0 {
        return 0;
    }
    let Some(ptr) = cell_ptr(handle) else {
        raise_fault(TrapKind::Invalid, "opaque_handle: invalid handle");
        return -1;
    };
    match unsafe { &(*ptr).body } {
        CellBody::Opaque {
            inner_ty,
            provider_handle,
            ..
        } => {
            if *provider_handle != 0 {
                *provider_handle as i32
            } else if *inner_ty != 0 {
                raise_fault(
                    TrapKind::Invalid,
                    "opaque_handle: rut erasure box has no provider handle",
                );
                -1
            } else {
                0
            }
        }
        _ => {
            raise_fault(TrapKind::Invalid, "opaque_handle: not an opaque value");
            -1
        }
    }
}

pub fn value_new(desc: u32) -> i32 {
    let n = desc_field_count(desc);
    charge_items(n as usize);
    let mut fields = RVec::with_capacity_in(n as usize, state().alloc);
    for _ in 0..n {
        fields.push(0);
    }
    new_cell(desc, CellKind::Record, CellBody::Record { fields })
}

pub fn value_new_tuple(desc: u32, count: i32) -> i32 {
    let n = if count < 0 { 0 } else { count as u32 };
    charge_items(n as usize);
    let mut fields = RVec::with_capacity_in(n as usize, state().alloc);
    for _ in 0..n {
        fields.push(0);
    }
    new_cell(desc, CellKind::Record, CellBody::Record { fields })
}

pub fn value_new_enum(desc: u32, member: i32) -> i32 {
    new_cell(
        desc,
        CellKind::Enum,
        CellBody::Enum {
            member: member.max(0) as u32,
        },
    )
}

pub fn value_enum_member(handle: i32) -> i32 {
    if let Some(ptr) = cell_ptr(handle) {
        if let CellBody::Enum { member } = unsafe { &(*ptr).body } {
            return *member as i32;
        }
    }
    -1
}

pub fn value_new_opt(desc: u32, bits: u64) -> i32 {
    let elem_ty = desc_elem_ty(desc);
    if bits == 0 && elem_ty != 0 && !type_is_ref(elem_ty) {
        // scalar zero is still Some(0) when explicitly boxed
    }
    new_cell(
        desc,
        CellKind::Opt,
        CellBody::Opt {
            inner_bits: bits,
            inner_ty: elem_ty,
        },
    )
}

pub fn value_field_count(handle: i32) -> i32 {
    if let Some(ptr) = cell_ptr(handle) {
        match unsafe { &(*ptr).body } {
            CellBody::Record { fields } => return fields.len() as i32,
            CellBody::Closure { captures, .. } => return captures.len() as i32,
            _ => {}
        }
    }
    if let Some(h) = header(handle) {
        return desc_field_count(h.ty) as i32;
    }
    0
}

pub fn value_field_set(handle: i32, idx: i32, bits: u64, desc: u32) -> i32 {
    if idx < 0 {
        return 0;
    }
    let Some(ptr) = cell_ptr(handle) else {
        return 0;
    };
    let ty = h_ty(handle);
    let fty = if desc != 0 {
        desc
    } else {
        desc_field(ty, idx as u32).map(|f| f.ty).unwrap_or(0)
    };
    match unsafe { &mut (*ptr).body } {
        CellBody::Record { fields } => {
            if idx as usize >= fields.len() {
                return 0;
            }
            let old = fields[idx as usize];
            if type_is_ref(fty) && old != 0 {
                release(old as u32 as i32);
            }
            fields[idx as usize] = bits;
            1
        }
        _ => 0,
    }
}

pub fn value_new_str(ptr: u32, len: i32) -> i32 {
    if len < 0 {
        raise_fault(TrapKind::Invalid, "str: negative length");
        return 0;
    }
    let Some(bytes) = sys::guest_slice(ptr, len as u32) else {
        raise_fault(TrapKind::Invalid, "str: out-of-memory-bounds source");
        return 0;
    };
    charge_bytes_scan(bytes.len());
    if core::str::from_utf8(bytes).is_err() {
        raise_fault(TrapKind::Invalid, "str: invalid utf-8");
        return 0;
    }
    str_cell(copy_bytes_charged(bytes, state().alloc))
}

pub fn value_str_len(handle: i32) -> i32 {
    let Some(bytes) = str_bytes(handle) else {
        return 0;
    };
    charge_bytes_scan(bytes.len());
    match core::str::from_utf8(bytes) {
        Ok(s) => {
            charge_bytes_scan(bytes.len());
            s.chars().count() as i32
        }
        Err(_) => bytes.len() as i32,
    }
}

pub fn value_str_code_at(handle: i32, idx: i32) -> i32 {
    let Some(bytes) = str_bytes(handle) else {
        raise_fault(TrapKind::Invalid, "str.code_at: not a str");
        return 0;
    };
    let Ok(s) = core::str::from_utf8(bytes) else {
        raise_fault(TrapKind::Invalid, "str.code_at: invalid utf-8");
        return 0;
    };
    if idx < 0 {
        let mut msg = RString::new_in(state().alloc);
        msg.push_str("str.code_at: index ");
        push_i64(&mut msg, idx as i64);
        msg.push_str(" is negative");
        raise_fault(TrapKind::IndexOutOfBounds, msg.as_str());
        return 0;
    }
    match s.chars().nth(idx as usize) {
        Some(c) => c as i32,
        None => {
            let n = s.chars().count() as i32;
            let msg = oob_index_msg("str.code_at", idx, n);
            raise_fault(TrapKind::IndexOutOfBounds, msg.as_str());
            0
        }
    }
}

pub fn value_str_slice(handle: i32, from: i32, to: i32) -> i32 {
    let Some(bytes) = str_bytes(handle) else {
        raise_fault(TrapKind::Invalid, "str.slice: not a str");
        return 0;
    };
    charge_bytes_scan(bytes.len());
    let Ok(s) = core::str::from_utf8(bytes) else {
        raise_fault(TrapKind::Invalid, "str.slice: invalid utf-8");
        return 0;
    };
    charge_bytes_scan(bytes.len());
    let n = s.chars().count() as i32;
    if from < 0 || to < from || to > n {
        let msg = oob_range_msg("str.slice", from, to, n, "codepoints");
        raise_fault(TrapKind::IndexOutOfBounds, msg.as_str());
        return 0;
    }
    let bfrom = s
        .char_indices()
        .nth(from as usize)
        .map(|(i, _)| i)
        .unwrap_or(s.len());
    let bto = s
        .char_indices()
        .nth(to as usize)
        .map(|(i, _)| i)
        .unwrap_or(s.len());
    str_cell(copy_bytes_charged(&s.as_bytes()[bfrom..bto], state().alloc))
}

pub fn value_str_starts_with(s: i32, head: i32) -> i32 {
    match (str_bytes(s), str_bytes(head)) {
        (Some(a), Some(b)) => a.starts_with(b) as i32,
        _ => 0,
    }
}

pub fn value_str_from_code(code: i32) -> i32 {
    let code = code as u32;
    let Some(c) = char::from_u32(code) else {
        let mut msg = RString::new_in(state().alloc);
        msg.push_str("str::from_code: not a Unicode scalar value: 0x");
        push_hex_u32(&mut msg, code);
        raise_fault(TrapKind::Invalid, msg.as_str());
        return 0;
    };
    let mut buf = [0u8; 4];
    let s = c.encode_utf8(&mut buf);
    str_cell(copy_bytes_charged(s.as_bytes(), state().alloc))
}

pub fn value_str_join(arr: i32) -> i32 {
    let Some(ptr) = cell_ptr(arr) else {
        raise_fault(TrapKind::Invalid, "str.join: not an array");
        return 0;
    };
    let alloc = state().alloc;
    let items: RVec<u64> = match unsafe { &(*ptr).body } {
        CellBody::Array { items, .. } => clone_items_charged(items, alloc),
        _ => {
            raise_fault(TrapKind::Invalid, "str.join: not an array");
            return 0;
        }
    };
    let mut out = RVec::new_in(alloc);
    for v in items {
        sys::fuel_check(1);
        let h = v as u32 as i32;
        if let Some(b) = str_bytes(h) {
            extend_bytes_charged(&mut out, b);
        }
    }
    str_cell(out)
}

pub fn value_str_concat(dst_hint: i32, parts_ptr: u32, parts_len: i32) -> i32 {
    if !(0..=100_000).contains(&parts_len) {
        raise_fault(TrapKind::Invalid, "str.concat: bad part count");
        return 0;
    }
    if sys::guest_slice(parts_ptr, (parts_len as u32).saturating_mul(4)).is_none() {
        raise_fault(TrapKind::Invalid, "str.concat: out-of-bounds parts");
        return 0;
    }
    let first_h = if parts_len > 0 {
        sys::read_u32(parts_ptr) as i32
    } else {
        0
    };
    // The accumulator lowering passes the target local's handle as
    // `dst_hint`. Append in place only when the first part is that same
    // dynamic str cell, uniquely owned (one live binding plus the read's
    // temporary reference), and no later part aliases it.
    if dst_hint != 0 && dst_hint == first_h {
        let hdr = header(first_h);
        let sole_owner = hdr.as_ref().is_some_and(|h| {
            h.kind == kind_code(CellKind::Str) && h.refs == 2 && !is_static(first_h)
        });
        if sole_owner {
            let mut aliases_self = false;
            for i in 1..parts_len as usize {
                sys::fuel_check(1);
                let h = sys::read_u32(parts_ptr + (i as u32) * 4) as i32;
                if h == first_h {
                    aliases_self = true;
                    break;
                }
            }
            if !aliases_self {
                let Some(ptr) = cell_ptr(first_h) else {
                    raise_fault(TrapKind::Invalid, "str.concat: invalid target");
                    return 0;
                };
                let dst: *mut RVec<u8> = match unsafe { &mut (*ptr).body } {
                    CellBody::Str(v) => v as *mut RVec<u8>,
                    _ => return str_cell(copy_parts(parts_ptr, parts_len)),
                };
                for i in 1..parts_len as usize {
                    sys::fuel_check(1);
                    let h = sys::read_u32(parts_ptr + (i as u32) * 4) as i32;
                    if let Some(b) = str_bytes(h) {
                        // No later part aliases the target cell (checked
                        // above), so this mutable append never reads from
                        // the destination buffer.
                        extend_bytes_charged(unsafe { &mut *dst }, b);
                    }
                }
                retain(first_h);
                return first_h;
            }
        }
    }
    str_cell(copy_parts(parts_ptr, parts_len))
}

fn copy_parts(parts_ptr: u32, parts_len: i32) -> RVec<u8> {
    let mut out = RVec::new_in(state().alloc);
    for i in 0..parts_len as usize {
        sys::fuel_check(1);
        let h = sys::read_u32(parts_ptr + (i as u32) * 4) as i32;
        if let Some(b) = str_bytes(h) {
            extend_bytes_charged(&mut out, b);
        }
    }
    out
}

pub fn value_to_str(bits: u64, desc: u32) -> i32 {
    let kind = type_kind(desc);
    let alloc = state().alloc;
    let mut text = RString::new_in(alloc);
    match kind {
        Some(TypeKind::Bool) => text.push_str(if bits != 0 { "true" } else { "false" }),
        Some(TypeKind::I8) => push_i64(&mut text, bits as i32 as i8 as i64),
        Some(TypeKind::I16) => push_i64(&mut text, bits as i32 as i16 as i64),
        Some(TypeKind::I32) => push_i64(&mut text, bits as i32 as i64),
        Some(TypeKind::I64) => push_i64(&mut text, bits as i64),
        Some(TypeKind::U8) => push_u64(&mut text, bits & 0xff),
        Some(TypeKind::U16) => push_u64(&mut text, bits & 0xffff),
        Some(TypeKind::U32) => push_u64(&mut text, bits & 0xffff_ffff),
        Some(TypeKind::U64) => push_u64(&mut text, bits),
        Some(TypeKind::F32) => super::float_fmt::format_f32(&mut text, f32::from_bits(bits as u32)),
        Some(TypeKind::F64) => super::float_fmt::format_f64(&mut text, f64::from_bits(bits)),
        Some(TypeKind::Str) => {
            let h = bits as u32 as i32;
            if let Some(b) = str_bytes(h) {
                charge_bytes_scan(b.len());
                text = RString::from_utf8_lossy_in(b, alloc);
            }
        }
        Some(TypeKind::Enum) => {
            let h = bits as u32 as i32;
            let m = value_enum_member(h);
            if m >= 0 {
                if let Some(n) = desc_member_name(desc, m as u32) {
                    charge_bytes_scan(n.len());
                    text = RString::from_utf8_lossy_in(n, alloc);
                }
            }
        }
        _ => {}
    }
    str_from_text(text.as_str())
}

pub fn push_u64(out: &mut RString, mut v: u64) {
    if v == 0 {
        out.push('0');
        return;
    }
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    while v > 0 {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
    }
    for &b in &buf[i..] {
        out.push(b as char);
    }
}

pub fn push_i64(out: &mut RString, v: i64) {
    if v < 0 {
        out.push('-');
        push_u64(out, v.unsigned_abs());
    } else {
        push_u64(out, v as u64);
    }
}

pub fn push_hex_u32(out: &mut RString, v: u32) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    if v == 0 {
        out.push('0');
        return;
    }
    let mut buf = [0u8; 8];
    let mut i = buf.len();
    let mut n = v;
    while n > 0 {
        i -= 1;
        buf[i] = HEX[(n & 0xf) as usize];
        n >>= 4;
    }
    for &b in &buf[i..] {
        out.push(b as char);
    }
}

fn oob_index_msg(op: &str, idx: i32, len: i32) -> RString {
    let mut msg = RString::new_in(state().alloc);
    msg.push_str(op);
    msg.push_str(": index ");
    push_i64(&mut msg, idx as i64);
    msg.push_str(" out of bounds (len ");
    push_u64(&mut msg, len as u64);
    msg.push(')');
    msg
}

fn oob_range_msg(op: &str, from: i32, to: i32, len: i32, unit: &str) -> RString {
    let mut msg = RString::new_in(state().alloc);
    msg.push_str(op);
    msg.push_str(": range ");
    push_i64(&mut msg, from as i64);
    msg.push_str("..");
    push_i64(&mut msg, to as i64);
    msg.push_str(" out of bounds (len ");
    push_u64(&mut msg, len as u64);
    if !unit.is_empty() {
        msg.push(' ');
        msg.push_str(unit);
    }
    msg.push(')');
    msg
}

pub fn value_new_bytes(ptr: u32, len: i32) -> i32 {
    if len < 0 {
        raise_fault(TrapKind::Invalid, "bytes: negative length");
        return 0;
    }
    let Some(b) = sys::guest_slice(ptr, len as u32) else {
        raise_fault(TrapKind::Invalid, "bytes: out-of-bounds source");
        return 0;
    };
    bytes_cell(copy_bytes_charged(b, state().alloc))
}

pub fn value_bytes_zeroed(n: i32) -> i32 {
    if n < 0 {
        return super::size::check_length(3, n);
    }
    charge_bytes_scan(n as usize);
    let mut out = RVec::with_capacity_in(n as usize, state().alloc);
    out.resize(n as usize, 0u8);
    bytes_cell(out)
}

pub fn value_bytes_slice(handle: i32, from: i32, to: i32) -> i32 {
    let Some(b) = bytes_data(handle) else {
        raise_fault(TrapKind::Invalid, "bytes.slice: not bytes");
        return 0;
    };
    if from < 0 || to < from || to as usize > b.len() {
        let msg = oob_range_msg("bytes.slice", from, to, b.len() as i32, "");
        raise_fault(TrapKind::IndexOutOfBounds, msg.as_str());
        return 0;
    }
    bytes_cell(copy_bytes_charged(
        &b[from as usize..to as usize],
        state().alloc,
    ))
}

pub fn value_bytes_concat(a: i32, b: i32) -> i32 {
    let (Some(x), Some(y)) = (bytes_data(a), bytes_data(b)) else {
        raise_fault(TrapKind::Invalid, "bytes.concat: not bytes");
        return 0;
    };
    let mut out = RVec::with_capacity_in(x.len() + y.len(), state().alloc);
    extend_bytes_charged(&mut out, x);
    extend_bytes_charged(&mut out, y);
    bytes_cell(out)
}

pub fn value_bytes_decode_utf8_lossy(handle: i32) -> i32 {
    let Some(b) = bytes_data(handle) else {
        raise_fault(TrapKind::Invalid, "decode_utf8_lossy: not bytes");
        return 0;
    };
    charge_bytes_scan(b.len());
    let s = RString::from_utf8_lossy_in(b, state().alloc);
    str_from_text(s.as_str())
}

pub fn value_new_array(desc: u32, cap: i32) -> i32 {
    let elem_ty = desc_elem_ty(desc);
    let cap = (cap.max(0) as usize).min(1 << 20);
    charge_items(cap);
    let items = RVec::with_capacity_in(cap, state().alloc);
    new_cell(desc, CellKind::Array, CellBody::Array { items, elem_ty })
}

pub fn value_array_len(handle: i32) -> i32 {
    if let Some(ptr) = cell_ptr(handle) {
        if let CellBody::Array { items, .. } = unsafe { &(*ptr).body } {
            return items.len() as i32;
        }
    }
    0
}

pub fn value_array_push(handle: i32, bits: u64) -> i32 {
    let Some(ptr) = cell_ptr(handle) else {
        raise_fault(TrapKind::Invalid, "array.push: invalid handle");
        return 0;
    };
    let elem_ty = match unsafe { &(*ptr).body } {
        CellBody::Array { elem_ty, .. } => *elem_ty,
        _ => {
            raise_fault(TrapKind::Invalid, "array.push: not an array");
            return 0;
        }
    };
    // ArrPush stores a borrowed element: ref elements are retained by the
    // array and released on replace/teardown/pop-transfer.
    if type_is_ref(elem_ty) && bits != 0 {
        retain(bits as u32 as i32);
    }
    match unsafe { &mut (*ptr).body } {
        CellBody::Array { items, .. } => {
            items.push(bits);
            0
        }
        _ => {
            raise_fault(TrapKind::Invalid, "array.push: not an array");
            0
        }
    }
}

pub fn value_array_pop(handle: i32) -> u64 {
    let Some(ptr) = cell_ptr(handle) else {
        raise_fault(TrapKind::Invalid, "array.pop: invalid handle");
        return 0;
    };
    match unsafe { &mut (*ptr).body } {
        CellBody::Array { items, .. } => match items.pop() {
            Some(v) => v,
            None => {
                raise_fault(TrapKind::IndexOutOfBounds, "array.pop: empty array (len 0)");
                0
            }
        },
        _ => {
            raise_fault(TrapKind::Invalid, "array.pop: not an array");
            0
        }
    }
}

pub fn value_array_get(handle: i32, idx: i32) -> u64 {
    let Some(ptr) = cell_ptr(handle) else {
        raise_fault(TrapKind::Invalid, "array.get: invalid handle");
        return 0;
    };
    match unsafe { &(*ptr).body } {
        CellBody::Array { items, .. } => {
            let len = items.len() as i32;
            if idx < 0 || idx as usize >= items.len() {
                let msg = oob_index_msg("array.get", idx, len);
                raise_fault(TrapKind::IndexOutOfBounds, msg.as_str());
                return 0;
            }
            items[idx as usize]
        }
        _ => {
            raise_fault(TrapKind::Invalid, "array.get: not an array");
            0
        }
    }
}

pub fn value_array_set(handle: i32, idx: i32, bits: u64) {
    let Some(ptr) = cell_ptr(handle) else {
        raise_fault(TrapKind::Invalid, "array.set: invalid handle");
        return;
    };
    let elem_ty = match unsafe { &mut (*ptr).body } {
        CellBody::Array { items, elem_ty } => {
            let len = items.len() as i32;
            if idx < 0 || idx as usize >= items.len() {
                let msg = oob_index_msg("array.set", idx, len);
                raise_fault(TrapKind::IndexOutOfBounds, msg.as_str());
                return;
            }
            let old = items[idx as usize];
            let ety = *elem_ty;
            if type_is_ref(ety) && old != 0 {
                release(old as u32 as i32);
            }
            items[idx as usize] = bits;
            ety
        }
        _ => {
            raise_fault(TrapKind::Invalid, "array.set: not an array");
            return;
        }
    };
    let _ = elem_ty;
}

pub fn value_array_slice(handle: i32, from: i32, to: i32) -> i32 {
    let Some(ptr) = cell_ptr(handle) else {
        raise_fault(TrapKind::Invalid, "array.slice: invalid handle");
        return 0;
    };
    let ty = h_ty(handle);
    let (elem_ty, out) = match unsafe { &(*ptr).body } {
        CellBody::Array { items, elem_ty } => {
            let elem_ty = *elem_ty;
            if from < 0 || to < from || to as usize > items.len() {
                raise_fault(TrapKind::IndexOutOfBounds, "array.slice: out of bounds");
                return 0;
            }
            let mut out = RVec::with_capacity_in((to - from) as usize, state().alloc);
            for v in &items[from as usize..to as usize] {
                sys::fuel_check(1);
                if type_is_ref(elem_ty) {
                    retain(*v as u32 as i32);
                }
                out.push(*v);
            }
            (elem_ty, out)
        }
        _ => {
            raise_fault(TrapKind::Invalid, "array.slice: not an array");
            return 0;
        }
    };
    new_cell(
        ty,
        CellKind::Array,
        CellBody::Array {
            items: out,
            elem_ty,
        },
    )
}

pub fn value_map_new(desc: u32, cap: i32) -> i32 {
    if cap < 0 {
        raise_fault(TrapKind::Invalid, "map::with_capacity: negative capacity");
        return 0;
    }
    let key_ty = desc_key_ty(desc);
    let val_ty = desc_val_ty(desc);
    let alloc = state().alloc;
    let map = RMap::with_capacity_in(cap as usize, alloc, key_ty, val_ty);
    new_cell(desc, CellKind::Map, CellBody::Map { map })
}

pub fn value_map_put(handle: i32, key_bits: u64, val_bits: u64) -> i32 {
    let Some(ptr) = cell_ptr(handle) else {
        raise_fault(TrapKind::Invalid, "map.put: invalid handle");
        return 0;
    };
    match unsafe { &mut (*ptr).body } {
        CellBody::Map { map } => {
            let kty = map.key_ty();
            let vty = map.val_ty();
            let stored_val = if vty == TY_NIL.0 { 0 } else { val_bits };
            match map.put(key_bits, stored_val) {
                Some(old) => {
                    if vty != TY_NIL.0 && type_is_ref(vty) && old != 0 {
                        release(old as u32 as i32);
                    }
                    if type_is_ref(kty) {
                        release(key_bits as u32 as i32);
                    }
                    0
                }
                None => 1,
            }
        }
        _ => {
            raise_fault(TrapKind::Invalid, "map.put: not a map");
            0
        }
    }
}

pub fn value_map_get(handle: i32, key_bits: u64, out_ptr: u32) -> i32 {
    let Some(ptr) = cell_ptr(handle) else {
        return 0;
    };
    let map = match unsafe { &(*ptr).body } {
        CellBody::Map { map } => map,
        _ => return 0,
    };
    match map.get(key_bits) {
        Some(slot) => {
            if out_ptr != 0 && out_ptr <= sys::memory_bytes().saturating_sub(8) {
                unsafe { ptr::write_unaligned(out_ptr as *mut u64, slot.val) };
            }
            1
        }
        None => 0,
    }
}

pub fn value_map_has(handle: i32, key_bits: u64) -> i32 {
    value_map_get(handle, key_bits, 0)
}

pub fn value_map_remove(handle: i32, key_bits: u64) -> i32 {
    let Some(ptr) = cell_ptr(handle) else {
        return 0;
    };
    match unsafe { &mut (*ptr).body } {
        CellBody::Map { map } => {
            let kty = map.key_ty();
            let vty = map.val_ty();
            if let Some(slot) = map.remove(key_bits) {
                if type_is_ref(kty) {
                    release(slot.key as u32 as i32);
                }
                if vty != TY_NIL.0 && type_is_ref(vty) {
                    release(slot.val as u32 as i32);
                }
                1
            } else {
                0
            }
        }
        _ => 0,
    }
}

pub fn value_map_len(handle: i32) -> i32 {
    if let Some(ptr) = cell_ptr(handle) {
        if let CellBody::Map { map } = unsafe { &(*ptr).body } {
            return map.len() as i32;
        }
    }
    0
}

pub fn value_opaque_box(bits: u64, desc: u32) -> i32 {
    new_cell(
        0,
        CellKind::Opaque,
        CellBody::Opaque {
            inner_bits: bits,
            inner_ty: desc,
            provider_handle: 0,
        },
    )
}

pub fn value_opaque_unbox(handle: i32, desc: u32) -> u64 {
    let mut actual = None;
    if handle > 0 {
        if let Some(ptr) = cell_ptr(handle) {
            if let CellBody::Opaque {
                inner_bits,
                inner_ty,
                provider_handle,
            } = unsafe { &(*ptr).body }
            {
                let (inner_bits, inner_ty, provider_handle) =
                    (*inner_bits, *inner_ty, *provider_handle);
                if provider_handle == 0 && inner_ty == desc {
                    if type_is_ref(desc) && inner_bits != 0 {
                        retain(inner_bits as u32 as i32);
                    }
                    return inner_bits;
                }
                let alloc = state().alloc;
                actual = Some(if provider_handle != 0 {
                    RString::from_str_in("provider handle", alloc)
                } else {
                    type_name(inner_ty)
                });
            }
        }
    }
    let alloc = state().alloc;
    let want = type_name(desc);
    let actual = match actual {
        Some(a) => a,
        None => {
            if handle > 0 {
                match header(handle) {
                    Some(h) => type_name(h.ty),
                    None => RString::from_str_in("invalid handle", alloc),
                }
            } else {
                RString::from_str_in("nil", alloc)
            }
        }
    };
    let mut msg = RString::new_in(alloc);
    msg.push_str("BadUnbox: cannot recover `");
    msg.push_str(want.as_str());
    msg.push_str("` from erased box holding `");
    msg.push_str(actual.as_str());
    msg.push('`');
    raise_fault(TrapKind::BadUnbox, msg.as_str());
    0
}

pub fn value_opaque_downcast(handle: i32, desc: u32) -> i32 {
    if handle == 0 {
        return 0;
    }
    let Some(ptr) = cell_ptr(handle) else {
        return 0;
    };
    let (inner_bits, inner_ty) = match unsafe { &(*ptr).body } {
        CellBody::Opaque {
            inner_bits,
            inner_ty,
            provider_handle,
        } => {
            if *provider_handle != 0 {
                return 0;
            }
            (*inner_bits, *inner_ty)
        }
        _ => return 0,
    };
    if inner_ty != desc {
        return 0;
    }
    let owned = if type_is_ref(desc) {
        retain(inner_bits as u32 as i32);
        inner_bits
    } else {
        inner_bits
    };
    new_cell(
        0,
        CellKind::Opt,
        CellBody::Opt {
            inner_bits: owned,
            inner_ty: desc,
        },
    )
}

pub fn value_opaque_new_provider(handle: i32, ty: u32) -> i32 {
    if handle <= 0 {
        return 0;
    }
    new_cell_flags(
        ty,
        CellKind::Opaque,
        cell_flag::OWNS_OPAQUE_HANDLE,
        CellBody::Opaque {
            inner_bits: 0,
            inner_ty: 0,
            provider_handle: handle as u32,
        },
    )
}

pub fn value_equal(a: u64, b: u64, desc: u32) -> i32 {
    sys::fuel_check(1);
    match type_kind(desc) {
        Some(TypeKind::Str) => {
            let (Some(x), Some(y)) = (str_bytes(a as u32 as i32), str_bytes(b as u32 as i32))
            else {
                return 0;
            };
            bytes_equal_charged(x, y) as i32
        }
        Some(TypeKind::Bytes) => {
            let (Some(x), Some(y)) = (bytes_data(a as u32 as i32), bytes_data(b as u32 as i32))
            else {
                return 0;
            };
            bytes_equal_charged(x, y) as i32
        }
        Some(TypeKind::Optional) => {
            if a == 0 && b == 0 {
                return 1;
            }
            if a == 0 || b == 0 {
                return 0;
            }
            let read_inner = |bits: u64| -> Option<(u64, u32)> {
                let ptr = cell_ptr(bits as u32 as i32)?;
                match unsafe { &(*ptr).body } {
                    CellBody::Opt {
                        inner_bits,
                        inner_ty,
                    } => Some((*inner_bits, *inner_ty)),
                    _ => None,
                }
            };
            let (Some((ai, aity)), Some((bi, bity))) = (read_inner(a), read_inner(b)) else {
                return 0;
            };
            let elem = desc_elem_ty(desc);
            let elem_ty = if elem != 0 {
                elem
            } else if aity != 0 {
                aity
            } else {
                bity
            };
            value_equal(ai, bi, elem_ty)
        }
        _ => {
            if a == b {
                1
            } else {
                0
            }
        }
    }
}

pub fn value_hash(bits: u64, desc: u32) -> u64 {
    super::map::hash_key(desc, bits)
}

pub fn value_move(src_ptr: u32, dst_ptr: u32, _desc: u32) {
    if src_ptr == 0 || dst_ptr == 0 {
        return;
    }
    let mem = sys::memory_bytes();
    if src_ptr > mem.saturating_sub(8) || dst_ptr > mem.saturating_sub(8) {
        return;
    }
    unsafe {
        let v = core::ptr::read_unaligned(src_ptr as *const u64);
        core::ptr::write_unaligned(dst_ptr as *mut u64, v);
        core::ptr::write_unaligned(src_ptr as *mut u64, 0u64);
    }
}

pub fn trace_cell(frames: RVec<TraceFrame>) -> i32 {
    new_cell(0, CellKind::Trace, CellBody::Trace(frames))
}

pub fn weak_cell(referent: i32) -> i32 {
    let alloc = state().alloc;
    new_cell(
        0,
        CellKind::Weak,
        CellBody::Weak(RBox::new_in(WeakInner { referent }, alloc)),
    )
}

pub fn weak_referent(handle: i32) -> Option<i32> {
    let ptr = cell_ptr(handle)?;
    match unsafe { &(*ptr).body } {
        CellBody::Weak(w) => Some(w.referent),
        _ => None,
    }
}

pub fn weak_clear_referent(handle: i32) {
    if let Some(ptr) = cell_ptr(handle) {
        if let CellBody::Weak(w) = unsafe { &mut (*ptr).body } {
            w.referent = 0;
        }
    }
}

pub fn iter_array_elems(handle: i32) -> Option<RVec<u64>> {
    let ptr = cell_ptr(handle)?;
    match unsafe { &(*ptr).body } {
        CellBody::Array { items, .. } => Some(clone_items_charged(items, state().alloc)),
        _ => None,
    }
}
