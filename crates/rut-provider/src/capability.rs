//! Fixed capability import wrappers for provider wasm modules.
//!
//! Browser console (`rut:console.log/error`) and fetch (`rut:fetch.*`) are the
//! catalog v1 capability imports defined by `rut-abi::capabilities`; they are
//! only linked into `wasm32-unknown-unknown` (web-wasm) providers. On other
//! targets the wrappers are inert stubs (console no-op, fetch denied/invalid)
//! so a multi-target provider crate compiles unchanged.

pub use rut_abi::capabilities::{
    RutFetchStatus, RutFetchTakeStatus, FETCH_ERR_DENIED, FETCH_ERR_INVALID, FETCH_ERR_NO_CAPACITY,
};

/// Browser console capability imports (`browser:console`).
pub mod console {
    #[cfg(all(target_arch = "wasm32", not(target_os = "wasi")))]
    #[link(wasm_import_module = "rut:console")]
    extern "C" {
        #[link_name = "log"]
        fn host_log(ptr: i32, len: i32);
        #[link_name = "error"]
        fn host_error(ptr: i32, len: i32);
    }

    fn send(error: bool, line: &str) {
        #[cfg(all(target_arch = "wasm32", not(target_os = "wasi")))]
        {
            let bytes = line.as_bytes();
            let ptr = if bytes.is_empty() {
                1
            } else {
                bytes.as_ptr() as usize as i32
            };
            let len = bytes.len() as i32;
            unsafe {
                if error {
                    host_error(ptr, len);
                } else {
                    host_log(ptr, len);
                }
            }
        }
        #[cfg(not(all(target_arch = "wasm32", not(target_os = "wasi"))))]
        {
            let _ = (error, line);
        }
    }

    /// Append one UTF-8 line to the session output capture and forward it to
    /// the host console (`rut:console.log`).
    pub fn log(line: &str) {
        send(false, line);
    }

    /// Append one UTF-8 error line to the session output capture and forward it
    /// to the host console (`rut:console.error`).
    pub fn error(line: &str) {
        send(true, line);
    }
}

/// Browser fetch capability imports (`browser:fetch`) with the exact
/// catalog v1 packet layouts and status tables from `rut-abi::capabilities`.
pub mod fetch {
    pub use super::{
        RutFetchStatus, RutFetchTakeStatus, FETCH_ERR_DENIED, FETCH_ERR_INVALID,
        FETCH_ERR_NO_CAPACITY,
    };

    use rut_abi::capabilities::{
        fetch_response_packet_len, headers_packet_len, FETCH_RESPONSE_STATUS_BYTES,
        HEADERS_COUNT_BYTES,
    };

    #[cfg(all(target_arch = "wasm32", not(target_os = "wasi")))]
    #[link(wasm_import_module = "rut:fetch")]
    extern "C" {
        #[link_name = "start"]
        fn host_start(
            method_ptr: i32,
            method_len: i32,
            url_ptr: i32,
            url_len: i32,
            headers_ptr: i32,
            headers_len: i32,
            body_ptr: i32,
            body_len: i32,
        ) -> i32;
        #[link_name = "status"]
        fn host_status(id: i32) -> i32;
        #[link_name = "fetch_result_len"]
        fn host_result_len(id: i32) -> i64;
        #[link_name = "fetch_take"]
        fn host_take(id: i32, out_ptr: i32, out_cap: i32) -> i32;
        #[link_name = "cancel_fetch"]
        fn host_cancel(id: i32);
    }

    #[cfg(all(target_arch = "wasm32", not(target_os = "wasi")))]
    fn ptr_i32(bytes: &[u8]) -> i32 {
        if bytes.is_empty() {
            1
        } else {
            bytes.as_ptr() as usize as i32
        }
    }

