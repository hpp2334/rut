//! Capability catalog v2: WASI 0.3 component package groups and the fixed
//! browser console/fetch modules, signatures, status tables and packet
//! layouts.
//!
//! WASI capability groups name WIT packages under the `wasi` namespace
//! (`wasi:cli`, `wasi:clocks`, `wasi:random`, `wasi:filesystem`,
//! `wasi:sockets`, `wasi:http`); a component's actual WIT interface
//! imports (`wasi:cli/stdout@0.3.0`, …) map to one of these packages.
//! `browser:dom` and `browser:webgpu` are not in the catalog.

use crate::wire::sig::{Sig, Val};

/// Capability catalog v2 variants (manifest names + policy keys).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Capability {
    WasiCli,
    WasiClocks,
    WasiRandom,
    WasiFilesystem,
    WasiSockets,
    WasiHttp,
    BrowserConsole,
    BrowserFetch,
}

/// All catalog v2 capabilities in canonical order.
pub const ALL_CAPABILITIES: [Capability; 8] = [
    Capability::WasiCli,
    Capability::WasiClocks,
    Capability::WasiRandom,
    Capability::WasiFilesystem,
    Capability::WasiSockets,
    Capability::WasiHttp,
    Capability::BrowserConsole,
    Capability::BrowserFetch,
];

impl Capability {
    pub const fn name(self) -> &'static str {
        match self {
            Capability::WasiCli => "wasi:cli",
            Capability::WasiClocks => "wasi:clocks",
            Capability::WasiRandom => "wasi:random",
            Capability::WasiFilesystem => "wasi:filesystem",
            Capability::WasiSockets => "wasi:sockets",
            Capability::WasiHttp => "wasi:http",
            Capability::BrowserConsole => "browser:console",
            Capability::BrowserFetch => "browser:fetch",
        }
    }

    pub fn from_name(name: &str) -> Option<Capability> {
        ALL_CAPABILITIES.iter().copied().find(|c| c.name() == name)
    }

    pub const fn is_browser(self) -> bool {
        matches!(self, Capability::BrowserConsole | Capability::BrowserFetch)
    }

    pub const fn is_wasi(self) -> bool {
        matches!(
            self,
            Capability::WasiCli
                | Capability::WasiClocks
                | Capability::WasiRandom
                | Capability::WasiFilesystem
                | Capability::WasiSockets
                | Capability::WasiHttp
        )
    }

    /// The WIT package name of a WASI capability group (`None` for a
    /// browser capability).
    pub const fn wasi_package(self) -> Option<&'static str> {
        if self.is_wasi() {
            Some(self.name())
        } else {
            None
        }
    }
}

/// The WASI 0.3 capability package names in canonical order.
pub const WASI_CAPABILITY_PACKAGES: [&str; 6] = [
    "wasi:cli",
    "wasi:clocks",
    "wasi:random",
    "wasi:filesystem",
    "wasi:sockets",
    "wasi:http",
];

/// Extract the WASI package name from a component WIT interface import
/// name: `wasi:cli/stdout@0.3.0` -> `wasi:cli`. Returns `None` for names
/// outside the `wasi:` namespace.
pub fn wasi_package_of_import(name: &str) -> Option<&str> {
    let package = name.split('/').next().unwrap_or(name);
    let package = package.split('@').next().unwrap_or(package);
    if package.starts_with("wasi:") {
        Some(package)
    } else {
        None
    }
}

/// Map a component WIT interface import name to its catalog-v2 WASI
/// capability group (`wasi:http/outgoing-handler@0.3.0` -> `WasiHttp`).
pub fn capability_for_wasi_import(name: &str) -> Option<Capability> {
    let package = wasi_package_of_import(name)?;
    let cap = Capability::from_name(package)?;
    cap.is_wasi().then_some(cap)
}

// ---- browser console ----

pub const BROWSER_CONSOLE_MODULE: &str = "browser:console";
pub const BROWSER_CONSOLE_IMPORT_MODULE: &str = "rut:console";
pub const CONSOLE_LOG: &str = "log";
pub const CONSOLE_ERROR: &str = "error";
pub const CONSOLE_SIG: Sig = Sig::void(&[Val::I32, Val::I32]);

