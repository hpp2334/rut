//! The `http` provider: package-local implementation of the seven `http`
//! host rows. WASI 0.3 component builds implement `wasi:http` through the
//! `wasip3` bindings; web-wasm builds implement the declared `browser:fetch`
//! capability imports. No static backend injection or `pkg*` door exists.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

#[cfg(not(all(target_os = "wasi", target_env = "p3")))]
use rut_provider::AsyncPoll;
use rut_provider::{
    async_row, encode_outcome, opaque, provider, sync_row, Cursor, Opaque, RowDef, RowOutcome,
    RutBytesHandle, RutStringHandle, Shape, Trap, TrapKind, Wire, TY_BYTES, TY_OPAQUE, TY_STRING,
};

#[cfg(all(target_os = "wasi", target_env = "p3"))]
use wasip3::wit_bindgen::rt::async_support::{
    FutureReader, FutureWriter, StreamReader, StreamResult,
};

#[derive(Default)]
struct ResponseState {
    status: i32,
    err: Option<String>,
    read_err: Option<String>,
    #[cfg(not(all(target_os = "wasi", target_env = "p3")))]
    body: Vec<u8>,
    body_taken: bool,
    stream_minted: bool,
    #[cfg(all(target_os = "wasi", target_env = "p3"))]
    incoming: Option<Incoming>,
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
struct Incoming {
    stream: Option<StreamReader<u8>>,
    trailers: Option<
        FutureReader<Result<Option<wasip3::http::types::Trailers>, wasip3::http::types::ErrorCode>>,
    >,
    _result: Option<FutureWriter<Result<(), wasip3::http::types::ErrorCode>>>,
}

#[derive(Clone)]
struct StreamState {
    resp: u32,
    #[cfg(not(all(target_os = "wasi", target_env = "p3")))]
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
    #[cfg(all(target_os = "wasi", target_env = "p3"))]
    let _ = body;
    let st = ResponseState {
        status,
        err,
        #[cfg(not(all(target_os = "wasi", target_env = "p3")))]
        body,
        ..Default::default()
    };
    responses().lock().unwrap().insert(h.local(), st);
    h
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
fn new_response_with_stream(
    status: i32,
    stream: StreamReader<u8>,
    trailers: FutureReader<
        Result<Option<wasip3::http::types::Trailers>, wasip3::http::types::ErrorCode>,
    >,
    result: FutureWriter<Result<(), wasip3::http::types::ErrorCode>>,
) -> Opaque {
    let h = opaque();
    let st = ResponseState {
        status,
        incoming: Some(Incoming {
            stream: Some(stream),
            trailers: Some(trailers),
            _result: Some(result),
        }),
        ..Default::default()
    };
    responses().lock().unwrap().insert(h.local(), st);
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
            #[cfg(not(all(target_os = "wasi", target_env = "p3")))]
            pos: 0,
            finished: dead,
        },
    );
    h
}

#[cfg(not(all(target_os = "wasi", target_env = "p3")))]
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

#[cfg(not(all(target_os = "wasi", target_env = "p3")))]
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

