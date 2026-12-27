//! The `http` package's crate — the bodies half (the pkgs/http/rut
//! redesign): the host rows of `pkgs/http/rut` itself — they ride
//! `http`'s own file set, faced by the struct wrappers (the ink
//! pattern). The rows live in TWO FILES:
//! `net/` carries the send + the response readbacks,
//! `stream/` the body lanes. Three ASYNC rows are one row each
//! answering `Future<T>` — `pkg_async_fn!` at the embedder, one `async`
//! Rust handler the engine drives — and five sync readbacks ride the
//! plain `pkg_fn!` boundary:
//!
//! ```rut
//! export * as net from "./net";       // net/index.rut
//! export * as stream from "./stream"; // stream/index.rut
//!
//! // net:
//! export host async function http_send(c, method, url, headers, body) -> opaque;
//! export host function http_status(r: opaque) -> i32;
//! export host function http_err(r: opaque) -> ?str;
//! export host function http_read_err(r: opaque) -> ?str;
//! export host function http_resp_stream(r: opaque) -> opaque;
//! // stream:
//! export host async function http_body(r: opaque) -> bytes;
//! export host async function http_stream_next(s: opaque) -> ?bytes;
//! ```
//!
//! The rows register path-qualified — the scope-relative spellings
//! below (`"net::http_send"` et al, `"stream::http_body"`);
//! the pkg scope prefixes once, at the install.
//!
//! The arrangement (the plan's streaming model, ruled):
//!
//! - `http_send` resolves at HEADERS. The backend's future sends the
//!   request, reads the status (+ headers), answers the response
//!   handle, and KEEPS READING the body on the same worker/task —
//!   each chunk lands in the shared chunk source
//!   (`Inner`, atomics-free apart from the one Mutex the thread law
//!   allows). The response body stays UNREAD until a taker comes.
//! - `http_body` drains the remaining wire in ONE future (the one-shot
//!   lane); `http_stream_next` answers one chunk per future (nil =
//!   EOF-or-failed — the sticky read err names which);
//!   `http_resp_stream` mints the reader instantly (sync).
//! - THE ONE-SHOT LAW: body xor stream per response. A late/second
//!   taker degrades — `http_body` answers empty, a second
//!   `http_resp_stream` mints a DEAD reader whose `next` is an
//!   immediate EOF — never a trap, disclosed.
//! - Mid-read wire death is DATA: the chunk source records the sticky
//!   failure; `http_stream_next` answers nil, `http_body` the short
//!   drain, `http_read_err` (and the stream's `error()`) go non-nil.
//!   The handler futures answer `Ok` throughout — callers never trap
//!   on network trouble.
//! - Transport failure at send: status 0 + `http_err` text (the kept
//!   law); the failure response's chunk source is born dead, so
//!   body/stream degrade to empty / immediate EOF.
//! - THE STREAM BUDGET: the queue is BOUNDED — once the queued bytes
//!   sit at the budget ([`HttpBodyWriter::DEFAULT_STREAM_BUDGET_BYTES`],
//!   64 × 16 KiB ≈ 1 MiB) the producer PARKS on the source's condvar
//!   until readers drain below it: real TCP flow control (the pump
//!   stalls, the socket fills, the server feels it), every
//!   [`pkg_over`] backend inherits it. One poll per `await next()` is
//!   the consumer pacing — nothing reads ahead. The one-shot body
//!   drain is EXEMPT (its answer IS the whole body — gating buys
//!   nothing): taking the body lane stands the gate down.
//! - CANCEL IS A DROP: a parked read/drain handler future holds a drop
//!   guard over its chunk source; the rut future's death drops the
//!   handler future, the guard marks the source with the sticky read
//!   failure `"cancelled"` — remaining readers degrade to nil +
//!   `read_error() == "cancelled"` (the data-not-a-trap lane), a
//!   budget-parked pump releases at the gate, and a pump that checks
//!   [`HttpBodyWriter::cancelled`] between chunks (the reqwest lane
//!   does) DROPS ITS RESPONSE — the connection closes. Disclosed:
//!   a blocking read already in flight still completes (cancel is
//!   between-chunk), and a pre-headers drop of `http_send` is
//!   best-effort — the late completion is simply never taken.
//!
//! THREAD LAW: the VM stays single-threaded. Worker threads touch only
//! the handler's `oneshot` and the chunk source (one `Mutex<Inner>` +
//! the sibling condvar the pump parks on at the budget — waiter wakers
//! and the budget notify fire OUTSIDE the lock; the slot Mutex and this
//! Mutex never nest). The response and stream rut cells are minted by
//! the rows ON the VM thread.
//! `std::thread` appears only in the reqwest lane's closures.
//!
//! THE SWAPPABLE-BACKEND SEAM: the lane-independent core above is the
//! public embedder API. [`HttpRequest`] carries the crossing parts,
//! [`HttpResponse::streaming`] mints the response + its
//! [`HttpBodyWriter`] at headers time, [`HttpResponse::failed`] mints
//! a transport-dead one, and [`HttpBackend`] is the ONE method an
//! embedder implements to bring their own transport (async-native on
//! THEIR runtime — this crate stays tokio-free; Gap 5 is answered by
//! the seam, not shipped). [`pkg_over`] binds all seven `http` rows
//! over any backend.
//!
//! Three doors build these bodies, ALL over the one seam:
//! [`pkg_over`] rides YOUR backend; [`pkg_with`] rides an injectable
//! fixture closure keyed on method+URL(+headers/body) and walks its
//! chunk schedule on the VIRTUAL clock (the settle handle is the
//! returned [`HttpFixture`] — the test's driving loop advances the
//! clock and settles the dues); [`pkg`] is the reqwest lane (one
//! shared blocking client, one worker thread per request) — the
//! reference [`HttpBackend`]. The `reqwest` cargo feature gates ONLY
//! the reqwest lane and is DEFAULT-OFF (reqwest-blocking does not
//! build on wasm32-unknown-unknown); the seam itself is feature-free —
//! a wasm embedder brings its own backend instead. Each door answers
//! [`rut_driver::Package`] — the zip ([`ZIP`]) beside the bodies; the
//! wasm `fetch` flavor of [`pkg`] rides `pkg_fetch` (the `fetch`
//! module, `fetch` feature on wasm32).

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll, Waker};

