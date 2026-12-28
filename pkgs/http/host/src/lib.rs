//! The `http` provider: package-local implementation of the seven `http`
//! host rows. Native builds implement an async blocking reqwest transport;
//! web-wasm builds implement the declared `browser:fetch` capability imports.
//! No static backend injection or `pkg*` door exists.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use rut_abi::shape::TY_I32;
#[cfg(not(target_arch = "wasm32"))]
use rut_provider::resolve_async;
use rut_provider::{
    encode_outcome, opaque, provider, AsyncPoll, Cursor, Opaque, RowDef, RowOutcome, Shape, Trap,
    TrapKind, Wire, TY_BYTES, TY_OPAQUE, TY_STR,
};

#[derive(Default)]
struct ResponseState {
    status: i32,
    err: Option<String>,
    read_err: Option<String>,
    body: Vec<u8>,
    body_taken: bool,
    stream_minted: bool,
}

#[derive(Clone)]
struct StreamState {
    resp: u32,
    pos: usize,
    finished: bool,
}

fn responses() -> &'static Mutex<BTreeMap<u32, ResponseState>> {
    static MAP: OnceLock<Mutex<BTreeMap<u32, ResponseState>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn streams() -> &'static Mutex<BTreeMap<u32, StreamState>> {
    static MAP: OnceLock<Mutex<BTreeMap<u32, StreamState>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn new_response(status: i32, body: Vec<u8>, err: Option<String>, _chunked: bool) -> Opaque {
    let h = opaque();
    responses().lock().unwrap().insert(
        h.local(),
        ResponseState {
            status,
            err,
            read_err: None,
            body,
            body_taken: false,
            stream_minted: false,
        },
    );
    h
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
    let mut map = responses().lock().unwrap();
    let dead = match map.get_mut(&r.local()) {
        Some(st) => {
            if st.body_taken || st.stream_minted {
                true
            } else {
                st.stream_minted = true;
                false
            }
        }
        None => true,
    };
    drop(map);
    let h = opaque();
    streams().lock().unwrap().insert(
        h.local(),
        StreamState {
            resp: r.local(),
            pos: 0,
            finished: dead,
        },
    );
    h
}

fn take_body(r: Opaque) -> Vec<u8> {
    let mut map = responses().lock().unwrap();
    match map.get_mut(&r.local()) {
        Some(st) => {
            if st.err.is_some() || st.body_taken || st.stream_minted {
                st.body_taken = true;
                Vec::new()
            } else {
                st.body_taken = true;
                std::mem::take(&mut st.body)
            }
        }
        None => Vec::new(),
    }
}

fn next_chunk(s: Opaque) -> Option<Vec<u8>> {
    let mut streams_map = streams().lock().unwrap();
    let stream = streams_map.get_mut(&s.local())?;
    if stream.finished {
        return None;
    }
    let resp = stream.resp;
    let pos = stream.pos;
    let step = 4usize;
    drop(streams_map);
    let mut map = responses().lock().unwrap();
    let st = map.get_mut(&resp)?;
    if st.err.is_some() || pos >= st.body.len() {
        streams_map = streams().lock().unwrap();
        if let Some(sm) = streams_map.get_mut(&s.local()) {
            sm.finished = true;
        }
        return None;
    }
    let total = st.body.len();
    let end = (pos + step).min(total);
    let chunk = st.body[pos..end].to_vec();
    drop(map);
    let mut streams_map = streams().lock().unwrap();
    if let Some(sm) = streams_map.get_mut(&s.local()) {
        sm.pos = end;
        if end >= total {
            sm.finished = true;
        }
    }
    Some(chunk)
}

// ---- native reqwest lane ------------------------------------------------

