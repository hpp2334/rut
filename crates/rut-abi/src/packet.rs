//! Packed packet format, result-block header and bounded trap packets.
//!
//! Everything is little-endian, alignment 4 for packets (8 for result
//! blocks). Normalized packet:
//!
//! ```text
//! { magic:u32, version:u32, status:u32, payload_len:u32,
//!   opaque_ref_count:u32, reserved:u32, opaque_refs:[u32], payload:[u8] }
//! ```
//!
//! A trap packet is the exact bounded schema:
//! `{ kind:u32, flags:u32, span_start:u32, span_end:u32,
//!    message_len:u32, trace_count:u32, message_utf8, frames:[{line,col}] }`
//! with a 24-byte header, at most 16 KiB message (truncated on a UTF-8
//! boundary) and at most 64 frames (keep first 64, drop trailing), so the
//! maximum encoded size is 16920 bytes, always below 64 KiB.

pub const RUT_PKT_MAGIC: u32 = 0x5254_504b; // "RTPK"
pub const RUT_PKT_VERSION: u32 = 1;
pub const PACKET_HEADER_BYTES: usize = 24;
pub const MAX_OPAQUE_REFS: usize = 1 << 20;
pub const RESULT_BLOCK_HEADER_BYTES: usize = 16;
pub const MAX_PROVIDER_RESULT_BYTES: usize = 256 * 1024 * 1024;

pub const TRAP_FLAG_TRUNCATED: u32 = 1;
pub const TRAP_PACKET_HEADER_BYTES: usize = 24;
pub const MAX_TRAP_MESSAGE_BYTES: usize = 16 * 1024;
pub const MAX_TRAP_FRAMES: usize = 64;
pub const TRAP_FRAME_BYTES: usize = 8;
pub const MAX_TRAP_PACKET_BYTES: usize = 64 * 1024;
pub const MAX_ENCODED_TRAP_PACKET_BYTES: usize =
    TRAP_PACKET_HEADER_BYTES + MAX_TRAP_MESSAGE_BYTES + MAX_TRAP_FRAMES * TRAP_FRAME_BYTES;

/// Normalized packet status — the one internal status authority.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum RutPacketStatus {
    Ok = 0,
    Failed = 1,
    Cancelled = 2,
}

impl RutPacketStatus {
    pub const fn from_u32(v: u32) -> Option<RutPacketStatus> {
        match v {
            0 => Some(RutPacketStatus::Ok),
            1 => Some(RutPacketStatus::Failed),
            2 => Some(RutPacketStatus::Cancelled),
            _ => None,
        }
    }
    pub const fn as_u32(self) -> u32 {
        self as u32
    }
}

/// Trap kind — exact ABI discriminants. An unknown numeric kind from the
/// ABI/guest decodes as `Invalid`.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum TrapKind {
    OutOfFuel = 0,
    OutOfMemory = 1,
    Interrupted = 2,
    Overflow = 3,
    DivByZero = 4,
    IndexOutOfBounds = 5,
    Panic = 6,
    BadUnbox = 7,
    Invalid = 8,
    NilDeref = 9,
    UnwakeablePending = 10,
    Busy = 11,
    Cancelled = 12,
    InvalidPacket = 13,
    ProviderProtocol = 14,
    ProviderResetRequired = 15,
    ShadowStackOverflow = 16,
    EmptyRace = 17,
}

impl TrapKind {
    pub const fn from_u32(v: u32) -> TrapKind {
        match v {
            0 => TrapKind::OutOfFuel,
            1 => TrapKind::OutOfMemory,
            2 => TrapKind::Interrupted,
            3 => TrapKind::Overflow,
            4 => TrapKind::DivByZero,
            5 => TrapKind::IndexOutOfBounds,
            6 => TrapKind::Panic,
            7 => TrapKind::BadUnbox,
            8 => TrapKind::Invalid,
            9 => TrapKind::NilDeref,
            10 => TrapKind::UnwakeablePending,
            11 => TrapKind::Busy,
            12 => TrapKind::Cancelled,
            13 => TrapKind::InvalidPacket,
            14 => TrapKind::ProviderProtocol,
            15 => TrapKind::ProviderResetRequired,
            16 => TrapKind::ShadowStackOverflow,
            17 => TrapKind::EmptyRace,
            _ => TrapKind::Invalid,
        }
    }