use rut_vm::interp::{HostPkg, Vm};
use rut_vm::{HostPayload, Hosted, Opaque, OpaqueRef, Trap};

/// The boxed future a backend's `send` answers (the engine polls it).
type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + 'static>>;

// --------------------------------------------------------- the crate ---
//
// The door law: the crate's whole surface is the zip + the fold doors
// (plus the contract types below and the transport variants) — no
// other door.

/// The package's source zip — byte-identical to `rut pack
/// pkgs/http/rut`.
pub const ZIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/pkg.zip"));

#[cfg(all(feature = "fetch", target_arch = "wasm32"))]
pub mod fetch;
#[cfg(all(feature = "fetch", target_arch = "wasm32"))]
pub use fetch::pkg_fetch;

// ------------------------------------------------------- the cancel ---
//
// Cancellation is a drop: a parked send/read handler future holds a
// guard that marks its chunk source cancelled when the future is
// dropped, so remaining readers degrade to nil + `read_error() ==
// "cancelled"` and a pump checking [`HttpBodyWriter::cancelled`]
// between chunks drops its response (the connection closes).

/// the sticky failure text a cancel lands — `read_error()` names it
const CANCELLED: &str = "cancelled";

// ----------------------------------------------------- the payload ----

/// The chunk source's state, shared between the response, its minted
/// reader and the worker thread: the queue the worker pushes into, its
/// byte weight (`queued` — what the budget gate reads), the sticky
/// mid-read failure, the EOF flag, and the two waker slots the pumped
/// read futures register. One Mutex; workers wake parked readers from
/// OUTSIDE the lock (the thread law: the slot Mutex and this Mutex
/// never nest).
pub(crate) struct Inner {
    /// the arrived chunks — `queued` is their byte weight, kept in
    /// step at every push / pop / drain (the budget gate's number)
    chunks: VecDeque<Vec<u8>>,
    queued: usize,
    eof: bool,
    /// the sticky mid-read failure — nil until one fails, then non-nil
    /// forever (`http_read_err` reads it; `next`'s nil means EOF *or*
    /// this)
    failed: Option<String>,
    body_waiter: Option<Waker>,
    stream_waiter: Option<Waker>,
    /// the one-shot law's bookkeeping: which lane took the body
    body_taken: bool,
    stream_minted: bool,
}

/// The chunk source's cells: the state mutex and the SIBLING condvar
/// the pump lane parks on while the queue sits at the budget (the
/// wait releases the mutex; the notify fires after it — the thread
/// law). The alias is the shared handle everything holds.
pub(crate) struct Source {
    g: Mutex<Inner>,
    room: Condvar,
}

pub(crate) type Shared = Arc<Source>;

impl Source {
    fn fresh() -> Shared {
        Arc::new(Source {
            g: Mutex::new(Inner::fresh()),
            room: Condvar::new(),
        })
    }
    fn dead() -> Shared {
        Arc::new(Source {
            g: Mutex::new(Inner::dead()),
            room: Condvar::new(),
        })
    }
    /// the one lock (the expect is the house panic text)
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.g.lock().expect("http read state")
    }
}

impl Inner {
    fn fresh() -> Inner {
        Inner {
            chunks: VecDeque::new(),
            queued: 0,
            eof: false,
            failed: None,
            body_waiter: None,
            stream_waiter: None,
            body_taken: false,
            stream_minted: false,
        }
    }
    /// a born-dead source: a transport-failed response's body/stream
    /// lane degrades to empty / immediate EOF
    fn dead() -> Inner {
        let mut i = Inner::fresh();
        i.eof = true;
        i
    }
    /// the budget gate's predicate: the queue sits at/over the budget
    /// (the gate bounds PUSHES, not chunk sizes — one push may take the
    /// queue one chunk past; the next parks until readers drain below)
    fn over_budget(&self) -> bool {
        self.queued >= HttpBodyWriter::DEFAULT_STREAM_BUDGET_BYTES
    }
}

/// A send future's drop guard over the response's chunk source: until
/// the send future resolves the answer, dropping it marks the source
/// `cancelled` so a worker pump parked with no reader can stop.
struct SendGuard {
    src: Shared,
    armed: bool,
}