#[cfg(not(target_arch = "wasm32"))]
fn send_native(method: String, url: String, headers: String, body: Vec<u8>) -> RowOutcome<Opaque> {
    let client = match reqwest::blocking::Client::builder()
        .user_agent("rut-http/0.1")
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return RowOutcome::Ok(new_response(0, Vec::new(), Some(e.to_string()), false));
        }
    };
    let m = match reqwest::Method::from_bytes(method.as_bytes()) {
        Ok(m) => m,
        Err(e) => {
            return RowOutcome::Ok(new_response(
                0,
                Vec::new(),
                Some(format!("bad method `{method}`: {e}")),
                false,
            ));
        }
    };
    let mut rq = client.request(m, &url);
    for line in headers.split('\n') {
        if line.trim().is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            return RowOutcome::Ok(new_response(
                0,
                Vec::new(),
                Some(format!("bad header line `{line}` (want `Name: value`)")),
                false,
            ));
        };
        rq = rq.header(name.trim(), value.trim());
    }
    if !body.is_empty() {
        rq = rq.body(body);
    }
    let resp = match rq.send() {
        Ok(r) => r,
        Err(e) => {
            return RowOutcome::Ok(new_response(0, Vec::new(), Some(e.to_string()), false));
        }
    };
    let status = resp.status().as_u16() as i32;
    match resp.bytes() {
        Ok(bytes) => RowOutcome::Ok(new_response(status, bytes.to_vec(), None, true)),
        Err(e) => RowOutcome::Ok(new_response(0, Vec::new(), Some(e.to_string()), false)),
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn http_send(
    _c: Opaque,
    method: String,
    url: String,
    headers: String,
    body: Vec<u8>,
) -> AsyncPoll<Opaque> {
    let fut = rut_provider::current_fut_id();
    std::thread::spawn(move || {
        let outcome = send_native(method, url, headers, body);
        match outcome {
            RowOutcome::Ok(h) => {
                let _ = resolve_async(fut, RowOutcome::Ok(h));
            }
            RowOutcome::Failed(t) => {
                let _ = resolve_async::<Opaque>(fut, RowOutcome::Failed(t));
            }
            RowOutcome::Cancelled => {
                let _ = resolve_async::<Opaque>(fut, RowOutcome::Cancelled);
            }
        }
    });
    AsyncPoll::Pending
}

// ---- web-wasm browser:fetch lane ---------------------------------------

#[cfg(target_arch = "wasm32")]
pub fn http_send(
    _c: Opaque,
    method: String,
    url: String,
    headers: String,
    body: Vec<u8>,
) -> AsyncPoll<Opaque> {
    use rut_provider::fetch;
    let mut hs = Vec::new();
    for line in headers.split('\n') {
        if line.trim().is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            return AsyncPoll::Ready(RowOutcome::Ok(new_response(
                0,
                Vec::new(),
                Some(format!("bad header line `{line}` (want `Name: value`)")),
                false,
            )));
        };
        hs.push((name.trim().to_string(), value.trim().to_string()));
    }
    let id = fetch::start(&method, &url, &hs, &body);
    if id <= 0 {
        return AsyncPoll::Ready(RowOutcome::Ok(new_response(
            0,
            Vec::new(),
            Some(format!("fetch start failed: {id}")),
            false,
        )));
    }
    let st = fetch::status(id);
    if st == fetch::RutFetchStatus::Ready.as_i32() {
        let len = fetch::result_len(id);
        if len < 0 {
            return AsyncPoll::Ready(RowOutcome::Ok(new_response(
                0,
                Vec::new(),
                Some("fetch result_len invalid".into()),
                false,
            )));
        }
        let mut buf = vec![0u8; len as usize];
        let take = fetch::take(id, &mut buf);
        if take == fetch::RutFetchTakeStatus::Ok.as_i32() {
            match fetch::decode_response(&buf) {
                Some(resp) => {
                    return AsyncPoll::Ready(RowOutcome::Ok(new_response(
                        resp.status as i32,
                        resp.body,
                        None,
                        true,
                    )));
                }
                None => {
                    return AsyncPoll::Ready(RowOutcome::Ok(new_response(
                        0,
                        Vec::new(),
                        Some("malformed fetch response packet".into()),
                        false,
                    )));
                }
            }
        }
    }
    if st < 0 {
        return AsyncPoll::Ready(RowOutcome::Ok(new_response(
            0,
            Vec::new(),
            Some("invalid fetch id".into()),
            false,
        )));
    }
    // Pending fetch: the provider ABI's async row remains pending; the
    // browser capability host's promise drives the next turn.
    AsyncPoll::Pending
}

