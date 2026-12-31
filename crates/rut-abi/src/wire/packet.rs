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
//! A trap packet is the bounded v2 schema:
//! `{ kind:u32, flags:u32, site_present:u32, site_module:u32,
//!    site_span_start:u32, site_span_end:u32, site_line:u32, site_column:u32,
//!    message_len:u32, module_count:u32, module_bytes_len:u32,
//!    frame_count:u32 }` followed by the module table
//! `[{ off:u32, len:u32 }]`, module bytes, the message bytes and the frames
//! `[{ module_idx:u32, line:u32, column:u32 }]`. The bounds are at most 16 KiB
//! message (truncated on a UTF-8 boundary), 64 frames (keep first 64, drop
//! trailing), 512 B module paths, and 64 KiB total encoded size.

pub const RUT_PKT_MAGIC: u32 = 0x5254_504b; // "RTPK"
pub const RUT_PKT_VERSION: u32 = 1;
pub const PACKET_HEADER_BYTES: usize = 24;
/// Dedicated `PacketHeader.reserved` flag for guest reflection-dispatch
/// argument packets: top-level `Struct` arguments may be encoded as alias
/// markers (sentinel field-count followed by the original cell handle).
/// Accepted only by `packet_decode_new`; host/offer/result packets stay
/// strict `reserved == 0`.
pub const PACKET_RESERVED_DISPATCH_ALIASES: u32 = 1;
/// Field-count sentinel introducing a top-level struct alias marker
/// (`sentinel:u32, handle:u32`) in a dispatch argument packet.
pub const PACKET_STRUCT_ALIAS_SENTINEL: u32 = u32::MAX;
pub const MAX_OPAQUE_REFS: usize = 1 << 20;
pub const RESULT_BLOCK_HEADER_BYTES: usize = 16;
pub const MAX_PROVIDER_RESULT_BYTES: usize = 256 * 1024 * 1024;

/// True when `field` is exactly `h` + 8 lowercase hex digits — the one
/// home of the canonical guest import / host binding field spelling.
pub(crate) fn is_binding_field(field: &str) -> bool {
    let b = field.as_bytes();
    if b.len() != 9 || b[0] != b'h' {
        return false;
    }
    b[1..]
        .iter()
        .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c))
}

pub const TRAP_FLAG_TRUNCATED: u32 = 1;
pub const TRAP_PACKET_HEADER_BYTES: usize = 48;
pub const MAX_TRAP_MESSAGE_BYTES: usize = 16 * 1024;
pub const MAX_TRAP_FRAMES: usize = 64;
pub const MAX_TRAP_MODULES: usize = MAX_TRAP_FRAMES + 1;
pub const MAX_TRAP_MODULE_BYTES: usize = 512;
pub const TRAP_MODULE_ENTRY_BYTES: usize = 8;
pub const TRAP_FRAME_BYTES: usize = 12;
pub const MAX_TRAP_PACKET_BYTES: usize = 64 * 1024;
pub const MAX_ENCODED_TRAP_PACKET_BYTES: usize = TRAP_PACKET_HEADER_BYTES
    + MAX_TRAP_MODULES * TRAP_MODULE_ENTRY_BYTES
    + MAX_TRAP_MODULES * MAX_TRAP_MODULE_BYTES
    + MAX_TRAP_MESSAGE_BYTES
    + MAX_TRAP_FRAMES * TRAP_FRAME_BYTES;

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

    fn decode_raw(bytes: &[u8]) -> Option<PacketHeader> {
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
        if h.magic != RUT_PKT_MAGIC || h.version != RUT_PKT_VERSION {
            return None;
        }
        RutPacketStatus::from_u32(h.status)?;
        Some(h)
    }

    /// Validate and decode a header from the first 24 bytes. Strict:
    /// `reserved` must be zero (host/offer/result packets).
    pub fn decode(bytes: &[u8]) -> Option<PacketHeader> {
        let h = Self::decode_raw(bytes)?;
        if h.reserved != 0 {
            return None;
        }
        Some(h)
    }

    /// Decode a header for the guest reflection-dispatch adapter path,
    /// which is the only consumer allowed to observe the dispatch-alias
    /// reserved flag.
    pub fn decode_dispatch(bytes: &[u8]) -> Option<PacketHeader> {
        let h = Self::decode_raw(bytes)?;
        if h.reserved != 0 && h.reserved != PACKET_RESERVED_DISPATCH_ALIASES {
            return None;
        }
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

/// A decoded trap primary site (borrowed module bytes).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TrapSiteRef<'a> {
    pub module: &'a [u8],
    pub span_start: u32,
    pub span_end: u32,
    pub line: u32,
    pub column: u32,
}