impl SendGuard {
    fn new(src: Shared) -> SendGuard {
        SendGuard { src, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for SendGuard {
    fn drop(&mut self) {
        if self.armed {
            fail_source(&self.src, CANCELLED.to_string());
        }
    }
}

/// The response handle's payload: the status word, the send-time
/// failure text, and the shared chunk source. Minted by `http_send`'s
/// take row ON the VM thread (the thread law); the sync readbacks and
/// the reader mint ride it through `Opaque<HttpResponse>`.
pub struct HttpResponse {
    /// the HTTP status word — 0 is RESERVED for transport failure
    pub(crate) status: u16,
    /// the transport-failure text; always `None` unless status == 0
    pub(crate) err: Option<String>,
    /// the shared chunk source (the body lane and the stream mint)
    pub(crate) read: Shared,
    /// the send future's drop guard, disarmed when the send resolves
    send_guard: Option<SendGuard>,
}

impl HostPayload for HttpResponse {}

impl HttpResponse {
    /// Mint a response at HEADERS time plus the writer that drives
    /// its body: a backend answers its send future with the response
    /// half (wrapped `Hosted::new` — the box mints ON the VM thread, at
    /// the poll), then pumps the body through the writer half (from any
    /// thread). The body stays UNREAD until a taker comes — the one-shot
    /// law starts here.
    pub fn streaming(status: u16) -> (HttpResponse, HttpBodyWriter) {
        let src: Shared = Source::fresh();
        (
            HttpResponse {
                status,
                err: None,
                read: Arc::clone(&src),
                send_guard: Some(SendGuard::new(Arc::clone(&src))),
            },
            HttpBodyWriter { src },
        )
    }

    /// Mint a transport-failed response: status 0 + the message (the
    /// kept law); the chunk source is born dead, so the body/stream
    /// lanes degrade to empty / immediate EOF.
    pub fn failed(msg: String) -> HttpResponse {
        HttpResponse {
            status: 0,
            err: Some(msg),
            read: Source::dead(),
            send_guard: None,
        }
    }
}

/// The minted reader's payload: the same shared chunk source as its
/// response, plus the dead flag (a degraded second mint — immediate
/// EOF forever).
pub struct HttpStream {
    pub(crate) src: Shared,
    pub(crate) dead: bool,
}

impl HostPayload for HttpStream {}

// -------------------------------------------------------- the seam ---
//
// The embedder's own-backend API: the crossing parts, the body
// writer, the ONE-method transport trait, and the pkg door that binds
// all seven rows over any backend. Feature-free by law — a wasm
// embedder brings its own transport instead of reqwest.

/// The crossing parts of a request — exactly what the VM lane hands a
/// backend. `headers` is the builder's `"\n"`-joined `Name: value`
/// block (empty = none); `body` is the raw bytes (empty = none — the
/// disclosed empty-vs-none merge).
#[derive(Clone)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: String,
    pub body: Vec<u8>,
}

/// The body driver a backend keeps after answering at headers:
/// `push_chunk` feeds one chunk (a parked stream read takes the
/// queue's front immediately, FIFO), `end` is the clean EOF, `fail`
/// the sticky mid-read death (the queued chunks stay readable — they
/// did arrive). Callable from ANY thread; one Mutex inside, never
/// nested with a waiter's waker slot (the thread law). The terminal flags
/// are sticky — the read side answers EOF/failed from the first
/// terminal on.
///
/// THE BOUNDED LANE: `push_chunk` is the budget gate's home — past
/// [`HttpBodyWriter::DEFAULT_STREAM_BUDGET_BYTES`] queued it PARKS the
/// calling thread on the source's condvar until readers drain below
/// the budget (real TCP flow control: the pump stalls, the socket
/// fills, the server feels it). MAY BLOCK — the worker thread only
/// (the backend contract's never-block-the-VM law). The one-shot body
/// drain stands the gate down (its answer IS the whole body).
pub struct HttpBodyWriter {
    src: Shared,
}

impl HttpBodyWriter {
    /// the stream budget: the queue bound the pump gate enforces —
    /// 64 × 16 KiB chunks ≈ 1 MiB. Past it [`HttpBodyWriter::push_chunk`]
    /// parks the producer until readers drain below; the one-shot body
    /// lane is exempt.
    pub const DEFAULT_STREAM_BUDGET_BYTES: usize = 64 * 16 * 1024;

    /// one more chunk arrived — BOUNDED: while the queue sits at the
    /// budget and the one-shot body lane hasn't taken over (its answer
    /// IS the whole body — gating buys nothing there), the caller
    /// parks on the source's condvar until readers drain below it. A
    /// terminal seen under the lock (a watchdog `end`/`fail` from
    /// another thread) releases the park. Consumer pacing propagates
    /// end to end: one poll per `await next()` pops one chunk, the pop
    /// notifies, the pump re-checks.
    pub fn push_chunk(&self, chunk: Vec<u8>) {
        {
            let mut g = self.src.lock();
            while g.over_budget() && !g.body_taken && !g.eof && g.failed.is_none() {
                g = self.src.room.wait(g).expect("http read state");
            }
        }
        push_chunk(&self.src, chunk);
    }

    /// clean EOF — the body lane drains, the stream lane sees nil
    pub fn end(&self) {
        end_source(&self.src);
    }

    /// the wire died mid-read — the sticky failure lands (data,
    /// never a trap)
    pub fn fail(&self, msg: String) {
        fail_source(&self.src, msg);
    }

    /// the wire-abort probe a pump lane checks BETWEEN chunks: true
    /// once a cancel marked this source (a dropped read guard's sticky
    /// failure). The reqwest pump drops its response on true — the
    /// connection closes with the cancelled frame. A blocking read
    /// already in flight still completes first (cancel is
    /// between-chunk — the disclosed law).
    pub fn cancelled(&self) -> bool {
        self.src.lock().failed.as_deref() == Some(CANCELLED)
    }

    /// THE BUDGET GATE, wasm flavor: true while a `push_chunk` would
    /// park the producer on the condvar gate — the queue at the
    /// budget, the one-shot body lane not taken over, no terminal
    /// yet. The JS thread has no condvar (a park there blocks the
    /// whole world), so the fetch pump checks this BETWEEN reads and
    /// parks by re-arming itself one macrotask at a time; the guest's
    /// one-pop-per-await pacing drains below the budget and the
    /// parked pump resumes. Feature-free — it reads the same cells
    /// the condvar gate does, so every backend sees one predicate.
    pub fn parked_at_budget(&self) -> bool {
        let g = self.src.lock();
        g.over_budget() && !g.body_taken && !g.eof && g.failed.is_none()
    }
}

/// The embedder's transport: the ONE method a custom backend
/// implements. It answers a Rust future resolving at HEADERS with
/// [`HttpResponse::streaming`]'s response half or with
/// [`HttpResponse::failed`] on transport trouble, then drives the minted
/// [`HttpBodyWriter`] from any thread. The engine polls the future; the
/// answer crosses onto the heap on the VM thread.
pub trait HttpBackend: Send + Sync + 'static {
    fn send(
        &self,
        req: &HttpRequest,
    ) -> Pin<Box<dyn Future<Output = Hosted<HttpResponse>> + 'static>>;
}

// ------------------------------------------------ the chunk wakeups ---
//
// Three transitions, all "mutate under one lock, wake the parked
// waiters OUTSIDE it". Callable from any thread: the reqwest pump
// (a worker) and the fixture settle (the test loop) land here alike.

/// one more chunk arrived — a parked stream read's waker is woken and
/// the reader pops it on its next poll (ONE POLL PER AWAIT: one pop per
/// completion). UNGATED on purpose: the fixture's virtual-clock lane
/// rides this path ON the VM thread (a park here would deadlock the
/// driving loop); the BUDGET gate lives on
/// [`HttpBodyWriter::push_chunk`] — every real backend's lane.
fn push_chunk(src: &Shared, chunk: Vec<u8>) {
    let waker = {
        let mut g = src.lock();
        g.queued += chunk.len();
        g.chunks.push_back(chunk);
        g.stream_waiter.take()
    };
    if let Some(w) = waker {
        w.wake();
    }
}

/// the wire died mid-read — the sticky failure lands, the stream lane
/// wakes to nil, the body lane to the short drain (never a trap)
fn fail_source(src: &Shared, msg: String) {
    let (sw, bw) = {
        let mut g = src.lock();
        g.failed = Some(msg);
        (g.stream_waiter.take(), g.body_waiter.take())
    };
    // release a pump parked at the budget (a terminal stands the gait
    // down — it re-checks under the lock and moves on)
    src.room.notify_all();
    if let Some(w) = sw {
        w.wake();
    }
    if let Some(w) = bw {
        w.wake();
    }
}

/// clean EOF — the stream lane's parked read wakes to nil, the body
/// lane drains
fn end_source(src: &Shared) {
    let (sw, bw) = {
        let mut g = src.lock();
        g.eof = true;
        (g.stream_waiter.take(), g.body_waiter.take())
    };
    // release a pump parked at the budget (same law as the failure)
    src.room.notify_all();
    if let Some(w) = sw {
        w.wake();
    }
    if let Some(w) = bw {
        w.wake();
    }
}

/// The body lane's wait for the terminal: one whole-body drain.
struct BodyWait {
    src: Shared,
    armed: bool,
}

impl Future for BodyWait {
    type Output = Result<Vec<u8>, Trap>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut g = self.src.lock();
        if g.failed.is_some() || g.eof {
            let drain: Vec<u8> = g.chunks.drain(..).flatten().collect();
            g.queued -= drain.len();
            drop(g);
            self.armed = false;
            return Poll::Ready(Ok(drain));
        }
        g.body_waiter = Some(cx.waker().clone());
        Poll::Pending
    }
}

