//! Native WASI 0.3 component provider adapter: one compiled
//! `rut:provider/api` component in its own wasmtime Store, driven on a
//! dedicated host worker thread with a component-model-async executor. The
//! guest thread only exchanges commands/results with the worker; host WASI
//! I/O (http/sockets/filesystem/clocks) stays on the host side.

use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::thread::JoinHandle;

use rut_abi::capabilities::Capability;
use rut_abi::packet::{
    encode_trap_packet, ProviderResultStatus, TrapKind, MAX_ENCODED_TRAP_PACKET_BYTES,
};
use rut_abi::provider::{RUT_PROVIDER_API_EXPORT, RUT_PROVIDER_API_EXPORT_VERSIONED};
use rut_host::{
    OutputCapture, ProviderAsyncPoll, ProviderAsyncStart, ProviderInstance, ProviderLoadInfo,
    ProviderOutcome, ProviderPolicy, Trap, WakeSource,
};
use wasmtime::component::{
    Component, Func, Instance, JoinHandle as ComponentJoinHandle, Linker, ResourceTable, Val,
};
use wasmtime::{Config, Engine, OptLevel, Store, WasmBacktraceDetails, WasmFeatures};
use wasmtime_wasi::p2::pipe::MemoryOutputPipe;
use wasmtime_wasi::{FsPerms, WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};
use wasmtime_wasi_http::{WasiHttpCtx, WasiHttpCtxView, WasiHttpView};

fn proto(msg: impl Into<String>) -> Trap {
    Trap::new(TrapKind::ProviderProtocol, msg)
}

fn reset_err(msg: impl Into<String>) -> Trap {
    Trap::new(TrapKind::ProviderResetRequired, msg)
}