/// Exact browser console import table: `(module, name, sig)`.
pub const BROWSER_CONSOLE_IMPORTS: &[(&str, &str, Sig)] = &[
    (BROWSER_CONSOLE_IMPORT_MODULE, CONSOLE_LOG, CONSOLE_SIG),
    (BROWSER_CONSOLE_IMPORT_MODULE, CONSOLE_ERROR, CONSOLE_SIG),
];

// ---- browser fetch ----

pub const BROWSER_FETCH_MODULE: &str = "browser:fetch";
pub const BROWSER_FETCH_IMPORT_MODULE: &str = "rut:fetch";

pub const FETCH_START: &str = "start";
pub const FETCH_STATUS: &str = "status";
pub const FETCH_RESULT_LEN: &str = "fetch_result_len";
pub const FETCH_TAKE: &str = "fetch_take";
pub const FETCH_CANCEL: &str = "cancel_fetch";

pub const FETCH_START_SIG: Sig = Sig::new(
    &[
        Val::I32,
        Val::I32,
        Val::I32,
        Val::I32,
        Val::I32,
        Val::I32,
        Val::I32,
        Val::I32,
    ],
    Some(Val::I32),
);
pub const FETCH_STATUS_SIG: Sig = Sig::new(&[Val::I32], Some(Val::I32));
pub const FETCH_RESULT_LEN_SIG: Sig = Sig::new(&[Val::I32], Some(Val::I64));
pub const FETCH_TAKE_SIG: Sig = Sig::new(&[Val::I32, Val::I32, Val::I32], Some(Val::I32));
pub const FETCH_CANCEL_SIG: Sig = Sig::void(&[Val::I32]);

pub const BROWSER_FETCH_IMPORTS: &[(&str, &str, Sig)] = &[
    (BROWSER_FETCH_IMPORT_MODULE, FETCH_START, FETCH_START_SIG),
    (BROWSER_FETCH_IMPORT_MODULE, FETCH_STATUS, FETCH_STATUS_SIG),
    (
        BROWSER_FETCH_IMPORT_MODULE,
        FETCH_RESULT_LEN,
        FETCH_RESULT_LEN_SIG,
    ),
    (BROWSER_FETCH_IMPORT_MODULE, FETCH_TAKE, FETCH_TAKE_SIG),
    (BROWSER_FETCH_IMPORT_MODULE, FETCH_CANCEL, FETCH_CANCEL_SIG),
];

/// Fetch status (`rut:fetch.status`): 0 pending, 1 ready, 2 failed,
/// 3 cancelled; negative invalid/stale.
#[repr(i32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RutFetchStatus {
    Pending = 0,
    Ready = 1,
    Failed = 2,
    Cancelled = 3,
    Invalid = -1,
}

impl RutFetchStatus {
    pub const fn from_i32(v: i32) -> RutFetchStatus {
        match v {
            0 => RutFetchStatus::Pending,
            1 => RutFetchStatus::Ready,
            2 => RutFetchStatus::Failed,
            3 => RutFetchStatus::Cancelled,
            _ => RutFetchStatus::Invalid,
        }
    }
    pub const fn as_i32(self) -> i32 {
        self as i32
    }
}

/// Fetch take status: OK=0 terminal ready consumed+written, NEED_MORE=1,
/// FAILED=2 terminal failure/cancelled consumed+error written, PENDING=3,
/// INVALID=-1.
#[repr(i32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RutFetchTakeStatus {
    Ok = 0,
    NeedMore = 1,
    Failed = 2,
    Pending = 3,
    Invalid = -1,
}

impl RutFetchTakeStatus {
    pub const fn as_i32(self) -> i32 {
        self as i32
    }
}

/// `rut:fetch.start` negative errors (no id allocated).
pub const FETCH_ERR_INVALID: i32 = -1;
pub const FETCH_ERR_NO_CAPACITY: i32 = -2;
pub const FETCH_ERR_DENIED: i32 = -3;

/// Headers packet layout: `{count:u32, entries:(name_len:u32,name,
/// value_len:u32,value)*}`; little-endian.
pub const HEADERS_COUNT_BYTES: usize = 4;

/// Response packet layout: `{status:u32, headers same, body_len:u32,body}`.
pub const FETCH_RESPONSE_STATUS_BYTES: usize = 4;