#[cfg(all(target_os = "wasi", target_env = "p3"))]
fn set_read_error(r: Opaque, msg: String) {
    let mut map = responses().lock().unwrap();
    if let Some(st) = map.get_mut(&r.local()) {
        if st.read_err.is_none() {
            st.read_err = Some(msg);
        }
    }
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
fn mark_stream_finished(s: Opaque) -> Option<u32> {
    let mut streams_map = streams().lock().unwrap();
    let sm = streams_map.get_mut(&s.local())?;
    sm.finished = true;
    Some(sm.resp)
}

// ---- WASI 0.3 wasi:http lane --------------------------------------------

#[cfg(all(target_os = "wasi", target_env = "p3"))]
fn parse_url(url: &str) -> Result<(wasip3::http::types::Scheme, String, String), String> {
    use wasip3::http::types::Scheme;
    let Some((scheme_s, rest)) = url.split_once("://") else {
        return Err(format!("bad url `{url}`: missing scheme"));
    };
    if scheme_s.is_empty() {
        return Err(format!("bad url `{url}`: empty scheme"));
    }
    let scheme = match scheme_s {
        "http" => Scheme::Http,
        "https" => Scheme::Https,
        other => Scheme::Other(other.to_string()),
    };
    let (authority, path) = match rest.find(['/', '?']) {
        Some(0) => {
            return Err(format!("bad url `{url}`: missing authority"));
        }
        Some(at) if rest.as_bytes()[at] == b'?' => {
            (rest[..at].to_string(), format!("/{}", &rest[at..]))
        }
        Some(at) => (rest[..at].to_string(), rest[at..].to_string()),
        None => (rest.to_string(), "/".to_string()),
    };
    if authority.is_empty() {
        return Err(format!("bad url `{url}`: missing authority"));
    }
    Ok((scheme, authority, path))
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
fn wasi_method(method: &str) -> Result<wasip3::http::types::Method, ()> {
    use wasip3::http::types::Method;
    let upper = method.to_ascii_uppercase();
    let parsed = match upper.as_str() {
        "GET" => Method::Get,
        "HEAD" => Method::Head,
        "POST" => Method::Post,
        "PUT" => Method::Put,
        "DELETE" => Method::Delete,
        "CONNECT" => Method::Connect,
        "OPTIONS" => Method::Options,
        "TRACE" => Method::Trace,
        "PATCH" => Method::Patch,
        _ => Method::Other(method.to_string()),
    };
    if matches!(parsed, Method::Other(_)) && method.is_empty() {
        return Err(());
    }
    Ok(parsed)
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
async fn send_wasi(
    method: RutStringHandle,
    url: RutStringHandle,
    headers: RutStringHandle,
    body: RutBytesHandle,
) -> RowOutcome<Opaque> {
    use wasip3::http::types::{ErrorCode, Fields, Request, Response, Trailers};

    let fail = |msg: String| RowOutcome::Ok(new_response(0, Vec::new(), Some(msg), false));

    let (scheme, authority, path) = match parse_url(url.as_str()) {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    let method = match wasi_method(method.as_str()) {
        Ok(m) => m,
        Err(()) => return fail(format!("bad method `{}`", method.as_str())),
    };

    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for line in headers.as_str().split('\n') {
        if line.trim().is_empty() {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            return fail(format!("bad header line `{line}` (want `Name: value`)"));
        };
        entries.push((name.trim().to_string(), value.trim().as_bytes().to_vec()));
    }
    let fields = match Fields::from_list(&entries) {
        Ok(f) => f,
        Err(e) => return fail(format!("bad headers: {e:?}")),
    };

    let (contents, trailers_reader) = if body.is_empty() {
        let (trailers_writer, trailers_reader) =
            wasip3::wit_future::new::<Result<Option<Trailers>, ErrorCode>>(|| Ok(None));
        drop(trailers_writer);
        (None, trailers_reader)
    } else {
        let body = body.to_vec();
        let (mut stream_writer, stream_reader) = wasip3::wit_stream::new::<u8>();
        let (trailers_writer, trailers_reader) =
            wasip3::wit_future::new::<Result<Option<Trailers>, ErrorCode>>(|| Ok(None));
        wasip3::wit_bindgen::spawn_local(async move {
            let leftover = stream_writer.write_all(body).await;
            drop(stream_writer);
            drop(leftover);
            let _ = trailers_writer.write(Ok(None)).await;
        });
        (Some(stream_reader), trailers_reader)
    };

    let (req, _req_result) = Request::new(fields, contents, trailers_reader, None);
    if req.set_method(&method).is_err() {
        return fail(format!("bad method `{method:?}`"));
    }
    if req.set_scheme(Some(&scheme)).is_err() {
        return fail(format!("bad url `{}`: invalid scheme", url.as_str()));
    }
    if req.set_authority(Some(&authority)).is_err() {
        return fail(format!("bad url `{}`: invalid authority", url.as_str()));
    }
    if req.set_path_with_query(Some(&path)).is_err() {
        return fail(format!("bad url `{}`: invalid path", url.as_str()));
    }

    let resp = match wasip3::http::client::send(req).await {
        Ok(r) => r,
        Err(e) => return fail(e.to_string()),
    };
    let status = resp.get_status_code() as i32;
    let (result_writer, result_reader) =
        wasip3::wit_future::new::<Result<(), ErrorCode>>(|| Ok(()));
    let (stream, trailers) = Response::consume_body(resp, result_reader);
    RowOutcome::Ok(new_response_with_stream(
        status,
        stream,
        trailers,
        result_writer,
    ))
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
pub async fn http_send(
    _c: Opaque,
    method: RutStringHandle,
    url: RutStringHandle,
    headers: RutStringHandle,
    body: RutBytesHandle,
) -> RowOutcome<Opaque> {
    send_wasi(method, url, headers, body).await
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
pub async fn http_body(r: Opaque) -> RowOutcome<RutBytesHandle> {
    let incoming = {
        let mut map = responses().lock().unwrap();
        match map.get_mut(&r.local()) {
            Some(st) => {
                if st.err.is_some() || st.body_taken || st.stream_minted {
                    st.body_taken = true;
                    None
                } else {
                    st.body_taken = true;
                    st.incoming.take()
                }
            }
            None => None,
        }
    };
    let Some(mut incoming) = incoming else {
        return RowOutcome::Ok(RutBytesHandle::from(Vec::new()));
    };
    let mut out = Vec::new();
    let mut read_err = None;
    if let Some(mut stream) = incoming.stream.take() {
        loop {
            let (status, buf) = stream.read(Vec::with_capacity(4096)).await;
            match status {
                StreamResult::Complete(n) => {
                    out.extend_from_slice(&buf);
                    if n == 0 {
                        break;
                    }
                }
                StreamResult::Dropped => break,
                StreamResult::Cancelled => {}
            }
        }
    }
    if let Some(trailers) = incoming.trailers.take() {
        if let Err(e) = trailers.await {
            read_err = Some(e.to_string());
        }
    }
    if let Some(msg) = read_err {
        set_read_error(r, msg);
    }
    RowOutcome::Ok(RutBytesHandle::from(out))
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
async fn http_stream_next_p3(s: Opaque) -> RowOutcome<Option<RutBytesHandle>> {
    let resp = {
        let mut streams_map = streams().lock().unwrap();
        match streams_map.get_mut(&s.local()) {
            Some(sm) if !sm.finished => Some(sm.resp),
            _ => None,
        }
    };
    let Some(resp) = resp else {
        return RowOutcome::Ok(None);
    };
    let incoming = {
        let mut map = responses().lock().unwrap();
        match map.get_mut(&resp) {
            Some(st) if st.err.is_none() => st.incoming.take(),
            Some(st) => {
                st.incoming.take();
                None
            }
            None => None,
        }
    };
    let Some(mut incoming) = incoming else {
        mark_stream_finished(s);
        return RowOutcome::Ok(None);
    };
    let mut finished = false;
    let mut chunk = None;
    let mut read_err = None;
    if let Some(stream) = incoming.stream.as_mut() {
        loop {
            let (status, buf) = stream.read(Vec::with_capacity(4096)).await;
            match status {
                StreamResult::Complete(n) if n > 0 => {
                    chunk = Some(RutBytesHandle::from(buf));
                    break;
                }
                StreamResult::Complete(_) => continue,
                StreamResult::Dropped => {
                    finished = true;
                    break;
                }
                StreamResult::Cancelled => continue,
            }
        }
    } else {
        finished = true;
    }
    if finished {
        incoming.stream = None;
        if let Some(trailers) = incoming.trailers.take() {
            if let Err(e) = trailers.await {
                read_err = Some(e.to_string());
            }
        }
        mark_stream_finished(s);
        if let Some(msg) = read_err {
            if let Some(resp) = {
                let streams_map = streams().lock().unwrap();
                streams_map.get(&s.local()).map(|sm| sm.resp)
            } {
                set_read_error(Opaque(resp), msg);
            }
        }
        RowOutcome::Ok(None)
    } else {
        let mut map = responses().lock().unwrap();
        if let Some(st) = map.get_mut(&resp) {
            st.incoming = Some(incoming);
        }
        RowOutcome::Ok(chunk)
    }
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
fn call_stream_async_p3(_token: u32, bytes: Vec<u8>) -> rut_provider::P3AsyncFuture {
    Box::pin(async move {
        let mut cur = Cursor::from_vec(bytes);
        let body = async {
            let s = <Opaque as Wire>::decode(&mut cur)?;
            let out: RowOutcome<Option<RutBytesHandle>> = http_stream_next_p3(s).await;
            Ok::<_, Trap>(out)
        }
        .await;
        match body {
            Ok(out) if cur.finish().is_ok() => encode_outcome::<Option<RutBytesHandle>>(out),
            Ok(_) => encode_outcome::<Option<RutBytesHandle>>(RowOutcome::Failed(Trap::new(
                TrapKind::Invalid,
                "trailing row args",
            ))),
            Err(t) => encode_outcome::<Option<RutBytesHandle>>(RowOutcome::Failed(t)),
        }
    })
}

// ---- web-wasm browser:fetch lane ----------------------------------------

#[cfg(all(
    target_arch = "wasm32",
    not(all(target_os = "wasi", target_env = "p3"))
))]
pub fn http_send(
    _c: Opaque,
    method: RutStringHandle,
    url: RutStringHandle,
    headers: RutStringHandle,
    body: RutBytesHandle,
) -> AsyncPoll<Opaque> {
    use rut_provider::fetch;
    let mut hs = Vec::new();
    for line in headers.as_str().split('\n') {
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
    let id = fetch::start(method.as_str(), url.as_str(), &hs, body.as_slice());
    if id <= 0 {
        return AsyncPoll::Ready(RowOutcome::Ok(new_response(
            0,
            Vec::new(),
            Some(format!("fetch start failed: {id}")),
            false,
        )));
    }
    AsyncPoll::Poll(Box::new(move || poll_http_fetch(id)))
}

#[cfg(all(
    target_arch = "wasm32",
    not(all(target_os = "wasi", target_env = "p3"))
))]
fn poll_http_fetch(id: i32) -> AsyncPoll<Opaque> {
    use rut_provider::fetch::{self, FetchPoll};
    match fetch::poll_fetch(id) {
        FetchPoll::Pending => AsyncPoll::Pending,
        FetchPoll::Response { status, body, .. } => AsyncPoll::Ready(RowOutcome::Ok(new_response(
            status as i32,
            body,
            None,
            true,
        ))),
        FetchPoll::Failed(msg) => AsyncPoll::Ready(RowOutcome::Ok(new_response(
            0,
            Vec::new(),
            Some(msg),
            false,
        ))),
        FetchPoll::Cancelled => AsyncPoll::Ready(RowOutcome::Ok(new_response(
            0,
            Vec::new(),
            Some("fetch cancelled".into()),
            false,
        ))),
        FetchPoll::Invalid => AsyncPoll::Ready(RowOutcome::Ok(new_response(
            0,
            Vec::new(),
            Some("invalid fetch id".into()),
            false,
        ))),
    }
}

#[cfg(all(
    target_arch = "wasm32",
    not(all(target_os = "wasi", target_env = "p3"))
))]
pub fn http_body(r: Opaque) -> AsyncPoll<RutBytesHandle> {
    AsyncPoll::Ready(RowOutcome::Ok(RutBytesHandle::from(take_body(r))))
}