    pub const fn as_u32(self) -> u32 {
        self as u32
    }

    pub const fn name(self) -> &'static str {
        match self {
            TrapKind::OutOfFuel => "OutOfFuel",
            TrapKind::OutOfMemory => "OutOfMemory",
            TrapKind::Interrupted => "Interrupted",
            TrapKind::Overflow => "Overflow",
            TrapKind::DivByZero => "DivByZero",
            TrapKind::IndexOutOfBounds => "IndexOutOfBounds",
            TrapKind::Panic => "Panic",
            TrapKind::BadUnbox => "BadUnbox",
            TrapKind::Invalid => "Invalid",
            TrapKind::NilDeref => "NilDeref",
            TrapKind::UnwakeablePending => "UnwakeablePending",
            TrapKind::Busy => "Busy",
            TrapKind::Cancelled => "Cancelled",
            TrapKind::InvalidPacket => "InvalidPacket",
            TrapKind::ProviderProtocol => "ProviderProtocol",
            TrapKind::ProviderResetRequired => "ProviderResetRequired",
            TrapKind::ShadowStackOverflow => "ShadowStackOverflow",
            TrapKind::EmptyRace => "EmptyRace",
        }
    }
}

/// Normalized packet header fields (held as a plain record; encoding is
/// little-endian into a byte slice).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PacketHeader {
    pub magic: u32,
    pub version: u32,
    pub status: u32,
    pub payload_len: u32,
    pub opaque_ref_count: u32,
    pub reserved: u32,
}

impl PacketHeader {
    pub const fn new(status: RutPacketStatus, payload_len: u32, opaque_ref_count: u32) -> Self {
        PacketHeader {
            magic: RUT_PKT_MAGIC,
            version: RUT_PKT_VERSION,
            status: status.as_u32(),
            payload_len,
            opaque_ref_count,
            reserved: 0,
        }
    }

    /// Validate and decode a header from the first 24 bytes.
    pub fn decode(bytes: &[u8]) -> Option<PacketHeader> {
        if bytes.len() < PACKET_HEADER_BYTES {
            return None;
        }
        let h = PacketHeader {
            magic: u32_at(bytes, 0)?,
            version: u32_at(bytes, 4)?,
            status: u32_at(bytes, 8)?,
            payload_len: u32_at(bytes, 12)?,
            opaque_ref_count: u32_at(bytes, 16)?,
            reserved: u32_at(bytes, 20)?,
        };
        if h.magic != RUT_PKT_MAGIC || h.version != RUT_PKT_VERSION || h.reserved != 0 {
            return None;
        }
        RutPacketStatus::from_u32(h.status)?;
        Some(h)
    }

    pub fn encode(&self, out: &mut [u8]) -> Option<()> {
        if out.len() < PACKET_HEADER_BYTES {
            return None;
        }
        put_u32(out, 0, self.magic)?;
        put_u32(out, 4, self.version)?;
        put_u32(out, 8, self.status)?;
        put_u32(out, 12, self.payload_len)?;
        put_u32(out, 16, self.opaque_ref_count)?;
        put_u32(out, 20, self.reserved)?;
        Some(())
    }

    /// Total packet byte length given the header; validates overflow.
    pub fn total_len(&self) -> Option<usize> {
        let refs = (self.opaque_ref_count as usize).checked_mul(4)?;
        let payload = self.payload_len as usize;
        PACKET_HEADER_BYTES.checked_add(refs)?.checked_add(payload)
    }

    /// Self-consistency with a complete packet length.
    pub fn matches_len(&self, len: usize) -> bool {
        self.total_len() == Some(len)
    }
}

