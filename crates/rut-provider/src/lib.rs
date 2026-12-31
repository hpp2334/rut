//! `rut-provider` — the provider-author SDK for rut ABI v1.
//!
//! Explicit imports only (no prelude). The SDK re-exports the wire types from
//! `rut-abi` and generates the fixed ABI v1 exports:
//! `rut_host_{abi_v1,init_v1,reset_v1,alloc_v1,free_v1,result_free_v1,
//! describe_v1,call_v1,call_async_v1,poll_async_v1,cancel_async_v1,
//! opaque_drop_v1}`.
//!
//! Row bodies are ordinary Rust functions named after the row leaf. Sync
//! rows return [`RowOutcome<T>`]. Async rows return [`AsyncPoll<T>`] (a
//! `RowOutcome<T>` converts with `.into()`); a pending async row resolves
//! later with [`resolve_async`] using `current_fut_id()` or returns
//! [`AsyncPoll::Poll`] with a wasm-safe re-poll continuation.
//!
//! Row parameter and return types share one grammar (`?T` / `Option<T>`,
//! scalars, `str`, `bytes`, `[T]`, `map<K, V>`, `opaque`, `()` and tuples of
//! 1-8); `str`/`bytes`/`[T]`/`map<K, V>` map to the shared
//! [`RutStrHandle`]/[`RutBytesHandle`]/[`RutArrayHandle`]/[`RutMapHandle`]
//! handles, and rows accept 0-8 arguments on the core sync/async lanes and
//! the WASI 0.3 component async lane. [`on_reset`] registers reset hooks and
//! [`on_opaque_drop`] registers per-handle opaque-drop hooks. On wasm32 a
//! silent recording panic hook is installed once per provider instance at SDK
//! entry; native builds leave the host panic hook untouched and contain row
//! panics into `TrapKind::Panic` failures.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

mod capability;
pub mod codec;
#[cfg(all(target_os = "wasi", target_env = "p3"))]
#[doc(hidden)]
pub mod component;

pub use capability::{console, fetch};
#[cfg(all(target_os = "wasi", target_env = "p3"))]
pub use wasip3;

pub use codec::{Cursor, Wire};
pub use rut_abi::provider::{
    LocalOpaque, ProviderKind, RowSpec, RutHostApiV1, ABI_VERSION, LOCAL_OPAQUE_NULL,
    MEMORY_EXPORT, PROVIDER_API_MODULE, WAKE_IMPORT,
};
pub use rut_abi::refs::{
    RutArrayHandle, RutBytesHandle, RutHandleError, RutMapHandle, RutStrHandle,
};
pub use rut_abi::shape::{Shape, TY_BOOL, TY_BYTES, TY_OPAQUE, TY_STR};
pub use rut_abi::TrapKind;

#[doc(hidden)]
pub use codec::{Decoded, Ty};
#[doc(hidden)]
pub use rut_abi::packet::{
    encode_trap_packet, ProviderResultStatus, ResultBlockHeader, TrapPacket,
    MAX_ENCODED_TRAP_PACKET_BYTES,
};

use rut_abi::packet::{TrapFrameRef, TrapSiteRef};

/// Provider-local opaque handle minted by [`opaque`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Opaque(pub u32);

impl Opaque {
    /// The raw provider-local handle (`0` is the null placeholder).
    pub fn local(self) -> u32 {
        self.0
    }
}

/// A provider row failure converted to the bounded `TrapPacket` payload.
#[derive(Clone, Debug)]
pub struct Trap {
    /// Trap kind discriminant.
    pub kind: TrapKind,
    /// Human-readable trap message.
    pub message: String,
    /// Source span start.
    pub span_start: u32,
    /// Source span end.
    pub span_end: u32,
    /// Source line/column trace frames.
    pub trace: Vec<(u32, u32)>,
}

impl Trap {
    /// Construct a trap with the given kind and message.
    pub fn new(kind: TrapKind, message: impl Into<String>) -> Trap {
        Trap {
            kind,
            message: message.into(),
            span_start: 0,
            span_end: 0,
            trace: Vec::new(),
        }
    }
}

impl From<&str> for Trap {
    fn from(s: &str) -> Trap {
        Trap::new(TrapKind::Invalid, s)
    }
}

impl From<String> for Trap {
    fn from(s: String) -> Trap {
        Trap::new(TrapKind::Invalid, s)
    }
}

impl std::fmt::Display for Trap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Trap {}

/// Outcome returned by every provider row body.
pub enum RowOutcome<T> {
    /// Successful return value.
    Ok(T),
    /// Catchable failure row result (encoded as a FAILED trap packet).
    Failed(Trap),
    /// Cancelled row result.
    Cancelled,
}

impl<T> From<Trap> for RowOutcome<T> {
    fn from(t: Trap) -> RowOutcome<T> {
        RowOutcome::Failed(t)
    }
}

/// Async row first-poll outcome.
pub enum AsyncPoll<T> {
    /// The row already settled with an outcome.
    Ready(RowOutcome<T>),
    /// The row is pending and will signal wake/resolve later.
    Pending,
    /// The row is pending with no wake source (host reports Unwakeable).
    PendingUnwakeable,
    /// The row is pending with a re-poll continuation. The SDK stores the
    /// continuation against the current fut id; each `poll_async_v1`
    /// invocation calls it again (outside the state lock) until it returns
    /// `Ready` or a terminal `PendingUnwakeable`. The continuation is
    /// single-threaded (`!Send`): it may hold handles over shared backing.
    Poll(Box<dyn FnMut() -> AsyncPoll<T> + 'static>),
}

impl<T> From<RowOutcome<T>> for AsyncPoll<T> {
    fn from(o: RowOutcome<T>) -> AsyncPoll<T> {
        AsyncPoll::Ready(o)
    }
}

impl<T> From<Trap> for AsyncPoll<T> {
    fn from(t: Trap) -> AsyncPoll<T> {
        AsyncPoll::Ready(RowOutcome::Failed(t))
    }
}

/// Encoded row result (status + raw provider payload) stored by the SDK.
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct RowCallResult {
    status: u32,
    payload: Vec<u8>,
}

impl RowCallResult {
    fn ok_bytes(payload: Vec<u8>) -> RowCallResult {
        RowCallResult {
            status: ProviderResultStatus::Ok as u32,
            payload,
        }
    }

    fn failed(trap: Trap) -> RowCallResult {
        let mut buf = vec![0u8; MAX_ENCODED_TRAP_PACKET_BYTES];
        let site = if trap.span_start != 0 || trap.span_end != 0 {
            Some(TrapSiteRef {
                module: b"",
                span_start: trap.span_start,
                span_end: trap.span_end,
                line: 0,
                col: 0,
            })
        } else {
            None
        };
        let frames: Vec<TrapFrameRef<'_>> = trap
            .trace
            .iter()
            .map(|&(line, col)| TrapFrameRef {
                module: b"",
                line,
                col,
            })
            .collect();
        let (n, _) = encode_trap_packet(
            trap.kind.as_u32(),
            site,
            trap.message.as_bytes(),
            &frames,
            false,
            &mut buf,
        )
        .unwrap_or((0, false));
        buf.truncate(n);
        RowCallResult {
            status: ProviderResultStatus::Failed as u32,
            payload: buf,
        }
    }

    fn cancelled() -> RowCallResult {
        RowCallResult {
            status: ProviderResultStatus::Cancelled as u32,
            payload: Vec::new(),
        }
    }
}

/// Encode a typed row outcome into its provider result payload.
pub fn encode_outcome<T: Wire>(outcome: RowOutcome<T>) -> RowCallResult {
    match outcome {
        RowOutcome::Ok(v) => {
            let mut payload = Vec::new();
            v.encode(&mut payload);
            RowCallResult::ok_bytes(payload)
        }
        RowOutcome::Failed(t) => RowCallResult::failed(t),
        RowOutcome::Cancelled => RowCallResult::cancelled(),
    }
}

/// Boxed future produced by a WASI 0.3 component async row handler.
#[cfg(all(target_os = "wasi", target_env = "p3"))]
#[doc(hidden)]
pub type P3AsyncFuture = std::pin::Pin<Box<dyn std::future::Future<Output = RowCallResult>>>;

/// One custom borrowed-args row declaration consumed by [`provider`].
/// The row macros emit [`RowEntry`] directly with an owned-args dispatch;
/// a custom `RowDef` literal converts through [`RowDef::into_row`].
pub struct RowDef {
    /// Module file path under `src/` (`index.rut` root).
    pub module: &'static str,
    /// Leaf name.
    pub leaf: &'static str,
    /// Number of leading generic type-id leaves in params.
    pub type_params: u32,
    /// True for `host async function` rows.
    pub is_async: bool,
    /// Parameter shapes in wire order (including leading type-id leaves).
    pub params_shape: fn() -> Vec<Shape>,
    /// Answer-only inner return shape.
    pub ret_shape: fn() -> Shape,
    /// Sync dispatch.
    pub call_sync: fn(&[u8]) -> RowCallResult,
    /// Async start dispatch (pre-registers the future id).
    pub call_async: fn(u32, &[u8]) -> Result<(), Trap>,
    /// WASI 0.3 component async dispatch: decode args, await the handler and
    /// encode the row result.
    #[cfg(all(target_os = "wasi", target_env = "p3"))]
    pub call_async_p3: fn(u32, Vec<u8>) -> P3AsyncFuture,
}

/// Sync dispatch of one runtime row: borrowed-slice rows (legacy/custom
/// row literals) or owned-args rows (the `sync_row!` macro's dual closures,
/// so the component lane moves its WIT args buffer into `Cursor::from_vec`
/// without an extra copy).
#[doc(hidden)]
#[derive(Clone, Copy)]
pub enum RowSync {
    Borrowed(fn(&[u8]) -> RowCallResult),
    Owned {
        borrowed: fn(&[u8]) -> RowCallResult,
        owned: fn(Vec<u8>) -> RowCallResult,
    },
}

impl RowSync {
    fn call_borrowed(self, args: &[u8]) -> RowCallResult {
        match self {
            RowSync::Borrowed(f) => f(args),
            RowSync::Owned { borrowed, .. } => borrowed(args),
        }
    }

