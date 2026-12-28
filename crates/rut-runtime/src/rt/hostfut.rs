//! Host future/result delivery and the shape-driven packet decoder.

use alloc::vec::Vec;

use rut_abi::packet::{PacketHeader, RutPacketStatus, TrapKind, TrapPacket, PACKET_HEADER_BYTES};
use rut_abi::runtime::HostFutureStatus;
use rut_abi::static_data::*;

use super::cells::{self, CellBody, CellKind};
use super::futures::{self, FutState, Source};
use super::heap;
use super::state::state;
use super::sys;

const KIND_TEMP: u32 = heap::KIND_TEMP;

pub fn host_buffer(len: i32) -> i32 {
    if len <= 0 {
        return 0;
    }
    heap::try_alloc(len as u32, KIND_TEMP).unwrap_or(0)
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
    Oom,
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
    opaque_cells: Vec<i32>,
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

fn field_types(desc: u32) -> Result<Vec<u32>, DecErr> {
    let n = cells::desc_field_count(desc);
    if n > 4096 {
        return Err(DecErr::Malformed);
    }
    let mut out = Vec::new();
    out.try_reserve(n as usize).map_err(|_| DecErr::Oom)?;
    for i in 0..n {
        sys::fuel_check(1);
        let f = cells::desc_field(desc, i).ok_or(DecErr::Malformed)?;
        out.push(f.ty);
    }
    Ok(out)
}

fn skip_value(desc: u32, r: &mut Reader<'_>) -> Result<(), DecErr> {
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
                1 => skip_value(elem, r)?,
                _ => return Err(DecErr::Malformed),
            }
        }
        TypeKind::Struct => {
            let fields = field_types(desc)?;
            let n = r.u32()? as usize;
            if n != fields.len() {
                return Err(DecErr::Malformed);
            }
            for fty in fields {
                sys::fuel_check(1);
                skip_value(fty, r)?;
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
                skip_value(elem, r)?;
            }
        }
        _ => return Err(DecErr::Malformed),
    }
    Ok(())
}