/// A decoded trap call-stack frame (borrowed module bytes).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TrapFrameRef<'a> {
    pub module: &'a [u8],
    pub line: u32,
    pub column: u32,
}

/// Decoded view of a bounded trap packet (data is exposed through accessor
/// methods only).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TrapPacket<'a> {
    bytes: &'a [u8],
    kind: TrapKind,
    kind_raw: u32,
    flags: u32,
    site_present: bool,
    site_module: u32,
    site_span_start: u32,
    site_span_end: u32,
    site_line: u32,
    site_column: u32,
    message_start: usize,
    message_len: usize,
    module_table_start: usize,
    module_count: usize,
    module_bytes_start: usize,
    frames_start: usize,
    frame_count: usize,
}

impl<'a> TrapPacket<'a> {
    pub fn kind(&self) -> TrapKind {
        self.kind
    }

    pub fn kind_raw(&self) -> u32 {
        self.kind_raw
    }

    pub fn flags(&self) -> u32 {
        self.flags
    }

    pub const fn truncated(&self) -> bool {
        self.flags & TRAP_FLAG_TRUNCATED != 0
    }

    pub fn message(&self) -> &'a [u8] {
        &self.bytes[self.message_start..self.message_start + self.message_len]
    }

    fn module(&self, idx: usize) -> Option<&'a [u8]> {
        if idx >= self.module_count {
            return None;
        }
        let entry = self.module_table_start + idx * TRAP_MODULE_ENTRY_BYTES;
        let off = u32_at(self.bytes, entry)? as usize;
        let len = u32_at(self.bytes, entry + 4)? as usize;
        let start = self.module_bytes_start.checked_add(off)?;
        let end = start.checked_add(len)?;
        self.bytes.get(start..end)
    }

    pub fn site(&self) -> Option<TrapSiteRef<'a>> {
        if !self.site_present {
            return None;
        }
        Some(TrapSiteRef {
            module: self.module(self.site_module as usize)?,
            span_start: self.site_span_start,
            span_end: self.site_span_end,
            line: self.site_line,
            column: self.site_column,
        })
    }

    pub fn frame_count(&self) -> usize {
        self.frame_count
    }

    pub fn frame(&self, i: usize) -> Option<TrapFrameRef<'a>> {
        if i >= self.frame_count {
            return None;
        }
        let at = self.frames_start + i * TRAP_FRAME_BYTES;
        let module_idx = u32_at(self.bytes, at)? as usize;
        Some(TrapFrameRef {
            module: self.module(module_idx)?,
            line: u32_at(self.bytes, at + 4)?,
            column: u32_at(self.bytes, at + 8)?,
        })
    }

    pub fn frames(&self) -> impl Iterator<Item = TrapFrameRef<'a>> + '_ {
        (0..self.frame_count).filter_map(move |i| self.frame(i))
    }

    pub fn decode(bytes: &'a [u8]) -> Option<TrapPacket<'a>> {
        if bytes.len() < TRAP_PACKET_HEADER_BYTES || bytes.len() > MAX_TRAP_PACKET_BYTES {
            return None;
        }
        let kind_raw = u32_at(bytes, 0)?;
        let flags = u32_at(bytes, 4)?;
        if flags & !TRAP_FLAG_TRUNCATED != 0 {
            return None;
        }
        let site_present_raw = u32_at(bytes, 8)?;
        if site_present_raw > 1 {
            return None;
        }
        let site_module = u32_at(bytes, 12)?;
        let site_span_start = u32_at(bytes, 16)?;
        let site_span_end = u32_at(bytes, 20)?;
        let site_line = u32_at(bytes, 24)?;
        let site_column = u32_at(bytes, 28)?;
        let message_len = u32_at(bytes, 32)? as usize;
        let module_count = u32_at(bytes, 36)? as usize;
        let module_bytes_len = u32_at(bytes, 40)? as usize;
        let frame_count = u32_at(bytes, 44)? as usize;
        if message_len > MAX_TRAP_MESSAGE_BYTES
            || module_count > MAX_TRAP_MODULES
            || frame_count > MAX_TRAP_FRAMES
        {
            return None;
        }
        if module_bytes_len > module_count.checked_mul(MAX_TRAP_MODULE_BYTES)? {
            return None;
        }
        let module_table_start = TRAP_PACKET_HEADER_BYTES;
        let module_bytes_start =
            module_table_start.checked_add(module_count.checked_mul(TRAP_MODULE_ENTRY_BYTES)?)?;
        let message_start = module_bytes_start.checked_add(module_bytes_len)?;
        let frames_start = message_start.checked_add(message_len)?;
        let total = frames_start.checked_add(frame_count.checked_mul(TRAP_FRAME_BYTES)?)?;
        if total != bytes.len() {
            return None;
        }
        let module_bytes = &bytes[module_bytes_start..message_start];
        for i in 0..module_count {
            let entry = module_table_start + i * TRAP_MODULE_ENTRY_BYTES;
            let off = u32_at(bytes, entry)? as usize;
            let len = u32_at(bytes, entry + 4)? as usize;
            if len > MAX_TRAP_MODULE_BYTES {
                return None;
            }
            let end = off.checked_add(len)?;
            if end > module_bytes.len() {
                return None;
            }
            if core::str::from_utf8(&module_bytes[off..end]).is_err() {
                return None;
            }
        }
        if core::str::from_utf8(&bytes[message_start..frames_start]).is_err() {
            return None;
        }
        let site_present = site_present_raw == 1;
        if site_present && site_module as usize >= module_count {
            return None;
        }
        for i in 0..frame_count {
            let at = frames_start + i * TRAP_FRAME_BYTES;
            let module_idx = u32_at(bytes, at)? as usize;
            if module_idx >= module_count {
                return None;
            }
            // validate line/column are present (bounds checked by total length)
            let _ = u32_at(bytes, at + 4)?;
            let _ = u32_at(bytes, at + 8)?;
        }
        Some(TrapPacket {
            bytes,
            kind: TrapKind::from_u32(kind_raw),
            kind_raw,
            flags,
            site_present,
            site_module,
            site_span_start,
            site_span_end,
            site_line,
            site_column,
            message_start,
            message_len,
            module_table_start,
            module_count,
            module_bytes_start,
            frames_start,
            frame_count,
        })
    }
}