#[cfg(all(
    target_arch = "wasm32",
    not(all(target_os = "wasi", target_env = "p3"))
))]
pub fn http_stream_next(s: Opaque) -> AsyncPoll<Option<RutBytesHandle>> {
    AsyncPoll::Ready(RowOutcome::Ok(next_chunk(s).map(RutBytesHandle::from)))
}

// ---- non-wasm host build (compile-only stub; NOT a provider lane) ----
//
// Host builds of this workspace member only need to compile for
// `cargo check`/`clippy --workspace`: no manifest row declares a native
// artifact, and provider build only compiles wasm32 wasi/web rows.

#[cfg(not(target_arch = "wasm32"))]
pub fn http_send(
    _c: Opaque,
    _method: RutStringHandle,
    _url: RutStringHandle,
    _headers: RutStringHandle,
    _body: RutBytesHandle,
) -> AsyncPoll<Opaque> {
    AsyncPoll::Ready(RowOutcome::Ok(new_response(
        0,
        Vec::new(),
        Some("http provider requires wasm32-wasip3 or wasm32-unknown-unknown".into()),
        false,
    )))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn http_body(r: Opaque) -> AsyncPoll<RutBytesHandle> {
    AsyncPoll::Ready(RowOutcome::Ok(RutBytesHandle::from(take_body(r))))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn http_stream_next(s: Opaque) -> AsyncPoll<Option<RutBytesHandle>> {
    AsyncPoll::Ready(RowOutcome::Ok(next_chunk(s).map(RutBytesHandle::from)))
}

// ---- shared sync rows ---------------------------------------------------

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

#[cfg(not(all(target_os = "wasi", target_env = "p3")))]
fn async_reply<T: Wire + 'static>(fut: u32, out: AsyncPoll<T>) {
    match out {
        AsyncPoll::Ready(o) => rut_provider::async_ready(fut, encode_outcome::<T>(o)),
        AsyncPoll::Pending => {}
        AsyncPoll::PendingUnwakeable => rut_provider::async_pending_unwakeable(fut),
        AsyncPoll::Poll(cont) => rut_provider::async_polling(fut, cont),
    }
}

fn call_opt_str(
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

const fn opt_bytes_shape() -> Shape {
    Shape::opt(Shape::elem(TY_BYTES))
}

fn call_stream_sync(_bytes: &[u8]) -> rut_provider::RowCallResult {
    encode_outcome::<Option<RutBytesHandle>>(RowOutcome::Failed(Trap::new(
        TrapKind::Invalid,
        "async row called sync",
    )))
}

fn call_send_sync(_bytes: &[u8]) -> rut_provider::RowCallResult {
    encode_outcome::<Opaque>(RowOutcome::Failed(Trap::new(
        TrapKind::Invalid,
        "async row called sync",
    )))
}

fn call_send_async(fut: u32, bytes: &[u8]) -> Result<(), Trap> {
    #[cfg(not(all(target_os = "wasi", target_env = "p3")))]
    {
        let mut cur = Cursor::new(bytes);
        let c = <Opaque as Wire>::decode(&mut cur)?;
        let method = <RutStringHandle as Wire>::decode(&mut cur)?;
        let url = <RutStringHandle as Wire>::decode(&mut cur)?;
        let headers = <RutStringHandle as Wire>::decode(&mut cur)?;
        let body = <RutBytesHandle as Wire>::decode(&mut cur)?;
        if cur.finish().is_err() {
            return Err(Trap::new(TrapKind::Invalid, "trailing row args"));
        }
        async_reply(fut, http_send(c, method, url, headers, body));
        Ok(())
    }
    #[cfg(all(target_os = "wasi", target_env = "p3"))]
    {
        let _ = (fut, bytes);
        Err(Trap::new(
            TrapKind::Invalid,
            "core async dispatch unavailable on component lane",
        ))
    }
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
fn call_send_async_p3(_token: u32, bytes: Vec<u8>) -> rut_provider::P3AsyncFuture {
    Box::pin(async move {
        let mut cur = Cursor::from_vec(bytes);
        let body = async {
            let c = <Opaque as Wire>::decode(&mut cur)?;
            let method = <RutStringHandle as Wire>::decode(&mut cur)?;
            let url = <RutStringHandle as Wire>::decode(&mut cur)?;
            let headers = <RutStringHandle as Wire>::decode(&mut cur)?;
            let body = <RutBytesHandle as Wire>::decode(&mut cur)?;
            if cur.finish().is_err() {
                return Err(Trap::new(TrapKind::Invalid, "trailing row args"));
            }
            Ok::<_, Trap>(http_send(c, method, url, headers, body).await)
        }
        .await;
        match body {
            Ok(out) => encode_outcome::<Opaque>(out),
            Err(t) => encode_outcome::<Opaque>(RowOutcome::Failed(t)),
        }
    })
}

fn call_stream_async(fut: u32, bytes: &[u8]) -> Result<(), Trap> {
    #[cfg(not(all(target_os = "wasi", target_env = "p3")))]
    {
        let mut cur = Cursor::new(bytes);
        let s = <Opaque as Wire>::decode(&mut cur)?;
        if cur.finish().is_err() {
            return Err(Trap::new(TrapKind::Invalid, "trailing row args"));
        }
        async_reply(fut, http_stream_next(s));
        Ok(())
    }
    #[cfg(all(target_os = "wasi", target_env = "p3"))]
    {
        let _ = (fut, bytes);
        Err(Trap::new(
            TrapKind::Invalid,
            "core async dispatch unavailable on component lane",
        ))
    }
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
        sync_row!(module = "net/index.rut", http_status: (opaque) -> int32),
        RowDef {
            module: "net/index.rut",
            leaf: "http_err",
            type_params: 0,
            is_async: false,
            params_shape: || vec![Shape::elem(TY_OPAQUE)],
            ret_shape: || Shape::opt(Shape::elem(TY_STRING)),
            call_sync: |bytes| call_opt_str(bytes, http_err),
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
            ret_shape: || Shape::opt(Shape::elem(TY_STRING)),
            call_sync: |bytes| call_opt_str(bytes, http_read_err),
            call_async: sync_only,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: rut_provider::component::not_async_row,
        },
        sync_row!(module = "net/index.rut", http_resp_stream: (opaque) -> opaque),
        async_row!(module = "stream/index.rut", http_body: (opaque) -> bytes),
        RowDef {
            module: "stream/index.rut",
            leaf: "http_stream_next",
            type_params: 0,
            is_async: true,
            params_shape: || vec![Shape::elem(TY_OPAQUE)],
            ret_shape: || opt_bytes_shape(),
            call_sync: call_stream_sync,
            call_async: call_stream_async,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: call_stream_async_p3,
        },
    ]
);