impl Drop for BodyWait {
    fn drop(&mut self) {
        if self.armed {
            fail_source(&self.src, CANCELLED.to_string());
        }
    }
}

/// The stream lane's wait for one chunk: one pop per completion.
struct StreamNext {
    src: Shared,
    armed: bool,
}

impl Future for StreamNext {
    type Output = Result<Option<Vec<u8>>, Trap>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut g = self.src.lock();
        if let Some(chunk) = g.chunks.pop_front() {
            g.queued -= chunk.len();
            g.stream_waiter = None;
            drop(g);
            // a chunk left the queue — the parked pump re-checks the
            // budget (real flow control: one read, one push's worth of
            // room)
            self.src.room.notify_all();
            self.armed = false;
            return Poll::Ready(Ok(Some(chunk)));
        }
        if g.failed.is_some() || g.eof {
            g.stream_waiter = None;
            drop(g);
            self.armed = false;
            return Poll::Ready(Ok(None));
        }
        g.stream_waiter = Some(cx.waker().clone());
        Poll::Pending
    }
}

impl Drop for StreamNext {
    fn drop(&mut self) {
        if self.armed {
            fail_source(&self.src, CANCELLED.to_string());
        }
    }
}

// ---------------------------------------------------------- the rows ---

/// The one-shot drain handler: the WHOLE remaining body in one future.
/// A transport-failed response, a second taker (body twice, or body
/// after a stream mint) degrade to EMPTY — the disclosed law.
async fn http_body_fut(r: Opaque<HttpResponse>) -> Result<Vec<u8>, Trap> {
    let mut immediate: Option<Vec<u8>> = None;
    // did this call TAKE the body lane (vs degrade)? only a take
    // stands the budget gate down
    let mut took = false;
    let mut src: Option<Shared> = None;
    r.with(|resp| {
        let mut g = resp.read.lock();
        src = Some(Arc::clone(&resp.read));
        if resp.err.is_some() || g.body_taken || g.stream_minted {
            immediate = Some(Vec::new());
            return;
        }
        g.body_taken = true;
        took = true;
        if g.failed.is_some() {
            let short: Vec<u8> = g.chunks.drain(..).flatten().collect();
            g.queued -= short.len();
            immediate = Some(short);
            return;
        }
        if g.eof {
            let rest: Vec<u8> = g.chunks.drain(..).flatten().collect();
            g.queued -= rest.len();
            immediate = Some(rest);
        }
    })?;
    let src = src.expect("http_body: the response handle is live");
    if took {
        // the body lane took over: STAND THE GATE DOWN (its answer IS
        // the whole body — gating buys nothing) and release a pump
        // parked at the budget
        src.room.notify_all();
    }
    if let Some(bytes) = immediate {
        return Ok(bytes);
    }
    BodyWait { src, armed: true }.await
}

