//! The capability host trait (wasm32-clean), output capture, and a deny-all
//! default host.

use std::sync::{Arc, Mutex};

use rut_abi::capabilities::{RutFetchTakeStatus, FETCH_ERR_DENIED};

/// Engine-owned output line capture shared by the host engine, native wasi
/// stdio capture and browser console providers.
#[derive(Debug, Default)]
pub struct OutputCapture {
    lines: Mutex<Vec<String>>,
}

impl OutputCapture {
    pub fn new() -> OutputCapture {
        OutputCapture::default()
    }

    pub fn push_line(&self, line: String) {
        self.lines.lock().unwrap().push(line);
    }

    pub fn extend(&self, lines: impl IntoIterator<Item = String>) {
        self.lines.lock().unwrap().extend(lines);
    }

    pub fn take_lines(&self) -> Vec<String> {
        std::mem::take(&mut *self.lines.lock().unwrap())
    }

    pub fn snapshot(&self) -> Vec<String> {
        self.lines.lock().unwrap().clone()
    }
}

/// Browser capability bridge implemented by `rut-wasm` (web-sys/js-sys) or a
/// test/headless host. Console lines are already captured by the engine's
/// `OutputCapture`; the console methods forward them to an external console.
pub trait CapabilityHost: Send + Sync + 'static {
    fn console_log(&self, _line: &str) {}
    fn console_error(&self, _line: &str) {}

    fn fetch_start(
        &self,
        _method: &str,
        _url: &str,
        _headers: &[(String, String)],
        _body: &[u8],
    ) -> i32 {
        FETCH_ERR_DENIED
    }

    fn fetch_status(&self, _id: i32) -> i32 {
        -1
    }

    fn fetch_result_len(&self, _id: i32) -> i64 {
        -1
    }

    /// Terminal take: returns a `RutFetchTakeStatus` discriminant and
    /// writes the response/error packet into `out` when it fits (when it
    /// does not fit, returns `NeedMore` and reports the required size).
    fn fetch_take(&self, _id: i32, _out: &mut [u8]) -> (i32, i64) {
        (RutFetchTakeStatus::Invalid.as_i32(), -1)
    }

    fn fetch_cancel(&self, _id: i32) {}

    /// Reset orchestration hook called on ordered teardown.
    fn reset(&self) {}
}

impl<T: CapabilityHost + ?Sized> CapabilityHost for Arc<T> {
    fn console_log(&self, line: &str) {
        (**self).console_log(line);
    }
    fn console_error(&self, line: &str) {
        (**self).console_error(line);
    }
    fn fetch_start(
        &self,
        method: &str,
        url: &str,
        headers: &[(String, String)],
        body: &[u8],
    ) -> i32 {
        (**self).fetch_start(method, url, headers, body)
    }
    fn fetch_status(&self, id: i32) -> i32 {
        (**self).fetch_status(id)
    }
    fn fetch_result_len(&self, id: i32) -> i64 {
        (**self).fetch_result_len(id)
    }
    fn fetch_take(&self, id: i32, out: &mut [u8]) -> (i32, i64) {
        (**self).fetch_take(id, out)
    }
    fn fetch_cancel(&self, id: i32) {
        (**self).fetch_cancel(id);
    }
    fn reset(&self) {
        (**self).reset();
    }
}

/// Default capability host: no external console, fetch always denied.
#[derive(Debug, Default)]
pub struct DenyAllCapabilityHost;

impl CapabilityHost for DenyAllCapabilityHost {}