pub fn http_status(r: Opaque) -> RowOutcome<i32> {
    RowOutcome::Ok(status_of(r))
}

pub fn http_err(r: Opaque) -> RowOutcome<Option<String>> {
    RowOutcome::Ok(err_of(r))
}

pub fn http_read_err(r: Opaque) -> RowOutcome<Option<String>> {
    RowOutcome::Ok(read_err_of(r))
}

pub fn http_resp_stream(r: Opaque) -> RowOutcome<Opaque> {
    RowOutcome::Ok(mint_stream(r))
}

pub fn http_body(r: Opaque) -> RowOutcome<Vec<u8>> {
    RowOutcome::Ok(take_body(r))
}

pub fn http_stream_next(s: Opaque) -> RowOutcome<Option<Vec<u8>>> {
    RowOutcome::Ok(next_chunk(s))
}

fn async_reply<T: Wire>(fut: u32, out: AsyncPoll<T>) {
    match out {
        AsyncPoll::Ready(o) => rut_provider::async_ready(fut, encode_outcome::<T>(o)),
        AsyncPoll::Pending => {}
        AsyncPoll::PendingUnwakeable => rut_provider::async_pending_unwakeable(fut),
    }
}

fn decode_opaque(cur: &mut Cursor<'_>) -> Result<Opaque, Trap> {
    <Opaque as Wire>::decode(cur)
}

fn decode_trailing(cur: &Cursor<'_>) -> Result<(), Trap> {
    cur.finish()
}

fn call_opt_str(
    bytes: &[u8],
    f: fn(Opaque) -> RowOutcome<Option<String>>,
) -> rut_provider::RowCallResult {
    let mut cur = Cursor::new(bytes);
    let Ok(r) = decode_opaque(&mut cur) else {
        return encode_outcome::<Option<String>>(RowOutcome::Failed(Trap::new(
            TrapKind::Invalid,
            "bad args",
        )));
    };
    if decode_trailing(&cur).is_err() {
        return encode_outcome::<Option<String>>(RowOutcome::Failed(Trap::new(
            TrapKind::Invalid,
            "trailing row args",
        )));
    }
    encode_outcome::<Option<String>>(f(r))
}

const fn opt_bytes_shape() -> Shape {
    Shape::opt(Shape::elem(TY_BYTES))
}

fn call_status(bytes: &[u8]) -> rut_provider::RowCallResult {
    let mut cur = Cursor::new(bytes);
    let Ok(r) = decode_opaque(&mut cur) else {
        return encode_outcome::<i32>(RowOutcome::Failed(Trap::new(TrapKind::Invalid, "bad args")));
    };
    if decode_trailing(&cur).is_err() {
        return encode_outcome::<i32>(RowOutcome::Failed(Trap::new(
            TrapKind::Invalid,
            "trailing row args",
        )));
    }
    encode_outcome::<i32>(http_status(r))
}