/// The stream read handler: one chunk per future; nil = EOF-or-failed
/// (the sticky read err names which). A degraded mint answers an
/// immediate EOF. ONE POLL PER AWAIT: one pop per completion.
async fn http_stream_next_fut(s: Opaque<HttpStream>) -> Result<Option<Vec<u8>>, Trap> {
    let (src, dead) = s.with(|st| (Arc::clone(&st.src), st.dead))?;
    if dead {
        return Ok(None);
    }
    StreamNext { src, armed: true }.await
}

/// The lane-independent rows: the body drain, the stream read, and the
/// five sync readbacks. Both lanes register these — only `http_send`
/// differs (a worker thread vs the virtual clock).
fn install_read_rows(pkg: &mut HostPkg) {
    rut_vm::pkg_async_fn!(
        pkg,
        ("stream/index.rut", "http_body"),
        (Opaque<HttpResponse>,) -> Vec<u8>,
        |r: Opaque<HttpResponse>| http_body_fut(r),
    );
    rut_vm::pkg_async_fn!(
        pkg,
        ("stream/index.rut", "http_stream_next"),
        (Opaque<HttpStream>,) -> Option<Vec<u8>>,
        |s: Opaque<HttpStream>| http_stream_next_fut(s),
    );
    // the sync readbacks (the kept law: 0 is the transport verdict)
    rut_vm::pkg_fn!(
        pkg,
        ("net/index.rut", "http_status"),
        (Opaque<HttpResponse>,) -> i32,
        |_vm: &mut Vm, r: Opaque<HttpResponse>| -> Result<i32, Trap> {
            r.with(|resp| resp.status as i32)
        },
    );
    rut_vm::pkg_fn!(
        pkg,
        ("net/index.rut", "http_err"),
        (Opaque<HttpResponse>,) -> Option<String>,
        |_vm: &mut Vm, r: Opaque<HttpResponse>| -> Result<Option<String>, Trap> {
            r.with(|resp| resp.err.clone())
        },
    );
    rut_vm::pkg_fn!(
        pkg,
        ("net/index.rut", "http_read_err"),
        (Opaque<HttpResponse>,) -> Option<String>,
        |_vm: &mut Vm, r: Opaque<HttpResponse>| -> Result<Option<String>, Trap> {
            r.with(|resp| resp.read.lock().failed.clone())
        },
    );
    // the reader mint: instant, sync. The FIRST mint takes the stream
    // lane (body is now refused); a SECOND mint answers a dead reader
    // (immediate EOF) — the one-shot law's degrade, never a trap.
    rut_vm::pkg_fn!(
        pkg,
        ("net/index.rut", "http_resp_stream"),
        (Opaque<HttpResponse>,) -> OpaqueRef,
        |vm: &mut Vm, r: Opaque<HttpResponse>| -> Result<OpaqueRef, Trap> {
            let (src, dead) = r.with(|resp| {
                let mut g = resp.read.lock();
                if g.body_taken || g.stream_minted {
                    (Arc::clone(&resp.read), true)
                } else {
                    g.stream_minted = true;
                    (Arc::clone(&resp.read), false)
                }
            })?;
            let boxed = Opaque::alloc_hosted(vm, HttpStream { src, dead })?;
            Ok(boxed.handle().clone())
        },
    );
}

