//! Canned HTTP fixture provider: scripted responses keyed by URL and
//! request count, sharing the real `http` package's seven-row facade.
//! Tests observe requests through the two fixture control rows.

// Host-target clippy sees the wasm row table's manual dispatch helpers as unused.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use rut_abi::shape::TY_INT32;
use rut_provider::{
    encode_outcome, opaque, provider, sync_row, Cursor, Opaque, RowDef, RowOutcome, RutBytesHandle,
    RutStringHandle, Shape, Trap, TrapKind, Wire, TY_BYTES, TY_OPAQUE, TY_STRING,
};

#[derive(Clone, Default)]
struct Resp {
    status: i32,
    err: Option<String>,
    read_err: Option<String>,
    parts: Vec<Vec<u8>>,
    fail_after: Option<usize>,
    body_taken: bool,
    stream_minted: bool,
}

#[derive(Clone)]
struct Stream {
    resp: u32,
    idx: usize,
    done: bool,
}

fn responses() -> &'static Mutex<BTreeMap<u32, Resp>> {
    static M: OnceLock<Mutex<BTreeMap<u32, Resp>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(BTreeMap::new()))
}
fn streams() -> &'static Mutex<BTreeMap<u32, Stream>> {
    static M: OnceLock<Mutex<BTreeMap<u32, Stream>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(BTreeMap::new()))
}
fn calls() -> &'static Mutex<BTreeMap<String, i32>> {
    static M: OnceLock<Mutex<BTreeMap<String, i32>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(BTreeMap::new()))
}
fn requests() -> &'static Mutex<BTreeMap<String, String>> {
    static M: OnceLock<Mutex<BTreeMap<String, String>>> = OnceLock::new();
    M.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn clear_state() {
    responses().lock().unwrap().clear();
    streams().lock().unwrap().clear();
    calls().lock().unwrap().clear();
    requests().lock().unwrap().clear();
}

fn ensure_reset_hook() {
    static HOOKED: OnceLock<()> = OnceLock::new();
    HOOKED.get_or_init(|| rut_provider::on_reset(clear_state));
}

fn insert_resp(status: i32, err: Option<String>, mut spec: Resp) -> Opaque {
    spec.status = status;
    spec.err = err;
    let h = opaque();
    responses().lock().unwrap().insert(h.local(), spec);
    h
}

struct Scripted {
    status: i32,
    err: Option<String>,
    parts: Vec<Vec<u8>>,
    fail_after: Option<usize>,
    read_err: Option<String>,
}

fn text(parts: &[&[u8]]) -> Vec<Vec<u8>> {
    parts.iter().map(|p| p.to_vec()).collect()
}

fn has_header(headers: &str, line: &str) -> bool {
    headers.split('\n').any(|l| l.trim() == line)
}