fn call_resp_stream(bytes: &[u8]) -> rut_provider::RowCallResult {
    let mut cur = Cursor::new(bytes);
    let Ok(r) = decode_opaque(&mut cur) else {
        return encode_outcome::<Opaque>(RowOutcome::Failed(Trap::new(
            TrapKind::Invalid,
            "bad args",
        )));
    };
    if decode_trailing(&cur).is_err() {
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
    let c = decode_opaque(&mut cur)?;
    let method = <String as Wire>::decode(&mut cur)?;
    let url = <String as Wire>::decode(&mut cur)?;
    let headers = <String as Wire>::decode(&mut cur)?;
    let body = <Vec<u8> as Wire>::decode(&mut cur)?;
    if decode_trailing(&cur).is_err() {
        return Err(Trap::new(TrapKind::Invalid, "trailing row args"));
    }
    async_reply(fut, http_send(c, method, url, headers, body));
    Ok(())
}

fn call_body_sync(_bytes: &[u8]) -> rut_provider::RowCallResult {
    encode_outcome::<Vec<u8>>(RowOutcome::Failed(Trap::new(
        TrapKind::Invalid,
        "async row called sync",
    )))
}

fn call_body_async(fut: u32, bytes: &[u8]) -> Result<(), Trap> {
    let mut cur = Cursor::new(bytes);
    let r = decode_opaque(&mut cur)?;
    if decode_trailing(&cur).is_err() {
        return Err(Trap::new(TrapKind::Invalid, "trailing row args"));
    }
    async_reply(fut, AsyncPoll::Ready(http_body(r)));
    Ok(())
}

fn call_stream_sync(_bytes: &[u8]) -> rut_provider::RowCallResult {
    encode_outcome::<Option<Vec<u8>>>(RowOutcome::Failed(Trap::new(
        TrapKind::Invalid,
        "async row called sync",
    )))
}

fn call_stream_async(fut: u32, bytes: &[u8]) -> Result<(), Trap> {
    let mut cur = Cursor::new(bytes);
    let s = decode_opaque(&mut cur)?;
    if decode_trailing(&cur).is_err() {
        return Err(Trap::new(TrapKind::Invalid, "trailing row args"));
    }
    async_reply(fut, AsyncPoll::Ready(http_stream_next(s)));
    Ok(())
}

fn sync_only(_fut: u32, _bytes: &[u8]) -> Result<(), Trap> {
    Err(Trap::new(TrapKind::Invalid, "sync row called async"))
}

provider!(
    package = "http",
    rows = [
        RowDef {
            module: "net/index.rut",
            leaf: "http_send",
            type_params: 0,
            is_async: true,
            params_shape: || vec![
                Shape::elem(TY_OPAQUE),
                Shape::elem(TY_STR),
                Shape::elem(TY_STR),
                Shape::elem(TY_STR),
                Shape::elem(TY_BYTES),
            ],
            ret_shape: || Shape::elem(TY_OPAQUE),
            call_sync: call_send_sync,
            call_async: call_send_async,
        },
        RowDef {
            module: "net/index.rut",
            leaf: "http_status",
            type_params: 0,
            is_async: false,
            params_shape: || vec![Shape::elem(TY_OPAQUE)],
            ret_shape: || Shape::elem(TY_I32),
            call_sync: call_status,
            call_async: sync_only,
        },
        RowDef {
            module: "net/index.rut",
            leaf: "http_err",
            type_params: 0,
            is_async: false,
            params_shape: || vec![Shape::elem(TY_OPAQUE)],
            ret_shape: || Shape::opt(Shape::elem(TY_STR)),
            call_sync: |bytes| call_opt_str(bytes, http_err),
            call_async: sync_only,
        },
        RowDef {
            module: "net/index.rut",
            leaf: "http_read_err",
            type_params: 0,
            is_async: false,
            params_shape: || vec![Shape::elem(TY_OPAQUE)],
            ret_shape: || Shape::opt(Shape::elem(TY_STR)),
            call_sync: |bytes| call_opt_str(bytes, http_read_err),
            call_async: sync_only,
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
        },
        RowDef {
            module: "stream/index.rut",
            leaf: "http_stream_next",
            type_params: 0,
            is_async: true,
            params_shape: || vec![Shape::elem(TY_OPAQUE)],
            ret_shape: || opt_bytes_shape(),
            call_sync: call_stream_sync,
            call_async: call_stream_async,
        },
    ]
);