/// A bounded trap description: first line only, no wasm stack dump.
fn trap_text(raw: &str) -> String {
    const MAX_TRAP_TEXT_BYTES: usize = 240;
    let cut = raw
        .find("\nwasm backtrace:")
        .or_else(|| raw.find("wasm backtrace:"))
        .unwrap_or(raw.len());
    let head = raw[..cut].lines().next().unwrap_or("").trim();
    let mut out = String::new();
    for ch in head.chars() {
        if out.len() + ch.len_utf8() > MAX_TRAP_TEXT_BYTES {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    if out.is_empty() {
        "component trap".to_owned()
    } else {
        out
    }
}

fn failed_outcome(kind: TrapKind, msg: &str) -> ProviderOutcome {
    let mut buf = vec![0u8; MAX_ENCODED_TRAP_PACKET_BYTES];
    let msg = trap_text(msg);
    let (n, _) = encode_trap_packet(kind.as_u32(), None, msg.as_bytes(), &[], false, &mut buf)
        .unwrap_or((0, false));
    buf.truncate(n);
    ProviderOutcome {
        status: ProviderResultStatus::Failed as u32,
        refs: Vec::new(),
        payload: buf,
    }
}

/// Component-provider engine configuration: component model + native async +
/// concurrency support for the wasmtime-wasi p3 host, with all guest-forbidden
/// core features (GC/SIMD/threads/memory64/exceptions/stack-switching) off.
pub(crate) fn component_config() -> Result<Config, Trap> {
    let mut cfg = Config::new();
    // Fast one-shot compilation: no optimization pass, functions compiled in
    // parallel on the host (host worker threads, never guest cells).
    cfg.cranelift_opt_level(OptLevel::None);
    cfg.parallel_compilation(true);
    cfg.concurrency_support(true);
    cfg.wasm_component_model(true);
    cfg.wasm_component_model_async(true);
    cfg.wasm_component_model_async_stackful(false);
    cfg.wasm_component_model_gc(false);
    cfg.wasm_component_model_threading(false);
    cfg.wasm_component_model_memory64(false);
    cfg.wasm_component_model_error_context(false);
    cfg.wasm_backtrace_max_frames(None);
    cfg.wasm_backtrace_details(WasmBacktraceDetails::Disable);
    for f in [
        WasmFeatures::FUNCTION_REFERENCES,
        WasmFeatures::TAIL_CALL,
        WasmFeatures::EXTENDED_CONST,
        WasmFeatures::MEMORY64,
        WasmFeatures::MULTI_MEMORY,
        WasmFeatures::SIMD,
        WasmFeatures::RELAXED_SIMD,
        WasmFeatures::THREADS,
        WasmFeatures::GC,
        WasmFeatures::GC_TYPES,
        WasmFeatures::CUSTOM_PAGE_SIZES,
        WasmFeatures::STACK_SWITCHING,
        WasmFeatures::WIDE_ARITHMETIC,
        WasmFeatures::EXCEPTIONS,
        WasmFeatures::LEGACY_EXCEPTIONS,
        WasmFeatures::SATURATING_FLOAT_TO_INT,
    ] {
        cfg.wasm_features(f, false);
    }
    for f in [
        WasmFeatures::MUTABLE_GLOBAL,
        WasmFeatures::SIGN_EXTENSION,
        WasmFeatures::BULK_MEMORY,
        WasmFeatures::MULTI_VALUE,
        WasmFeatures::FLOATS,
        WasmFeatures::REFERENCE_TYPES,
    ] {
        cfg.wasm_features(f, true);
    }
    Ok(cfg)
}

// ---- component store state + output capture ----

struct WasiComponentState {
    wasi: WasiCtx,
    http: WasiHttpCtx,
    table: ResourceTable,
}

impl WasiView for WasiComponentState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

impl WasiHttpView for WasiComponentState {
    fn http(&mut self) -> WasiHttpCtxView<'_> {
        WasiHttpCtxView {
            ctx: &mut self.http,
            table: &mut self.table,
            hooks: Default::default(),
        }
    }
}

struct OutputDrainer {
    stdout: MemoryOutputPipe,
    stderr: MemoryOutputPipe,
    stdout_seen: usize,
    stderr_seen: usize,
    stdout_pending: Vec<u8>,
    stderr_pending: Vec<u8>,
    output: Arc<OutputCapture>,
}

fn feed_lines(data: &[u8], pending: &mut Vec<u8>, output: &Arc<OutputCapture>) {
    pending.extend_from_slice(data);
    while let Some(pos) = pending.iter().position(|&b| b == b'\n') {
        let line: Vec<u8> = pending.drain(..=pos).collect();
        let mut slice = &line[..line.len() - 1];
        if slice.ends_with(b"\r") {
            slice = &slice[..slice.len() - 1];
        }
        output.push_line(String::from_utf8_lossy(slice).into_owned());
    }
}

impl OutputDrainer {
    fn new(stdout: MemoryOutputPipe, stderr: MemoryOutputPipe, output: Arc<OutputCapture>) -> Self {
        OutputDrainer {
            stdout,
            stderr,
            stdout_seen: 0,
            stderr_seen: 0,
            stdout_pending: Vec::new(),
            stderr_pending: Vec::new(),
            output,
        }
    }

    fn drain(&mut self) {
        let out = self.stdout.contents();
        if out.len() > self.stdout_seen {
            feed_lines(
                &out[self.stdout_seen..],
                &mut self.stdout_pending,
                &self.output,
            );
            self.stdout_seen = out.len();
        }
        let err = self.stderr.contents();
        if err.len() > self.stderr_seen {
            feed_lines(
                &err[self.stderr_seen..],
                &mut self.stderr_pending,
                &self.output,
            );
            self.stderr_seen = err.len();
        }
    }
}

// ---- normalized async completion state ----

enum AsyncEntry {
    Running,
    Ready(ProviderOutcome),
    Failed { kind: TrapKind, msg: String },
    Cancelled,
}

struct SharedState {
    futures: BTreeMap<u32, AsyncEntry>,
    wakes: Vec<u32>,
    session_failed: Option<Trap>,
}

struct ComponentShared {
    state: Mutex<SharedState>,
    poisoned: AtomicBool,
}

impl ComponentShared {
    fn new() -> ComponentShared {
        ComponentShared {
            state: Mutex::new(SharedState {
                futures: BTreeMap::new(),
                wakes: Vec::new(),
                session_failed: None,
            }),
            poisoned: AtomicBool::new(false),
        }
    }

    fn reset(&self) {
        let mut s = self.state.lock().unwrap();
        s.futures.clear();
        s.wakes.clear();
        s.session_failed = None;
        self.poisoned.store(false, Ordering::SeqCst);
    }

    fn is_poisoned(&self) -> bool {
        self.poisoned.load(Ordering::SeqCst)
    }

    fn clear_poisoned(&self) {
        self.poisoned.store(false, Ordering::SeqCst);
    }

    /// The current component instance trapped: settle every running async
    /// future as a contained Panic failure and flag the session for
    /// recreation (never a session-wide reset failure).
    fn poison(&self, msg: &str) {
        self.poisoned.store(true, Ordering::SeqCst);
        let mut s = self.state.lock().unwrap();
        let mut woken = Vec::new();
        for (&id, entry) in s.futures.iter_mut() {
            if matches!(entry, AsyncEntry::Running) {
                *entry = AsyncEntry::Failed {
                    kind: TrapKind::Panic,
                    msg: msg.to_owned(),
                };
                woken.push(id);
            }
        }
        s.wakes.extend(woken);
    }

    fn register(&self, fut_id: u32) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        if let Some(trap) = &s.session_failed {
            return Err(trap.message.clone());
        }
        if s.futures.contains_key(&fut_id) {
            return Err(format!("duplicate component future token {fut_id}"));
        }
        s.futures.insert(fut_id, AsyncEntry::Running);
        Ok(())
    }

    fn failure(&self) -> Option<Trap> {
        self.state.lock().unwrap().session_failed.clone()
    }

    fn remove(&self, fut_id: u32) {
        self.state.lock().unwrap().futures.remove(&fut_id);
    }

    fn complete(&self, fut_id: u32, entry: AsyncEntry) {
        let mut s = self.state.lock().unwrap();
        if let Some(slot @ AsyncEntry::Running) = s.futures.get_mut(&fut_id) {
            *slot = entry;
            s.wakes.push(fut_id);
        }
    }

    fn mark_cancelled(&self, fut_id: u32) {
        let mut s = self.state.lock().unwrap();
        let had_entry = s.futures.insert(fut_id, AsyncEntry::Cancelled).is_some();
        if had_entry {
            s.wakes.push(fut_id);
        }
    }

    fn is_terminal(&self, fut_id: u32) -> bool {
        matches!(
            self.state.lock().unwrap().futures.get(&fut_id),
            Some(AsyncEntry::Ready(_))
                | Some(AsyncEntry::Failed { .. })
                | Some(AsyncEntry::Cancelled)
        )
    }

    fn fail_all(&self, trap: &Trap) {
        let mut s = self.state.lock().unwrap();
        s.session_failed = Some(trap.clone());
        let mut woken = Vec::new();
        for (&id, entry) in s.futures.iter_mut() {
            if matches!(entry, AsyncEntry::Running) {
                *entry = AsyncEntry::Failed {
                    kind: TrapKind::Panic,
                    msg: trap.message.clone(),
                };
                woken.push(id);
            }
        }
        s.wakes.extend(woken);
    }

    fn poll(&self, fut_id: u32) -> Result<ProviderAsyncPoll, Trap> {
        let mut s = self.state.lock().unwrap();
        let outcome = match s.futures.get(&fut_id) {
            Some(AsyncEntry::Running) => return Ok(ProviderAsyncPoll::Pending),
            Some(AsyncEntry::Ready(_)) => s.futures.remove(&fut_id),
            Some(AsyncEntry::Failed { .. }) => s.futures.remove(&fut_id),
            Some(AsyncEntry::Cancelled) => s.futures.remove(&fut_id),
            None => {
                if let Some(trap) = &s.session_failed {
                    return Err(trap.clone());
                }
                return Err(proto(format!(
                    "component provider polled unknown future token {fut_id}"
                )));
            }
        };
        let outcome = match outcome {
            Some(AsyncEntry::Ready(o)) => o,
            Some(AsyncEntry::Failed { kind, msg }) => failed_outcome(kind, &msg),
            Some(AsyncEntry::Cancelled) => ProviderOutcome {
                status: ProviderResultStatus::Cancelled as u32,
                refs: Vec::new(),
                payload: Vec::new(),
            },
            _ => unreachable!("matched terminal entry above"),
        };
        Ok(ProviderAsyncPoll::Ready(outcome))
    }

    fn wake_sources(&self, fut_id: u32) -> Vec<WakeSource> {
        if self.state.lock().unwrap().futures.contains_key(&fut_id) {
            vec![WakeSource::WasiComponent]
        } else {
            Vec::new()
        }
    }

    fn take_wakes(&self) -> Vec<u32> {
        std::mem::take(&mut self.state.lock().unwrap().wakes)
    }
}