fn script(url: &str, count: i32, headers: &str) -> Scripted {
    let ok_chunks = |parts: Vec<Vec<u8>>| Scripted {
        status: 200,
        err: None,
        parts,
        fail_after: None,
        read_err: None,
    };
    let stop = || Scripted {
        status: 204,
        err: None,
        parts: Vec::new(),
        fail_after: None,
        read_err: None,
    };
    match url {
        "fixture://ok" => ok_chunks(text(&[b"hello rut"])),
        "fixture://bad" => Scripted {
            status: 0,
            err: Some(format!("boom: {url} failed")),
            parts: Vec::new(),
            fail_after: None,
            read_err: None,
        },
        "fixture://404" => Scripted {
            status: 404,
            err: None,
            parts: text(&[b"nope"]),
            fail_after: None,
            read_err: None,
        },
        "fixture://chunks" => ok_chunks(text(&[b"ab", b"cde", b"f"])),
        "fixture://die" => Scripted {
            status: 200,
            err: None,
            parts: text(&[b"ab", b"cd", b"ef"]),
            fail_after: Some(2),
            read_err: Some("connection reset by peer".into()),
        },
        "fixture://short" => Scripted {
            status: 200,
            err: None,
            parts: text(&[b"xy", b"zw"]),
            fail_after: Some(1),
            read_err: Some("eof in chunk".into()),
        },
        "fixture://oneshot" => ok_chunks(text(&[b"ab", b"cd"])),
        // ---- SSE scripted scenarios -----------------------------------
        "fixture://sse/chunks" => {
            if count == 1 {
                ok_chunks(text(&[b"data: he", b"llo\n\n"]))
            } else {
                stop()
            }
        }
        "fixture://sse/multibyte" => {
            if count == 1 {
                ok_chunks(vec![b"data: \xe4\xb8".to_vec(), b"\xad\n\n".to_vec()])
            } else {
                stop()
            }
        }
        "fixture://sse/reconnect" => {
            if count == 1 {
                ok_chunks(text(&[b"id: 7\ndata: first\n\n"]))
            } else if count == 2 {
                if has_header(headers, "Last-Event-ID: 7") {
                    ok_chunks(text(&[b"data: after\n\n"]))
                } else {
                    Scripted {
                        status: 400,
                        err: None,
                        parts: Vec::new(),
                        fail_after: None,
                        read_err: None,
                    }
                }
            } else {
                stop()
            }
        }
        "fixture://sse/retry" => {
            if count == 1 {
                ok_chunks(text(&[b"retry: 250\nid: 9\ndata: a\n\n"]))
            } else if count == 2 {
                if has_header(headers, "Last-Event-ID: 9") {
                    stop()
                } else {
                    Scripted {
                        status: 400,
                        err: None,
                        parts: Vec::new(),
                        fail_after: None,
                        read_err: None,
                    }
                }
            } else {
                stop()
            }
        }
        "fixture://sse/cut" => {
            if count == 1 {
                Scripted {
                    status: 200,
                    err: None,
                    parts: text(&[b"id: 5\ndata: cut\n\n"]),
                    fail_after: Some(1),
                    read_err: Some("connection reset by peer".into()),
                }
            } else if count == 2 {
                if has_header(headers, "Last-Event-ID: 5") {
                    ok_chunks(text(&[b"data: resumed\n\n"]))
                } else {
                    Scripted {
                        status: 400,
                        err: None,
                        parts: Vec::new(),
                        fail_after: None,
                        read_err: None,
                    }
                }
            } else {
                stop()
            }
        }
        "fixture://sse/transport" => match count {
            1 => ok_chunks(text(&[b"data: one\n\n"])),
            2 => Scripted {
                status: 0,
                err: Some("fixture: network unreachable".into()),
                parts: Vec::new(),
                fail_after: None,
                read_err: None,
            },
            3 => ok_chunks(text(&[b"data: two\n\n"])),
            _ => stop(),
        },
        "fixture://sse/403" => Scripted {
            status: 403,
            err: None,
            parts: Vec::new(),
            fail_after: None,
            read_err: None,
        },
        "fixture://sse/close" => ok_chunks(vec![format!("data: k{count}\n\n").into_bytes()]),
        "fixture://sse/facts" => {
            if count == 1 {
                ok_chunks(text(&[b"id: 3\nretry: 1200\ndata: f\n\n"]))
            } else if count == 2 {
                if has_header(headers, "Last-Event-ID: 3") {
                    stop()
                } else {
                    Scripted {
                        status: 400,
                        err: None,
                        parts: Vec::new(),
                        fail_after: None,
                        read_err: None,
                    }
                }
            } else {
                stop()
            }
        }
        _ => ok_chunks(Vec::new()),
    }
}