    fn call_owned(self, args: Vec<u8>) -> RowCallResult {
        match self {
            RowSync::Borrowed(f) => f(&args),
            RowSync::Owned { owned, .. } => owned(args),
        }
    }
}

/// Runtime row record consumed by the SDK entry points.
#[doc(hidden)]
pub struct RowEntry {
    pub module: &'static str,
    pub leaf: &'static str,
    pub type_params: u32,
    pub is_async: bool,
    pub params_shape: fn() -> Vec<Shape>,
    pub ret_shape: fn() -> Shape,
    pub call_sync: RowSync,
    pub call_async: fn(u32, &[u8]) -> Result<(), Trap>,
    #[cfg(all(target_os = "wasi", target_env = "p3"))]
    pub call_async_p3: fn(u32, Vec<u8>) -> P3AsyncFuture,
}

impl RowDef {
    /// Convert a borrowed-args row literal into its runtime record.
    #[doc(hidden)]
    pub const fn into_row(self) -> RowEntry {
        RowEntry {
            module: self.module,
            leaf: self.leaf,
            type_params: self.type_params,
            is_async: self.is_async,
            params_shape: self.params_shape,
            ret_shape: self.ret_shape,
            call_sync: RowSync::Borrowed(self.call_sync),
            call_async: self.call_async,
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: self.call_async_p3,
        }
    }

    #[doc(hidden)]
    pub fn hash(&self, package: &str) -> u64 {
        let params = (self.params_shape)();
        let ret = (self.ret_shape)();
        rut_abi::provider::row_hash(&RowSpec {
            package_name: package,
            module_path: self.module,
            leaf: self.leaf,
            type_params: self.type_params,
            params: &params,
            ret,
            is_async: self.is_async,
        })
    }
}

impl RowEntry {
    #[doc(hidden)]
    pub const fn into_row(self) -> RowEntry {
        self
    }

    #[doc(hidden)]
    pub fn hash(&self, package: &str) -> u64 {
        let params = (self.params_shape)();
        let ret = (self.ret_shape)();
        rut_abi::provider::row_hash(&RowSpec {
            package_name: package,
            module_path: self.module,
            leaf: self.leaf,
            type_params: self.type_params,
            params: &params,
            ret,
            is_async: self.is_async,
        })
    }
}

// ---- global SDK state ----

fn global_async_map() -> &'static Mutex<BTreeMap<u32, GlobalAsyncState>> {
    static MAP: OnceLock<Mutex<BTreeMap<u32, GlobalAsyncState>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn with_global<R>(f: impl FnOnce(&mut BTreeMap<u32, GlobalAsyncState>) -> R) -> R {
    f(&mut global_async_map().lock().unwrap())
}

/// Cross-thread async states: every payload is an encoded `RowCallResult`
/// (`Send`), so a worker thread may resolve a pending future by its id.
enum GlobalAsyncState {
    Pending,
    PendingUnwakeable,
    Done(RowCallResult),
}

fn take_done(fut_id: u32) -> Option<RowCallResult> {
    with_global(|map| match map.get(&fut_id) {
        Some(GlobalAsyncState::Done(_)) => match map.remove(&fut_id) {
            Some(GlobalAsyncState::Done(r)) => Some(r),
            _ => None,
        },
        _ => None,
    })
}

type PollingMap = BTreeMap<u32, Box<dyn FnMut() -> RowCallResult>>;

thread_local! {
    static POLLING_MAP: std::cell::RefCell<PollingMap> =
        const { std::cell::RefCell::new(BTreeMap::new()) };
}

fn with_polling<R>(f: impl FnOnce(&mut PollingMap) -> R) -> R {
    POLLING_MAP.with(|cell| f(&mut cell.borrow_mut()))
}

fn take_polling(fut_id: u32) -> Option<Box<dyn FnMut() -> RowCallResult>> {
    with_polling(|map| map.remove(&fut_id))
}

fn drop_polling(fut_id: u32) {
    let old = take_polling(fut_id);
    drop(old);
}

// Internal continuation sentinels carried in `RowCallResult::status` between
// the adapted polling closure and `poll_result_block`; they never reach a
// result block.
const POLL_PENDING_STATUS: u32 = u32::MAX;
const POLL_UNWAKEABLE_STATUS: u32 = u32::MAX - 1;

fn poll_pending_result() -> RowCallResult {
    RowCallResult {
        status: POLL_PENDING_STATUS,
        payload: Vec::new(),
    }
}

fn poll_unwakeable_result() -> RowCallResult {
    RowCallResult {
        status: POLL_UNWAKEABLE_STATUS,
        payload: Vec::new(),
    }
}

fn adapt_poll<T: Wire + 'static>(
    cont: Box<dyn FnMut() -> AsyncPoll<T> + 'static>,
) -> Box<dyn FnMut() -> RowCallResult> {
    let mut current = Some(cont);
    Box::new(move || {
        let Some(mut cont) = current.take() else {
            return poll_unwakeable_result();
        };
        match cont() {
            AsyncPoll::Ready(outcome) => encode_outcome::<T>(outcome),
            AsyncPoll::Pending => {
                current = Some(cont);
                poll_pending_result()
            }
            AsyncPoll::PendingUnwakeable => {
                drop(cont);
                poll_unwakeable_result()
            }
            AsyncPoll::Poll(next) => {
                current = Some(next);
                poll_pending_result()
            }
        }
    })
}

fn opaque_locals() -> &'static Mutex<HashSet<u32>> {
    static SET: OnceLock<Mutex<HashSet<u32>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
}

static NEXT_OPAQUE: AtomicU32 = AtomicU32::new(1);

/// Mint a fresh provider-local opaque handle.
pub fn opaque() -> Opaque {
    let id = NEXT_OPAQUE.fetch_add(1, Ordering::Relaxed);
    let id = if id == 0 {
        NEXT_OPAQUE.fetch_add(1, Ordering::Relaxed)
    } else {
        id
    };
    opaque_locals().lock().unwrap().insert(id);
    Opaque(id)
}

thread_local! {
    static CURRENT_FUT: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// The fut id currently being started/polled by this thread.
pub fn current_fut_id() -> u32 {
    CURRENT_FUT.with(|c| c.get())
}

fn set_current_fut(id: u32) {
    CURRENT_FUT.with(|c| c.set(id));
}

/// Resolve a pending async row by its fut id and wake the host. Returns false
/// if the id is unknown or already terminal.
pub fn resolve_async<T: Wire>(fut_id: u32, outcome: RowOutcome<T>) -> bool {
    let result = encode_outcome(outcome);
    let old = with_global(|map| match map.get_mut(&fut_id) {
        Some(slot @ (GlobalAsyncState::Pending | GlobalAsyncState::PendingUnwakeable)) => {
            Some(std::mem::replace(slot, GlobalAsyncState::Done(result)))
        }
        _ => None,
    });
    match old {
        Some(old) => {
            drop(old);
            drop_polling(fut_id);
            let _ = wake(fut_id);
            true
        }
        None => false,
    }
}

/// Resolve the currently executing async row (`current_fut_id()`).
pub fn resolve_current<T: Wire>(outcome: RowOutcome<T>) -> bool {
    let id = current_fut_id();
    if id == 0 {
        return false;
    }
    resolve_async(id, outcome)
}

// ---- host API vtable / wake ----

fn host_api() -> &'static Mutex<Option<RutHostApiV1>> {
    static API: OnceLock<Mutex<Option<RutHostApiV1>>> = OnceLock::new();
    API.get_or_init(|| Mutex::new(None))
}

/// Signal the host that async row `fut_id` has a result ready.
pub fn wake(fut_id: u32) -> i32 {
    if fut_id == 0 {
        return -1;
    }
    #[cfg(all(
        target_arch = "wasm32",
        not(all(target_os = "wasi", target_env = "p3"))
    ))]
    {
        unsafe { host_wake(fut_id as i32) }
    }
    #[cfg(all(target_os = "wasi", target_env = "p3"))]
    {
        // Component async rows settle through the WIT async call; there is
        // no core `rut:provider_api` wake import on the component lane.
        0
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let api = host_api().lock().unwrap().as_ref().copied();
        match api {
            Some(api) => (api.wake)(api.userdata, fut_id),
            None => 0,
        }
    }
}