// ---- host worker command queue ----

enum Command {
    Call {
        row_hash: u64,
        args: Vec<u8>,
        reply: Sender<Result<ProviderOutcome, Trap>>,
    },
    CallAsync {
        row_hash: u64,
        args: Vec<u8>,
        fut_id: u32,
        reply: Sender<Result<ProviderAsyncStart, Trap>>,
    },
    Cancel {
        fut_id: u32,
        reply: Sender<Result<(), Trap>>,
    },
    OpaqueDrop {
        local: u32,
        reply: Sender<Result<(), Trap>>,
    },
    Describe {
        reply: Sender<Result<Vec<u8>, Trap>>,
    },
    Reset {
        reply: Sender<Result<(), Trap>>,
    },
    Shutdown,
}

struct CommandQueue {
    commands: VecDeque<Command>,
    alive: bool,
    waker: Option<Waker>,
}

struct CommandSender {
    queue: Arc<Mutex<CommandQueue>>,
}

impl CommandSender {
    fn send(&self, command: Command) -> Result<(), ()> {
        let mut q = self.queue.lock().unwrap();
        if !q.alive {
            return Err(());
        }
        q.commands.push_back(command);
        let waker = q.waker.take();
        drop(q);
        if let Some(waker) = waker {
            waker.wake();
        }
        Ok(())
    }
}

struct CommandReceiver {
    queue: Arc<Mutex<CommandQueue>>,
}

impl Drop for CommandReceiver {
    fn drop(&mut self) {
        let mut q = self.queue.lock().unwrap();
        q.alive = false;
        q.commands.clear();
    }
}

struct RecvFuture {
    queue: Arc<Mutex<CommandQueue>>,
}