fn send(
    method: RutStringHandle,
    url: RutStringHandle,
    headers: RutStringHandle,
    body: RutBytesHandle,
) -> RowOutcome<Opaque> {
    ensure_reset_hook();
    let count = {
        let mut map = calls().lock().unwrap();
        let slot = map.entry(url.as_str().to_string()).or_insert(0);
        *slot += 1;
        *slot
    };
    requests().lock().unwrap().insert(
        url.as_str().to_string(),
        format!(
            "{} {} headers=[{}] body={}",
            method.as_str(),
            url.as_str(),
            headers.as_str(),
            String::from_utf8_lossy(body.as_slice())
        ),
    );
    let sc = script(url.as_str(), count, headers.as_str());
    let resp = Resp {
        parts: sc.parts,
        fail_after: sc.fail_after,
        read_err: sc.read_err,
        ..Resp::default()
    };
    RowOutcome::Ok(insert_resp(sc.status, sc.err, resp))
}

fn status_of(r: Opaque) -> i32 {
    responses()
        .lock()
        .unwrap()
        .get(&r.local())
        .map(|s| s.status)
        .unwrap_or(0)
}
fn err_of(r: Opaque) -> Option<String> {
    responses()
        .lock()
        .unwrap()
        .get(&r.local())
        .and_then(|s| s.err.clone())
}
fn read_err_of(r: Opaque) -> Option<String> {
    responses()
        .lock()
        .unwrap()
        .get(&r.local())
        .and_then(|s| s.read_err.clone())
}
fn mint_stream(r: Opaque) -> Opaque {
    let dead = {
        let mut map = responses().lock().unwrap();
        match map.get_mut(&r.local()) {
            Some(st) if !st.body_taken && !st.stream_minted => {
                st.stream_minted = true;
                false
            }
            _ => true,
        }
    };
    let h = opaque();
    streams().lock().unwrap().insert(
        h.local(),
        Stream {
            resp: r.local(),
            idx: 0,
            done: dead,
        },
    );
    h
}
fn take_body(r: Opaque) -> Vec<u8> {
    let mut map = responses().lock().unwrap();
    let Some(st) = map.get_mut(&r.local()) else {
        return Vec::new();
    };
    if st.err.is_some() || st.body_taken || st.stream_minted {
        st.body_taken = true;
        return Vec::new();
    }
    st.body_taken = true;
    let avail = st
        .fail_after
        .map(|n| n.min(st.parts.len()))
        .unwrap_or(st.parts.len());
    if st.fail_after.is_some_and(|n| n < st.parts.len()) && st.read_err.is_none() {
        st.read_err = Some("connection failed".into());
    }
    let mut out = Vec::new();
    for p in st.parts.iter().take(avail) {
        out.extend_from_slice(p);
    }
    out
}
fn next_chunk(s: Opaque) -> Option<Vec<u8>> {
    let mut streams_map = streams().lock().unwrap();
    let stream = streams_map.get_mut(&s.local())?;
    if stream.done {
        return None;
    }
    let resp = stream.resp;
    let idx = stream.idx;
    drop(streams_map);
    let mut map = responses().lock().unwrap();
    let st = map.get_mut(&resp)?;
    if st.err.is_some() {
        streams_map = streams().lock().unwrap();
        if let Some(sm) = streams_map.get_mut(&s.local()) {
            sm.done = true;
        }
        return None;
    }
    if st.fail_after.is_some_and(|n| idx >= n) {
        if st.read_err.is_none() {
            st.read_err = Some("connection failed".into());
        }
        drop(map);
        let mut streams_map = streams().lock().unwrap();
        if let Some(sm) = streams_map.get_mut(&s.local()) {
            sm.done = true;
        }
        return None;
    }
    if idx >= st.parts.len() {
        drop(map);
        let mut streams_map = streams().lock().unwrap();
        if let Some(sm) = streams_map.get_mut(&s.local()) {
            sm.done = true;
        }
        return None;
    }
    let chunk = st.parts[idx].clone();
    let last = idx + 1 >= st.parts.len() || st.fail_after.is_some_and(|n| idx + 1 >= n);
    drop(map);
    let mut streams_map = streams().lock().unwrap();
    if let Some(sm) = streams_map.get_mut(&s.local()) {
        sm.idx = idx + 1;
        if last {
            sm.done = true;
        }
    }
    Some(chunk)
}

