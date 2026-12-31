//! The wire — url bytes over HTTP, install's fetcher. [`HttpRemote`]
//! is THE WIRE and nothing else: a miss GETs on a private worker
//! thread and hands the bytes back under hard timeouts (10 s connect,
//! 60 s whole-request) — a stalled host fails loudly, never hangs. It
//! caches nothing: the store's publish is install's verify-then-rename
//! (through the depot), never a side effect of a fetch. There is no
//! bytes seam and no default home: the closed world is a primed
//! [`MemDepot`](crate::MemDepot), and the conventional embedder depot
//! is `FileDepot::at(&mut fs, &rut_native::rut_home_key()?)`. The `http`
//! feature (default on) arms the wire; without it the door errors
//! loudly.

use crate::error::RemoteError;

/// The fetch cap: a bundle beyond this is refused without buffering
/// it (the content-length is honored when present; the buffered length
/// is checked regardless). Wire-lane only: without the `http` feature
/// nothing fetches, so the cap has no caller.
#[cfg(feature = "http")]
const MAX_FETCH_BYTES: usize = 256 * 1024 * 1024;

/// The wire's reply: the status and response body bytes — status is for
/// the caller's protocol (a public metadata probe reads 200/404, a
/// publish PUT reads 201/200/409), never pre-judged here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpReply {
    pub status: u16,
    pub body: Vec<u8>,
}

/// The wire: `get_bytes` is install's fetcher — the bare GET, the
/// transport only. It never writes anywhere (the store's publish is
/// install's verify-then-rename through the depot), and it has no
/// cache to consult — the depot (`FileDepot`/`MemDepot`) is where dep
/// bytes are held, not here.
pub struct HttpRemote {
    #[cfg(feature = "http")]
    client: reqwest::Client,
}

impl HttpRemote {
    /// The wire, armed — every miss GETs (redirects on, loud status
    /// errors, the size cap) under hard timeouts. The ONLY flavor:
    /// the remote is the wire alone.
    pub fn online() -> Self {
        HttpRemote {
            #[cfg(feature = "http")]
            client: wired_client(),
        }
    }

    /// The bare GET — redirects on, loud status errors, the size cap,
    /// the hard timeouts (10 s connect, 60 s whole-request), run to
    /// completion on a private worker thread. The lane that
    /// verify-then-publishes (the global store's `rut install`) calls
    /// this — a blind cache write would publish bytes no pin has
    /// vouched for.
    #[cfg(feature = "http")]
    pub fn get_bytes(&self, url: &str) -> Result<Vec<u8>, RemoteError> {
        let url = url.to_string();
        let client = self.client.clone();
        let joined_url = url.clone();
        // one thread, one request: executor-agnosticism (the caller is
        // a sync CLI lane); sequential misses = sequential requests —
        // install's fetch is sequential by law
        let handle = std::thread::Builder::new()
            .name("rut-http".into())
            .spawn(move || {
                let rt = tokio::runtime::Runtime::new()
                    .map_err(|e| RemoteError::new(format!("{url}: {e}")))?;
                rt.block_on(async move {
                    // GET (redirects on by default), loud status errors
                    let resp = client
                        .get(&url)
                        .send()
                        .await
                        .map_err(|e| RemoteError::new(format!("{url}: {e}")))?;
                    let resp = resp
                        .error_for_status()
                        .map_err(|e| RemoteError::new(format!("{url}: {e}")))?;
                    if let Some(len) = resp.content_length() {
                        if len as usize > MAX_FETCH_BYTES {
                            return Err(RemoteError::new(format!(
                                "{url}: {len} bytes exceeds the fetch cap ({MAX_FETCH_BYTES})"
                            )));
                        }
                    }
                    let bytes = resp
                        .bytes()
                        .await
                        .map_err(|e| RemoteError::new(format!("{url}: {e}")))?
                        .to_vec();
                    if bytes.len() > MAX_FETCH_BYTES {
                        return Err(RemoteError::new(format!(
                            "{url}: {} bytes exceeds the fetch cap ({MAX_FETCH_BYTES})",
                            bytes.len()
                        )));
                    }
                    Ok(bytes)
                })
            })
            .map_err(|e| {
                RemoteError::new(format!("{joined_url}: cannot spawn the fetch thread: {e}"))
            })?;
        match handle.join() {
            Ok(r) => r,
            Err(_) => Err(RemoteError::new(format!(
                "{joined_url}: the fetch thread panicked"
            ))),
        }
    }