/// Provider result-block header (16 bytes: status, reserved=0, payload_len u64).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ResultBlockHeader {
    pub status: u32,
    pub reserved: u32,
    pub payload_len: u64,
}

/// Provider result-block status.
#[repr(u32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProviderResultStatus {
    Ok = 0,
    Failed = 1,
    Cancelled = 2,
}

impl ProviderResultStatus {
    pub const fn from_u32(v: u32) -> Option<ProviderResultStatus> {
        match v {
            0 => Some(ProviderResultStatus::Ok),
            1 => Some(ProviderResultStatus::Failed),
            2 => Some(ProviderResultStatus::Cancelled),
            _ => None,
        }
    }
    pub const fn as_u32(self) -> u32 {
        self as u32
    }
}

impl ResultBlockHeader {
    pub const fn new(status: ProviderResultStatus, payload_len: u64) -> ResultBlockHeader {
        ResultBlockHeader {
            status: status.as_u32(),
            reserved: 0,
            payload_len,
        }
    }

    pub fn decode(bytes: &[u8]) -> Option<ResultBlockHeader> {
        if bytes.len() < RESULT_BLOCK_HEADER_BYTES {
            return None;
        }
        let h = ResultBlockHeader {
            status: u32_at(bytes, 0)?,
            reserved: u32_at(bytes, 4)?,
            payload_len: u64::from_le_bytes([
                bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14],
                bytes[15],
            ]),
        };
        if h.reserved != 0 || ProviderResultStatus::from_u32(h.status).is_none() {
            return None;
        }
        if h.payload_len > MAX_PROVIDER_RESULT_BYTES as u64 {
            return None;
        }
        Some(h)
    }

    pub fn encode(&self, out: &mut [u8]) -> Option<()> {
        if out.len() < RESULT_BLOCK_HEADER_BYTES {
            return None;
        }
        put_u32(out, 0, self.status)?;
        put_u32(out, 4, self.reserved)?;
        out[8..16].copy_from_slice(&self.payload_len.to_le_bytes());
        Some(())
    }

    pub fn total_len(&self) -> Option<usize> {
        RESULT_BLOCK_HEADER_BYTES.checked_add(usize::try_from(self.payload_len).ok()?)
    }
}

/// Owned view of a decoded trap packet (no allocation; message/frames are
/// borrowed slices into the encoded bytes).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TrapPacket<'a> {
    pub kind: TrapKind,
    pub kind_raw: u32,
    pub flags: u32,
    pub span_start: u32,
    pub span_end: u32,
    pub message: &'a [u8],
    pub frames: &'a [u8],
}

impl<'a> TrapPacket<'a> {
    pub const fn truncated(&self) -> bool {
        self.flags & TRAP_FLAG_TRUNCATED != 0
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len() / TRAP_FRAME_BYTES
    }

    pub fn frame(&self, i: usize) -> Option<(u32, u32)> {
        let o = i.checked_mul(TRAP_FRAME_BYTES)?;
        let s = self.frames.get(o..o + TRAP_FRAME_BYTES)?;
        Some((
            u32::from_le_bytes([s[0], s[1], s[2], s[3]]),
            u32::from_le_bytes([s[4], s[5], s[6], s[7]]),
        ))
    }