#[cfg(all(
    target_arch = "wasm32",
    not(all(target_os = "wasi", target_env = "p3"))
))]
#[link(wasm_import_module = "rut:provider_api")]
extern "C" {
    #[link_name = "wake"]
    fn host_wake(fut_id: i32) -> i32;
}

// ---- descriptor/result-block helpers ----

#[doc(hidden)]
pub fn describe_payload(package: &str, rows: &[RowEntry]) -> Option<Vec<u8>> {
    let mut shapes: Vec<Vec<Shape>> = Vec::with_capacity(rows.len());
    let mut rets: Vec<Shape> = Vec::with_capacity(rows.len());
    let mut hashes: Vec<u64> = Vec::with_capacity(rows.len());
    for row in rows {
        shapes.push((row.params_shape)());
        rets.push((row.ret_shape)());
        hashes.push(row.hash(package));
    }
    let desc_rows: Vec<rut_abi::provider::DescriptorRow<'_>> = rows
        .iter()
        .enumerate()
        .map(|(i, row)| rut_abi::provider::DescriptorRow {
            row_hash: hashes[i],
            type_params: row.type_params,
            params: &shapes[i],
            ret: rets[i],
            is_async: row.is_async,
        })
        .collect();
    let cap = 64 + rows.len() * (64 + shapes.iter().map(|s| s.len() * 5).sum::<usize>());
    let mut out = vec![0u8; cap.max(256)];
    let n = rut_abi::provider::encode_descriptor(package, &desc_rows, &mut out)?;
    out.truncate(n);
    Some(out)
}

fn make_block(result: RowCallResult) -> *mut u8 {
    let total = result.payload.len() + 16;
    let layout = std::alloc::Layout::from_size_align(total.max(1), 8).unwrap();
    let ptr = unsafe { std::alloc::alloc(layout) };
    if ptr.is_null() {
        return std::ptr::null_mut();
    }
    let hdr = ResultBlockHeader::new(
        ProviderResultStatus::from_u32(result.status).unwrap_or(ProviderResultStatus::Failed),
        result.payload.len() as u64,
    );
    let buf = unsafe { std::slice::from_raw_parts_mut(ptr, total) };
    hdr.encode(buf);
    buf[16..].copy_from_slice(&result.payload);
    ptr
}

fn free_block(ptr: *mut u8) -> i32 {
    if ptr.is_null() {
        return -1;
    }
    let hdr_bytes = unsafe { std::slice::from_raw_parts(ptr, 16) };
    let Some(hdr) = ResultBlockHeader::decode(hdr_bytes) else {
        return -1;
    };
    let Some(total) = hdr.total_len() else {
        return -1;
    };
    let layout = std::alloc::Layout::from_size_align(total.max(1), 8).unwrap();
    unsafe { std::alloc::dealloc(ptr, layout) };
    0
}

#[doc(hidden)]
pub fn alloc_raw(len: usize) -> *mut u8 {
    let layout = std::alloc::Layout::from_size_align(len.max(1), 8).unwrap();
    unsafe { std::alloc::alloc(layout) }
}

#[allow(clippy::not_unsafe_ptr_arg_deref)] // fixed ABI helpers take raw provider pointers by contract
#[doc(hidden)]
pub fn free_raw(ptr: *mut u8, len: usize) {
    if ptr.is_null() {
        return;
    }
    let layout = std::alloc::Layout::from_size_align(len.max(1), 8).unwrap();
    unsafe { std::alloc::dealloc(ptr, layout) };
}

type ResetHookList = Mutex<Vec<fn()>>;

fn reset_hooks() -> &'static ResetHookList {
    static HOOKS: OnceLock<ResetHookList> = OnceLock::new();
    HOOKS.get_or_init(|| Mutex::new(Vec::new()))
}

/// Register a reset hook invoked by `rut_host_reset_v1` before the SDK state
/// is cleared (used by native providers to join background worker threads
/// before library unload). Hooks run without any SDK state lock held.
pub fn on_reset(hook: fn()) {
    reset_hooks().lock().unwrap().push(hook);
}

type OpaqueDropHookList = Mutex<Vec<fn(u32)>>;

fn opaque_drop_hooks() -> &'static OpaqueDropHookList {
    static HOOKS: OnceLock<OpaqueDropHookList> = OnceLock::new();
    HOOKS.get_or_init(|| Mutex::new(Vec::new()))
}

/// Register a per-handle opaque-drop hook. The hook is invoked at most once
/// for each live provider-local opaque handle, either when the handle is
/// dropped via `rut_host_opaque_drop_v1` / the component `opaque-drop` export
/// or when [`reset_state`] releases every still-live handle. Hooks run
/// without any SDK state lock held.
pub fn on_opaque_drop(hook: fn(u32)) {
    opaque_drop_hooks().lock().unwrap().push(hook);
}

fn invoke_opaque_drop_hooks(local: u32) {
    let hooks = opaque_drop_hooks().lock().unwrap().clone();
    for hook in hooks {
        hook(local);
    }
}

#[doc(hidden)]
pub fn reset_state() {
    let hooks = reset_hooks().lock().unwrap().clone();
    for hook in hooks {
        hook();
    }
    let states = with_global(std::mem::take);
    drop(states);
    let polling = with_polling(std::mem::take);
    drop(polling);
    let live: Vec<u32> = {
        let set = opaque_locals().lock().unwrap();
        set.iter().copied().collect()
    };
    for local in &live {
        invoke_opaque_drop_hooks(*local);
    }
    if !live.is_empty() {
        let mut set = opaque_locals().lock().unwrap();
        for local in live {
            set.remove(&local);
        }
    }
}

#[doc(hidden)]
pub fn opaque_drop_local(local: u32) -> i32 {
    let removed = opaque_locals().lock().unwrap().remove(&local);
    if removed {
        invoke_opaque_drop_hooks(local);
    }
    0
}

#[doc(hidden)]
pub fn poll_result_block(fut_id: u32) -> *mut u8 {
    if let Some(done) = take_done(fut_id) {
        drop_polling(fut_id);
        return make_block(done);
    }
    if let Some(mut f) = take_polling(fut_id) {
        let result = f();
        if result.status == POLL_PENDING_STATUS {
            if let Some(done) = take_done(fut_id) {
                drop(f);
                return make_block(done);
            }
            with_global(|map| {
                map.insert(fut_id, GlobalAsyncState::Pending);
            });
            with_polling(|map| {
                map.insert(fut_id, f);
            });
            std::ptr::null_mut()
        } else if result.status == POLL_UNWAKEABLE_STATUS {
            drop(f);
            with_global(|map| {
                map.insert(fut_id, GlobalAsyncState::PendingUnwakeable);
            });
            std::ptr::null_mut()
        } else {
            drop(f);
            with_global(|map| {
                map.remove(&fut_id);
            });
            make_block(result)
        }
    } else {
        let state = with_global(|map| match map.get(&fut_id) {
            Some(GlobalAsyncState::Pending) => 0u8,
            Some(GlobalAsyncState::PendingUnwakeable) => 1u8,
            Some(GlobalAsyncState::Done(_)) => 2u8,
            None => 3u8,
        });
        match state {
            0 | 1 => std::ptr::null_mut(),
            2 => match take_done(fut_id) {
                Some(done) => make_block(done),
                None => (-1isize) as *mut u8,
            },
            _ => (-1isize) as *mut u8,
        }
    }
}

/// The `rut:provider/api` outcome record fields: result status code
/// (`ProviderResultStatus`), provider-local opaque handles in normalized
/// `refs` order, and the shared value-codec payload (or trap packet).
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComponentOutcome {
    pub status: u8,
    pub refs: Vec<u32>,
    pub payload: Vec<u8>,
}

impl ComponentOutcome {
    fn from_raw(status: u32, payload: Vec<u8>) -> ComponentOutcome {
        ComponentOutcome {
            status: u8::try_from(status).unwrap_or(ProviderResultStatus::Failed as u8),
            refs: Vec::new(),
            payload,
        }
    }
}

/// Convert a raw SDK row result into the component `outcome` fields: an OK
/// payload is normalized into the shared value codec with provider-local
/// opaque handles listed in `refs`; FAILED/CANCELLED payloads pass through.
#[doc(hidden)]
pub fn component_outcome_from_result(shape: Shape, result: RowCallResult) -> ComponentOutcome {
    if result.status != ProviderResultStatus::Ok as u32 {
        return ComponentOutcome::from_raw(result.status, result.payload);
    }
    match normalize_ok_payload(shape, result.payload) {
        Ok((refs, payload)) => ComponentOutcome {
            status: ProviderResultStatus::Ok as u8,
            refs,
            payload,
        },
        Err(trap) => {
            let failed = RowCallResult::failed(Trap::new(
                TrapKind::ProviderProtocol,
                format!("provider result decode failed: {}", trap.message),
            ));
            ComponentOutcome::from_raw(failed.status, failed.payload)
        }
    }
}

fn normalize_ok_payload(shape: Shape, payload: Vec<u8>) -> Result<(Vec<u32>, Vec<u8>), Trap> {
    let ty = codec::parse_shape(&shape)?;
    let mut cur = Cursor::from_vec(payload);
    let value = codec::decode_ty(&ty, &mut cur)?;
    cur.finish()?;
    let mut refs = Vec::new();
    let mut out = Vec::new();
    codec::encode_normalized_ty(&ty, &value, &mut refs, &mut out)?;
    Ok((refs, out))
}

