//! Host future/result delivery and the shape-driven packet decoder.

use rut_abi::packet::{
    PacketHeader, RutPacketStatus, TrapKind, TrapPacket, MAX_OPAQUE_REFS, PACKET_HEADER_BYTES,
    PACKET_RESERVED_DISPATCH_ALIASES, PACKET_STRUCT_ALIAS_SENTINEL,
};
use rut_abi::runtime::HostFutureStatus;
use rut_abi::static_data::*;

use super::cells::{self, CellBody, CellKind};
use super::futures::{self, FutState, Source};
use super::heap::{self, AllocKind};
use super::state::state;
use super::support::RVec;
use super::sys;

pub fn host_buffer(len: i32) -> i32 {
    if len <= 0 {
        return 0;
    }
    heap::alloc_raw(len as u32, AllocKind::Temp)
}

fn release_refs(refs: &[u32]) {
    for &r in refs {
        sys::fuel_check(1);
        if r != 0 {
            sys::opaque_drop_hook(r as i32);
        }
    }
}

#[derive(Debug)]
enum DecErr {
    Malformed,
}

#[derive(Clone, Copy)]
pub(crate) struct Decoded {
    pub bits: u64,
    pub ty: u32,
    pub is_ref: bool,
}

impl Decoded {
    fn release(self) {
        if self.is_ref && self.bits != 0 {
            cells::release(self.bits as u32 as i32);
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
    refs: &'a [u32],
    ref_idx: usize,
}

impl<'a> Reader<'a> {
    fn remain(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], DecErr> {
        if self.remain() < n {
            return Err(DecErr::Malformed);
        }
        let s = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, DecErr> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> Result<u32, DecErr> {
        let s = self.take(4)?;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    }
    fn u64(&mut self) -> Result<u64, DecErr> {
        let s = self.take(8)?;
        Ok(u64::from_le_bytes([
            s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
        ]))
    }
    fn next_ref(&mut self) -> Result<u32, DecErr> {
        if self.ref_idx >= self.refs.len() {
            return Err(DecErr::Malformed);
        }
        let r = self.refs[self.ref_idx];
        self.ref_idx += 1;
        Ok(r)
    }
}

fn field_types(desc: u32, alloc: heap::HeapAlloc) -> Result<RVec<u32>, DecErr> {
    let n = cells::desc_field_count(desc);
    if n > 4096 {
        return Err(DecErr::Malformed);
    }
    let mut out = RVec::with_capacity_in(n as usize, alloc);
    for i in 0..n {
        sys::fuel_check(1);
        let f = cells::desc_field(desc, i).ok_or(DecErr::Malformed)?;
        out.push(f.ty);
    }
    Ok(out)
}

fn skip_value(desc: u32, r: &mut Reader<'_>, alloc: heap::HeapAlloc) -> Result<(), DecErr> {
    let kind = cells::type_kind(desc).ok_or(DecErr::Malformed)?;
    match kind {
        TypeKind::Nil => {}
        TypeKind::Bool => {
            r.take(1)?;
        }
        TypeKind::I8 | TypeKind::U8 => {
            r.take(1)?;
        }
        TypeKind::I16 | TypeKind::U16 => {
            r.take(2)?;
        }
        TypeKind::I32 | TypeKind::U32 | TypeKind::F32 => {
            r.take(4)?;
        }
        TypeKind::I64 | TypeKind::U64 | TypeKind::F64 => {
            r.take(8)?;
        }
        TypeKind::Str => {
            let n = r.u32()? as usize;
            let b = r.take(n)?;
            cells::charge_bytes_scan(b.len());
            if core::str::from_utf8(b).is_err() {
                return Err(DecErr::Malformed);
            }
        }
        TypeKind::Bytes => {
            let n = r.u32()? as usize;
            r.take(n)?;
        }
        TypeKind::Opaque => {
            let _ = r.next_ref()?;
        }
        TypeKind::Optional => {
            let elem = cells::desc_elem_ty(desc);
            let present = r.u8()?;
            match present {
                0 => {}
                1 => skip_value(elem, r, alloc)?,
                _ => return Err(DecErr::Malformed),
            }
        }
        TypeKind::Struct => {
            let fields = field_types(desc, alloc)?;
            let n = r.u32()?;
            if n == PACKET_STRUCT_ALIAS_SENTINEL || n as usize != fields.len() {
                return Err(DecErr::Malformed);
            }
            for fty in fields {
                sys::fuel_check(1);
                skip_value(fty, r, alloc)?;
            }
        }
        TypeKind::Array => {
            let elem = cells::desc_elem_ty(desc);
            let n = r.u32()? as usize;
            if n > 1_000_000 {
                return Err(DecErr::Malformed);
            }
            for _ in 0..n {
                sys::fuel_check(1);
                skip_value(elem, r, alloc)?;
            }
        }
        TypeKind::Enum => {
            let member = r.u32()?;
            if member >= cells::desc_member_count(desc) {
                return Err(DecErr::Malformed);
            }
        }
        TypeKind::Map => {
            let key_ty = cells::desc_key_ty(desc);
            let val_ty = cells::desc_val_ty(desc);
            let n = r.u32()? as usize;
            if n > 1_000_000 {
                return Err(DecErr::Malformed);
            }
            for _ in 0..n {
                sys::fuel_check(1);
                skip_value(key_ty, r, alloc)?;
                skip_value(val_ty, r, alloc)?;
            }
        }
        TypeKind::Interface | TypeKind::Fn | TypeKind::Future => return Err(DecErr::Malformed),
    }
    Ok(())
}

fn decode_value(
    desc: u32,
    r: &mut Reader<'_>,
    alloc: heap::HeapAlloc,
    allow_alias: bool,
) -> Result<Decoded, DecErr> {
    let kind = cells::type_kind(desc).ok_or(DecErr::Malformed)?;
    match kind {
        TypeKind::Nil => Ok(Decoded {
            bits: 0,
            ty: desc,
            is_ref: false,
        }),
        TypeKind::Bool => {
            let v = r.u8()?;
            if v > 1 {
                return Err(DecErr::Malformed);
            }
            Ok(Decoded {
                bits: v as u64,
                ty: desc,
                is_ref: false,
            })
        }
        TypeKind::I8 => Ok(Decoded {
            bits: (r.u8()? as i8 as i64) as u64,
            ty: desc,
            is_ref: false,
        }),
        TypeKind::U8 => Ok(Decoded {
            bits: r.u8()? as u64,
            ty: desc,
            is_ref: false,
        }),
        TypeKind::I16 => {
            let s = r.take(2)?;
            let v = i16::from_le_bytes([s[0], s[1]]);
            Ok(Decoded {
                bits: v as i64 as u64,
                ty: desc,
                is_ref: false,
            })
        }
        TypeKind::U16 => {
            let s = r.take(2)?;
            Ok(Decoded {
                bits: u16::from_le_bytes([s[0], s[1]]) as u64,
                ty: desc,
                is_ref: false,
            })
        }
        TypeKind::I32 => Ok(Decoded {
            bits: (r.u32()? as i32 as i64) as u64,
            ty: desc,
            is_ref: false,
        }),
        TypeKind::U32 => Ok(Decoded {
            bits: r.u32()? as u64,
            ty: desc,
            is_ref: false,
        }),
        TypeKind::F32 => Ok(Decoded {
            bits: r.u32()? as u64,
            ty: desc,
            is_ref: false,
        }),
        TypeKind::I64 | TypeKind::U64 | TypeKind::F64 => Ok(Decoded {
            bits: r.u64()?,
            ty: desc,
            is_ref: false,
        }),
        TypeKind::Str => {
            let n = r.u32()? as usize;
            let b = r.take(n)?;
            cells::charge_bytes_scan(b.len());
            if core::str::from_utf8(b).is_err() {
                return Err(DecErr::Malformed);
            }
            let v = cells::copy_bytes_charged(b, alloc);
            let cell = cells::new_cell(desc, CellKind::Str, CellBody::Str(v));
            Ok(Decoded {
                bits: cell as u32 as u64,
                ty: desc,
                is_ref: true,
            })
        }
        TypeKind::Bytes => {
            let n = r.u32()? as usize;
            let b = r.take(n)?;
            let v = cells::copy_bytes_charged(b, alloc);
            let cell = cells::new_cell(desc, CellKind::Bytes, CellBody::Bytes(v));
            Ok(Decoded {
                bits: cell as u32 as u64,
                ty: desc,
                is_ref: true,
            })
        }
        TypeKind::Opaque => {
            let h = r.next_ref()?;
            if h == 0 {
                return Ok(Decoded {
                    bits: 0,
                    ty: desc,
                    is_ref: true,
                });
            }
            // The decoded cell owns its transferred pin immediately: any
            // later overwrite or decode-error teardown releases the pin once.
            let cell = cells::new_cell_flags(
                0,
                CellKind::Opaque,
                cell_flag::OWNS_OPAQUE_HANDLE,
                CellBody::Opaque {
                    inner_bits: 0,
                    inner_ty: 0,
                    provider_handle: h,
                },
            );
            Ok(Decoded {
                bits: cell as u32 as u64,
                ty: desc,
                is_ref: true,
            })
        }
        TypeKind::Optional => {
            let elem = cells::desc_elem_ty(desc);
            let present = r.u8()?;
            match present {
                0 => Ok(Decoded {
                    bits: 0,
                    ty: desc,
                    is_ref: true,
                }),
                1 => {
                    let inner = decode_value(elem, r, alloc, false)?;
                    let cell = cells::new_cell(
                        desc,
                        CellKind::Opt,
                        CellBody::Opt {
                            inner_bits: inner.bits,
                            inner_ty: elem,
                        },
                    );
                    Ok(Decoded {
                        bits: cell as u32 as u64,
                        ty: desc,
                        is_ref: true,
                    })
                }
                _ => Err(DecErr::Malformed),
            }
        }
        TypeKind::Struct => {
            let fields = field_types(desc, alloc)?;
            let n_raw = r.u32()?;
            if n_raw == PACKET_STRUCT_ALIAS_SENTINEL {
                if !allow_alias {
                    return Err(DecErr::Malformed);
                }
                let handle = r.u32()? as i32;
                let Some(ptr) = cells::cell_ptr(handle) else {
                    return Err(DecErr::Malformed);
                };
                let cell = unsafe { &*ptr };
                if cell.hdr.ty != desc || !matches!(cell.body, CellBody::Record { .. }) {
                    return Err(DecErr::Malformed);
                }
                // Alias decode transfers a balanced owned handle to the
                // caller: the direct body releases it as an owned param.
                cells::retain(handle);
                return Ok(Decoded {
                    bits: handle as u32 as u64,
                    ty: desc,
                    is_ref: true,
                });
            }
            let n = n_raw as usize;
            if n != fields.len() {
                return Err(DecErr::Malformed);
            }
            let mut bits = RVec::with_capacity_in(fields.len(), alloc);
            let mut decoded: RVec<Decoded> = RVec::with_capacity_in(fields.len(), alloc);
            for fty in &fields {
                sys::fuel_check(1);
                match decode_value(*fty, r, alloc, false) {
                    Ok(d) => {
                        bits.push(d.bits);
                        decoded.push(d);
                    }
                    Err(e) => {
                        for d in decoded {
                            d.release();
                        }
                        return Err(e);
                    }
                }
            }
            let cell = cells::new_cell(desc, CellKind::Record, CellBody::Record { fields: bits });
            Ok(Decoded {
                bits: cell as u32 as u64,
                ty: desc,
                is_ref: true,
            })
        }
        TypeKind::Array => {
            let elem = cells::desc_elem_ty(desc);
            let n = r.u32()? as usize;
            if n > 1_000_000 {
                return Err(DecErr::Malformed);
            }
            let mut items: RVec<u64> = RVec::with_capacity_in(n, alloc);
            let mut decoded: RVec<Decoded> = RVec::with_capacity_in(n, alloc);
            for _ in 0..n {
                sys::fuel_check(1);
                match decode_value(elem, r, alloc, false) {
                    Ok(d) => {
                        items.push(d.bits);
                        decoded.push(d);
                    }
                    Err(e) => {
                        for d in decoded {
                            d.release();
                        }
                        return Err(e);
                    }
                }
            }
            let cell = cells::new_cell(
                desc,
                CellKind::Array,
                CellBody::Array {
                    items,
                    elem_ty: elem,
                },
            );
            Ok(Decoded {
                bits: cell as u32 as u64,
                ty: desc,
                is_ref: true,
            })
        }
        TypeKind::Enum => {
            let member = r.u32()?;
            if member >= cells::desc_member_count(desc) {
                return Err(DecErr::Malformed);
            }
            sys::fuel_check(1);
            let cell = cells::new_cell(desc, CellKind::Enum, CellBody::Enum { member });
            Ok(Decoded {
                bits: cell as u32 as u64,
                ty: desc,
                is_ref: true,
            })
        }
        TypeKind::Map => {
            let key_ty = cells::desc_key_ty(desc);
            let val_ty = cells::desc_val_ty(desc);
            let n = r.u32()? as usize;
            if n > 1_000_000 {
                return Err(DecErr::Malformed);
            }
            let map = cells::value_map_new(desc, 0);
            for _ in 0..n {
                sys::fuel_check(1);
                let key = match decode_value(key_ty, r, alloc, false) {
                    Ok(d) => d,
                    Err(e) => {
                        cells::release(map);
                        return Err(e);
                    }
                };
                let val = match decode_value(val_ty, r, alloc, false) {
                    Ok(d) => d,
                    Err(e) => {
                        key.release();
                        cells::release(map);
                        return Err(e);
                    }
                };
                // Map put transfers ownership of key/value; a duplicate key
                // replaces the earlier value (last-wins) and releases the new
                // key plus the displaced value.
                let _ = cells::value_map_put(map, key.bits, val.bits);
            }
            Ok(Decoded {
                bits: map as u32 as u64,
                ty: desc,
                is_ref: true,
            })
        }
        TypeKind::Interface | TypeKind::Fn | TypeKind::Future => Err(DecErr::Malformed),
    }
}

pub(crate) enum PacketDecode {
    Ok(Decoded),
    Failed(i32),
    Cancelled,
    Malformed,
}

fn collect_refs_charged(packet: &[u8], refs_end: usize, alloc: heap::HeapAlloc) -> RVec<u32> {
    let count = refs_end.saturating_sub(PACKET_HEADER_BYTES) / 4;
    let mut refs = RVec::with_capacity_in(count, alloc);
    let mut at = PACKET_HEADER_BYTES;
    while at + 4 <= refs_end {
        sys::fuel_check(1);
        refs.push(u32::from_le_bytes([
            packet[at],
            packet[at + 1],
            packet[at + 2],
            packet[at + 3],
        ]));
        at += 4;
    }
    refs
}

/// Decode a self-describing normalized packet into a value (OK), a trap
/// cell handle (FAILED) or Cancelled. `refs` pins are transferred to the
/// decoded value only on `Ok`/`Failed` success (Failed releases refs).
fn decode_packet(desc: u32, packet: &[u8]) -> PacketDecode {
    let Some(hdr) = PacketHeader::decode(packet) else {
        return PacketDecode::Malformed;
    };
    if !hdr.matches_len(packet.len()) {
        return PacketDecode::Malformed;
    }
    let refs_len = hdr.opaque_ref_count as usize;
    let refs_end = PACKET_HEADER_BYTES + refs_len * 4;
    let alloc = state().alloc;
    let refs = collect_refs_charged(packet, refs_end, alloc);
    let payload = &packet[refs_end..];
    match RutPacketStatus::from_u32(hdr.status) {
        Some(RutPacketStatus::Ok) => {
            // full shape validation before any allocation
            let mut pre = Reader {
                bytes: payload,
                pos: 0,
                refs: &refs,
                ref_idx: 0,
            };
            if skip_value(desc, &mut pre, alloc).is_err() || pre.pos != payload.len() {
                release_refs(&refs);
                return PacketDecode::Malformed;
            }
            let mut r = Reader {
                bytes: payload,
                pos: 0,
                refs: &refs,
                ref_idx: 0,
            };
            match decode_value(desc, &mut r, alloc, false) {
                Ok(d) => {
                    if r.pos != payload.len() || r.ref_idx != refs.len() {
                        // d owns the pins for the refs it consumed; release
                        // only the refs this decode never consumed.
                        d.release();
                        release_refs(&refs[r.ref_idx..]);
                        return PacketDecode::Malformed;
                    }
                    PacketDecode::Ok(d)
                }
                Err(DecErr::Malformed) => {
                    // decode_value released its partial cells (and their
                    // owned pins); only the unconsumed refs remain.
                    release_refs(&refs[r.ref_idx..]);
                    PacketDecode::Malformed
                }
            }
        }
        Some(RutPacketStatus::Failed) => {
            if TrapPacket::decode(payload).is_none() {
                release_refs(&refs);
                return PacketDecode::Malformed;
            }
            let trap = cells::new_trap(0, cells::copy_bytes_charged(payload, state().alloc));
            // keep kind from payload
            if let Some(tp) = TrapPacket::decode(payload) {
                if let Some(ptr) = cells::cell_ptr(trap) {
                    if let CellBody::Trap(inner) = unsafe { &mut (*ptr).body } {
                        inner.kind = tp.kind().as_u32();
                    }
                }
            }
            release_refs(&refs);
            PacketDecode::Failed(trap)
        }
        Some(RutPacketStatus::Cancelled) => {
            if !payload.is_empty() {
                release_refs(&refs);
                return PacketDecode::Malformed;
            }
            release_refs(&refs);
            PacketDecode::Cancelled
        }
        None => {
            release_refs(&refs);
            PacketDecode::Malformed
        }
    }
}

/// Decode a normalized packet returned by a guest interface adapter
/// (`interface(args_ptr,args_len) -> packet_ptr`), freeing the packet
/// allocation on every path.
pub(crate) fn decode_owned_packet(ptr: i32, desc: u32) -> PacketDecode {
    if ptr <= 0 {
        return PacketDecode::Malformed;
    }
    let Some(hdr_bytes) = sys::guest_slice(ptr as u32, PACKET_HEADER_BYTES as u32) else {
        let _ = heap::packet_free(ptr);
        return PacketDecode::Malformed;
    };
    let Some(hdr) = PacketHeader::decode(hdr_bytes) else {
        let _ = heap::packet_free(ptr);
        return PacketDecode::Malformed;
    };
    let Some(total) = hdr.total_len() else {
        let _ = heap::packet_free(ptr);
        return PacketDecode::Malformed;
    };
    if total > u32::MAX as usize {
        let _ = heap::packet_free(ptr);
        return PacketDecode::Malformed;
    }
    let Some(packet) = sys::guest_slice(ptr as u32, total as u32) else {
        let _ = heap::packet_free(ptr);
        return PacketDecode::Malformed;
    };
    if !hdr.matches_len(packet.len()) {
        let _ = heap::packet_free(ptr);
        return PacketDecode::Malformed;
    }
    let outcome = decode_packet(desc, packet);
    let _ = heap::packet_free(ptr);
    outcome
}

// ---- runtime packet codec exports: decoder cursor ----

const PACKET_CURSOR_MAGIC: u32 = 0x4355_5253; // "CURS"

#[repr(C)]
struct PacketDecodeCursor {
    magic: u32,
    payload: RVec<u8>,
    refs: RVec<u32>,
    pos: usize,
    ref_idx: usize,
    allow_alias: bool,
}

fn cursor_ptr(handle: i32) -> Option<*mut PacketDecodeCursor> {
    if handle <= 0 {
        return None;
    }
    let addr = handle as usize;
    if !addr.is_multiple_of(core::mem::align_of::<PacketDecodeCursor>()) {
        return None;
    }
    sys::guest_slice(
        handle as u32,
        core::mem::size_of::<PacketDecodeCursor>() as u32,
    )?;
    let ptr = handle as *mut PacketDecodeCursor;
    if unsafe { (*ptr).magic } != PACKET_CURSOR_MAGIC {
        return None;
    }
    Some(ptr)
}

fn release_refs_in_packet(packet: &[u8], refs_end: usize) {
    let mut at = PACKET_HEADER_BYTES;
    while at + 4 <= refs_end && at + 4 <= packet.len() {
        sys::fuel_check(1);
        let r = u32::from_le_bytes([packet[at], packet[at + 1], packet[at + 2], packet[at + 3]]);
        if r != 0 {
            sys::opaque_drop_hook(r as i32);
        }
        at += 4;
    }
}

fn fail_packet_decode(packet: &[u8], refs_end: Option<usize>, msg: &str) -> i32 {
    if let Some(end) = refs_end {
        release_refs_in_packet(packet, end);
    }
    cells::raise_fault(TrapKind::InvalidPacket, msg);
    0
}

pub fn packet_decode_new(ptr: i32, len: i32) -> i32 {
    if ptr <= 0 || len < PACKET_HEADER_BYTES as i32 {
        cells::raise_fault(
            TrapKind::InvalidPacket,
            "reflect packet decode: invalid bounds",
        );
        return 0;
    }
    let Some(packet) = sys::guest_slice(ptr as u32, len as u32) else {
        cells::raise_fault(
            TrapKind::InvalidPacket,
            "reflect packet decode: invalid bounds",
        );
        return 0;
    };
    let Some(hdr) = PacketHeader::decode_dispatch(packet) else {
        cells::raise_fault(
            TrapKind::InvalidPacket,
            "reflect packet decode: malformed header",
        );
        return 0;
    };
    let refs_len = hdr.opaque_ref_count as usize;
    let refs_bytes = refs_len
        .checked_mul(4)
        .and_then(|n| PACKET_HEADER_BYTES.checked_add(n));
    let refs_readable = match refs_bytes {
        Some(end) if end <= packet.len() => Some(end),
        _ => None,
    };
    if RutPacketStatus::from_u32(hdr.status) != Some(RutPacketStatus::Ok) {
        return fail_packet_decode(
            packet,
            refs_readable,
            "reflect packet decode: status not ok",
        );
    }
    if !hdr.matches_len(packet.len()) {
        return fail_packet_decode(
            packet,
            refs_readable,
            "reflect packet decode: malformed packet length",
        );
    }
    if refs_len > MAX_OPAQUE_REFS {
        return fail_packet_decode(
            packet,
            refs_readable,
            "reflect packet decode: too many refs",
        );
    }
    let refs_end = refs_bytes.expect("matched length makes refs readable");
    let alloc = state().alloc;
    let refs = collect_refs_charged(packet, refs_end, alloc);
    let payload = cells::copy_bytes_charged(&packet[refs_end..], alloc);
    let size = core::mem::size_of::<PacketDecodeCursor>() as u32;
    let handle = heap::alloc_raw(size, AllocKind::Temp);
    if handle <= 0 {
        heap::oom();
    }
    let cur = PacketDecodeCursor {
        magic: PACKET_CURSOR_MAGIC,
        payload,
        refs,
        pos: 0,
        ref_idx: 0,
        allow_alias: hdr.reserved == PACKET_RESERVED_DISPATCH_ALIASES,
    };
    unsafe {
        core::ptr::write(handle as *mut PacketDecodeCursor, cur);
    }
    handle
}

pub fn packet_take(handle: i32, desc: i32) -> i64 {
    let Some(cur) = cursor_ptr(handle).map(|p| unsafe { &mut *p }) else {
        cells::raise_fault(
            TrapKind::InvalidPacket,
            "reflect packet decode: invalid cursor",
        );
        return 0;
    };
    sys::fuel_check(1);
    let alloc = state().alloc;
    let (result, new_pos, new_ref_idx) = {
        let mut r = Reader {
            bytes: cur.payload.as_slice(),
            pos: cur.pos,
            refs: cur.refs.as_slice(),
            ref_idx: cur.ref_idx,
        };
        let result = decode_value(desc as u32, &mut r, alloc, cur.allow_alias);
        (result, r.pos, r.ref_idx)
    };
    cur.pos = new_pos;
    cur.ref_idx = new_ref_idx;
    match result {
        Ok(d) => d.bits as i64,
        Err(DecErr::Malformed) => {
            // decode_value released its partial cells and their owned pins;
            // the consumed refs are already advanced and must not drop again.
            cells::raise_fault(
                TrapKind::InvalidPacket,
                "reflect packet decode: malformed value",
            );
            0
        }
    }
}

pub fn packet_decode_end(handle: i32) {
    let Some(ptr) = cursor_ptr(handle) else {
        cells::raise_fault(
            TrapKind::InvalidPacket,
            "reflect packet decode end: invalid cursor",
        );
        return;
    };
    let cur = unsafe { core::ptr::read(ptr) };
    let _ = heap::temp_free(handle);
    if cur.pos == cur.payload.len() && cur.ref_idx == cur.refs.len() {
        drop(cur);
        return;
    }
    let idx = cur.ref_idx.min(cur.refs.len());
    release_refs(&cur.refs.as_slice()[idx..]);
    drop(cur);
    cells::raise_fault(
        TrapKind::InvalidPacket,
        "reflect packet decode: trailing payload or refs",
    );
}

pub fn packet_failed(trap: i32) -> i32 {
    let Some(packet) = cells::trap_packet_bytes(trap) else {
        cells::raise_fault(
            TrapKind::InvalidPacket,
            "reflect packet failed: invalid trap handle",
        );
        return 0;
    };
    let payload_len = match u32::try_from(packet.len()) {
        Ok(n) => n,
        Err(_) => {
            cells::raise_fault(
                TrapKind::InvalidPacket,
                "reflect packet failed: trap packet too large",
            );
            return 0;
        }
    };
    let total = match (payload_len as usize).checked_add(PACKET_HEADER_BYTES) {
        Some(total) if total <= i32::MAX as usize => total,
        _ => {
            cells::raise_fault(
                TrapKind::InvalidPacket,
                "reflect packet failed: trap packet too large",
            );
            return 0;
        }
    };
    let hdr = PacketHeader::new(RutPacketStatus::Failed, payload_len, 0);
    let mut hdr_bytes = [0u8; PACKET_HEADER_BYTES];
    if hdr.encode(&mut hdr_bytes).is_none() {
        cells::raise_fault(
            TrapKind::InvalidPacket,
            "reflect packet failed: header encode failed",
        );
        return 0;
    }
    let out = heap::alloc_raw(total as u32, AllocKind::Packet);
    if out <= 0 {
        heap::oom();
    }
    sys::write_bytes(out as u32, &hdr_bytes);
    sys::write_bytes(out as u32 + PACKET_HEADER_BYTES as u32, packet);
    super::faults::trap_free(trap);
    out
}

pub fn adopt_host_result(token: i32, desc: u32) -> i64 {
    let status = sys::host_result_status_hook(token);
    if status < 0 {
        sys::host_result_release_hook(token);
        cells::raise_fault(TrapKind::Invalid, "adopt_host_result: invalid token");
        return 0;
    }
    let len = sys::host_result_len_hook(token);
    if len < 0 || len > u32::MAX as i64 {
        sys::host_result_release_hook(token);
        cells::raise_fault(TrapKind::Invalid, "adopt_host_result: invalid length");
        return 0;
    }
    let len = len as u32;
    let tmp = heap::alloc_raw(len, AllocKind::Temp);
    let read = sys::host_result_read_hook(token, tmp, len as i32);
    if read != 0 {
        // read<0 leaves pins on the token; token release drops them once
        heap::temp_free(tmp);
        sys::host_result_release_hook(token);
        cells::raise_fault(TrapKind::Invalid, "adopt_host_result: read failed");
        return 0;
    }
    let packet_bytes = cells::copy_bytes_charged(sys::read_bytes(tmp as u32, len), state().alloc);
    let outcome = decode_packet(desc, &packet_bytes);
    heap::temp_free(tmp);
    sys::host_result_release_hook(token);
    match outcome {
        PacketDecode::Ok(d) => d.bits as i64,
        PacketDecode::Failed(trap) => {
            super::faults::fault_raise(trap);
            0
        }
        PacketDecode::Cancelled => {
            let t = cells::raise_fault(TrapKind::Cancelled, "host result cancelled");
            super::faults::fault_raise(t);
            0
        }
        PacketDecode::Malformed => {
            cells::raise_fault(
                TrapKind::InvalidPacket,
                "adopt_host_result: malformed packet",
            );
            0
        }
    }
}

pub fn future_from_host(host_handle: i32, desc: u32) -> i32 {
    if host_handle <= 0 {
        cells::raise_fault(TrapKind::Invalid, "future_from_host: invalid host handle");
        return 0;
    }
    let status = sys::host_future_status_hook(host_handle);
    if status < 0 {
        cells::raise_fault(TrapKind::Invalid, "future_from_host: unknown host future");
        return 0;
    }
    if status == HostFutureStatus::Running as i32 {
        let st = state();
        if st.host_futures.contains_key(&(host_handle as u32)) {
            cells::raise_fault(TrapKind::Invalid, "future_from_host: duplicate host handle");
            return 0;
        }
        let fut = futures::new_future(
            FutState::Running,
            Some(Source::Host {
                host_handle: host_handle as u32,
            }),
            desc,
        );
        state().host_futures.insert(host_handle as u32, fut);
        return fut;
    }
    // Immediate terminal (DONE/FAILED/CANCELLED)
    let len = sys::host_future_len_hook(host_handle);
    if len < 0 || len > u32::MAX as i64 {
        sys::host_future_release_hook(host_handle);
        cells::raise_fault(TrapKind::Invalid, "future_from_host: invalid packet length");
        return 0;
    }
    let len = len as u32;
    let tmp = heap::alloc_raw(len, AllocKind::Temp);
    let read = sys::host_future_read_hook(host_handle, tmp, len as i32);
    if read != 0 {
        heap::temp_free(tmp);
        sys::host_future_release_hook(host_handle);
        cells::raise_fault(TrapKind::Invalid, "future_from_host: read failed");
        return 0;
    }
    let bytes = cells::copy_bytes_charged(sys::read_bytes(tmp as u32, len), state().alloc);
    heap::temp_free(tmp);
    sys::host_future_release_hook(host_handle);
    let outcome = decode_packet(desc, &bytes);
    match outcome {
        PacketDecode::Ok(d) => {
            futures::new_future(FutState::Settled(futures::Settled::Done), None, desc)
                .tap_settled_answer(d.bits, desc, desc)
        }
        PacketDecode::Failed(trap) => {
            futures::new_future(FutState::Settled(futures::Settled::Failed), None, desc)
                .tap_settled_trap(trap)
        }
        PacketDecode::Cancelled => {
            futures::new_future(FutState::Settled(futures::Settled::Cancelled), None, desc)
        }
        PacketDecode::Malformed => {
            cells::raise_fault(
                TrapKind::InvalidPacket,
                "future_from_host: malformed packet",
            );
            0
        }
    }
}

trait SettledTap {
    fn tap_settled_answer(self, bits: u64, answer_ty: u32, _desc: u32) -> i32;
    fn tap_settled_trap(self, trap: i32) -> i32;
}
impl SettledTap for i32 {
    fn tap_settled_answer(self, bits: u64, answer_ty: u32, _desc: u32) -> i32 {
        if let Some(inner) = futures::future_mut(self) {
            inner.answer_bits = bits;
            inner.answer_ty = answer_ty;
        }
        self
    }
    fn tap_settled_trap(self, trap: i32) -> i32 {
        if let Some(inner) = futures::future_mut(self) {
            inner.trap = trap;
        }
        self
    }
}

pub fn host_future_settle(host_handle: i32, packet_ptr: i32, packet_len: i32) -> i32 {
    if host_handle <= 0 || packet_ptr <= 0 || packet_len < PACKET_HEADER_BYTES as i32 {
        if packet_ptr > 0 {
            heap::temp_free(packet_ptr);
        }
        return -2;
    }
    let Some(packet) = sys::guest_slice(packet_ptr as u32, packet_len as u32) else {
        heap::temp_free(packet_ptr);
        return -2;
    };
    let Some(hdr) = PacketHeader::decode(packet) else {
        heap::temp_free(packet_ptr);
        return -2;
    };
    if !hdr.matches_len(packet.len()) {
        // Settle is the sole freer: release any header opaque_refs that are
        // readable in the delivered length before returning -2.
        let refs_end = PACKET_HEADER_BYTES.saturating_add(hdr.opaque_ref_count as usize * 4);
        if refs_end <= packet.len() {
            let refs = collect_refs_charged(packet, refs_end, state().alloc);
            release_refs(&refs);
        }
        heap::temp_free(packet_ptr);
        return -2;
    }
    let refs_end = PACKET_HEADER_BYTES + hdr.opaque_ref_count as usize * 4;
    let refs = collect_refs_charged(packet, refs_end, state().alloc);
    let st = state();
    let Some(&fut) = st.host_futures.get(&(host_handle as u32)) else {
        release_refs(&refs);
        heap::temp_free(packet_ptr);
        return 0;
    };
    let elem_ty = {
        let Some(inner) = futures::future_mut(fut) else {
            release_refs(&refs);
            heap::temp_free(packet_ptr);
            return 0;
        };
        if !matches!(
            inner.source.as_ref(),
            Some(Source::Host { host_handle: h }) if *h == host_handle as u32
        ) {
            release_refs(&refs);
            heap::temp_free(packet_ptr);
            return 0;
        }
        inner.elem_ty
    };
    let status = RutPacketStatus::from_u32(hdr.status);
    if status.is_none() {
        release_refs(&refs);
        heap::temp_free(packet_ptr);
        return -2;
    }
    let outcome = decode_packet(elem_ty, packet);
    match outcome {
        PacketDecode::Ok(d) => {
            futures::detach_host_future(host_handle as u32, fut);
            futures::future_resolve(fut, d.bits, d.ty);
            sys::host_future_release_hook(host_handle);
            heap::temp_free(packet_ptr);
            0
        }
        PacketDecode::Failed(trap) => {
            futures::detach_host_future(host_handle as u32, fut);
            futures::future_reject(fut, trap, 0);
            sys::host_future_release_hook(host_handle);
            heap::temp_free(packet_ptr);
            0
        }
        PacketDecode::Cancelled => {
            futures::detach_host_future(host_handle as u32, fut);
            futures::future_cancel(fut);
            sys::host_future_release_hook(host_handle);
            heap::temp_free(packet_ptr);
            0
        }
        PacketDecode::Malformed => {
            heap::temp_free(packet_ptr);
            -2
        }
    }
}