fn clamp_utf8(bytes: &[u8], max: usize) -> (&[u8], bool) {
    let mut len = bytes.len().min(max);
    let mut cut = len < bytes.len();
    if let Err(err) = core::str::from_utf8(&bytes[..len]) {
        len = err.valid_up_to().min(len);
        cut = true;
    }
    (&bytes[..len], cut)
}

struct Modules<'a> {
    list: [&'a [u8]; MAX_TRAP_MODULES],
    count: usize,
}

impl<'a> Modules<'a> {
    fn new() -> Modules<'a> {
        Modules {
            list: [&[] as &[u8]; MAX_TRAP_MODULES],
            count: 0,
        }
    }

    fn intern(&mut self, module: &'a [u8]) -> Option<u32> {
        for (i, existing) in self.list[..self.count].iter().enumerate() {
            if *existing == module {
                return Some(i as u32);
            }
        }
        if self.count >= MAX_TRAP_MODULES {
            return None;
        }
        let idx = self.count;
        self.list[idx] = module;
        self.count += 1;
        Some(idx as u32)
    }
}

/// One bounded trap encoder shared by faults, result blocks and fetch. Returns
/// `(bytes_written, truncated)`; `out` must be sized to fit the bounded data
/// (smaller buffers truncate the message/frames to fit).
pub fn encode_trap_packet<'a>(
    kind_raw: u32,
    site: Option<TrapSiteRef<'a>>,
    message: &'a [u8],
    frames: &'a [TrapFrameRef<'a>],
    already_truncated: bool,
    out: &mut [u8],
) -> Option<(usize, bool)> {
    let cap = out.len().min(MAX_TRAP_PACKET_BYTES);
    if cap < TRAP_PACKET_HEADER_BYTES {
        return None;
    }
    let mut truncated = already_truncated;
    let mut site_present = site.is_some();
    let mut site_module: &'a [u8] = &[];
    let (site_span_start, site_span_end, site_line, site_column) = match site {
        Some(s) => {
            let (module, cut) = clamp_utf8(s.module, MAX_TRAP_MODULE_BYTES);
            site_module = module;
            truncated |= cut;
            (s.span_start, s.span_end, s.line, s.column)
        }
        None => (0, 0, 0, 0),
    };
    let (mut message, msg_cut) = clamp_utf8(message, MAX_TRAP_MESSAGE_BYTES);
    truncated |= msg_cut;
    let mut frame_count = frames.len().min(MAX_TRAP_FRAMES);
    if frames.len() > MAX_TRAP_FRAMES {
        truncated = true;
    }
    loop {
        let mut modules = Modules::new();
        let mut cut_extra = false;
        let site_idx = if site_present {
            Some(modules.intern(site_module)?)
        } else {
            None
        };
        let mut frame_modules = [0u32; MAX_TRAP_FRAMES];
        for i in 0..frame_count {
            let (module, cut) = clamp_utf8(frames[i].module, MAX_TRAP_MODULE_BYTES);
            cut_extra |= cut;
            frame_modules[i] = modules.intern(module)?;
        }
        let module_bytes_len: usize = modules.list[..modules.count].iter().map(|m| m.len()).sum();
        let needed_without_msg = TRAP_PACKET_HEADER_BYTES
            + modules.count * TRAP_MODULE_ENTRY_BYTES
            + module_bytes_len
            + frame_count * TRAP_FRAME_BYTES;
        if needed_without_msg > cap {
            if frame_count > 0 {
                frame_count -= 1;
                truncated = true;
                continue;
            }
            if site_present {
                site_present = false;
                truncated = true;
                continue;
            }
            return None;
        }
        let avail = cap - needed_without_msg;
        if message.len() > avail {
            message = clamp_utf8(message, avail).0;
            truncated = true;
            continue;
        }
        truncated |= cut_extra;
        let total = needed_without_msg + message.len();
        put_u32(out, 0, kind_raw)?;
        put_u32(out, 4, if truncated { TRAP_FLAG_TRUNCATED } else { 0 })?;
        put_u32(out, 8, u32::from(site_present))?;
        put_u32(out, 12, site_idx.unwrap_or(0))?;
        put_u32(out, 16, site_span_start)?;
        put_u32(out, 20, site_span_end)?;
        put_u32(out, 24, site_line)?;
        put_u32(out, 28, site_column)?;
        put_u32(out, 32, message.len() as u32)?;
        put_u32(out, 36, modules.count as u32)?;
        put_u32(out, 40, module_bytes_len as u32)?;
        put_u32(out, 44, frame_count as u32)?;
        let mut at = TRAP_PACKET_HEADER_BYTES;
        let mut off = 0usize;
        for module in &modules.list[..modules.count] {
            put_u32(out, at, off as u32)?;
            put_u32(out, at + 4, module.len() as u32)?;
            at += TRAP_MODULE_ENTRY_BYTES;
            off += module.len();
        }
        for module in &modules.list[..modules.count] {
            out[at..at + module.len()].copy_from_slice(module);
            at += module.len();
        }
        out[at..at + message.len()].copy_from_slice(message);
        at += message.len();
        for i in 0..frame_count {
            put_u32(out, at, frame_modules[i])?;
            put_u32(out, at + 4, frames[i].line)?;
            put_u32(out, at + 8, frames[i].column)?;
            at += TRAP_FRAME_BYTES;
        }
        return Some((total, truncated));
    }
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