// ------------------------------------------------- the one installer —

/// The send row over ANY answering closure — the ONE installer every
/// door rides ([`pkg_over`], [`pkg_with`], [`pkg`], and the wasm
/// fetch lane's `pkg_fetch` over in [`crate::fetch`]). `send` receives
/// the crossing parts and answers the Rust future the engine polls.
/// The decl-row arity (the opaque cx + the four crossing values) lives
/// HERE once — no lane re-spells it.
pub(crate) fn pkg_send_with_reg<S>(send: S) -> HostPkg
where
    S: Fn(&HttpRequest) -> BoxFuture<Hosted<HttpResponse>> + 'static,
{
    let mut pkg = HostPkg::new("http");
    rut_vm::pkg_async_fn!(
        pkg,
        ("net/index.rut", "http_send"),
        (OpaqueRef, String, String, String, Vec<u8>) -> Hosted<HttpResponse>,
        move |_cx: OpaqueRef,
              method: String,
              url: String,
              headers: String,
              body: Vec<u8>| {
            let req = HttpRequest {
                method,
                url,
                headers,
                body,
            };
            let fut = send(&req);
            async move {
                let hosted = fut.await;
                let mut resp = hosted.into_inner();
                if let Some(mut guard) = resp.send_guard.take() {
                    guard.disarm();
                }
                Ok::<Hosted<HttpResponse>, Trap>(Hosted::new(resp))
            }
        },
    );
    install_read_rows(&mut pkg);
    pkg.build()
}

/// Bind ALL seven `http` rows over any backend: `http_send`
/// marshals the crossing parts into an [`HttpRequest`] and answers
/// the backend's future; the five sync readbacks and the two body
/// lanes are the shared rows. The decl↔body join is pinned in
/// `tests/http.rs` (`the_decl_rows_join_both_lanes`).
pub(crate) fn host_pkg_over(backend: Arc<dyn HttpBackend>) -> HostPkg {
    pkg_send_with_reg(move |req| backend.send(req))
}

/// The package as its crate hands it over — BOTH halves: the zip and
/// the seven rows' bodies over `backend` (the embedder's own transport;
/// feature-free — no reqwest, that's the point).
pub fn pkg_over(backend: Arc<dyn HttpBackend>) -> rut_driver::Package {
    rut_driver::Package::with_hosts(ZIP, vec![host_pkg_over(backend)])
}

// ------------------------------------------------------ the fixture ---
//
// The fixture lane: the request answers on the virtual clock. The
// `HttpFixture` handle is the test's side — the driving loop settles
// the dues (`settle(now_ms)`) and advances to `next_due()`, exactly
// like the async suite's fixture lanes (the same virtual-clock
// shape). Chunk
// arrival is deterministic: the send at tick 0, chunk i at tick i+1,
// the terminal (EOF or the mid-read failure) one tick after the last.

/// The fixture's recorded reply: the status word and the CHUNK PLAN —
/// the body cut into exactly these pieces, released one per tick (the
/// deterministic small chunks the streaming tests assert on).
pub struct FixtureReply {
    pub status: u16,
    pub chunks: Vec<Vec<u8>>,
    /// a mid-read wire death: after this many released chunks the
    /// source fails with `fail_msg` (the rest never arrives)
    pub fail_after: Option<usize>,
    pub fail_msg: String,
}

impl Clone for FixtureReply {
    fn clone(&self) -> Self {
        FixtureReply {
            status: self.status,
            chunks: self.chunks.clone(),
            fail_after: self.fail_after,
            fail_msg: self.fail_msg.clone(),
        }
    }
}

impl FixtureReply {
    /// the whole body as ONE chunk (the buffered shape)
    pub fn ok(status: u16, body: &[u8]) -> FixtureReply {
        FixtureReply {
            status,
            chunks: vec![body.to_vec()],
            fail_after: None,
            fail_msg: String::new(),
        }
    }
    /// the body as an explicit chunk plan
    pub fn chunked(status: u16, chunks: Vec<Vec<u8>>) -> FixtureReply {
        FixtureReply {
            status,
            chunks,
            fail_after: None,
            fail_msg: String::new(),
        }
    }
    /// chunks up to `after` arrive, then the wire dies with `msg`
    pub fn failing(status: u16, chunks: Vec<Vec<u8>>, after: usize, msg: &str) -> FixtureReply {
        FixtureReply {
            status,
            chunks,
            fail_after: Some(after),
            fail_msg: msg.to_string(),
        }
    }
}

enum Due {
    Send {
        reply: Result<FixtureReply, String>,
        tx: rut_vm::Sender<Hosted<HttpResponse>>,
        src: Shared,
    },
    Chunk {
        src: Shared,
        chunk: Vec<u8>,
    },
    Terminal {
        src: Shared,
    },
    Fail {
        src: Shared,
        msg: String,
    },
}