    /// A bare GET returning the status and body without judging the
    /// status: `rut publish`'s public exact-version existence probe.
    #[cfg(feature = "http")]
    pub fn get_response(&self, url: &str) -> Result<HttpReply, RemoteError> {
        self.request(reqwest::Method::GET, url, None, None)
    }

    /// A bare GET without the wire feature: loud, naming the fix.
    #[cfg(not(feature = "http"))]
    pub fn get_response(&self, _url: &str) -> Result<HttpReply, RemoteError> {
        Err(RemoteError::new(
            "this build does not network — build with the `http` feature",
        ))
    }

    /// PUT a source zip with `Authorization: Bearer <token>` and
    /// `Content-Type: application/zip`, returning the status and body
    /// without judging the status: `rut publish`'s upload lane.
    #[cfg(feature = "http")]
    pub fn put_zip(&self, url: &str, token: &str, bytes: &[u8]) -> Result<HttpReply, RemoteError> {
        self.request(
            reqwest::Method::PUT,
            url,
            Some(token.to_string()),
            Some(bytes.to_vec()),
        )
    }

    /// PUT without the wire feature: loud, naming the fix.
    #[cfg(not(feature = "http"))]
    pub fn put_zip(
        &self,
        _url: &str,
        _token: &str,
        _bytes: &[u8],
    ) -> Result<HttpReply, RemoteError> {
        Err(RemoteError::new(
            "this build does not network — build with the `http` feature",
        ))
    }

    #[cfg(feature = "http")]
    fn request(
        &self,
        method: reqwest::Method,
        url: &str,
        bearer: Option<String>,
        body: Option<Vec<u8>>,
    ) -> Result<HttpReply, RemoteError> {
        let url = url.to_string();
        let client = self.client.clone();
        let joined_url = url.clone();
        let handle = std::thread::Builder::new()
            .name("rut-http".into())
            .spawn(move || {
                let rt = tokio::runtime::Runtime::new()
                    .map_err(|e| RemoteError::new(format!("{url}: {e}")))?;
                rt.block_on(async move {
                    let mut req = client.request(method, &url);
                    if let Some(token) = bearer {
                        req = req.header(reqwest::header::AUTHORIZATION, format!("Bearer {token}"));
                    }
                    if let Some(bytes) = body {
                        req = req
                            .header(reqwest::header::CONTENT_TYPE, "application/zip")
                            .body(bytes);
                    }
                    let resp = req
                        .send()
                        .await
                        .map_err(|e| RemoteError::new(format!("{url}: {e}")))?;
                    let status = resp.status().as_u16();
                    if let Some(len) = resp.content_length() {
                        if len as usize > MAX_FETCH_BYTES {
                            return Err(RemoteError::new(format!(
                                "{url}: {len} bytes exceeds the fetch cap ({MAX_FETCH_BYTES})"
                            )));
                        }
                    }
                    let bytes = resp
                        .bytes()
                        .await
                        .map_err(|e| RemoteError::new(format!("{url}: {e}")))?
                        .to_vec();
                    if bytes.len() > MAX_FETCH_BYTES {
                        return Err(RemoteError::new(format!(
                            "{url}: {} bytes exceeds the fetch cap ({MAX_FETCH_BYTES})",
                            bytes.len()
                        )));
                    }
                    Ok(HttpReply {
                        status,
                        body: bytes,
                    })
                })
            })
            .map_err(|e| {
                RemoteError::new(format!("{joined_url}: cannot spawn the fetch thread: {e}"))
            })?;
        match handle.join() {
            Ok(r) => r,
            Err(_) => Err(RemoteError::new(format!(
                "{joined_url}: the fetch thread panicked"
            ))),
        }
    }

    /// The bare GET without the wire feature: loud, naming the fix.
    #[cfg(not(feature = "http"))]
    pub fn get_bytes(&self, _url: &str) -> Result<Vec<u8>, RemoteError> {
        Err(RemoteError::new(
            "this build does not network — build with the `http` feature",
        ))
    }
}

/// The wire client: hard timeouts so a stalled host fails loudly —
/// 10 s to connect, 60 s for the whole request — never a silent
/// hang (the run lane's old disease, kept out of the wire lanes).
#[cfg(feature = "http")]
fn wired_client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .expect("http client")
}