    /// Encode the fetch request headers packet:
    /// `{count:u32, (name_len:u32,name,value_len:u32,value)*}` little-endian.
    pub fn encode_headers(headers: &[(String, String)]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(headers.len() as u32).to_le_bytes());
        for (name, value) in headers {
            out.extend_from_slice(&(name.len() as u32).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&(value.len() as u32).to_le_bytes());
            out.extend_from_slice(value.as_bytes());
        }
        out
    }

    /// Decode a headers packet prefix, returning `(headers, bytes_consumed)`.
    pub fn decode_headers(packet: &[u8]) -> Option<(Vec<(String, String)>, usize)> {
        let (total, count) = headers_packet_len(packet)?;
        let mut out = Vec::with_capacity(count as usize);
        let mut at = HEADERS_COUNT_BYTES;
        for _ in 0..count {
            let nlen = u32::from_le_bytes([
                packet.get(at)?.to_owned(),
                *packet.get(at + 1)?,
                *packet.get(at + 2)?,
                *packet.get(at + 3)?,
            ]) as usize;
            at += 4;
            let name = std::str::from_utf8(packet.get(at..at.checked_add(nlen)?)?)
                .ok()?
                .to_owned();
            at += nlen;
            let vlen = u32::from_le_bytes([
                *packet.get(at)?,
                *packet.get(at + 1)?,
                *packet.get(at + 2)?,
                *packet.get(at + 3)?,
            ]) as usize;
            at += 4;
            let value = std::str::from_utf8(packet.get(at..at.checked_add(vlen)?)?)
                .ok()?
                .to_owned();
            at += vlen;
            out.push((name, value));
        }
        Some((out, total.min(packet.len())))
    }

    /// Decoded fetch response packet record.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Response {
        pub status: u32,
        pub headers: Vec<(String, String)>,
        pub body: Vec<u8>,
    }

    /// Decode a fetch response packet:
    /// `{status:u32, headers packet, body_len:u32, body}`.
    pub fn decode_response(packet: &[u8]) -> Option<Response> {
        let (total, headers_len) = fetch_response_packet_len(packet)?;
        if total > packet.len() {
            return None;
        }
        let status = u32::from_le_bytes([packet[0], packet[1], packet[2], packet[3]]);
        let (headers, used) = decode_headers(&packet[FETCH_RESPONSE_STATUS_BYTES..])?;
        if used != headers_len {
            return None;
        }
        let body_len_at = FETCH_RESPONSE_STATUS_BYTES + headers_len;
        let body_len = u32::from_le_bytes([
            *packet.get(body_len_at)?,
            *packet.get(body_len_at + 1)?,
            *packet.get(body_len_at + 2)?,
            *packet.get(body_len_at + 3)?,
        ]) as usize;
        let body_start = body_len_at + 4;
        let body = packet
            .get(body_start..body_start.checked_add(body_len)?)?
            .to_vec();
        Some(Response {
            status,
            headers,
            body,
        })
    }

    /// Start a fetch (`rut:fetch.start`); returns a positive generation-tagged
    /// id or a negative error (`FETCH_ERR_*`).
    pub fn start(method: &str, url: &str, headers: &[(String, String)], body: &[u8]) -> i32 {
        #[cfg(all(target_arch = "wasm32", not(target_os = "wasi")))]
        {
            let hp = encode_headers(headers);
            let m = method.as_bytes();
            let u = url.as_bytes();
            unsafe {
                host_start(
                    ptr_i32(m),
                    m.len() as i32,
                    ptr_i32(u),
                    u.len() as i32,
                    ptr_i32(&hp),
                    hp.len() as i32,
                    ptr_i32(body),
                    body.len() as i32,
                )
            }
        }
        #[cfg(not(all(target_arch = "wasm32", not(target_os = "wasi"))))]
        {
            let _ = (method, url, headers, body);
            FETCH_ERR_DENIED
        }
    }

    /// Fetch status (`rut:fetch.status`) per `RutFetchStatus`; negative
    /// invalid/stale.
    pub fn status(id: i32) -> i32 {
        #[cfg(all(target_arch = "wasm32", not(target_os = "wasi")))]
        {
            unsafe { host_status(id) }
        }
        #[cfg(not(all(target_arch = "wasm32", not(target_os = "wasi"))))]
        {
            let _ = id;
            RutFetchStatus::Invalid.as_i32()
        }
    }

    /// Required result packet size in bytes (`rut:fetch.fetch_result_len`),
    /// negative invalid/stale.
    pub fn result_len(id: i32) -> i64 {
        #[cfg(all(target_arch = "wasm32", not(target_os = "wasi")))]
        {
            unsafe { host_result_len(id) }
        }
        #[cfg(not(all(target_arch = "wasm32", not(target_os = "wasi"))))]
        {
            let _ = id;
            -1
        }
    }

    /// Take a terminal result packet into the caller's buffer
    /// (`rut:fetch.fetch_take`) per `RutFetchTakeStatus`.
    pub fn take(id: i32, out: &mut [u8]) -> i32 {
        #[cfg(all(target_arch = "wasm32", not(target_os = "wasi")))]
        {
            let cap = out.len() as i32;
            let ptr = if out.is_empty() {
                1
            } else {
                out.as_mut_ptr() as usize as i32
            };
            unsafe { host_take(id, ptr, cap) }
        }
        #[cfg(not(all(target_arch = "wasm32", not(target_os = "wasi"))))]
        {
            let _ = (id, out);
            RutFetchTakeStatus::Invalid.as_i32()
        }
    }

    /// Cancel/abort a pending or untaken terminal fetch (`rut:fetch.cancel_fetch`).
    pub fn cancel(id: i32) {
        #[cfg(all(target_arch = "wasm32", not(target_os = "wasi")))]
        {
            unsafe { host_cancel(id) }
        }
        #[cfg(not(all(target_arch = "wasm32", not(target_os = "wasi"))))]
        {
            let _ = id;
        }
    }

    /// One terminal-or-pending poll result for a browser fetch id.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum FetchPoll {
        /// The fetch is still in flight.
        Pending,
        /// A completed response packet was taken and decoded.
        Response {
            status: u32,
            headers: Vec<(String, String)>,
            body: Vec<u8>,
        },
        /// The fetch failed with a trap/message.
        Failed(String),
        /// The fetch was cancelled.
        Cancelled,
        /// The id is stale or unknown.
        Invalid,
    }

    const MAX_FETCH_PACKET_BYTES: usize = 16 * 1024 * 1024;

    fn trap_message(packet: &[u8]) -> Option<String> {
        let trap = rut_abi::packet::TrapPacket::decode(packet)?;
        let msg = std::str::from_utf8(trap.message()).ok()?;
        if msg.is_empty() {
            None
        } else {
            Some(msg.to_owned())
        }
    }

    /// Poll one fetch id and decode its terminal packet. This is the one
    /// status/take/decode transition for wasm providers: it consults `status`,
    /// allocates from `result_len` (looping only on `NeedMore`, capped at
    /// 16 MiB), performs the terminal `take` once, and decodes the response
    /// packet or failure/cancel message through the shared capability
    /// helpers.
    pub fn poll_fetch(id: i32) -> FetchPoll {
        let st = RutFetchStatus::from_i32(status(id));
        match st {
            RutFetchStatus::Pending => FetchPoll::Pending,
            RutFetchStatus::Invalid => FetchPoll::Invalid,
            RutFetchStatus::Ready | RutFetchStatus::Failed | RutFetchStatus::Cancelled => {
                poll_terminal(id, st)
            }
        }
    }

    fn poll_terminal(id: i32, st: RutFetchStatus) -> FetchPoll {
        let mut cap = match result_len(id) {
            n if n < 0 => return FetchPoll::Invalid,
            n if n as u64 > MAX_FETCH_PACKET_BYTES as u64 => {
                cancel(id);
                return FetchPoll::Failed("fetch result too large".to_owned());
            }
            n => n as usize,
        };
        let mut buf = vec![0u8; cap];
        loop {
            let take_status = take(id, &mut buf);
            if take_status == RutFetchTakeStatus::NeedMore.as_i32() {
                let need = result_len(id);
                if need < 0 {
                    return FetchPoll::Invalid;
                }
                if need as u64 > MAX_FETCH_PACKET_BYTES as u64 {
                    cancel(id);
                    return FetchPoll::Failed("fetch result too large".to_owned());
                }
                let need = need as usize;
                if need <= cap {
                    cancel(id);
                    return FetchPoll::Failed("fetch packet size mismatch".to_owned());
                }
                cap = need;
                buf = vec![0u8; cap];
                continue;
            }
            if take_status == RutFetchTakeStatus::Ok.as_i32() {
                let packet = &buf[..cap];
                return match rut_abi::capabilities::decode_response(packet) {
                    Some(resp) => FetchPoll::Response {
                        status: resp.status,
                        headers: resp
                            .headers
                            .map(|(name, value)| (name.to_owned(), value.to_owned()))
                            .collect(),
                        body: resp.body.to_vec(),
                    },
                    None => FetchPoll::Failed("malformed fetch response packet".to_owned()),
                };
            }
            if take_status == RutFetchTakeStatus::Failed.as_i32() {
                let packet = &buf[..cap];
                if st == RutFetchStatus::Cancelled {
                    return FetchPoll::Cancelled;
                }
                if let Some(trap) = rut_abi::packet::TrapPacket::decode(packet) {
                    if trap.kind() == rut_abi::packet::TrapKind::Cancelled {
                        return FetchPoll::Cancelled;
                    }
                }
                let message = trap_message(packet).unwrap_or_else(|| "fetch failed".to_owned());
                return FetchPoll::Failed(message);
            }
            if take_status == RutFetchTakeStatus::Pending.as_i32() {
                return FetchPoll::Pending;
            }
            return FetchPoll::Invalid;
        }
    }
}