    pub fn decode(bytes: &'a [u8]) -> Option<TrapPacket<'a>> {
        if bytes.len() < TRAP_PACKET_HEADER_BYTES {
            return None;
        }
        let kind_raw = u32_at(bytes, 0)?;
        let flags = u32_at(bytes, 4)?;
        let span_start = u32_at(bytes, 8)?;
        let span_end = u32_at(bytes, 12)?;
        let message_len = u32_at(bytes, 16)? as usize;
        let trace_count = u32_at(bytes, 20)? as usize;
        if message_len > MAX_TRAP_MESSAGE_BYTES || trace_count > MAX_TRAP_FRAMES {
            return None;
        }
        let msg_start = TRAP_PACKET_HEADER_BYTES;
        let msg_end = msg_start.checked_add(message_len)?;
        let frames_end = msg_end.checked_add(trace_count.checked_mul(TRAP_FRAME_BYTES)?)?;
        if frames_end > bytes.len() {
            return None;
        }
        if core::str::from_utf8(&bytes[msg_start..msg_end]).is_err() {
            return None;
        }
        Some(TrapPacket {
            kind: TrapKind::from_u32(kind_raw),
            kind_raw,
            flags,
            span_start,
            span_end,
            message: &bytes[msg_start..msg_end],
            frames: &bytes[msg_end..frames_end],
        })
    }
}

/// One bounded encoder shared by faults, result blocks and fetch. Returns
/// `(bytes_written, truncated)`; `out` must be at least
/// `MAX_ENCODED_TRAP_PACKET_BYTES` to never fail on bounded data (smaller
/// buffers are accepted and the result is truncated to fit).
pub fn encode_trap_packet(
    kind_raw: u32,
    span_start: u32,
    span_end: u32,
    message: &[u8],
    frames: &[(u32, u32)],
    out: &mut [u8],
) -> Option<(usize, bool)> {
    if out.len() < TRAP_PACKET_HEADER_BYTES {
        return None;
    }
    let kind = TrapKind::from_u32(kind_raw);
    let mut truncated = false;
    // Message: clamp to MAX_TRAP_MESSAGE_BYTES and to the output slice,
    // then truncate on a UTF-8 character boundary.
    let max_msg = MAX_TRAP_MESSAGE_BYTES.min(out.len() - TRAP_PACKET_HEADER_BYTES);
    let mut msg_len = message.len().min(max_msg);
    if msg_len < message.len() {
        truncated = true;
    }
    if core::str::from_utf8(&message[..msg_len]).is_err() {
        // walk back to a UTF-8 boundary (input producers pass valid UTF-8
        // or lossy bytes; walk back conservatively)
        while msg_len > 0 && core::str::from_utf8(&message[..msg_len]).is_err() {
            msg_len -= 1;
        }
        if msg_len < message.len() {
            truncated = true;
        }
    }
    let max_frames =
        MAX_TRAP_FRAMES.min((out.len() - TRAP_PACKET_HEADER_BYTES - msg_len) / TRAP_FRAME_BYTES);
    let frame_count = frames.len().min(max_frames);
    if frame_count < frames.len() {
        truncated = true;
    }
    let total = TRAP_PACKET_HEADER_BYTES + msg_len + frame_count * TRAP_FRAME_BYTES;
    put_u32(out, 0, kind.as_u32())?;
    put_u32(out, 4, if truncated { TRAP_FLAG_TRUNCATED } else { 0 })?;
    put_u32(out, 8, span_start)?;
    put_u32(out, 12, span_end)?;
    put_u32(out, 16, msg_len as u32)?;
    put_u32(out, 20, frame_count as u32)?;
    out[TRAP_PACKET_HEADER_BYTES..TRAP_PACKET_HEADER_BYTES + msg_len]
        .copy_from_slice(&message[..msg_len]);
    let mut at = TRAP_PACKET_HEADER_BYTES + msg_len;
    for &(line, col) in &frames[..frame_count] {
        put_u32(out, at, line)?;
        put_u32(out, at + 4, col)?;
        at += TRAP_FRAME_BYTES;
    }
    Some((total, truncated))
}

// ---- little-endian primitives (shared by runtime encoders) ----

pub fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let s = bytes.get(at..at + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

pub fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    let s = bytes.get(at..at + 8)?;
    Some(u64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

pub fn put_u32(bytes: &mut [u8], at: usize, v: u32) -> Option<()> {
    let s = bytes.get_mut(at..at + 4)?;
    s.copy_from_slice(&v.to_le_bytes());
    Some(())
}

pub fn put_u64(bytes: &mut [u8], at: usize, v: u64) -> Option<()> {
    let s = bytes.get_mut(at..at + 8)?;
    s.copy_from_slice(&v.to_le_bytes());
    Some(())
}