impl Future for RecvFuture {
    type Output = Option<Command>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut q = self.queue.lock().unwrap();
        if let Some(command) = q.commands.pop_front() {
            return Poll::Ready(Some(command));
        }
        if !q.alive {
            return Poll::Ready(None);
        }
        q.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

fn recv_command(queue: Arc<Mutex<CommandQueue>>) -> RecvFuture {
    RecvFuture { queue }
}

// ---- component session ----

#[derive(Clone, Copy)]
struct ProviderFuncs {
    describe: Func,
    call: Func,
    call_async: Func,
    cancel: Func,
    opaque_drop: Func,
}

struct ComponentSession {
    store: Store<WasiComponentState>,
    _instance: Instance,
    funcs: ProviderFuncs,
    drainer: Arc<Mutex<OutputDrainer>>,
}

enum PendingReply {
    Call(Sender<Result<ProviderOutcome, Trap>>),
    CallAsync {
        fut_id: u32,
        registered: bool,
        reply: Sender<Result<ProviderAsyncStart, Trap>>,
    },
    Cancel(Sender<Result<(), Trap>>),
    OpaqueDrop(Sender<Result<(), Trap>>),
    Describe(Sender<Result<Vec<u8>, Trap>>),
    Reset(Sender<Result<(), Trap>>),
}

enum PostReply {
    Reply(Sender<Result<(), Trap>>),
    Reset(Sender<Result<(), Trap>>),
}

enum SessionExit {
    Reset {
        reply: Sender<Result<(), Trap>>,
    },
    Shutdown,
    Poisoned {
        message: String,
        post_reply: Option<Sender<Result<(), Trap>>>,
    },
    SessionError {
        message: String,
        post_reply: Option<Sender<Result<(), Trap>>>,
    },
}

fn finish_session_error(
    pending: Option<PendingReply>,
    raw_message: String,
    shared: &ComponentShared,
) -> SessionExit {
    let message = trap_text(&raw_message);
    let exit = match pending {
        Some(PendingReply::Call(reply)) => {
            let _ = reply.send(Ok(failed_outcome(
                TrapKind::Panic,
                &format!("component provider call trapped: {message}"),
            )));
            SessionExit::SessionError {
                message: message.clone(),
                post_reply: None,
            }
        }
        Some(PendingReply::CallAsync {
            fut_id,
            registered,
            reply,
        }) => {
            if registered {
                shared.complete(
                    fut_id,
                    AsyncEntry::Failed {
                        kind: TrapKind::Panic,
                        msg: format!("component provider call-async trapped: {message}"),
                    },
                );
                let _ = reply.send(Ok(ProviderAsyncStart::Registered));
            } else {
                shared.remove(fut_id);
                let _ = reply.send(Ok(ProviderAsyncStart::StartupFailed(format!(
                    "component provider call-async trapped: {message}"
                ))));
            }
            SessionExit::SessionError {
                message: message.clone(),
                post_reply: None,
            }
        }
        Some(PendingReply::Cancel(reply)) | Some(PendingReply::OpaqueDrop(reply)) => {
            SessionExit::SessionError {
                message: message.clone(),
                post_reply: Some(reply),
            }
        }
        Some(PendingReply::Describe(reply)) => {
            let _ = reply.send(Err(proto(format!(
                "component provider describe failed: {message}"
            ))));
            SessionExit::SessionError {
                message: message.clone(),
                post_reply: None,
            }
        }
        Some(PendingReply::Reset(reply)) => SessionExit::Reset { reply },
        None => SessionExit::SessionError {
            message: message.clone(),
            post_reply: None,
        },
    };
    shared.poison(&format!("component provider session trapped: {message}"));
    exit
}

fn build_linker(
    engine: &Engine,
    granted: &[Capability],
    record_label: &str,
) -> Result<Linker<WasiComponentState>, Trap> {
    let mut linker: Linker<WasiComponentState> = Linker::new(engine);
    if granted.contains(&Capability::WasiCli) {
        wasmtime_wasi::p3::cli::add_to_linker(&mut linker)
            .map_err(|e| proto(format!("{record_label} wasi:cli linker failed: {e}")))?;
    }
    if granted.contains(&Capability::WasiClocks) {
        wasmtime_wasi::p3::clocks::add_to_linker(&mut linker)
            .map_err(|e| proto(format!("{record_label} wasi:clocks linker failed: {e}")))?;
    }
    if granted.contains(&Capability::WasiRandom) {
        wasmtime_wasi::p3::random::add_to_linker(&mut linker)
            .map_err(|e| proto(format!("{record_label} wasi:random linker failed: {e}")))?;
    }
    if granted.contains(&Capability::WasiFilesystem) {
        wasmtime_wasi::p3::filesystem::add_to_linker(&mut linker)
            .map_err(|e| proto(format!("{record_label} wasi:filesystem linker failed: {e}")))?;
    }
    if granted.contains(&Capability::WasiSockets) {
        wasmtime_wasi::p3::sockets::add_to_linker(&mut linker)
            .map_err(|e| proto(format!("{record_label} wasi:sockets linker failed: {e}")))?;
    }
    if granted.contains(&Capability::WasiHttp) {
        wasmtime_wasi_http::p3::add_to_linker(&mut linker)
            .map_err(|e| proto(format!("{record_label} wasi:http linker failed: {e}")))?;
    }
    Ok(linker)
}

fn lookup_api(
    component: &Component,
    instance: &Instance,
    store: &mut Store<WasiComponentState>,
) -> Result<ProviderFuncs, String> {
    let iface = component
        .get_export_index(None, RUT_PROVIDER_API_EXPORT)
        .or_else(|| component.get_export_index(None, RUT_PROVIDER_API_EXPORT_VERSIONED))
        .ok_or_else(|| "missing exported rut:provider/api interface".to_owned())?;
    let get = |name: &str, store: &mut Store<WasiComponentState>| -> Result<Func, String> {
        let index = component
            .get_export_index(Some(&iface), name)
            .ok_or_else(|| format!("missing exported rut:provider/api.{name}"))?;
        instance
            .get_func(&mut *store, index)
            .ok_or_else(|| format!("exported rut:provider/api.{name} is not a function"))
    };
    Ok(ProviderFuncs {
        describe: get(rut_abi::provider::RUT_PROVIDER_DESCRIBE, store)?,
        call: get(rut_abi::provider::RUT_PROVIDER_CALL, store)?,
        call_async: get(rut_abi::provider::RUT_PROVIDER_CALL_ASYNC, store)?,
        cancel: get(rut_abi::provider::RUT_PROVIDER_CANCEL, store)?,
        opaque_drop: get(rut_abi::provider::RUT_PROVIDER_OPAQUE_DROP, store)?,
    })
}

fn create_session(
    engine: &Engine,
    component: &Component,
    policy: &ProviderPolicy,
    record: &rut_host::ProviderRecord,
    granted: &[Capability],
    output: &Arc<OutputCapture>,
) -> Result<ComponentSession, Trap> {
    let label = format!(
        "provider {} spec {:016x} kind {} target {}",
        record.package_name,
        record.package_hash,
        record.kind.name(),
        record.target
    );
    let stdout = MemoryOutputPipe::new(16 * 1024 * 1024);
    let stderr = MemoryOutputPipe::new(16 * 1024 * 1024);
    let mut builder = WasiCtxBuilder::new();
    builder.args(&["rut-provider"]);
    builder.stdout(stdout.clone());
    builder.stderr(stderr.clone());
    for (host_path, guest_path) in policy.preopens_for(&record.package_name, record.package_hash) {
        builder
            .preopened_dir(&host_path, guest_path, FsPerms::ReadWrite)
            .map_err(|e| proto(format!("{label} wasi preopen {}: {e}", host_path.display())))?;
    }
    let wasi = builder.build();
    let state = WasiComponentState {
        wasi,
        http: WasiHttpCtx::default(),
        table: ResourceTable::new(),
    };
    let mut store = Store::new(engine, state);
    let linker = build_linker(engine, granted, &label)?;
    let instance = wasmtime_wasi::runtime::in_tokio(async {
        linker.instantiate_async(&mut store, component).await
    })
    .map_err(|e| proto(format!("{label} component instantiation failed: {e}")))?;
    let funcs = lookup_api(component, &instance, &mut store)
        .map_err(|msg| proto(format!("{label}: {msg}")))?;
    let drainer = Arc::new(Mutex::new(OutputDrainer::new(
        stdout,
        stderr,
        output.clone(),
    )));
    Ok(ComponentSession {
        store,
        _instance: instance,
        funcs,
        drainer,
    })
}

async fn call_export(
    accessor: &wasmtime::component::Accessor<WasiComponentState>,
    func: Func,
    params: Vec<Val>,
) -> Result<Val, String> {
    let mut results = vec![Val::U8(0)];
    func.call_concurrent(accessor, &params, &mut results)
        .await
        .map_err(|e| trap_text(&e.to_string()))?;
    Ok(results.into_iter().next().unwrap_or(Val::U8(0)))
}

fn u8_list(items: &[Val]) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Val::U8(b) => out.push(*b),
            other => return Err(format!("expected u8 list item, got {other:?}")),
        }
    }
    Ok(out)
}

