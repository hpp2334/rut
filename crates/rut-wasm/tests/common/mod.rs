#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use rut_abi::capabilities::{
    RutFetchStatus, RutFetchTakeStatus, FETCH_ERR_DENIED, FETCH_ERR_NO_CAPACITY,
};
use rut_abi::packet::{encode_trap_packet, TrapKind, MAX_ENCODED_TRAP_PACKET_BYTES};
use rut_host::CapabilityHost;

pub fn response_packet(status: u32, headers: &[(String, String)], body: &[u8]) -> Vec<u8> {
    let pairs: Vec<(&str, &str)> = headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let total = rut_abi::capabilities::response_packet_size(&pairs, body.len())
        .expect("test response packet fits the wire");
    let mut out = vec![0u8; total];
    let written = rut_abi::capabilities::encode_response(status, &pairs, body, &mut out)
        .expect("test response packet encodes");
    out.truncate(written);
    out
}

fn trap_packet(kind: TrapKind, message: &str) -> Vec<u8> {
    let mut buf = vec![0u8; MAX_ENCODED_TRAP_PACKET_BYTES];
    let (len, _) = encode_trap_packet(
        kind.as_u32(),
        None,
        message.as_bytes(),
        &[],
        false,
        &mut buf,
    )
    .unwrap_or((0, false));
    buf.truncate(len);
    buf
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MockFetchStatus {
    Pending,
    Ready,
    Failed,
    Cancelled,
}

struct MockFetchEntry {
    status: MockFetchStatus,
    packet: Option<Vec<u8>>,
}

struct MockState {
    next_id: i32,
    entries: BTreeMap<i32, MockFetchEntry>,
    pending_mode: bool,
    response: Vec<u8>,
    cancelled: Vec<i32>,
    reset_calls: usize,
}

/// A standalone `CapabilityHost` mock implementing the public trait
/// (console capture is the engine's OutputCapture; fetch can stay
/// pending and be completed by the test).
#[derive(Clone)]
pub struct MockCapabilityHost {
    state: Arc<Mutex<MockState>>,
}

impl Default for MockCapabilityHost {
    fn default() -> Self {
        Self::new()
    }
}

impl MockCapabilityHost {
    pub fn new() -> MockCapabilityHost {
        MockCapabilityHost {
            state: Arc::new(Mutex::new(MockState {
                next_id: 1,
                entries: BTreeMap::new(),
                pending_mode: true,
                response: response_packet(
                    200,
                    &[("content-type".to_string(), "text/plain".to_string())],
                    b"ok",
                ),
                cancelled: Vec::new(),
                reset_calls: 0,
            })),
        }
    }

    /// Complete every pending fetch with the configured response.
    pub fn complete_pending(&self) {
        let mut st = self.state.lock().unwrap();
        let response = st.response.clone();
        for entry in st.entries.values_mut() {
            if entry.status == MockFetchStatus::Pending {
                entry.status = MockFetchStatus::Ready;
                entry.packet = Some(response.clone());
            }
        }
    }

    /// Fail every pending fetch with a trap packet carrying `message`.
    pub fn fail_pending(&self, message: &str) {
        let packet = trap_packet(TrapKind::Invalid, message);
        let mut st = self.state.lock().unwrap();
        for entry in st.entries.values_mut() {
            if entry.status == MockFetchStatus::Pending {
                entry.status = MockFetchStatus::Failed;
                entry.packet = Some(packet.clone());
            }
        }
    }

    /// Cancel every pending fetch through the capability-host cancel hook.
    pub fn cancel_pending(&self) {
        let ids: Vec<i32> = {
            let st = self.state.lock().unwrap();
            st.entries
                .iter()
                .filter(|(_, e)| e.status == MockFetchStatus::Pending)
                .map(|(id, _)| *id)
                .collect()
        };
        for id in ids {
            self.fetch_cancel(id);
        }
    }

    pub fn set_pending(&self, pending: bool) {
        self.state.lock().unwrap().pending_mode = pending;
    }

    pub fn set_response(&self, status: u32, body: &[u8]) {
        self.state.lock().unwrap().response = response_packet(status, &[], body);
    }

    pub fn active_fetches(&self) -> usize {
        self.state.lock().unwrap().entries.len()
    }

    /// Fetch ids passed to `CapabilityHost::fetch_cancel`, in call order.
    pub fn cancelled_ids(&self) -> Vec<i32> {
        self.state.lock().unwrap().cancelled.clone()
    }

    /// Count of `CapabilityHost::reset` calls.
    pub fn reset_calls(&self) -> usize {
        self.state.lock().unwrap().reset_calls
    }
}

impl CapabilityHost for MockCapabilityHost {
    fn fetch_start(
        &self,
        _method: &str,
        _url: &str,
        _headers: &[(String, String)],
        _body: &[u8],
    ) -> i32 {
        let mut st = self.state.lock().unwrap();
        if st.entries.len() >= 32 {
            return FETCH_ERR_NO_CAPACITY;
        }
        let id = st.next_id;
        st.next_id += 1;
        let packet = st.response.clone();
        let entry = if st.pending_mode {
            MockFetchEntry {
                status: MockFetchStatus::Pending,
                packet: None,
            }
        } else {
            MockFetchEntry {
                status: MockFetchStatus::Ready,
                packet: Some(packet),
            }
        };
        st.entries.insert(id, entry);
        id
    }

    fn fetch_status(&self, id: i32) -> i32 {
        let st = self.state.lock().unwrap();
        match st.entries.get(&id) {
            Some(e) => match e.status {
                MockFetchStatus::Pending => RutFetchStatus::Pending.as_i32(),
                MockFetchStatus::Ready => RutFetchStatus::Ready.as_i32(),
                MockFetchStatus::Failed => RutFetchStatus::Failed.as_i32(),
                MockFetchStatus::Cancelled => RutFetchStatus::Cancelled.as_i32(),
            },
            None => RutFetchStatus::Invalid.as_i32(),
        }
    }

    fn fetch_result_len(&self, id: i32) -> i64 {
        let st = self.state.lock().unwrap();
        match st.entries.get(&id) {
            Some(e) => match e.status {
                MockFetchStatus::Pending => 0,
                _ => e.packet.as_ref().map(|p| p.len() as i64).unwrap_or(-1),
            },
            None => -1,
        }
    }

    fn fetch_take(&self, id: i32, out: &mut [u8]) -> (i32, i64) {
        let mut st = self.state.lock().unwrap();
        let Some(entry) = st.entries.get(&id) else {
            return (RutFetchTakeStatus::Invalid.as_i32(), -1);
        };
        match entry.status {
            MockFetchStatus::Pending => (RutFetchTakeStatus::Pending.as_i32(), 0),
            MockFetchStatus::Ready | MockFetchStatus::Failed | MockFetchStatus::Cancelled => {
                let packet = entry.packet.clone().unwrap_or_default();
                let required = packet.len();
                if out.len() < required {
                    return (RutFetchTakeStatus::NeedMore.as_i32(), required as i64);
                }
                out[..required].copy_from_slice(&packet);
                let code = if entry.status == MockFetchStatus::Ready {
                    RutFetchTakeStatus::Ok.as_i32()
                } else {
                    RutFetchTakeStatus::Failed.as_i32()
                };
                st.entries.remove(&id);
                (code, required as i64)
            }
        }
    }

    fn fetch_cancel(&self, id: i32) {
        let mut st = self.state.lock().unwrap();
        st.cancelled.push(id);
        if let Some(entry) = st.entries.get_mut(&id) {
            if entry.status != MockFetchStatus::Cancelled {
                entry.status = MockFetchStatus::Cancelled;
                entry.packet = Some(trap_packet(TrapKind::Cancelled, "fetch cancelled"));
            }
        }
    }

    fn reset(&self) {
        let mut st = self.state.lock().unwrap();
        st.entries.clear();
        st.reset_calls += 1;
    }
}

/// A capability host that explicitly denies every fetch (also the
/// shape the headless default exposes).
#[derive(Clone, Default)]
pub struct DenyFetchHost;

impl CapabilityHost for DenyFetchHost {
    fn fetch_start(
        &self,
        _method: &str,
        _url: &str,
        _headers: &[(String, String)],
        _body: &[u8],
    ) -> i32 {
        FETCH_ERR_DENIED
    }
}

/// Top-level JSON object keys of one envelope (exact key-set pins).
pub fn top_level_keys(json: &str) -> Vec<String> {
    let bytes = json.as_bytes();
    let mut keys = Vec::new();
    let mut at = 0usize;
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escaped = false;
    let mut expect_key = false;
    let mut string_start = 0usize;
    while at < bytes.len() {
        let b = bytes[at];
        if in_str {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
                if depth == 1 && expect_key {
                    keys.push(String::from_utf8_lossy(&bytes[string_start..at]).into_owned());
                    expect_key = false;
                }
            }
            at += 1;
            continue;
        }
        match b {
            b'"' => {
                in_str = true;
                string_start = at + 1;
                if depth == 1 && expect_key {
                    expect_key = true;
                }
            }
            b'{' => {
                depth += 1;
                if depth == 1 {
                    expect_key = true;
                }
            }
            b'[' => depth += 1,
            b'}' | b']' => depth = depth.saturating_sub(1),
            b',' if depth == 1 => expect_key = true,
            _ => {}
        }
        at += 1;
    }
    keys
}

pub fn escape_for_pattern(s: &str) -> String {
    let _ = s;
    String::new()
}