#[doc(hidden)]
pub fn cancel_async_id(fut_id: u32) -> i32 {
    let removed = with_global(|map| map.remove(&fut_id));
    drop(removed);
    drop_polling(fut_id);
    0
}

#[doc(hidden)]
pub fn start_async_row(row: &RowEntry, fut_id: u32, args: &[u8]) -> Result<(), Trap> {
    if !row.is_async {
        return Err(Trap::new(TrapKind::Invalid, "row is not async"));
    }
    with_global(|map| {
        map.insert(fut_id, GlobalAsyncState::Pending);
    });
    drop_polling(fut_id);
    set_current_fut(fut_id);
    let res = (row.call_async)(fut_id, args);
    set_current_fut(0);
    if res.is_err() {
        let removed = with_global(|map| map.remove(&fut_id));
        drop(removed);
        drop_polling(fut_id);
    } else {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let pending =
                with_global(|map| matches!(map.get(&fut_id), Some(GlobalAsyncState::Pending)));
            if pending {
                // Native SDK rows that are pending register a native wake
                // source on the host vtable (the host tracks it per future).
                let _ = wake(fut_id);
            }
        }
    }
    res
}

pub fn dispatch_call(row: &RowEntry, package: &str, row_hash: u64, args: &[u8]) -> RowCallResult {
    if row.hash(package) != row_hash {
        return RowCallResult::failed(Trap::new(TrapKind::Invalid, "row hash mismatch"));
    }
    row.call_sync.call_borrowed(args)
}

fn dispatch_call_owned(
    row: &RowEntry,
    package: &str,
    row_hash: u64,
    args: Vec<u8>,
) -> RowCallResult {
    if row.hash(package) != row_hash {
        return RowCallResult::failed(Trap::new(TrapKind::Invalid, "row hash mismatch"));
    }
    row.call_sync.call_owned(args)
}

/// Sync entry point for an owned args buffer (the component lane moves its
/// WIT `list<u8>` args here without copying).
#[doc(hidden)]
pub fn call_sync_entry(
    rows: &[RowEntry],
    package: &str,
    row_hash: u64,
    args: Vec<u8>,
) -> RowCallResult {
    catch_native(
        move || match rows.iter().find(|r| r.hash(package) == row_hash) {
            Some(row) if !row.is_async => {
                let row: &'static RowEntry = unsafe { &*(row as *const RowEntry) };
                dispatch_call_owned(row, package, row_hash, args)
            }
            Some(_) => RowCallResult::failed(Trap::new(TrapKind::Invalid, "row is async")),
            None => RowCallResult::failed(Trap::new(TrapKind::Invalid, "unknown row hash")),
        },
        panic_result(),
    )
}

/// Sync entry point for a borrowed args slice (the core wasm/native lanes
/// copy the slice once into the cursor's shared backing).
fn call_sync_entry_slice(
    rows: &[RowEntry],
    package: &str,
    row_hash: u64,
    args: &[u8],
) -> RowCallResult {
    catch_native(
        move || match rows.iter().find(|r| r.hash(package) == row_hash) {
            Some(row) if !row.is_async => {
                let row: &'static RowEntry = unsafe { &*(row as *const RowEntry) };
                dispatch_call(row, package, row_hash, args)
            }
            Some(_) => RowCallResult::failed(Trap::new(TrapKind::Invalid, "row is async")),
            None => RowCallResult::failed(Trap::new(TrapKind::Invalid, "unknown row hash")),
        },
        panic_result(),
    )
}

#[doc(hidden)]
pub fn call_async_entry(
    rows: &[RowEntry],
    package: &str,
    row_hash: u64,
    args: &[u8],
    fut_id: u32,
) -> Result<(), Trap> {
    match rows.iter().find(|r| r.hash(package) == row_hash) {
        Some(row) => {
            let row: &'static RowEntry = unsafe { &*(row as *const RowEntry) };
            start_async_row(row, fut_id, args)
        }
        None => Err(Trap::new(TrapKind::Invalid, "unknown row hash")),
    }
}

#[cfg(target_arch = "wasm32")]
mod panic_capture {
    //! Silent recording panic hook for wasm provider instances: the default
    //! Rust panic printer would write backtrace text to WASI/browser stderr,
    //! so the SDK replaces it once with a hook that only records a bounded
    //! panic message. Native builds never touch the host panic hook.

    use std::sync::{Mutex, Once};

    static INSTALL: Once = Once::new();
    static LAST_PANIC: Mutex<String> = Mutex::new(String::new());

    pub fn install() {
        INSTALL.call_once(|| {
            std::panic::set_hook(Box::new(|info| {
                let message = if let Some(s) = info.payload().downcast_ref::<&str>() {
                    (*s).to_owned()
                } else if let Some(s) = info.payload().downcast_ref::<String>() {
                    s.clone()
                } else {
                    "provider panicked".to_owned()
                };
                let bounded: String = message.chars().take(512).collect();
                if let Ok(mut slot) = LAST_PANIC.lock() {
                    *slot = bounded;
                }
            }));
        });
    }

    pub fn take_recorded() -> Option<String> {
        LAST_PANIC.lock().ok().and_then(|mut slot| {
            let message = std::mem::take(&mut *slot);
            if message.is_empty() {
                None
            } else {
                Some(message)
            }
        })
    }
}

/// Install the SDK's silent recording panic hook on wasm32 targets (once per
/// provider instance). Native builds leave the host panic hook untouched.
/// Every `provider!` export calls this before dispatching.
#[doc(hidden)]
pub fn install_panic_hook() {
    #[cfg(target_arch = "wasm32")]
    {
        panic_capture::install();
    }
}

#[doc(hidden)]
pub fn catch_native<T>(f: impl FnOnce() -> T, fallback: T) -> T {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = fallback;
        f()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
            Ok(v) => v,
            Err(_) => fallback,
        }
    }
}

#[doc(hidden)]
pub fn panic_result() -> RowCallResult {
    #[cfg(target_arch = "wasm32")]
    {
        if let Some(message) = panic_capture::take_recorded() {
            return RowCallResult::failed(Trap::new(
                TrapKind::Panic,
                format!("provider row panicked: {message}"),
            ));
        }
    }
    RowCallResult::failed(Trap::new(TrapKind::Panic, "provider row panicked"))
}

#[doc(hidden)]
pub fn make_result_block(result: RowCallResult) -> *mut u8 {
    make_block(result)
}

#[doc(hidden)]
pub fn free_result_block(ptr: *mut u8) -> i32 {
    free_block(ptr)
}

// ---- type-token helpers used by the row macros ----