fn parse_outcome(val: &Val) -> Result<ProviderOutcome, String> {
    let Val::Record(fields) = val else {
        return Err(format!("outcome is not a record: {val:?}"));
    };
    let field = |name: &str| -> Result<&Val, String> {
        fields
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v)
            .ok_or_else(|| format!("outcome record missing field {name}"))
    };
    let status = match field("status")? {
        Val::U8(v) => u32::from(*v),
        other => return Err(format!("outcome.status is not u8: {other:?}")),
    };
    let refs = match field("refs")? {
        Val::List(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item {
                    Val::U32(v) => out.push(*v),
                    other => return Err(format!("outcome.refs item is not u32: {other:?}")),
                }
            }
            out
        }
        other => return Err(format!("outcome.refs is not a list: {other:?}")),
    };
    let payload = match field("payload")? {
        Val::List(items) => u8_list(items)?,
        other => return Err(format!("outcome.payload is not a list: {other:?}")),
    };
    Ok(ProviderOutcome {
        status,
        refs,
        payload,
    })
}

fn parse_describe_result(val: &Val) -> Result<Vec<u8>, Trap> {
    match val {
        Val::Result(Ok(Some(inner))) => match inner.as_ref() {
            Val::List(items) => u8_list(items)
                .map_err(|msg| proto(format!("component provider describe malformed: {msg}"))),
            other => Err(proto(format!(
                "component provider describe returned non-bytes ok value: {other:?}"
            ))),
        },
        Val::Result(Err(Some(inner))) => match inner.as_ref() {
            Val::String(s) => Err(proto(format!("component provider describe failed: {s}"))),
            other => Err(proto(format!(
                "component provider describe returned malformed error: {other:?}"
            ))),
        },
        other => Err(proto(format!(
            "component provider describe returned malformed result: {other:?}"
        ))),
    }
}

fn parse_unit_result(val: &Val) -> Result<(), String> {
    match val {
        Val::Result(Ok(None)) => Ok(()),
        Val::Result(Err(Some(inner))) => match inner.as_ref() {
            Val::String(s) => Err(s.clone()),
            other => Err(format!("malformed error value: {other:?}")),
        },
        other => Err(format!("malformed unit result: {other:?}")),
    }
}

/// Whether the compiled component's wit-bindgen async runtime was built with
/// cross-task wakeup support (the pinned `inter-task-wakeup` feature, which
/// imports the unit inter-task stream intrinsics). Without it, invoking the
/// provider `cancel` export from a second component task panics when it wakes
/// a suspended task; the worker then cancels via component task drop first.
fn artifact_supports_inter_task_wakeup(bytes: &[u8]) -> bool {
    const MARKER: &[u8] = b"[stream-new-unit]";
    bytes.windows(MARKER.len()).any(|w| w == MARKER)
}

async fn invoke_cancel(
    accessor: &wasmtime::component::Accessor<WasiComponentState>,
    cancel: Func,
    fut_id: u32,
) -> Result<Result<(), Trap>, String> {
    match call_export(accessor, cancel, vec![Val::U32(fut_id)]).await {
        Ok(val) => Ok(parse_unit_result(&val)
            .map_err(|msg| reset_err(format!("component provider cancel failed: {msg}")))),
        Err(msg) => Err(msg),
    }
}