/// Validate and measure one headers packet prefix at `bytes`; returns the
/// expected total byte length and entry count.
pub fn headers_packet_len(bytes: &[u8]) -> Option<(usize, u32)> {
    let count = u32_at(bytes, 0)?;
    let mut at = HEADERS_COUNT_BYTES;
    let mut i = 0u32;
    while i < count {
        let nlen = u32_at(bytes, at)? as usize;
        at = at.checked_add(4)?.checked_add(nlen)?;
        if at > bytes.len() {
            return None;
        }
        let vlen = u32_at(bytes, at)? as usize;
        at = at.checked_add(4)?.checked_add(vlen)?;
        if at > bytes.len() {
            return None;
        }
        i += 1;
    }
    Some((at, count))
}

/// Measure/validate a fetch response packet, returning
/// `(total_len, headers_len)`.
pub fn fetch_response_packet_len(bytes: &[u8]) -> Option<(usize, usize)> {
    if bytes.len() < FETCH_RESPONSE_STATUS_BYTES + HEADERS_COUNT_BYTES {
        return None;
    }
    let (headers_len, _) = headers_packet_len(&bytes[FETCH_RESPONSE_STATUS_BYTES..])?;
    let body_len_at = FETCH_RESPONSE_STATUS_BYTES + headers_len;
    let body_len = u32_at(bytes, body_len_at)? as usize;
    let total = body_len_at.checked_add(4)?.checked_add(body_len)?;
    if total > bytes.len() {
        return None;
    }
    Some((total, headers_len))
}

fn put_u32(out: &mut [u8], at: usize, v: u32) -> Option<()> {
    let s = out.get_mut(at..at.checked_add(4)?)?;
    s.copy_from_slice(&v.to_le_bytes());
    Some(())
}

/// Encoded byte length of one headers packet (`{count:u32,
/// entries:(name_len:u32,name,value_len:u32,value)*}`), or `None` when a
/// count/name/value length cannot be represented in the wire's `u32`
/// fields or the size overflows.
pub fn headers_packet_size(headers: &[(&str, &str)]) -> Option<usize> {
    u32::try_from(headers.len()).ok()?;
    let mut at = HEADERS_COUNT_BYTES;
    for (name, value) in headers {
        let nlen = u32::try_from(name.len()).ok()? as usize;
        let vlen = u32::try_from(value.len()).ok()? as usize;
        at = at.checked_add(4)?.checked_add(nlen)?;
        at = at.checked_add(4)?.checked_add(vlen)?;
    }
    Some(at)
}

/// Encode one headers packet into `out` (little-endian), returning the
/// exact byte length written. `None` when a length is unrepresentable or
/// `out` is too small.
pub fn encode_headers(headers: &[(&str, &str)], out: &mut [u8]) -> Option<usize> {
    let total = headers_packet_size(headers)?;
    if out.len() < total {
        return None;
    }
    let count = u32::try_from(headers.len()).ok()?;
    put_u32(out, 0, count)?;
    let mut at = HEADERS_COUNT_BYTES;
    for (name, value) in headers {
        let nlen = u32::try_from(name.len()).ok()?;
        let vlen = u32::try_from(value.len()).ok()?;
        put_u32(out, at, nlen)?;
        at += 4;
        out.get_mut(at..at.checked_add(nlen as usize)?)?
            .copy_from_slice(name.as_bytes());
        at += nlen as usize;
        put_u32(out, at, vlen)?;
        at += 4;
        out.get_mut(at..at.checked_add(vlen as usize)?)?
            .copy_from_slice(value.as_bytes());
        at += vlen as usize;
    }
    Some(at)
}

/// Encoded byte length of one response packet
/// (`{status:u32, headers, body_len:u32, body}`).
pub fn response_packet_size(headers: &[(&str, &str)], body_len: usize) -> Option<usize> {
    let hlen = headers_packet_size(headers)?;
    let body_len_u32 = u32::try_from(body_len).ok()? as usize;
    FETCH_RESPONSE_STATUS_BYTES
        .checked_add(hlen)?
        .checked_add(4)?
        .checked_add(body_len_u32)
}

/// Encode one fetch response packet (`{status:u32, headers, body_len:u32,
/// body}`, little-endian) into `out`, returning the exact byte length.
/// `None` when a length is unrepresentable or `out` is too small.
pub fn encode_response(
    status: u32,
    headers: &[(&str, &str)],
    body: &[u8],
    out: &mut [u8],
) -> Option<usize> {
    let total = response_packet_size(headers, body.len())?;
    if out.len() < total {
        return None;
    }
    put_u32(out, 0, status)?;
    let mut at = FETCH_RESPONSE_STATUS_BYTES;
    let hlen = encode_headers(headers, out.get_mut(at..)?)?;
    at += hlen;
    let blen = u32::try_from(body.len()).ok()?;
    put_u32(out, at, blen)?;
    at += 4;
    out.get_mut(at..at.checked_add(body.len())?)?
        .copy_from_slice(body);
    at += body.len();
    Some(at)
}

