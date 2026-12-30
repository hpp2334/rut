//! Capability hosts: the browser implementation (`browser:console` +
//! `browser:fetch` complete generation-fenced state machine) and the
//! real non-wasm headless embedder default (console line capture is the
//! engine's `OutputCapture`; fetch denied).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use rut_host::CapabilityHost;

/// The one session/provider generation counter — bumped on fresh run,
/// compile replacement, abandon, mount/capability mutation, and terminal
/// reset. Fetch ids and wake callbacks are fenced by it.
#[derive(Clone, Debug, Default)]
pub struct SessionGeneration(Arc<AtomicU64>);

impl SessionGeneration {
    pub fn new() -> SessionGeneration {
        SessionGeneration(Arc::new(AtomicU64::new(0)))
    }

    pub fn bump(&self) -> u64 {
        self.0.fetch_add(1, Ordering::SeqCst) + 1
    }

    #[cfg(target_arch = "wasm32")]
    pub fn get(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// The real non-wasm headless embedder default: compiled unconditionally.
/// Console lines are already captured by the engine's output sink; fetch
/// is denied (`browser:fetch` unavailable without a browser capability).
#[derive(Debug, Default)]
pub struct HeadlessCapabilityHost;

impl CapabilityHost for HeadlessCapabilityHost {
    fn fetch_start(
        &self,
        _method: &str,
        _url: &str,
        _headers: &[(String, String)],
        _body: &[u8],
    ) -> i32 {
        rut_abi::capabilities::FETCH_ERR_DENIED
    }
}

#[cfg(target_arch = "wasm32")]
mod browser {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    use js_sys::{Array, JsString, Promise, Uint8Array};
    use rut_abi::capabilities::{
        RutFetchStatus, RutFetchTakeStatus, FETCH_ERR_INVALID, FETCH_ERR_NO_CAPACITY,
    };
    use rut_abi::packet::{encode_trap_packet, TrapKind, MAX_ENCODED_TRAP_PACKET_BYTES};
    use rut_host::CapabilityHost;
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::{spawn_local, JsFuture};
    use web_sys::{AbortController, Headers, RequestInit, Response, Window};

    use super::SessionGeneration;

    const MAX_FETCHES: usize = 256;
    const MAX_SEQ: u32 = 0xFFFF;

    thread_local! {
        static ABORTS: RefCell<BTreeMap<(u64, i32), AbortController>> =
            const { RefCell::new(BTreeMap::new()) };
    }

    fn abort_remove(engine_id: u64, id: i32) {
        let controller = ABORTS.with(|map| map.borrow_mut().remove(&(engine_id, id)));
        if let Some(c) = controller {
            c.abort();
        }
    }

    fn abort_all(engine_id: u64) {
        let controllers: Vec<AbortController> = ABORTS.with(|map| {
            let mut m = map.borrow_mut();
            let keys: Vec<(u64, i32)> =
                m.keys().filter(|(e, _)| *e == engine_id).cloned().collect();
            let mut out = Vec::with_capacity(keys.len());
            for key in keys {
                if let Some(c) = m.remove(&key) {
                    out.push(c);
                }
            }
            out
        });
        for c in controllers {
            c.abort();
        }
    }

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    enum FetchState {
        Pending,
        Ready,
        Failed,
        Cancelled,
    }

    struct FetchEntry {
        generation: u64,
        state: FetchState,
        packet: Option<Vec<u8>>,
    }

    #[derive(Default)]
    struct FetchTable {
        entries: BTreeMap<i32, FetchEntry>,
        next_seq: u32,
    }

    impl FetchTable {
        fn clear(&mut self) {
            self.entries.clear();
            self.next_seq = 0;
        }

        fn alloc(&mut self, generation: u64) -> Option<i32> {
            if self.entries.len() >= MAX_FETCHES {
                return None;
            }
            for _ in 0..MAX_SEQ {
                self.next_seq = self.next_seq.wrapping_add(1);
                let seq = self.next_seq;
                if seq == 0 || seq > MAX_SEQ {
                    continue;
                }
                let tag = (generation as u32) & 0x3FFF;
                let id = ((tag << 16) | seq) as i32;
                if id > 0 && !self.entries.contains_key(&id) {
                    self.entries.insert(
                        id,
                        FetchEntry {
                            generation,
                            state: FetchState::Pending,
                            packet: None,
                        },
                    );
                    return Some(id);
                }
            }
            None
        }

        fn entry(&self, id: i32) -> Option<&FetchEntry> {
            if id <= 0 {
                return None;
            }
            self.entries.get(&id)
        }

        fn entry_mut(&mut self, id: i32) -> Option<&mut FetchEntry> {
            if id <= 0 {
                return None;
            }
            self.entries.get_mut(&id)
        }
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

    fn cancelled_packet() -> Vec<u8> {
        trap_packet(TrapKind::Cancelled, "fetch cancelled")
    }

    fn encode_response(
        status: u32,
        headers: &[(String, String)],
        body: &[u8],
    ) -> Result<Vec<u8>, String> {
        let pairs: Vec<(&str, &str)> = headers
            .iter()
            .map(|(n, v)| (n.as_str(), v.as_str()))
            .collect();
        let total = rut_abi::capabilities::response_packet_size(&pairs, body.len())
            .ok_or_else(|| "fetch response packet too large".to_string())?;
        let mut out = vec![0u8; total];
        let written = rut_abi::capabilities::encode_response(status, &pairs, body, &mut out)
            .ok_or_else(|| "fetch response packet encode failed".to_string())?;
        out.truncate(written);
        Ok(out)
    }

    fn js_error(e: JsValue) -> String {
        if let Some(s) = e.as_string() {
            return s;
        }
        if let Ok(s) = e.clone().dyn_into::<JsString>() {
            return String::from(s);
        }
        format!("{e:?}")
    }

    async fn fetch_packet(promise: Promise) -> Result<Vec<u8>, String> {
        let value = JsFuture::from(promise).await.map_err(js_error)?;
        let resp: Response = value
            .dyn_into()
            .map_err(|_| "fetch resolved to a non-Response".to_string())?;
        let status = resp.status() as u32;
        let headers = resp.headers();
        let iter_value: JsValue = headers.entries().into();
        let mut out_headers: Vec<(String, String)> = Vec::new();
        if let Some(iter) = js_sys::try_iter(&iter_value).map_err(js_error)? {
            for item in iter {
                let item = item.map_err(js_error)?;
                let pair = Array::from(&item);
                let name = pair.get(0).as_string().unwrap_or_default();
                let value = pair.get(1).as_string().unwrap_or_default();
                out_headers.push((name, value));
            }
        }
        let body_promise = resp.array_buffer().map_err(js_error)?;
        let body_value = JsFuture::from(body_promise).await.map_err(js_error)?;
        let body = Uint8Array::new(&body_value).to_vec();
        encode_response(status, &out_headers, &body)
    }

    /// The wasm32 browser capability host: `browser:console` forwards to
    /// the page console (the engine captures lines before forwarding);
    /// `browser:fetch` is the complete nonblocking state machine with a
    /// generation-fenced JS Promise and wake bridge.
    pub struct BrowserCapabilityHost {
        generation: SessionGeneration,
        table: Arc<Mutex<FetchTable>>,
        engine_id: u64,
    }

    impl BrowserCapabilityHost {
        pub fn new(generation: SessionGeneration, engine_id: u64) -> BrowserCapabilityHost {
            BrowserCapabilityHost {
                generation,
                table: Arc::new(Mutex::new(FetchTable::default())),
                engine_id,
            }
        }

        fn start(&self, method: &str, url: &str, headers: &[(String, String)], body: &[u8]) -> i32 {
            if method.is_empty() || url.is_empty() {
                return FETCH_ERR_INVALID;
            }
            let init = RequestInit::new();
            init.set_method(method);
            let js_headers = match Headers::new() {
                Ok(h) => h,
                Err(_) => return FETCH_ERR_INVALID,
            };
            for (name, value) in headers {
                if js_headers.set(name, value).is_err() {
                    return FETCH_ERR_INVALID;
                }
            }
            init.set_headers_headers(&js_headers);
            if !body.is_empty() {
                let arr = Uint8Array::from(body);
                init.set_body_opt_u8_array(Some(&arr));
            }
            let controller = match AbortController::new() {
                Ok(c) => c,
                Err(_) => return FETCH_ERR_INVALID,
            };
            init.set_signal(Some(&controller.signal()));

            let generation = self.generation.get();
            let id = {
                let mut table = self.table.lock().unwrap();
                match table.alloc(generation) {
                    Some(id) => id,
                    None => return FETCH_ERR_NO_CAPACITY,
                }
            };
            ABORTS.with(|map| {
                map.borrow_mut().insert((self.engine_id, id), controller);
            });

            let global: Window = js_sys::global().unchecked_into();
            let promise = global.fetch_with_str_and_init(url, &init);
            let table = self.table.clone();
            let engine_id = self.engine_id;
            spawn_local(async move {
                let result = fetch_packet(promise).await;
                let (state, packet) = match result {
                    Ok(bytes) => (FetchState::Ready, bytes),
                    Err(msg) => (FetchState::Failed, trap_packet(TrapKind::Invalid, &msg)),
                };
                let updated = {
                    let mut t = table.lock().unwrap();
                    match t.entry_mut(id) {
                        Some(entry)
                            if entry.generation == generation
                                && entry.state == FetchState::Pending =>
                        {
                            entry.state = state;
                            entry.packet = Some(packet);
                            true
                        }
                        _ => false,
                    }
                };
                if updated {
                    abort_remove(engine_id, id);
                    crate::wake::notify(engine_id, generation);
                }
            });
            id
        }

        fn status(&self, id: i32) -> i32 {
            let table = self.table.lock().unwrap();
            match table.entry(id) {
                Some(e) => match e.state {
                    FetchState::Pending => RutFetchStatus::Pending.as_i32(),
                    FetchState::Ready => RutFetchStatus::Ready.as_i32(),
                    FetchState::Failed => RutFetchStatus::Failed.as_i32(),
                    FetchState::Cancelled => RutFetchStatus::Cancelled.as_i32(),
                },
                None => RutFetchStatus::Invalid.as_i32(),
            }
        }

        fn result_len(&self, id: i32) -> i64 {
            let table = self.table.lock().unwrap();
            match table.entry(id) {
                Some(e) => match e.state {
                    FetchState::Pending => 0,
                    _ => e.packet.as_ref().map(|p| p.len() as i64).unwrap_or(0),
                },
                None => -1,
            }
        }

        fn take(&self, id: i32, out: &mut [u8]) -> (i32, i64) {
            let mut table = self.table.lock().unwrap();
            let Some(entry) = table.entry_mut(id) else {
                return (RutFetchTakeStatus::Invalid.as_i32(), -1);
            };
            match entry.state {
                FetchState::Pending => (RutFetchTakeStatus::Pending.as_i32(), 0),
                FetchState::Ready | FetchState::Failed | FetchState::Cancelled => {
                    let required = entry.packet.as_ref().map(|p| p.len()).unwrap_or(0);
                    if out.len() < required {
                        return (RutFetchTakeStatus::NeedMore.as_i32(), required as i64);
                    }
                    if required > 0 {
                        if let Some(p) = &entry.packet {
                            out[..required].copy_from_slice(p);
                        }
                    }
                    let status = match entry.state {
                        FetchState::Ready => RutFetchTakeStatus::Ok.as_i32(),
                        FetchState::Failed | FetchState::Cancelled => {
                            RutFetchTakeStatus::Failed.as_i32()
                        }
                        FetchState::Pending => unreachable!(),
                    };
                    let _ = table.entries.remove(&id);
                    drop(table);
                    abort_remove(self.engine_id, id);
                    (status, required as i64)
                }
            }
        }

        fn cancel(&self, id: i32) {
            let mut table = self.table.lock().unwrap();
            if let Some(entry) = table.entry_mut(id) {
                if entry.state != FetchState::Cancelled {
                    entry.state = FetchState::Cancelled;
                    entry.packet = Some(cancelled_packet());
                }
            }
            drop(table);
            abort_remove(self.engine_id, id);
        }
    }

    impl CapabilityHost for BrowserCapabilityHost {
        fn console_log(&self, line: &str) {
            web_sys::console::log_1(&JsValue::from_str(line));
        }

        fn console_error(&self, line: &str) {
            web_sys::console::error_1(&JsValue::from_str(line));
        }

        fn fetch_start(
            &self,
            method: &str,
            url: &str,
            headers: &[(String, String)],
            body: &[u8],
        ) -> i32 {
            self.start(method, url, headers, body)
        }

        fn fetch_status(&self, id: i32) -> i32 {
            self.status(id)
        }

        fn fetch_result_len(&self, id: i32) -> i64 {
            self.result_len(id)
        }

        fn fetch_take(&self, id: i32, out: &mut [u8]) -> (i32, i64) {
            self.take(id, out)
        }

        fn fetch_cancel(&self, id: i32) {
            self.cancel(id)
        }

        fn reset(&self) {
            let g = self.generation.bump();
            self.table.lock().unwrap().clear();
            abort_all(self.engine_id);
            crate::wake::set_generation(self.engine_id, g);
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub use browser::BrowserCapabilityHost;