fn run_session(
    session: &mut ComponentSession,
    queue: Arc<Mutex<CommandQueue>>,
    shared: &Arc<ComponentShared>,
    cooperative_cancel: bool,
) -> SessionExit {
    let funcs = session.funcs;
    let drainer = session.drainer.clone();
    let shared_outer = shared.clone();
    let shared_loop = shared.clone();
    let store = &mut session.store;
    let in_flight: Arc<Mutex<Option<PendingReply>>> = Arc::new(Mutex::new(None));
    let in_flight_loop = in_flight.clone();
    wasmtime_wasi::runtime::in_tokio(async move {
        let run = store
            .run_concurrent(async move |accessor| {
                let mut active: BTreeMap<u32, ComponentJoinHandle> = BTreeMap::new();
                loop {
                    let Some(cmd) = recv_command(queue.clone()).await else {
                        drop(std::mem::take(&mut active));
                        return SessionExit::Shutdown;
                    };
                    if shared_loop.is_poisoned() {
                        match cmd {
                            Command::Shutdown => {
                                drop(std::mem::take(&mut active));
                                return SessionExit::Shutdown;
                            }
                            Command::Reset { reply } => {
                                drop(std::mem::take(&mut active));
                                return SessionExit::Reset { reply };
                            }
                            other => {
                                queue.lock().unwrap().commands.push_front(other);
                                drop(std::mem::take(&mut active));
                                return SessionExit::Poisoned {
                                    message: "component provider session trapped".to_owned(),
                                    post_reply: None,
                                };
                            }
                        }
                    }
                    match cmd {
                        Command::Describe { reply } => {
                            *in_flight_loop.lock().unwrap() =
                                Some(PendingReply::Describe(reply.clone()));
                            let res = match call_export(accessor, funcs.describe, Vec::new()).await
                            {
                                Ok(val) => parse_describe_result(&val),
                                Err(msg) => {
                                    let msg = format!("component provider describe trapped: {msg}");
                                    shared_loop.poison(&msg);
                                    drainer.lock().unwrap().drain();
                                    *in_flight_loop.lock().unwrap() = None;
                                    let _ = reply.send(Err(proto(msg.clone())));
                                    return SessionExit::Poisoned {
                                        message: msg,
                                        post_reply: None,
                                    };
                                }
                            };
                            drainer.lock().unwrap().drain();
                            *in_flight_loop.lock().unwrap() = None;
                            let _ = reply.send(res);
                        }
                        Command::Call {
                            row_hash,
                            args,
                            reply,
                        } => {
                            *in_flight_loop.lock().unwrap() =
                                Some(PendingReply::Call(reply.clone()));
                            let params = vec![
                                Val::U64(row_hash),
                                Val::List(args.into_iter().map(Val::U8).collect()),
                            ];
                            let res = match call_export(accessor, funcs.call, params).await {
                                Ok(val) => match parse_outcome(&val) {
                                    Ok(outcome) => Ok(outcome),
                                    Err(msg) => Ok(failed_outcome(
                                        TrapKind::ProviderProtocol,
                                        &format!(
                                            "component provider call outcome malformed: {msg}"
                                        ),
                                    )),
                                },
                                Err(msg) => {
                                    let msg = format!("component provider call trapped: {msg}");
                                    shared_loop.poison(&msg);
                                    drainer.lock().unwrap().drain();
                                    *in_flight_loop.lock().unwrap() = None;
                                    let _ = reply.send(Ok(failed_outcome(TrapKind::Panic, &msg)));
                                    return SessionExit::Poisoned {
                                        message: msg,
                                        post_reply: None,
                                    };
                                }
                            };
                            drainer.lock().unwrap().drain();
                            *in_flight_loop.lock().unwrap() = None;
                            let _ = reply.send(res);
                        }
                        Command::CallAsync {
                            row_hash,
                            args,
                            fut_id,
                            reply,
                        } => {
                            if let Err(msg) = shared_loop.register(fut_id) {
                                let _ = reply.send(Ok(ProviderAsyncStart::StartupFailed(msg)));
                                continue;
                            }
                            *in_flight_loop.lock().unwrap() =
                                Some(PendingReply::CallAsync {
                                    fut_id,
                                    registered: true,
                                    reply: reply.clone(),
                                });
                            let params = vec![
                                Val::U32(fut_id),
                                Val::U64(row_hash),
                                Val::List(args.into_iter().map(Val::U8).collect()),
                            ];
                            let task_func = funcs.call_async;
                            let task_shared = shared_loop.clone();
                            let task_drainer = drainer.clone();
                            let spawned = accessor.spawn(async move |accessor| {
                                let mut results = vec![Val::U8(0)];
                                let completion = match task_func
                                    .call_concurrent(accessor, &params, &mut results)
                                    .await
                                {
                                    Ok(()) => match parse_outcome(&results[0]) {
                                        Ok(outcome) => AsyncEntry::Ready(outcome),
                                        Err(msg) => AsyncEntry::Failed {
                                            kind: TrapKind::ProviderProtocol,
                                            msg: format!(
                                                "component provider call-async outcome malformed: {msg}"
                                            ),
                                        },
                                    },
                                    Err(e) => {
                                        let msg = format!(
                                            "component provider call-async trapped: {}",
                                            trap_text(&e.to_string())
                                        );
                                        task_drainer.lock().unwrap().drain();
                                        task_shared.complete(
                                            fut_id,
                                            AsyncEntry::Failed {
                                                kind: TrapKind::Panic,
                                                msg: msg.clone(),
                                            },
                                        );
                                        task_shared.poison(&msg);
                                        return Ok(());
                                    }
                                };
                                task_drainer.lock().unwrap().drain();
                                task_shared.complete(fut_id, completion);
                                Ok(())
                            });
                            match spawned {
                                Ok(join) => {
                                    active.insert(fut_id, join);
                                    *in_flight_loop.lock().unwrap() = None;
                                    let _ = reply.send(Ok(ProviderAsyncStart::Registered));
                                }
                                Err(e) => {
                                    let msg = format!(
                                        "component provider call-async spawn failed: {}",
                                        trap_text(&e.to_string())
                                    );
                                    shared_loop.remove(fut_id);
                                    *in_flight_loop.lock().unwrap() = None;
                                    let _ = reply.send(Ok(ProviderAsyncStart::StartupFailed(msg)));
                                }
                            }
                        }
                        Command::Cancel { fut_id, reply } => {
                            let was_active =
                                active.contains_key(&fut_id) && !shared_loop.is_terminal(fut_id);
                            *in_flight_loop.lock().unwrap() =
                                Some(PendingReply::Cancel(reply.clone()));
                            let res = if !was_active {
                                Ok(())
                            } else if cooperative_cancel {
                                // Provider cancel barrier first: it wakes and
                                // settles the suspended component task; the
                                // task is then left to finish inside the store.
                                match invoke_cancel(accessor, funcs.cancel, fut_id).await {
                                    Ok(inner) => inner,
                                    Err(msg) => {
                                        let msg = format!("component provider cancel trapped: {msg}");
                                        shared_loop.poison(&msg);
                                        drainer.lock().unwrap().drain();
                                        *in_flight_loop.lock().unwrap() = None;
                                        shared_loop.mark_cancelled(fut_id);
                                        drop(active.remove(&fut_id));
                                        return SessionExit::Poisoned {
                                            message: msg,
                                            post_reply: Some(reply),
                                        };
                                    }
                                }
                            } else {
                                // The component runtime lacks cross-task
                                // wakeup, so calling its cancel export while
                                // the task is suspended would panic on the
                                // wakeup. Drop the component task through the
                                // runtime and wait for its destructors.
                                if let Some(join) = active.remove(&fut_id) {
                                    join.abort();
                                    let _ = join.await;
                                }
                                Ok(())
                            };
                            shared_loop.mark_cancelled(fut_id);
                            drop(active.remove(&fut_id));
                            drainer.lock().unwrap().drain();
                            *in_flight_loop.lock().unwrap() = None;
                            let _ = reply.send(res);
                        }
                        Command::OpaqueDrop { local, reply } => {
                            *in_flight_loop.lock().unwrap() =
                                Some(PendingReply::OpaqueDrop(reply.clone()));
                            let res = match call_export(
                                accessor,
                                funcs.opaque_drop,
                                vec![Val::U32(local)],
                            )
                            .await
                            {
                                Ok(val) => parse_unit_result(&val).map_err(|msg| {
                                    reset_err(format!(
                                        "component provider opaque-drop failed: {msg}"
                                    ))
                                }),
                                Err(msg) => {
                                    let msg =
                                        format!("component provider opaque-drop trapped: {msg}");
                                    shared_loop.poison(&msg);
                                    drainer.lock().unwrap().drain();
                                    *in_flight_loop.lock().unwrap() = None;
                                    return SessionExit::Poisoned {
                                        message: msg,
                                        post_reply: Some(reply),
                                    };
                                }
                            };
                            drainer.lock().unwrap().drain();
                            *in_flight_loop.lock().unwrap() = None;
                            let _ = reply.send(res);
                        }
                        Command::Reset { reply } => {
                            *in_flight_loop.lock().unwrap() =
                                Some(PendingReply::Reset(reply.clone()));
                            let tasks: Vec<(u32, ComponentJoinHandle)> =
                                std::mem::take(&mut active).into_iter().collect();
                            if cooperative_cancel {
                                for (fut_id, _join) in tasks {
                                    let _ = invoke_cancel(accessor, funcs.cancel, fut_id).await;
                                    shared_loop.mark_cancelled(fut_id);
                                }
                            } else {
                                for (fut_id, join) in tasks {
                                    join.abort();
                                    let _ = join.await;
                                    shared_loop.mark_cancelled(fut_id);
                                }
                            }
                            drainer.lock().unwrap().drain();
                            *in_flight_loop.lock().unwrap() = None;
                            return SessionExit::Reset { reply };
                        }
                        Command::Shutdown => {
                            let tasks: Vec<(u32, ComponentJoinHandle)> =
                                std::mem::take(&mut active).into_iter().collect();
                            if cooperative_cancel {
                                for (fut_id, _join) in tasks {
                                    let _ = invoke_cancel(accessor, funcs.cancel, fut_id).await;
                                    shared_loop.mark_cancelled(fut_id);
                                }
                            } else {
                                for (fut_id, join) in tasks {
                                    join.abort();
                                    let _ = join.await;
                                    shared_loop.mark_cancelled(fut_id);
                                }
                            }
                            drainer.lock().unwrap().drain();
                            return SessionExit::Shutdown;
                        }
                    }
                }
            })
            .await;
        match run {
            Ok(exit) => exit,
            Err(e) => {
                let message = format!(
                    "component provider event loop failed: {}",
                    trap_text(&e.to_string())
                );
                let pending = in_flight.lock().unwrap().take();
                finish_session_error(pending, message, &shared_outer)
            }
        }
    })
}