pub fn http_send(
    _c: Opaque,
    method: RutStringHandle,
    url: RutStringHandle,
    headers: RutStringHandle,
    body: RutBytesHandle,
) -> RowOutcome<Opaque> {
    send(method, url, headers, body)
}
pub fn http_body(r: Opaque) -> RowOutcome<RutBytesHandle> {
    RowOutcome::Ok(RutBytesHandle::from(take_body(r)))
}
pub fn http_stream_next(s: Opaque) -> RowOutcome<Option<RutBytesHandle>> {
    RowOutcome::Ok(next_chunk(s).map(RutBytesHandle::from))
}
pub fn http_status(r: Opaque) -> RowOutcome<i32> {
    RowOutcome::Ok(status_of(r))
}
pub fn http_err(r: Opaque) -> RowOutcome<Option<RutStringHandle>> {
    RowOutcome::Ok(err_of(r).map(RutStringHandle::from))
}
pub fn http_read_err(r: Opaque) -> RowOutcome<Option<RutStringHandle>> {
    RowOutcome::Ok(read_err_of(r).map(RutStringHandle::from))
}
pub fn http_resp_stream(r: Opaque) -> RowOutcome<Opaque> {
    RowOutcome::Ok(mint_stream(r))
}
pub fn fixture_request(url: RutStringHandle) -> RowOutcome<RutStringHandle> {
    RowOutcome::Ok(RutStringHandle::from(
        requests()
            .lock()
            .unwrap()
            .get(url.as_str())
            .cloned()
            .unwrap_or_default(),
    ))
}
pub fn fixture_calls(url: RutStringHandle) -> RowOutcome<i32> {
    RowOutcome::Ok(
        calls()
            .lock()
            .unwrap()
            .get(url.as_str())
            .copied()
            .unwrap_or(0),
    )
}