/// Borrowed iterator over one headers packet's `(name, value)` pairs in
/// wire order.
#[derive(Clone, Copy, Debug)]
pub struct HeadersIter<'a> {
    bytes: &'a [u8],
    at: usize,
    remaining: u32,
}

impl<'a> Iterator for HeadersIter<'a> {
    type Item = (&'a str, &'a str);

    fn next(&mut self) -> Option<(&'a str, &'a str)> {
        if self.remaining == 0 {
            return None;
        }
        let nlen = u32_at(self.bytes, self.at)? as usize;
        let mut at = self.at.checked_add(4)?;
        let name = core::str::from_utf8(self.bytes.get(at..at.checked_add(nlen)?)?).ok()?;
        at = at.checked_add(nlen)?;
        let vlen = u32_at(self.bytes, at)? as usize;
        at = at.checked_add(4)?;
        let value = core::str::from_utf8(self.bytes.get(at..at.checked_add(vlen)?)?).ok()?;
        at = at.checked_add(vlen)?;
        self.at = at;
        self.remaining -= 1;
        Some((name, value))
    }
}

impl<'a> HeadersIter<'a> {
    /// Bytes consumed so far (the full packet length after exhausting the
    /// iterator).
    pub const fn consumed(&self) -> usize {
        self.at
    }

    /// True when every entry has been yielded.
    pub const fn is_done(&self) -> bool {
        self.remaining == 0
    }
}

/// Decode one headers packet into a borrowed entry iterator; validates the
/// complete layout and UTF-8 names/values first. (The iterator's
/// `consumed()` is the headers-packet byte length.)
pub fn decode_headers(bytes: &[u8]) -> Option<HeadersIter<'_>> {
    let (total, count) = headers_packet_len(bytes)?;
    let mut at = HEADERS_COUNT_BYTES;
    for _ in 0..count {
        let nlen = u32_at(bytes, at)? as usize;
        at = at.checked_add(4)?;
        core::str::from_utf8(bytes.get(at..at.checked_add(nlen)?)?).ok()?;
        at = at.checked_add(nlen)?;
        let vlen = u32_at(bytes, at)? as usize;
        at = at.checked_add(4)?;
        core::str::from_utf8(bytes.get(at..at.checked_add(vlen)?)?).ok()?;
        at = at.checked_add(vlen)?;
    }
    if at != total {
        return None;
    }
    Some(HeadersIter {
        bytes: &bytes[..total],
        at: HEADERS_COUNT_BYTES,
        remaining: count,
    })
}

/// One decoded fetch response packet borrowing its headers iterator and
/// body bytes from the wire buffer.
#[derive(Clone, Copy, Debug)]
pub struct ResponsePacket<'a> {
    pub status: u32,
    pub headers: HeadersIter<'a>,
    pub body: &'a [u8],
    /// Total response-packet byte length consumed.
    pub len: usize,
}

/// Decode one fetch response packet (`{status:u32, headers, body_len:u32,
/// body}`), validating complete layout and UTF-8 header names/values.
pub fn decode_response(bytes: &[u8]) -> Option<ResponsePacket<'_>> {
    let (total, headers_len) = fetch_response_packet_len(bytes)?;
    let status = u32_at(bytes, 0)?;
    let headers_end = FETCH_RESPONSE_STATUS_BYTES.checked_add(headers_len)?;
    let headers = decode_headers(&bytes[FETCH_RESPONSE_STATUS_BYTES..headers_end])?;
    let body_len_at = headers_end;
    let body_len = u32_at(bytes, body_len_at)? as usize;
    let body_start = body_len_at.checked_add(4)?;
    let body_end = body_start.checked_add(body_len)?;
    if body_end != total {
        return None;
    }
    let body = bytes.get(body_start..body_end)?;
    Some(ResponsePacket {
        status,
        headers,
        body,
        len: total,
    })
}

pub fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    crate::wire::packet::u32_at(bytes, at)
}