struct WorkerJob {
    engine: Engine,
    component: Component,
    policy: ProviderPolicy,
    output: Arc<OutputCapture>,
    record: rut_host::ProviderRecord,
    granted: Vec<Capability>,
    shared: Arc<ComponentShared>,
    label: String,
    cooperative_cancel: bool,
}

fn worker_main(job: WorkerJob, rx: CommandReceiver, ready: Sender<Result<(), Trap>>) {
    let WorkerJob {
        engine,
        component,
        policy,
        output,
        record,
        granted,
        shared,
        label,
        cooperative_cancel,
    } = job;
    let mut ready = Some(ready);
    let mut post_reply: Option<PostReply> = None;
    let queue = rx.queue.clone();
    loop {
        let mut session =
            match create_session(&engine, &component, &policy, &record, &granted, &output) {
                Ok(session) => session,
                Err(e) => {
                    shared.fail_all(&e);
                    if let Some(tx) = ready.take() {
                        let _ = tx.send(Err(e.clone()));
                    }
                    if let Some(pending) = post_reply.take() {
                        let tx = match pending {
                            PostReply::Reply(tx) | PostReply::Reset(tx) => tx,
                        };
                        let _ = tx.send(Err(e));
                    }
                    return;
                }
            };
        shared.clear_poisoned();
        if let Some(tx) = ready.take() {
            let _ = tx.send(Ok(()));
        }
        if let Some(pending) = post_reply.take() {
            let tx = match pending {
                PostReply::Reply(tx) => tx,
                PostReply::Reset(tx) => {
                    shared.reset();
                    tx
                }
            };
            let _ = tx.send(Ok(()));
        }
        let exit = run_session(&mut session, queue.clone(), &shared, cooperative_cancel);
        session.drainer.lock().unwrap().drain();
        drop(session);
        match exit {
            SessionExit::Shutdown => return,
            SessionExit::Reset { reply } => {
                post_reply = Some(PostReply::Reset(reply));
            }
            SessionExit::Poisoned {
                message,
                post_reply: reply,
            } => {
                shared.poison(&format!("{label} component session trapped: {message}"));
                post_reply = reply.map(PostReply::Reply);
            }
            SessionExit::SessionError {
                message,
                post_reply: reply,
            } => {
                shared.poison(&format!("{label} component event loop failed: {message}"));
                post_reply = reply.map(PostReply::Reply);
            }
        }
    }
}

// ---- ProviderInstance ----

pub(crate) struct ComponentProviderInstance {
    cmd_tx: CommandSender,
    worker: Option<JoinHandle<()>>,
    shared: Arc<ComponentShared>,
    label: String,
}