fn call_sync_opt(
    bytes: &[u8],
    f: fn(Opaque) -> RowOutcome<Option<RutStringHandle>>,
) -> rut_provider::RowCallResult {
    let mut cur = Cursor::new(bytes);
    let Ok(r) = <Opaque as Wire>::decode(&mut cur) else {
        return encode_outcome::<Option<RutStringHandle>>(RowOutcome::Failed(Trap::new(
            TrapKind::Invalid,
            "bad args",
        )));
    };
    if cur.finish().is_err() {
        return encode_outcome::<Option<RutStringHandle>>(RowOutcome::Failed(Trap::new(
            TrapKind::Invalid,
            "trailing row args",
        )));
    }
    encode_outcome::<Option<RutStringHandle>>(f(r))
}
fn call_status(bytes: &[u8]) -> rut_provider::RowCallResult {
    let mut cur = Cursor::new(bytes);
    let Ok(r) = <Opaque as Wire>::decode(&mut cur) else {
        return encode_outcome::<i32>(RowOutcome::Failed(Trap::new(TrapKind::Invalid, "bad args")));
    };
    if cur.finish().is_err() {
        return encode_outcome::<i32>(RowOutcome::Failed(Trap::new(
            TrapKind::Invalid,
            "trailing row args",
        )));
    }
    encode_outcome::<i32>(http_status(r))
}
fn call_resp_stream(bytes: &[u8]) -> rut_provider::RowCallResult {
    let mut cur = Cursor::new(bytes);
    let Ok(r) = <Opaque as Wire>::decode(&mut cur) else {
        return encode_outcome::<Opaque>(RowOutcome::Failed(Trap::new(
            TrapKind::Invalid,
            "bad args",
        )));
    };
    if cur.finish().is_err() {
        return encode_outcome::<Opaque>(RowOutcome::Failed(Trap::new(
            TrapKind::Invalid,
            "trailing row args",
        )));
    }
    encode_outcome::<Opaque>(http_resp_stream(r))
}
fn call_send_sync(_bytes: &[u8]) -> rut_provider::RowCallResult {
    encode_outcome::<Opaque>(RowOutcome::Failed(Trap::new(
        TrapKind::Invalid,
        "async row called sync",
    )))
}
fn call_send_async(fut: u32, bytes: &[u8]) -> Result<(), Trap> {
    let mut cur = Cursor::new(bytes);
    let c = <Opaque as Wire>::decode(&mut cur)?;
    let method = <RutStringHandle as Wire>::decode(&mut cur)?;
    let url = <RutStringHandle as Wire>::decode(&mut cur)?;
    let headers = <RutStringHandle as Wire>::decode(&mut cur)?;
    let body = <RutBytesHandle as Wire>::decode(&mut cur)?;
    if cur.finish().is_err() {
        return Err(Trap::new(TrapKind::Invalid, "trailing row args"));
    }
    rut_provider::async_ready(
        fut,
        encode_outcome::<Opaque>(http_send(c, method, url, headers, body)),
    );
    Ok(())
}
fn call_body_sync(_bytes: &[u8]) -> rut_provider::RowCallResult {
    encode_outcome::<RutBytesHandle>(RowOutcome::Failed(Trap::new(
        TrapKind::Invalid,
        "async row called sync",
    )))
}
fn call_body_async(fut: u32, bytes: &[u8]) -> Result<(), Trap> {
    let mut cur = Cursor::new(bytes);
    let r = <Opaque as Wire>::decode(&mut cur)?;
    if cur.finish().is_err() {
        return Err(Trap::new(TrapKind::Invalid, "trailing row args"));
    }
    rut_provider::async_ready(fut, encode_outcome::<RutBytesHandle>(http_body(r)));
    Ok(())
}
fn call_stream_sync(_bytes: &[u8]) -> rut_provider::RowCallResult {
    encode_outcome::<Option<RutBytesHandle>>(RowOutcome::Failed(Trap::new(
        TrapKind::Invalid,
        "async row called sync",
    )))
}
fn call_stream_async(fut: u32, bytes: &[u8]) -> Result<(), Trap> {
    let mut cur = Cursor::new(bytes);
    let s = <Opaque as Wire>::decode(&mut cur)?;
    if cur.finish().is_err() {
        return Err(Trap::new(TrapKind::Invalid, "trailing row args"));
    }
    rut_provider::async_ready(
        fut,
        encode_outcome::<Option<RutBytesHandle>>(http_stream_next(s)),
    );
    Ok(())
}
fn sync_only(_fut: u32, _bytes: &[u8]) -> Result<(), Trap> {
    Err(Trap::new(TrapKind::Invalid, "sync row called async"))
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
fn call_send_async_p3(_token: u32, bytes: Vec<u8>) -> rut_provider::P3AsyncFuture {
    Box::pin(async move {
        let mut cur = Cursor::from_vec(bytes);
        let decoded = (|| -> Result<RowOutcome<Opaque>, Trap> {
            let c = <Opaque as Wire>::decode(&mut cur)?;
            let method = <RutStringHandle as Wire>::decode(&mut cur)?;
            let url = <RutStringHandle as Wire>::decode(&mut cur)?;
            let headers = <RutStringHandle as Wire>::decode(&mut cur)?;
            let body = <RutBytesHandle as Wire>::decode(&mut cur)?;
            cur.finish()?;
            Ok(http_send(c, method, url, headers, body))
        })();
        encode_outcome::<Opaque>(match decoded {
            Ok(outcome) => outcome,
            Err(trap) => RowOutcome::Failed(trap),
        })
    })
}
#[cfg(all(target_os = "wasi", target_env = "p3"))]
fn call_body_async_p3(_token: u32, bytes: Vec<u8>) -> rut_provider::P3AsyncFuture {
    Box::pin(async move {
        let mut cur = Cursor::from_vec(bytes);
        let decoded = (|| -> Result<RowOutcome<RutBytesHandle>, Trap> {
            let r = <Opaque as Wire>::decode(&mut cur)?;
            cur.finish()?;
            Ok(http_body(r))
        })();
        encode_outcome::<RutBytesHandle>(match decoded {
            Ok(outcome) => outcome,
            Err(trap) => RowOutcome::Failed(trap),
        })
    })
}
#[cfg(all(target_os = "wasi", target_env = "p3"))]
fn call_stream_async_p3(_token: u32, bytes: Vec<u8>) -> rut_provider::P3AsyncFuture {
    Box::pin(async move {
        let mut cur = Cursor::from_vec(bytes);
        let decoded = (|| -> Result<RowOutcome<Option<RutBytesHandle>>, Trap> {
            let s = <Opaque as Wire>::decode(&mut cur)?;
            cur.finish()?;
            Ok(http_stream_next(s))
        })();
        encode_outcome::<Option<RutBytesHandle>>(match decoded {
            Ok(outcome) => outcome,
            Err(trap) => RowOutcome::Failed(trap),
        })
    })
}
fn opt_bytes_shape() -> Shape {
    Shape::opt(Shape::elem(TY_BYTES))
}
fn opt_str_shape() -> Shape {
    Shape::opt(Shape::elem(TY_STRING))
}

provider!(
    package = "http_fixture",
    rows = [
        RowDef {
            module: "net/index.rut",
            leaf: "http_send",
            type_params: 0,
            is_async: true,
            params_shape: || vec![
                Shape::elem(TY_OPAQUE),
                Shape::elem(TY_STRING),
                Shape::elem(TY_STRING),
                Shape::elem(TY_STRING),
                Shape::elem(TY_BYTES),
            ],
            ret_shape: || Shape::elem(TY_OPAQUE),
            call_sync: call_send_sync,
            call_async: call_send_async,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: call_send_async_p3,
        },
        RowDef {
            module: "net/index.rut",
            leaf: "http_status",
            type_params: 0,
            is_async: false,
            params_shape: || vec![Shape::elem(TY_OPAQUE)],
            ret_shape: || Shape::elem(TY_INT32),
            call_sync: call_status,
            call_async: sync_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        RowDef {
            module: "net/index.rut",
            leaf: "http_err",
            type_params: 0,
            is_async: false,
            params_shape: || vec![Shape::elem(TY_OPAQUE)],
            ret_shape: opt_str_shape,
            call_sync: |b| call_sync_opt(b, http_err),
            call_async: sync_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        RowDef {
            module: "net/index.rut",
            leaf: "http_read_err",
            type_params: 0,
            is_async: false,
            params_shape: || vec![Shape::elem(TY_OPAQUE)],
            ret_shape: opt_str_shape,
            call_sync: |b| call_sync_opt(b, http_read_err),
            call_async: sync_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        RowDef {
            module: "net/index.rut",
            leaf: "http_resp_stream",
            type_params: 0,
            is_async: false,
            params_shape: || vec![Shape::elem(TY_OPAQUE)],
            ret_shape: || Shape::elem(TY_OPAQUE),
            call_sync: call_resp_stream,
            call_async: sync_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        RowDef {
            module: "stream/index.rut",
            leaf: "http_body",
            type_params: 0,
            is_async: true,
            params_shape: || vec![Shape::elem(TY_OPAQUE)],
            ret_shape: || Shape::elem(TY_BYTES),
            call_sync: call_body_sync,
            call_async: call_body_async,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: call_body_async_p3,
        },
        RowDef {
            module: "stream/index.rut",
            leaf: "http_stream_next",
            type_params: 0,
            is_async: true,
            params_shape: || vec![Shape::elem(TY_OPAQUE)],
            ret_shape: opt_bytes_shape,
            call_sync: call_stream_sync,
            call_async: call_stream_async,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: call_stream_async_p3,
        },
        sync_row!(module = "index.rut", fixture_request: (string) -> string),
        sync_row!(module = "index.rut", fixture_calls: (string) -> int32),
    ]
);