#[derive(Default)]
struct FixtureState {
    dues: std::cell::RefCell<Vec<(u64, Due)>>,
}

/// The fixture lane's settle handle: the test loop's side of the
/// virtual clock. Clone = another handle on the same dues.
#[derive(Clone, Default)]
pub struct HttpFixture(std::rc::Rc<FixtureState>);

impl HttpFixture {
    /// fire every due at or before `now_ms`; true when anything fired
    /// (the loop spins the poll without advancing, the async suite's
    /// virtual-clock shape)
    pub fn settle(&self, now_ms: u64) -> bool {
        let mut fired = false;
        let mut dues = self.0.dues.borrow_mut();
        let mut rest = Vec::new();
        for (at, due) in dues.drain(..) {
            if at <= now_ms {
                fired = true;
                match due {
                    Due::Send { reply, tx, src } => match reply {
                        Err(msg) => {
                            let _ = tx.send(Hosted::new(HttpResponse::failed(msg)));
                        }
                        Ok(r) => {
                            let _ = tx.send(Hosted::new(HttpResponse {
                                status: r.status,
                                err: None,
                                read: Arc::clone(&src),
                                send_guard: Some(SendGuard::new(Arc::clone(&src))),
                            }));
                        }
                    },
                    Due::Chunk { src, chunk } => push_chunk(&src, chunk),
                    Due::Terminal { src } => end_source(&src),
                    Due::Fail { src, msg } => fail_source(&src, msg),
                }
            } else {
                rest.push((at, due));
            }
        }
        *dues = rest;
        fired
    }
    /// the earliest unsettled due (the loop's next clock stop)
    pub fn next_due(&self) -> Option<u64> {
        self.0.dues.borrow().iter().map(|(at, _)| *at).min()
    }
    pub fn has_pending(&self) -> bool {
        self.next_due().is_some()
    }
    /// arm a request's schedule: the send at 0 (answering the returned
    /// future's receiver), chunk i at i+1, the terminal one tick after
    /// the last released chunk
    fn arm(&self, reply: Result<FixtureReply, String>) -> BoxFuture<Hosted<HttpResponse>> {
        let src: Shared = Source::fresh();
        let (tx, rx) = rut_vm::oneshot::<Hosted<HttpResponse>>();
        let mut dues = self.0.dues.borrow_mut();
        // the body schedule is built from a borrow; the send due moves
        // `reply` and lands first, so the tick-0 send still fires
        // before its tick-i chunks when a settle covers both
        let mut later: Vec<(u64, Due)> = Vec::new();
        if let Ok(r) = &reply {
            let mut t = 0u64;
            for (i, chunk) in r.chunks.iter().enumerate() {
                if r.fail_after == Some(i) {
                    break; // the wire died before this chunk
                }
                t += 1;
                later.push((
                    t,
                    Due::Chunk {
                        src: Arc::clone(&src),
                        chunk: chunk.clone(),
                    },
                ));
            }
            t += 1;
            match r.fail_after {
                Some(after) if after <= r.chunks.len() => later.push((
                    t,
                    Due::Fail {
                        src: Arc::clone(&src),
                        msg: r.fail_msg.clone(),
                    },
                )),
                _ => later.push((
                    t,
                    Due::Terminal {
                        src: Arc::clone(&src),
                    },
                )),
            }
        }
        dues.push((0, Due::Send { reply, tx, src }));
        dues.extend(later);
        Box::pin(async move {
            match rx.await {
                Ok(resp) => resp,
                Err(_) => Hosted::new(HttpResponse::failed("fixture send cancelled".to_string())),
            }
        })
    }
}

/// Install the fixture lane over an injectable request closure: `f`
/// maps (method, url, headers, body) to the recorded reply — or
/// `Err(message)` for a transport failure, which lands as status 0
/// with the message in `http_err` and a born-dead body. The fixture
/// map's keys ARE the assertions: an unknown URL is a LOUD transport
/// failure, never a pass-through. Returns the settle handle the test's
/// driving loop walks. Rides the ONE seam installer: the closure
/// answers ON the VM thread (the virtual-clock lane spawns no
/// workers); the schedule fires through [`HttpFixture::settle`].
pub(crate) fn host_pkg_with<F>(f: F) -> (HostPkg, HttpFixture)
where
    F: Fn(&str, &str, &str, &[u8]) -> Result<FixtureReply, String> + 'static,
{
    let fixture = HttpFixture::default();
    let fx = fixture.clone();
    let pkg = pkg_send_with_reg(
        move |req: &HttpRequest| -> BoxFuture<Hosted<HttpResponse>> {
            let reply = f(&req.method, &req.url, &req.headers, &req.body);
            fx.arm(reply)
        },
    );
    (pkg, fixture)
}

/// The package as its crate hands it over — BOTH halves: the zip and
/// the seven rows' bodies over the fixture lane. Returns the settle
/// handle beside the package (the test's driving loop walks it).
pub fn pkg_with<F>(f: F) -> (rut_driver::Package, HttpFixture)
where
    F: Fn(&str, &str, &str, &[u8]) -> Result<FixtureReply, String> + 'static,
{
    let (pkg, fixture) = host_pkg_with(f);
    (rut_driver::Package::with_hosts(ZIP, vec![pkg]), fixture)
}