impl ComponentProviderInstance {
    pub(crate) fn load(
        policy: &ProviderPolicy,
        output: &Arc<OutputCapture>,
        info: &ProviderLoadInfo,
    ) -> Result<ComponentProviderInstance, Trap> {
        let record = &info.record;
        let label = format!(
            "provider {} spec {:016x} kind {} target {}",
            record.package_name,
            record.package_hash,
            record.kind.name(),
            record.target
        );
        let mut declared = Vec::with_capacity(record.imports.len());
        for name in &record.imports {
            let cap = Capability::from_name(name)
                .ok_or_else(|| proto(format!("{label} declares unknown capability {name}")))?;
            if !cap.is_wasi() {
                return Err(proto(format!(
                    "{label} kind wasi cannot declare capability {name}"
                )));
            }
            declared.push(cap);
        }
        let granted = info.allowed_capabilities.clone();
        for cap in &declared {
            if !granted.contains(cap) {
                return Err(proto(format!(
                    "{label} capability {} denied by policy",
                    cap.name()
                )));
            }
        }
        let report = rut_wasmcheck::validate_component_provider(
            &record.artifact_bytes,
            &rut_wasmcheck::WasiP3ProviderExpectations::new(&declared, &granted),
        )
        .map_err(|e| {
            proto(format!(
                "{label} component validation failed: {}",
                e.to_string().trim_start_matches("component provider: ")
            ))
        })?;
        for package in &report.imported_wasi_packages {
            let cap = Capability::from_name(package)
                .ok_or_else(|| proto(format!("{label} imports unknown WASI package {package}")))?;
            if !declared.contains(&cap) {
                return Err(proto(format!(
                    "{label} component imports undeclared capability {package}"
                )));
            }
            if !granted.contains(&cap) {
                return Err(proto(format!(
                    "{label} component imports ungranted capability {package}"
                )));
            }
        }
        let cfg = component_config()?;
        let engine = Engine::new(&cfg)
            .map_err(|e| proto(format!("{label} component engine config failed: {e}")))?;
        let component = Component::from_binary(&engine, &record.artifact_bytes)
            .map_err(|e| proto(format!("{label} component compile failed: {e}")))?;
        let shared = Arc::new(ComponentShared::new());
        let queue = Arc::new(Mutex::new(CommandQueue {
            commands: VecDeque::new(),
            alive: true,
            waker: None,
        }));
        let cmd_tx = CommandSender {
            queue: queue.clone(),
        };
        let rx = CommandReceiver { queue };
        let worker_record = record.clone();
        let worker_granted = granted.clone();
        let worker_policy = policy.clone();
        let worker_output = output.clone();
        let worker_shared = shared.clone();
        let worker_label = label.clone();
        let cooperative_cancel = artifact_supports_inter_task_wakeup(&record.artifact_bytes);
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), Trap>>();
        let worker = std::thread::Builder::new()
            .name(format!(
                "rut-wasi-component-{}-{:016x}",
                record.package_name, record.package_hash
            ))
            .spawn(move || {
                worker_main(
                    WorkerJob {
                        engine,
                        component,
                        policy: worker_policy,
                        output: worker_output,
                        record: worker_record,
                        granted: worker_granted,
                        shared: worker_shared,
                        label: worker_label,
                        cooperative_cancel,
                    },
                    rx,
                    ready_tx,
                )
            })
            .map_err(|e| reset_err(format!("{label} component worker spawn failed: {e}")))?;
        let ready = ready_rx.recv().unwrap_or_else(|_| {
            Err(reset_err(format!(
                "{label} component worker exited before readiness"
            )))
        });
        if let Err(trap) = ready {
            let _ = worker.join();
            return Err(trap);
        }
        Ok(ComponentProviderInstance {
            cmd_tx,
            worker: Some(worker),
            shared,
            label,
        })
    }

    fn failure_fallback(&self, outcome: &str) -> Trap {
        if let Some(trap) = self.shared.failure() {
            return trap;
        }
        reset_err(format!("{} component worker {outcome}", self.label))
    }

    fn request<R>(
        &self,
        build: impl FnOnce(Sender<Result<R, Trap>>) -> Command,
    ) -> Result<R, Trap> {
        let (tx, rx) = mpsc::channel();
        if self.cmd_tx.send(build(tx)).is_err() {
            return Err(self.failure_fallback("is not running"));
        }
        match rx.recv() {
            Ok(result) => result,
            Err(_) => Err(self.failure_fallback("closed its reply channel")),
        }
    }
}

impl Drop for ComponentProviderInstance {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(Command::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl ProviderInstance for ComponentProviderInstance {
    fn call(&mut self, row_hash: u64, args: &[u8]) -> Result<ProviderOutcome, Trap> {
        let args = args.to_vec();
        self.request(|reply| Command::Call {
            row_hash,
            args,
            reply,
        })
    }

    fn call_async(
        &mut self,
        row_hash: u64,
        args: &[u8],
        fut_id: u32,
    ) -> Result<ProviderAsyncStart, Trap> {
        let args = args.to_vec();
        self.request(|reply| Command::CallAsync {
            row_hash,
            args,
            fut_id,
            reply,
        })
    }

    fn poll_async(&mut self, fut_id: u32) -> Result<ProviderAsyncPoll, Trap> {
        self.shared.poll(fut_id)
    }

    fn cancel_async(&mut self, fut_id: u32) -> Result<(), Trap> {
        self.request(|reply| Command::Cancel { fut_id, reply })
    }

    fn opaque_drop(&mut self, local: u32) -> Result<(), Trap> {
        self.request(|reply| Command::OpaqueDrop { local, reply })
    }

    fn describe(&mut self) -> Result<Vec<u8>, Trap> {
        self.request(|reply| Command::Describe { reply })
    }

    fn reset(&mut self) -> Result<(), Trap> {
        self.request(|reply| Command::Reset { reply })
    }

    fn take_wakes(&mut self) -> Vec<u32> {
        self.shared.take_wakes()
    }

    fn future_wake_sources(&mut self, fut_id: u32) -> Vec<WakeSource> {
        self.shared.wake_sources(fut_id)
    }
}