fn decode_value(desc: u32, r: &mut Reader<'_>) -> Result<Decoded, DecErr> {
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
            let v = cells::try_copy_bytes_charged(b).ok_or(DecErr::Oom)?;
            let cell =
                cells::try_new_cell(desc, CellKind::Str, 0, CellBody::Str(v)).ok_or(DecErr::Oom)?;
            Ok(Decoded {
                bits: cell as u32 as u64,
                ty: desc,
                is_ref: true,
            })
        }
        TypeKind::Bytes => {
            let n = r.u32()? as usize;
            let b = r.take(n)?;
            let v = cells::try_copy_bytes_charged(b).ok_or(DecErr::Oom)?;
            let cell = cells::try_new_cell(desc, CellKind::Bytes, 0, CellBody::Bytes(v))
                .ok_or(DecErr::Oom)?;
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
            let cell = cells::try_new_cell(
                0,
                CellKind::Opaque,
                0, // ownership flag set only after full decode success
                CellBody::Opaque {
                    inner_bits: 0,
                    inner_ty: 0,
                    provider_handle: h,
                },
            )
            .ok_or(DecErr::Oom)?;
            r.opaque_cells.push(cell);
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
                    let inner = decode_value(elem, r)?;
                    let cell = match cells::try_new_cell(
                        desc,
                        CellKind::Opt,
                        0,
                        CellBody::Opt {
                            inner_bits: inner.bits,
                            inner_ty: elem,
                        },
                    ) {
                        Some(c) => c,
                        None => {
                            inner.release();
                            return Err(DecErr::Oom);
                        }
                    };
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
            let fields = field_types(desc)?;
            let n = r.u32()? as usize;
            if n != fields.len() {
                return Err(DecErr::Malformed);
            }
            let mut bits = Vec::new();
            bits.try_reserve_exact(fields.len())
                .map_err(|_| DecErr::Oom)?;
            let mut decoded: Vec<Decoded> = Vec::new();
            decoded
                .try_reserve_exact(fields.len())
                .map_err(|_| DecErr::Oom)?;
            for fty in &fields {
                sys::fuel_check(1);
                match decode_value(*fty, r) {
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
            let cell = match cells::try_new_cell(
                desc,
                CellKind::Record,
                0,
                CellBody::Record { fields: bits },
            ) {
                Some(c) => c,
                None => {
                    for d in decoded {
                        d.release();
                    }
                    return Err(DecErr::Oom);
                }
            };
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
            let mut items: Vec<u64> = Vec::new();
            items.try_reserve_exact(n).map_err(|_| DecErr::Oom)?;
            let mut decoded: Vec<Decoded> = Vec::new();
            decoded.try_reserve_exact(n).map_err(|_| DecErr::Oom)?;
            for _ in 0..n {
                sys::fuel_check(1);
                match decode_value(elem, r) {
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
            let cell = match cells::try_new_cell(
                desc,
                CellKind::Array,
                0,
                CellBody::Array {
                    items,
                    elem_ty: elem,
                },
            ) {
                Some(c) => c,
                None => {
                    for d in decoded {
                        d.release();
                    }
                    return Err(DecErr::Oom);
                }
            };
            Ok(Decoded {
                bits: cell as u32 as u64,
                ty: desc,
                is_ref: true,
            })
        }
        _ => Err(DecErr::Malformed),
    }
}

pub(crate) enum PacketDecode {
    Ok(Decoded),
    Failed(i32),
    Cancelled,
    Malformed,
    Oom,
}

fn collect_refs_charged(packet: &[u8], refs_end: usize) -> Vec<u32> {
    let count = refs_end.saturating_sub(PACKET_HEADER_BYTES) / 4;
    let mut refs = Vec::with_capacity(count);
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
    let refs = collect_refs_charged(packet, refs_end);
    let payload = &packet[refs_end..];
    match RutPacketStatus::from_u32(hdr.status) {
        Some(RutPacketStatus::Ok) => {
            // full shape validation before any allocation
            let mut pre = Reader {
                bytes: payload,
                pos: 0,
                refs: &refs,
                ref_idx: 0,
                opaque_cells: Vec::new(),
            };
            if skip_value(desc, &mut pre).is_err() || pre.pos != payload.len() {
                release_refs(&refs);
                return PacketDecode::Malformed;
            }
            let mut r = Reader {
                bytes: payload,
                pos: 0,
                refs: &refs,
                ref_idx: 0,
                opaque_cells: Vec::new(),
            };
            match decode_value(desc, &mut r) {
                Ok(d) => {
                    if r.pos != payload.len() || r.ref_idx != refs.len() {
                        d.release();
                        release_refs(&refs);
                        return PacketDecode::Malformed;
                    }
                    // transfer pin ownership to the decoded opaque cells
                    for c in r.opaque_cells {
                        if let Some(ptr) = cells::cell_ptr(c) {
                            unsafe {
                                (*ptr).hdr.flags |= cell_flag::OWNS_OPAQUE_HANDLE;
                            }
                        }
                    }
                    PacketDecode::Ok(d)
                }
                Err(DecErr::Malformed) => {
                    release_refs(&refs);
                    PacketDecode::Malformed
                }
                Err(DecErr::Oom) => {
                    release_refs(&refs);
                    PacketDecode::Oom
                }
            }
        }
        Some(RutPacketStatus::Failed) => {
            if TrapPacket::decode(payload).is_none() {
                release_refs(&refs);
                return PacketDecode::Malformed;
            }
            let trap = cells::new_trap(0, cells::copy_bytes_charged(payload));
            // keep kind from payload
            if let Some(tp) = TrapPacket::decode(payload) {
                if let Some(ptr) = cells::cell_ptr(trap) {
                    if let CellBody::Trap(inner) = unsafe { &mut (*ptr).body } {
                        inner.kind = tp.kind.as_u32();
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
    let Some(tmp) = heap::try_alloc(len, KIND_TEMP) else {
        sys::host_result_release_hook(token);
        sys::terminal_fault_kind(TrapKind::OutOfMemory)
    };
    let read = sys::host_result_read_hook(token, tmp, len as i32);
    if read != 0 {
        // read<0 leaves pins on the token; token release drops them once
        heap::temp_free(tmp);
        sys::host_result_release_hook(token);
        cells::raise_fault(TrapKind::Invalid, "adopt_host_result: read failed");
        return 0;
    }
    let packet_bytes = cells::copy_bytes_charged(sys::read_bytes(tmp as u32, len));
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
        PacketDecode::Oom => sys::terminal_fault_kind(TrapKind::OutOfMemory),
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
    let Some(tmp) = heap::try_alloc(len, KIND_TEMP) else {
        sys::host_future_release_hook(host_handle);
        sys::terminal_fault_kind(TrapKind::OutOfMemory)
    };
    let read = sys::host_future_read_hook(host_handle, tmp, len as i32);
    if read != 0 {
        heap::temp_free(tmp);
        sys::host_future_release_hook(host_handle);
        cells::raise_fault(TrapKind::Invalid, "future_from_host: read failed");
        return 0;
    }
    let bytes = cells::copy_bytes_charged(sys::read_bytes(tmp as u32, len));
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
        PacketDecode::Oom => sys::terminal_fault_kind(TrapKind::OutOfMemory),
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
            let refs = collect_refs_charged(packet, refs_end);
            release_refs(&refs);
        }
        heap::temp_free(packet_ptr);
        return -2;
    }
    let refs_end = PACKET_HEADER_BYTES + hdr.opaque_ref_count as usize * 4;
    let refs = collect_refs_charged(packet, refs_end);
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
        PacketDecode::Oom => {
            heap::temp_free(packet_ptr);
            -1
        }
    }
}