/// The one provider row type grammar shared by params and returns: base
/// scalars (`i8`/`i16`/`i32`/`i64`/`u8`/`u16`/`u32`/`u64`/`f32`/`f64`/`bool`),
/// `str` (`RutStrHandle`), `bytes` (`RutBytesHandle`), `opaque`, `[T]`
/// (`RutArrayHandle<T>`), `map<K, V>` (`RutMapHandle<K, V>`), `()`, tuples of
/// 1-8 elements, and `?T` / `Option<T>` (both normalize to Rust `Option<T>`
/// and `Shape::opt`). Map keys are restricted to integer primitives, `bool`,
/// `str`, or `bytes`; nested options are rejected at compile time.
#[doc(hidden)]
#[macro_export]
macro_rules! __rut_type {
    ($($tokens:tt)+) => {
        $crate::__rut_parse_one!(__rut_one_emit [] ; no ; $($tokens)+)
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_one_emit {
    ([] [$($t:tt)+]) => { $($t)+ };
    ([] []) => {
        compile_error!("expected a provider row type")
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_parse_one {
    ($cb:ident $payload:tt ; $no:ident ; $($tokens:tt)+) => {
        $crate::__rut_parse!(@go $cb $payload $no [[single]] [] [] [$($tokens)+])
    };
    ($cb:ident $payload:tt ; $no:ident ;) => {
        compile_error!("expected a provider row type")
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_parse_list {
    ($cb:ident $payload:tt ; $no:ident ;) => {
        $crate::$cb!($payload)
    };
    ($cb:ident $payload:tt ; $no:ident ; $($tokens:tt)+) => {
        $crate::__rut_parse!(@go $cb $payload $no [[args]] [] [] [$($tokens)+])
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_start_option_suffix {
    (yes $($rest:tt)*) => {
        compile_error!("nested option type is not supported in a provider row: `?T` / `Option<T>` cannot wrap another option")
    };
    (no $cb:ident $payload:tt [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [$($rest:tt)*]) => {
        $crate::__rut_parse!(@go $cb $payload yes [[optclose] $($stack)*]
            [$($out)* ::std::option::Option<] [$($groups)*] [$($rest)*])
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_start_option_gt {
    (yes $($rest:tt)*) => {
        compile_error!("nested option type is not supported in a provider row: `?T` / `Option<T>` cannot wrap another option")
    };
    (no $cb:ident $payload:tt [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [$($rest:tt)*]) => {
        $crate::__rut_parse!(@go $cb $payload yes [[gtopt] $($stack)*]
            [$($out)* ::std::option::Option<] [$($groups)*] [$($rest)*])
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_start_nil {
    (yes $($rest:tt)*) => {
        compile_error!("unsupported option payload `()`: `?T` / `Option<T>` cannot wrap nil")
    };
    (no $cb:ident $payload:tt [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [$($rest:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload no [$($stack)*]
            [$($out)* ()] [$($groups)*] [$($rest)*])
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_map_key_type {
    (i8) => { i8 };
    (i16) => { i16 };
    (i32) => { i32 };
    (i64) => { i64 };
    (u8) => { u8 };
    (u16) => { u16 };
    (u32) => { u32 };
    (u64) => { u64 };
    (bool) => { bool };
    (str) => { $crate::RutStrHandle };
    (bytes) => { $crate::RutBytesHandle };
    ($($other:tt)*) => {
        compile_error!(concat!(
            "unsupported map key type `",
            stringify!($($other)*),
            "` (map keys are integer primitives, bool, str, or bytes)"
        ))
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_parse {
    // @go: parse one type starting at the front of the token stream.
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] []) => {
        compile_error!("expected a provider row type")
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [i8 $($rest:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload $no [$($stack)*] [$($out)* i8] [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [i16 $($rest:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload $no [$($stack)*] [$($out)* i16] [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [i32 $($rest:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload $no [$($stack)*] [$($out)* i32] [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [i64 $($rest:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload $no [$($stack)*] [$($out)* i64] [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [u8 $($rest:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload $no [$($stack)*] [$($out)* u8] [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [u16 $($rest:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload $no [$($stack)*] [$($out)* u16] [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [u32 $($rest:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload $no [$($stack)*] [$($out)* u32] [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [u64 $($rest:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload $no [$($stack)*] [$($out)* u64] [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [f32 $($rest:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload $no [$($stack)*] [$($out)* f32] [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [f64 $($rest:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload $no [$($stack)*] [$($out)* f64] [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [bool $($rest:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload $no [$($stack)*] [$($out)* bool] [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [str $($rest:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload $no [$($stack)*] [$($out)* $crate::RutStrHandle] [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [bytes $($rest:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload $no [$($stack)*] [$($out)* $crate::RutBytesHandle] [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [opaque $($rest:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload $no [$($stack)*] [$($out)* $crate::Opaque] [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [() $($rest:tt)*]) => {
        $crate::__rut_start_nil!($no $cb $payload [$($stack)*] [$($out)*] [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [Option < $($rest:tt)*]) => {
        $crate::__rut_start_option_gt!($no $cb $payload [$($stack)*] [$($out)*] [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [? $($rest:tt)*]) => {
        $crate::__rut_start_option_suffix!($no $cb $payload [$($stack)*] [$($out)*] [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [[ $($inner:tt)+ ] $($rest:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload $no [$($stack)*]
            [$($out)* $crate::RutArrayHandle< $crate::__rut_parse_one!(__rut_one_emit [] ; $no ; $($inner)+) >]
            [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [( $($inner:tt)+ ) $($rest:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload $no [$($stack)*]
            [$($out)* $crate::__rut_parse_list!(__rut_tuple_emit [] ; $no ; $($inner)+)]
            [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [map < $k:ident , $($rest:tt)*]) => {
        $crate::__rut_parse!(@go $cb $payload $no [[gtmap] $($stack)*]
            [$($out)* $crate::RutMapHandle< $crate::__rut_map_key_type!($k),]
            [$($groups)*] [$($rest)*])
    };
    (@go $cb:ident $payload:tt $no:ident [$($stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [$t:tt $($rest:tt)*]) => {
        compile_error!(concat!(
            "unsupported provider row type `",
            stringify!($t $($rest)*),
            "` (supported: i8, i16, i32, i64, u8, u16, u32, u64, f32, f64, bool, str, bytes, opaque, [T], map<K, V>, (), tuples of 1-8, ?T, Option<T>)"
        ))
    };

    // @complete: finish the current type or close a pending wrapper.
    (@complete $cb:ident $payload:tt $no:ident [[single] $($rest_stack:tt)*] [$($out:tt)*] [$($groups:tt)*] []) => {
        $crate::$cb!($payload $($groups)* [$($out)*])
    };
    (@complete $cb:ident $payload:tt $no:ident [[single] $($rest_stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [$($tokens:tt)+]) => {
        compile_error!(concat!(
            "trailing tokens after provider row type: `",
            stringify!($($tokens)+),
            "`"
        ))
    };
    (@complete $cb:ident $payload:tt $no:ident [[gtmap] $($rest_stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [> $($rest:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload $no [$($rest_stack)*] [$($out)* >] [$($groups)*] [$($rest)*])
    };
    (@complete $cb:ident $payload:tt $no:ident [[gtmap] $($rest_stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [$($tokens:tt)*]) => {
        compile_error!("expected `>` to close a map type")
    };
    (@complete $cb:ident $payload:tt $no:ident [[gtopt] $($rest_stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [> $($rest:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload no [$($rest_stack)*] [$($out)* >] [$($groups)*] [$($rest)*])
    };
    (@complete $cb:ident $payload:tt $no:ident [[gtopt] $($rest_stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [$($tokens:tt)*]) => {
        compile_error!("expected `>` to close an Option type")
    };
    (@complete $cb:ident $payload:tt $no:ident [[optclose] $($rest_stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [$($tokens:tt)*]) => {
        $crate::__rut_parse!(@complete $cb $payload no [$($rest_stack)*] [$($out)* >] [$($groups)*] [$($tokens)*])
    };
    (@complete $cb:ident $payload:tt $no:ident [[args] $($rest_stack:tt)*] [$($out:tt)*] [$($groups:tt)*] []) => {
        $crate::$cb!($payload $($groups)* [$($out)*])
    };
    (@complete $cb:ident $payload:tt $no:ident [[args] $($rest_stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [,]) => {
        $crate::$cb!($payload $($groups)* [$($out)*])
    };
    (@complete $cb:ident $payload:tt $no:ident [[args] $($rest_stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [, $($rest:tt)+]) => {
        $crate::__rut_parse!(@go $cb $payload $no [[args] $($rest_stack)*] [] [$($groups)* [$($out)*]] [$($rest)+])
    };
    (@complete $cb:ident $payload:tt $no:ident [[args] $($rest_stack:tt)*] [$($out:tt)*] [$($groups:tt)*] [$($tokens:tt)+]) => {
        compile_error!(concat!(
            "expected `,` or end of provider row types, found `",
            stringify!($($tokens)+),
            "`"
        ))
    };
    (@complete $cb:ident $payload:tt $no:ident [] [$($out:tt)*] [$($groups:tt)*] [$($tokens:tt)*]) => {
        compile_error!("internal provider type parser error: empty continuation stack")
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_shapes {
    () => { ::std::vec::Vec::<$crate::Shape>::new() };
    ($($tokens:tt)+) => {
        $crate::__rut_parse_list!(__rut_shapes_emit [] ; no ; $($tokens)+)
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_shapes_emit {
    ([] $($groups:tt)*) => {
        $crate::__rut_shapes_from!([] $($groups)*)
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_shapes_from {
    ([$($out:tt)*]) => {
        ::std::vec![ $($out)* ]
    };
    ([$($out:tt)*] [$($t:tt)+] $($rest:tt)*) => {
        $crate::__rut_shapes_from!(
            [$($out)* <$($t)+ as $crate::Wire>::shape(),]
            $($rest)*
        )
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_tuple_emit {
    ([] [$($a:tt)+]) => {
        ($($a)+,)
    };
    ([] [$($a:tt)+] [$($b:tt)+]) => {
        ($($a)+, $($b)+,)
    };
    ([] [$($a:tt)+] [$($b:tt)+] [$($c:tt)+]) => {
        ($($a)+, $($b)+, $($c)+,)
    };
    ([] [$($a:tt)+] [$($b:tt)+] [$($c:tt)+] [$($d:tt)+]) => {
        ($($a)+, $($b)+, $($c)+, $($d)+,)
    };
    ([] [$($a:tt)+] [$($b:tt)+] [$($c:tt)+] [$($d:tt)+] [$($e:tt)+]) => {
        ($($a)+, $($b)+, $($c)+, $($d)+, $($e)+,)
    };
    ([] [$($a:tt)+] [$($b:tt)+] [$($c:tt)+] [$($d:tt)+] [$($e:tt)+] [$($f:tt)+]) => {
        ($($a)+, $($b)+, $($c)+, $($d)+, $($e)+, $($f)+,)
    };
    ([] [$($a:tt)+] [$($b:tt)+] [$($c:tt)+] [$($d:tt)+] [$($e:tt)+] [$($f:tt)+] [$($g:tt)+]) => {
        ($($a)+, $($b)+, $($c)+, $($d)+, $($e)+, $($f)+, $($g)+,)
    };
    ([] [$($a:tt)+] [$($b:tt)+] [$($c:tt)+] [$($d:tt)+] [$($e:tt)+] [$($f:tt)+] [$($g:tt)+] [$($h:tt)+]) => {
        ($($a)+, $($b)+, $($c)+, $($d)+, $($e)+, $($f)+, $($g)+, $($h)+,)
    };
    ($($other:tt)*) => {
        compile_error!("provider row tuple type must have 1 to 8 elements")
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_body_types {
    ([ ( $mode:ident ) ( $($cursor:tt)+ ) ( $ret:ty ) ( $handler:path ) ]) => {
        $crate::__rut_body_scan!(
            @scan $mode, ($($cursor)+), ($ret), ($handler),
            [], [], [v0 v1 v2 v3 v4 v5 v6 v7]
        )
    };
    ([ ( $mode:ident ) ( $($cursor:tt)+ ) ( $ret:ty ) ( $handler:path ) ] $($group:tt)+) => {
        $crate::__rut_body_scan!(
            @scan $mode, ($($cursor)+), ($ret), ($handler),
            [], [], [v0 v1 v2 v3 v4 v5 v6 v7] $($group)+
        )
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_body_scan {
    (@scan $mode:ident, ($cursor:expr), ($ret:ty), ($handler:path),
     [$($lets:tt)*], [$($names:ident)*], [$($next:ident)*]) => {
        $crate::__rut_body_emit!($mode, $cursor, $ret, $handler, [$($lets)*], [$($names)*])
    };
    (@scan $mode:ident, ($cursor:expr), ($ret:ty), ($handler:path),
     [$($lets:tt)*], [$($names:ident)*], [$n:ident $($more:ident)*] [$($t:tt)+] $($rest:tt)*) => {
        $crate::__rut_body_scan!(
            @scan $mode, ($cursor), ($ret), ($handler),
            [$($lets)*
             let $n = <$($t)+ as $crate::Wire>::decode($cursor)?;],
            [$($names)* $n],
            [$($more)*] $($rest)*
        )
    };
    (@scan $mode:ident, ($cursor:expr), ($ret:ty), ($handler:path),
     [$($lets:tt)*], [$($names:ident)*], [], $($rest:tt)*) => {
        compile_error!("provider row supports at most 8 arguments")
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_body_emit {
    (sync, $cursor:expr, $ret:ty, $handler:path, [$($lets:tt)*], [$($names:ident)*]) => {{
        $($lets)*
        let out: $crate::RowOutcome<$ret> = $handler($($names),*);
        ::std::result::Result::Ok(out)
    }};
    (async, $cursor:expr, $ret:ty, $handler:path, [$($lets:tt)*], [$($names:ident)*]) => {{
        $($lets)*
        let out: $crate::AsyncPoll<$ret> = $handler($($names),*).into();
        ::std::result::Result::Ok(out)
    }};
    (p3, $cursor:expr, $ret:ty, $handler:path, [$($lets:tt)*], [$($names:ident)*]) => {{
        $($lets)*
        let out: $crate::RowOutcome<$ret> = $handler($($names),*).await;
        ::std::result::Result::<$crate::RowOutcome<$ret>, $crate::Trap>::Ok(out)
    }};
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_sync_body {
    ($cur:expr, $ret:ty, $handler:path ; $($arg:tt)*) => {
        (|| -> ::std::result::Result<$crate::RowOutcome<$ret>, $crate::Trap> {
            $crate::__rut_parse_list!(
                __rut_body_types [ (sync) ($cur) ($ret) ($handler) ] ; no ; $($arg)*
            )
        })()
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_async_body {
    ($cur:expr, $ret:ty, $handler:path ; $($arg:tt)*) => {
        (|| -> ::std::result::Result<$crate::AsyncPoll<$ret>, $crate::Trap> {
            $crate::__rut_parse_list!(
                __rut_body_types [ (async) ($cur) ($ret) ($handler) ] ; no ; $($arg)*
            )
        })()
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_async_p3_body {
    ($cur:expr, $ret:ty, $handler:path ; $($arg:tt)*) => {
        (async {
            $crate::__rut_parse_list!(
                __rut_body_types [ (p3) ($cur) ($ret) ($handler) ] ; no ; $($arg)*
            )
        })
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_sync_call {
    ($cursor:expr, [$($ret:tt)+], $handler:ident ; $($arg:tt)*) => {{
        let mut cur = $cursor;
        let body = $crate::__rut_sync_body!(
            &mut cur, $crate::__rut_type!($($ret)+), $handler ; $($arg)*
        );
        if cur.finish().is_ok() {
            match body {
                ::std::result::Result::Ok(out) => {
                    $crate::encode_outcome::<$crate::__rut_type!($($ret)+)>(out)
                }
                ::std::result::Result::Err(t) => {
                    $crate::encode_outcome::<$crate::__rut_type!($($ret)+)>(
                        $crate::RowOutcome::Failed(t),
                    )
                }
            }
        } else {
            $crate::encode_outcome::<$crate::__rut_type!($($ret)+)>($crate::RowOutcome::Failed(
                $crate::Trap::new($crate::TrapKind::Invalid, "trailing row args"),
            ))
        }
    }};
}

/// Declare a synchronous provider row. Params and return use the shared row
/// type grammar: scalars, `str` (`RutStrHandle`), `bytes`
/// (`RutBytesHandle`), `[T]` (`RutArrayHandle<T>`), `map<K, V>`
/// (`RutMapHandle<K, V>`), `opaque`, `()`, tuples of 1-8, `?T`, and
/// `Option<T>`; rows accept 0-8 arguments (`type_params` counts leading
/// generic type-id leaves).
#[macro_export]
macro_rules! sync_row {
    (module = $m:literal, type_params = $tp:literal, $name:ident : ($($arg:tt)*) -> $($ret:tt)+) => {
        $crate::RowEntry {
            module: $m,
            leaf: stringify!($name),
            type_params: $tp,
            is_async: false,
            params_shape: || $crate::__rut_shapes!($($arg)*),
            ret_shape: || <$crate::__rut_type!($($ret)+) as $crate::Wire>::shape(),
            call_sync: $crate::RowSync::Owned {
                borrowed: |bytes: &[u8]| {
                    $crate::__rut_sync_call!(
                        $crate::Cursor::new(bytes), [$($ret)+], $name ; $($arg)*
                    )
                },
                owned: |bytes: ::std::vec::Vec<u8>| {
                    $crate::__rut_sync_call!(
                        $crate::Cursor::from_vec(bytes), [$($ret)+], $name ; $($arg)*
                    )
                },
            },
            call_async: |_fut: u32, _bytes: &[u8]| {
                ::std::result::Result::Err($crate::Trap::new(
                    $crate::TrapKind::Invalid,
                    "sync row called async",
                ))
            },
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: $crate::component::not_async_row,
        }
    };
    (module = $m:literal, $name:ident : ($($arg:tt)*) -> $($ret:tt)+) => {
        $crate::sync_row!(module = $m, type_params = 0, $name : ($($arg)*) -> $($ret)+)
    };
}

#[doc(hidden)]
pub fn async_pending_unwakeable(fut_id: u32) {
    let old = with_global(|map| map.insert(fut_id, GlobalAsyncState::PendingUnwakeable));
    drop(old);
    drop_polling(fut_id);
}

#[doc(hidden)]
pub fn async_ready(fut_id: u32, result: RowCallResult) {
    let old = with_global(|map| map.insert(fut_id, GlobalAsyncState::Done(result)));
    drop(old);
    drop_polling(fut_id);
}

#[doc(hidden)]
pub fn async_polling<T: Wire + 'static>(
    fut_id: u32,
    cont: Box<dyn FnMut() -> AsyncPoll<T> + 'static>,
) {
    with_global(|map| {
        map.insert(fut_id, GlobalAsyncState::Pending);
    });
    let old = with_polling(|map| map.insert(fut_id, adapt_poll(cont)));
    drop(old);
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_async_ready {
    ($fut:expr, $r:expr) => {
        $crate::async_ready($fut, $r)
    };
}

/// Declare an asynchronous provider row (core `AsyncPoll` lane and WASI 0.3
/// component async lane). Params and return use the shared row type grammar:
/// scalars, `str` (`RutStrHandle`), `bytes` (`RutBytesHandle`), `[T]`
/// (`RutArrayHandle<T>`), `map<K, V>` (`RutMapHandle<K, V>`), `opaque`,
/// `()`, tuples of 1-8, `?T`, and `Option<T>`; rows accept 0-8 arguments
/// (`type_params` counts leading generic type-id leaves).
#[macro_export]
macro_rules! async_row {
    (module = $m:literal, type_params = $tp:literal, $name:ident : ($($arg:tt)*) -> $($ret:tt)+) => {
        $crate::RowEntry {
            module: $m,
            leaf: stringify!($name),
            type_params: $tp,
            is_async: true,
            params_shape: || $crate::__rut_shapes!($($arg)*),
            ret_shape: || <$crate::__rut_type!($($ret)+) as $crate::Wire>::shape(),
            call_sync: $crate::RowSync::Borrowed(|_bytes: &[u8]| {
                $crate::encode_outcome::<$crate::__rut_type!($($ret)+)>($crate::RowOutcome::Failed(
                    $crate::Trap::new($crate::TrapKind::Invalid, "async row called sync"),
                ))
            }),
            call_async: {
                #[cfg(not(all(target_os = "wasi", target_env = "p3")))]
                {
                    |fut: u32, bytes: &[u8]| -> ::std::result::Result<(), $crate::Trap> {
                        let mut cur = $crate::Cursor::new(bytes);
                        let body = $crate::__rut_async_body!(&mut cur, $crate::__rut_type!($($ret)+), $name ; $($arg)*);
                        if cur.finish().is_err() {
                            return ::std::result::Result::Err($crate::Trap::new(
                                $crate::TrapKind::Invalid,
                                "trailing row args",
                            ));
                        }
                        match body? {
                            $crate::AsyncPoll::Ready(out) => {
                                let r = $crate::encode_outcome::<$crate::__rut_type!($($ret)+)>(out);
                                $crate::__rut_async_ready!(fut, r);
                                ::std::result::Result::Ok(())
                            }
                            $crate::AsyncPoll::Pending => ::std::result::Result::Ok(()),
                            $crate::AsyncPoll::PendingUnwakeable => {
                                $crate::async_pending_unwakeable(fut);
                                ::std::result::Result::Ok(())
                            }
                            $crate::AsyncPoll::Poll(cont) => {
                                $crate::async_polling::<$crate::__rut_type!($($ret)+)>(fut, cont);
                                ::std::result::Result::Ok(())
                            }
                        }
                    }
                }
                #[cfg(all(target_os = "wasi", target_env = "p3"))]
                {
                    |_fut: u32, _bytes: &[u8]| -> ::std::result::Result<(), $crate::Trap> {
                        ::std::result::Result::Err($crate::Trap::new(
                            $crate::TrapKind::Invalid,
                            "core async dispatch unavailable on component lane",
                        ))
                    }
                }
            },
            #[cfg(all(target_os = "wasi", target_env = "p3"))]
            call_async_p3: |_token: u32, bytes: ::std::vec::Vec<u8>| -> $crate::P3AsyncFuture {
                ::std::boxed::Box::pin(async move {
                    let mut cur = $crate::Cursor::from_vec(bytes);
                    let body = $crate::__rut_async_p3_body!(&mut cur, $crate::__rut_type!($($ret)+), $name ; $($arg)*).await;
                    match body {
                        ::std::result::Result::Ok(out) if cur.finish().is_ok() => {
                            $crate::encode_outcome::<$crate::__rut_type!($($ret)+)>(out)
                        }
                        ::std::result::Result::Ok(_) => {
                            $crate::encode_outcome::<$crate::__rut_type!($($ret)+)>(
                                $crate::RowOutcome::Failed($crate::Trap::new(
                                    $crate::TrapKind::Invalid,
                                    "trailing row args",
                                )),
                            )
                        }
                        ::std::result::Result::Err(trap) => {
                            $crate::encode_outcome::<$crate::__rut_type!($($ret)+)>(
                                $crate::RowOutcome::Failed(trap),
                            )
                        }
                    }
                })
            },
        }
    };
    (module = $m:literal, $name:ident : ($($arg:tt)*) -> $($ret:tt)+) => {
        $crate::async_row!(module = $m, type_params = 0, $name : ($($arg)*) -> $($ret)+)
    };
}

/// Declare a provider package and its complete ABI v1 export surface. Rows
/// follow the shared type grammar (`?T`/`Option<T>`, scalars, `str`, `bytes`,
/// `[T]`, `map<K, V>`, `opaque`, `()`, tuples of 1-8) and 0-8 argument arity
/// on all lanes. `str`/`bytes`/`[T]`/`map<K, V>` cross as the shared
/// `RutStrHandle`/`RutBytesHandle`/`RutArrayHandle`/`RutMapHandle` handles.
/// Every export installs the wasm32 silent panic hook once before dispatch;
/// hooks are registered through [`on_reset`] and [`on_opaque_drop`].
#[macro_export]
macro_rules! provider {
    (package = $pkg:literal, rows = [ $($row:expr),* $(,)? ]) => {
        /// Package name embedded in the provider descriptor.
        pub const RUT_PROVIDER_PACKAGE: &str = $pkg;
        static RUT_PROVIDER_ROWS: &[$crate::RowEntry] = &[ $( ($row).into_row() ),* ];

        #[cfg(all(target_arch = "wasm32", not(all(target_os = "wasi", target_env = "p3"))))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_abi_v1() -> i32 {
            $crate::install_panic_hook();
            $crate::ABI_VERSION as i32
        }
        #[cfg(not(target_arch = "wasm32"))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_abi_v1() -> u32 {
            $crate::install_panic_hook();
            $crate::ABI_VERSION
        }

        #[cfg(all(target_arch = "wasm32", not(all(target_os = "wasi", target_env = "p3"))))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_init_v1() -> i32 {
            $crate::install_panic_hook();
            0
        }
        #[cfg(not(target_arch = "wasm32"))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_init_v1(api: *const $crate::RutHostApiV1) -> i32 {
            $crate::install_panic_hook();
            $crate::catch_native(move || $crate::init_native(api), -1)
        }

        #[cfg(not(all(target_os = "wasi", target_env = "p3")))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_reset_v1() -> i32 {
            $crate::install_panic_hook();
            $crate::catch_native(
                move || {
                    $crate::reset_state();
                    0
                },
                -1,
            )
        }

        #[cfg(all(target_arch = "wasm32", not(all(target_os = "wasi", target_env = "p3"))))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_alloc_v1(len: i32) -> i32 {
            $crate::install_panic_hook();
            $crate::catch_native(
                move || {
                    if len <= 0 {
                        return 0;
                    }
                    $crate::alloc_raw(len as usize) as i32
                },
                0,
            )
        }
        #[cfg(not(target_arch = "wasm32"))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_alloc_v1(len: usize) -> *mut u8 {
            $crate::install_panic_hook();
            $crate::catch_native(
                move || {
                    if len == 0 {
                        return ::std::ptr::null_mut();
                    }
                    $crate::alloc_raw(len)
                },
                ::std::ptr::null_mut(),
            )
        }

        #[cfg(all(target_arch = "wasm32", not(all(target_os = "wasi", target_env = "p3"))))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_free_v1(ptr: i32, len: i32) -> i32 {
            $crate::install_panic_hook();
            $crate::catch_native(
                move || {
                    if ptr <= 0 || len < 0 {
                        return -1;
                    }
                    $crate::free_raw(ptr as usize as *mut u8, len as usize);
                    0
                },
                -1,
            )
        }
        #[cfg(not(target_arch = "wasm32"))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_free_v1(ptr: *mut u8, len: usize) -> i32 {
            $crate::install_panic_hook();
            $crate::catch_native(
                move || {
                    if ptr.is_null() {
                        return -1;
                    }
                    $crate::free_raw(ptr, len);
                    0
                },
                -1,
            )
        }

        #[cfg(all(target_arch = "wasm32", not(all(target_os = "wasi", target_env = "p3"))))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_result_free_v1(ptr: i32) -> i32 {
            $crate::install_panic_hook();
            $crate::catch_native(
                move || {
                    if ptr <= 0 {
                        return -1;
                    }
                    $crate::free_result_block(ptr as usize as *mut u8)
                },
                -1,
            )
        }
        #[cfg(not(target_arch = "wasm32"))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_result_free_v1(ptr: *mut u8) -> i32 {
            $crate::install_panic_hook();
            $crate::catch_native(move || $crate::free_result_block(ptr), -1)
        }

        #[cfg(all(target_arch = "wasm32", not(all(target_os = "wasi", target_env = "p3"))))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_describe_v1() -> i32 {
            $crate::install_panic_hook();
            $crate::catch_native(
                move || match $crate::describe_payload(RUT_PROVIDER_PACKAGE, RUT_PROVIDER_ROWS) {
                    Some(payload) => {
                        let mut r = $crate::RowCallResult::ok_from_payload(payload);
                        r.block_ptr()
                    }
                    None => 0,
                },
                0,
            )
        }
        #[cfg(not(target_arch = "wasm32"))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_describe_v1(out_block: *mut *mut u8) -> i32 {
            $crate::install_panic_hook();
            $crate::catch_native(
                move || {
                    if out_block.is_null() {
                        return -1;
                    }
                    match $crate::describe_payload(RUT_PROVIDER_PACKAGE, RUT_PROVIDER_ROWS) {
                        Some(payload) => {
                            let ptr = $crate::describe_block(payload);
                            if ptr.is_null() {
                                -1
                            } else {
                                unsafe { *out_block = ptr };
                                0
                            }
                        }
                        None => -1,
                    }
                },
                -1,
            )
        }

        #[cfg(all(target_arch = "wasm32", not(all(target_os = "wasi", target_env = "p3"))))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_call_v1(row_hash: i64, args_ptr: i32, args_len: i32) -> i32 {
            $crate::install_panic_hook();
            $crate::catch_native(
                move || {
                    $crate::wasm_call(
                        RUT_PROVIDER_PACKAGE,
                        RUT_PROVIDER_ROWS,
                        row_hash as u64,
                        args_ptr,
                        args_len,
                    )
                },
                -1,
            )
        }
        #[cfg(not(target_arch = "wasm32"))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_call_v1(
            row_hash: u64,
            args_ptr: *const u8,
            args_len: usize,
            out_block: *mut *mut u8,
        ) -> i32 {
            $crate::install_panic_hook();
            $crate::catch_native(
                move || {
                    $crate::native_call(
                        RUT_PROVIDER_PACKAGE,
                        RUT_PROVIDER_ROWS,
                        row_hash,
                        args_ptr,
                        args_len,
                        out_block,
                    )
                },
                -1,
            )
        }

        #[cfg(all(target_arch = "wasm32", not(all(target_os = "wasi", target_env = "p3"))))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_call_async_v1(
            row_hash: i64,
            args_ptr: i32,
            args_len: i32,
            fut_id: i32,
        ) -> i32 {
            $crate::install_panic_hook();
            $crate::catch_native(
                move || {
                    $crate::wasm_call_async(
                        RUT_PROVIDER_PACKAGE,
                        RUT_PROVIDER_ROWS,
                        row_hash as u64,
                        args_ptr,
                        args_len,
                        fut_id as u32,
                    )
                },
                -1,
            )
        }
        #[cfg(not(target_arch = "wasm32"))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_call_async_v1(
            row_hash: u64,
            args_ptr: *const u8,
            args_len: usize,
            fut_id: u32,
        ) -> i32 {
            $crate::install_panic_hook();
            $crate::catch_native(
                move || {
                    $crate::native_call_async(
                        RUT_PROVIDER_PACKAGE,
                        RUT_PROVIDER_ROWS,
                        row_hash,
                        args_ptr,
                        args_len,
                        fut_id,
                    )
                },
                -1,
            )
        }

        #[cfg(all(target_arch = "wasm32", not(all(target_os = "wasi", target_env = "p3"))))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_poll_async_v1(fut_id: i32) -> i32 {
            $crate::install_panic_hook();
            $crate::catch_native(
                move || $crate::poll_result_block(fut_id as u32) as i32,
                -1,
            )
        }
        #[cfg(not(target_arch = "wasm32"))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_poll_async_v1(
            fut_id: u32,
            out_block: *mut *mut u8,
        ) -> i32 {
            $crate::install_panic_hook();
            $crate::catch_native(
                move || {
                    let ptr = $crate::poll_result_block(fut_id);
                    let bad = (-1isize) as *mut u8;
                    if ptr == bad {
                        -1
                    } else if ptr.is_null() {
                        0
                    } else if out_block.is_null() {
                        let _ = $crate::free_result_block(ptr);
                        -1
                    } else {
                        unsafe { *out_block = ptr };
                        1
                    }
                },
                -1,
            )
        }

        #[cfg(all(target_arch = "wasm32", not(all(target_os = "wasi", target_env = "p3"))))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_cancel_async_v1(fut_id: i32) -> i32 {
            $crate::install_panic_hook();
            $crate::catch_native(move || $crate::cancel_async_id(fut_id as u32), -1)
        }
        #[cfg(not(target_arch = "wasm32"))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_cancel_async_v1(fut_id: u32) -> i32 {
            $crate::install_panic_hook();
            $crate::catch_native(move || $crate::cancel_async_id(fut_id), -1)
        }

        #[cfg(all(target_arch = "wasm32", not(all(target_os = "wasi", target_env = "p3"))))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_opaque_drop_v1(local: i32) -> i32 {
            $crate::install_panic_hook();
            $crate::catch_native(
                move || {
                    if local <= 0 {
                        return 0;
                    }
                    $crate::opaque_drop_local(local as u32)
                },
                -1,
            )
        }
        #[cfg(not(target_arch = "wasm32"))]
        #[allow(clippy::not_unsafe_ptr_arg_deref)]
        #[no_mangle]
        pub extern "C" fn rut_host_opaque_drop_v1(local: u32) -> i32 {
            $crate::install_panic_hook();
            $crate::catch_native(
                move || {
                    if local == 0 {
                        return 0;
                    }
                    $crate::opaque_drop_local(local)
                },
                -1,
            )
        }

        #[cfg(all(target_os = "wasi", target_env = "p3"))]
        #[doc(hidden)]
        struct __RutProviderComponent;

        #[cfg(all(target_os = "wasi", target_env = "p3"))]
        impl $crate::component::bindings::exports::rut::provider::api::Guest
            for __RutProviderComponent
        {
            fn describe() -> ::std::result::Result<::std::vec::Vec<u8>, ::std::string::String> {
                $crate::install_panic_hook();
                $crate::component::describe_component(RUT_PROVIDER_PACKAGE, RUT_PROVIDER_ROWS)
            }
            fn call(
                row_hash: u64,
                args: ::std::vec::Vec<u8>,
            ) -> $crate::component::bindings::exports::rut::provider::api::Outcome {
                $crate::install_panic_hook();
                $crate::component::call_component(
                    RUT_PROVIDER_PACKAGE,
                    RUT_PROVIDER_ROWS,
                    row_hash,
                    args,
                )
            }
            async fn call_async(
                token: u32,
                row_hash: u64,
                args: ::std::vec::Vec<u8>,
            ) -> $crate::component::bindings::exports::rut::provider::api::Outcome {
                $crate::install_panic_hook();
                $crate::component::call_async_component(
                    RUT_PROVIDER_PACKAGE,
                    RUT_PROVIDER_ROWS,
                    token,
                    row_hash,
                    args,
                )
                .await
            }
            fn cancel(token: u32) -> ::std::result::Result<(), ::std::string::String> {
                $crate::install_panic_hook();
                $crate::component::cancel_component(token)
            }
            fn opaque_drop(local: u32) -> ::std::result::Result<(), ::std::string::String> {
                $crate::install_panic_hook();
                $crate::component::opaque_drop_component(local)
            }
        }

        #[cfg(all(target_os = "wasi", target_env = "p3"))]
        $crate::__export_provider_impl!(
            __RutProviderComponent with_types_in $crate::component::bindings
        );
    };
}

#[allow(clippy::not_unsafe_ptr_arg_deref)] // fixed ABI helpers take raw provider pointers by contract
#[doc(hidden)]
pub fn init_native(api: *const RutHostApiV1) -> i32 {
    if api.is_null() {
        return -1;
    }
    let api = unsafe { *api };
    if api.version != ABI_VERSION {
        return -1;
    }
    *host_api().lock().unwrap() = Some(api);
    0
}

#[doc(hidden)]
#[macro_export]
macro_rules! __rut_init_native {
    ($api:expr) => {
        $crate::init_native($api)
    };
}

#[doc(hidden)]
pub fn describe_block(payload: Vec<u8>) -> *mut u8 {
    make_block(RowCallResult::ok_bytes(payload))
}

impl RowCallResult {
    #[doc(hidden)]
    pub fn ok_from_payload(payload: Vec<u8>) -> RowCallResult {
        RowCallResult::ok_bytes(payload)
    }
    #[doc(hidden)]
    pub fn block_ptr(self) -> i32 {
        make_block(self) as usize as i32
    }
}

#[doc(hidden)]
pub fn wasm_call(
    package: &str,
    rows: &[RowEntry],
    row_hash: u64,
    args_ptr: i32,
    args_len: i32,
) -> i32 {
    let result = if args_len < 0 || (args_len > 0 && args_ptr <= 0) {
        RowCallResult::failed(Trap::new(TrapKind::Invalid, "invalid args buffer"))
    } else {
        let args: &[u8] = if args_len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(args_ptr as usize as *const u8, args_len as usize) }
        };
        catch_native(
            move || call_sync_entry_slice(rows, package, row_hash, args),
            panic_result(),
        )
    };
    make_block(result) as usize as i32
}

#[doc(hidden)]
pub fn wasm_call_async(
    package: &str,
    rows: &[RowEntry],
    row_hash: u64,
    args_ptr: i32,
    args_len: i32,
    fut_id: u32,
) -> i32 {
    if args_len < 0 || fut_id == 0 || (args_len > 0 && args_ptr <= 0) {
        return -1;
    }
    let args: &[u8] = if args_len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(args_ptr as usize as *const u8, args_len as usize) }
    };
    let res = catch_native(
        move || call_async_entry(rows, package, row_hash, args, fut_id),
        Err(Trap::new(TrapKind::Panic, "provider async start panicked")),
    );
    match res {
        Ok(()) => 0,
        Err(_) => -1,
    }
}

#[allow(clippy::not_unsafe_ptr_arg_deref)] // fixed ABI helpers take raw provider pointers by contract
#[doc(hidden)]
pub fn native_call(
    package: &str,
    rows: &[RowEntry],
    row_hash: u64,
    args_ptr: *const u8,
    args_len: usize,
    out_block: *mut *mut u8,
) -> i32 {
    if out_block.is_null() {
        return -1;
    }
    if args_len > 0 && args_ptr.is_null() {
        return -1;
    }
    let args: &[u8] = if args_len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(args_ptr, args_len) }
    };
    let result = catch_native(
        move || call_sync_entry_slice(rows, package, row_hash, args),
        panic_result(),
    );
    let ptr = make_block(result);
    if ptr.is_null() {
        -1
    } else {
        unsafe { *out_block = ptr };
        0
    }
}

#[allow(clippy::not_unsafe_ptr_arg_deref)] // fixed ABI helpers take raw provider pointers by contract
#[doc(hidden)]
pub fn native_call_async(
    package: &str,
    rows: &[RowEntry],
    row_hash: u64,
    args_ptr: *const u8,
    args_len: usize,
    fut_id: u32,
) -> i32 {
    if fut_id == 0 || (args_len > 0 && args_ptr.is_null()) {
        return -1;
    }
    let args: &[u8] = if args_len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(args_ptr, args_len) }
    };
    let res = catch_native(
        move || call_async_entry(rows, package, row_hash, args, fut_id),
        Err(Trap::new(TrapKind::Panic, "provider async start panicked")),
    );
    match res {
        Ok(()) => 0,
        Err(_) => -1,
    }
}