// ----------------------------------------------------- the reqwest ----

/// The reqwest reference backend (the `reqwest` cargo feature): one
/// shared blocking client, one worker thread PER REQUEST — send,
/// complete at HEADERS, keep pumping the body into the chunk source
/// on the same thread.
#[cfg(feature = "reqwest")]
struct ReqwestBackend {
    client: Arc<reqwest::blocking::Client>,
}

#[cfg(feature = "reqwest")]
impl HttpBackend for ReqwestBackend {
    fn send(
        &self,
        req: &HttpRequest,
    ) -> Pin<Box<dyn Future<Output = Hosted<HttpResponse>> + 'static>> {
        let client = Arc::clone(&self.client);
        let req = req.clone();
        let (tx, rx) = rut_vm::oneshot::<Hosted<HttpResponse>>();
        // the worker owns the request end to end: send, answer at
        // HEADERS through the oneshot, then pump the body into the
        // chunk source. Dropping the returned future drops the
        // receiver, so the worker's `send` answers `Err` and the late
        // response drops (best-effort cancellation).
        std::thread::spawn(move || send_once(&client, &req, tx));
        Box::pin(async move {
            match rx.await {
                Ok(resp) => resp,
                Err(_) => Hosted::new(HttpResponse::failed("http send cancelled".to_string())),
            }
        })
    }
}

/// Build the reqwest lane's host pkg over the reference
/// [`HttpBackend`]: one shared blocking client (this UA, redirects on
/// — the default policy's ten hops; gzip/brotli arrive with the cargo
/// features). `http_send` resolves at HEADERS — the worker completes
/// the send completer the moment the status is known, then keeps
/// reading the (still unread) response body into the chunk source on
/// the same thread. Transport failure maps to status 0 + the message
/// (the kept law). Requires the `reqwest` cargo feature.
#[cfg(feature = "reqwest")]
pub(crate) fn host_pkg() -> HostPkg {
    let client = Arc::new(
        reqwest::blocking::Client::builder()
            .user_agent("rgh/0.1 (+https://github.com/rut)")
            .redirect(reqwest::redirect::Policy::default())
            .build()
            .expect("the std http client builds"),
    );
    let backend = Arc::new(ReqwestBackend { client });
    pkg_send_with_reg(move |req| backend.send(req))
}

/// The package as its crate hands it over — BOTH halves: the zip and
/// the seven rows' bodies over the reqwest lane. Requires the
/// `reqwest` cargo feature.
#[cfg(feature = "reqwest")]
pub fn pkg() -> rut_driver::Package {
    rut_driver::Package::with_hosts(ZIP, vec![host_pkg()])
}

/// The reqwest worker: build the request (canonical method, the
/// "\n"-joined `Name: value` header block, bytes with empty = none —
/// the disclosed empty-vs-none merge), execute, answer at HEADERS via
/// the oneshot with [`HttpResponse::streaming`], then pump the writer
/// until EOF or wire death. A cancelled source stops the pump at its
/// next between-chunk check — the response drops, the connection
/// closes (wire-abort).
#[cfg(feature = "reqwest")]
fn send_once(
    client: &reqwest::blocking::Client,
    req: &HttpRequest,
    tx: rut_vm::Sender<Hosted<HttpResponse>>,
) {
    use std::io::Read as _;
    let send = (|| -> Result<reqwest::blocking::Response, String> {
        let m = reqwest::Method::from_bytes(req.method.as_bytes())
            .map_err(|e| format!("bad method `{}`: {e}", req.method))?;
        let mut rq = client.request(m, &req.url);
        for line in req.headers.split('\n') {
            if line.trim().is_empty() {
                continue;
            }
            let (name, value) = line
                .split_once(':')
                .ok_or_else(|| format!("bad header line `{line}` (want `Name: value`)"))?;
            rq = rq.header(name.trim(), value.trim());
        }
        if !req.body.is_empty() {
            rq = rq.body(req.body.clone());
        }
        rq.send().map_err(|e| e.to_string())
    })();
    let mut resp = match send {
        Err(msg) => {
            let _ = tx.send(Hosted::new(HttpResponse::failed(msg)));
            return;
        }
        Ok(resp) => resp,
    };
    // HEADERS — the send resolves here; the body stays unread
    let (answer, body) = HttpResponse::streaming(resp.status().as_u16());
    if tx.send(Hosted::new(answer)).is_err() {
        return;
    }
    // the pump: this thread keeps reading the wire into the writer. A
    // fixed 16 KiB buffer — bounded memory end to end, and each read
    // lands as one stream chunk. The writer's BUDGET gate backs the
    // pressure all the way out: at the budget the park stalls this
    // loop, the socket fills, the server feels it (real flow control).
    // Between chunks the CANCEL probe runs: a marked source ends the
    // pump here — `resp` drops, the connection closes (wire-abort).
    let mut buf = [0u8; 16 * 1024];
    loop {
        if body.cancelled() {
            return;
        }
        match resp.read(&mut buf) {
            Ok(0) => {
                body.end();
                return;
            }
            Ok(n) => body.push_chunk(buf[..n].to_vec()),
            Err(e) => {
                body.fail(e.to_string());
                return;
            }
        }
    }
}
