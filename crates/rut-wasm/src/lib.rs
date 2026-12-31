//! `rut-wasm` — the ONLY runtime/engine wasm-bindgen face.
//!
//! `RutEngine` embeds `rut-compiler` + `rut-driver` + `rut-host` +
//! `rut-wasmi` + the committed `rut_runtime.wasm` artifact + the fixed
//! package zips (`ink`, `http`, `flow`, `json` via `build.rs`
//! `embed_zip`). Every method is synchronous and answers the pinned JSON
//! envelope as a `String`; wasm guest bytes never cross the JS boundary.
//!
//! Pinned methods:
//!   compile(src) -> CompileResult
//!   compile_manifest(src, manifest) -> CompileResult
//!   mount_package(zip: Uint8Array) -> {ok,package,spec,error}
//!   set_capabilities(grantsJson) -> {ok,error}
//!   set_wake(callback: (() => void) | null) -> void
//!   run(fuel: bigint, heapBytes: bigint) -> RunResult
//!   resume() -> RunResult
//!   abandon() -> {ok,trap}

mod capability;
mod compile;
mod envelope;
#[cfg(target_arch = "wasm32")]
mod wake;

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use rut_abi::capabilities::Capability;
use rut_host::{CapabilityHost, ClockMode, DriveOutcome, HostEngine, Limits, ProviderPolicy, Wait};
use wasm_bindgen::prelude::wasm_bindgen;

pub use capability::HeadlessCapabilityHost;
use capability::SessionGeneration;
use compile::{compile_world, decode_err, CompileOutcome, CompiledState, World};

#[cfg(target_arch = "wasm32")]
use capability::BrowserCapabilityHost;

static NEXT_ENGINE_ID: AtomicU64 = AtomicU64::new(1);

const INK_ZIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/ink.zip"));
const HTTP_ZIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/http.zip"));
const FLOW_ZIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/flow.zip"));
const JSON_ZIP: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/json.zip"));

const DEFAULT_CANCEL_FUEL: u64 = 1_000_000;

#[derive(Clone, Default)]
struct RunSnapshot {
    lines: Vec<String>,
    trap: Option<String>,
    err: Option<String>,
    fuel_used: u64,
    heap_bytes: u64,
    pending: bool,
    next_deadline: Option<u64>,
}

struct Session {
    engine: Option<rut_wasmi::Engine>,
    snapshot: RunSnapshot,
    pending: bool,
}

struct Inner {
    world: World,
    compiled: Option<CompiledState>,
    session: Option<Session>,
    grants: Vec<Capability>,
}

#[wasm_bindgen]
pub struct RutEngine {
    engine_id: u64,
    generation: SessionGeneration,
    cap: Arc<dyn CapabilityHost>,
    inner: RefCell<Inner>,
}

enum DriveStop {
    Done,
    Pending(Option<u64>),
    Unwakeable,
    Trap(String),
}

fn drive_to_block(engine: &mut rut_wasmi::Engine) -> DriveStop {
    loop {
        let now = clock_ms();
        engine.set_now(now);
        match engine.drive(Wait::NonBlock) {
            Ok(DriveOutcome::Idle) => return DriveStop::Done,
            Ok(DriveOutcome::Blocked { next_deadline }) => match next_deadline {
                Some(dl) => {
                    let now2 = clock_ms();
                    if now2 >= dl {
                        engine.set_now(now2);
                        continue;
                    }
                    return DriveStop::Pending(Some(dl));
                }
                None => return DriveStop::Pending(None),
            },
            Ok(DriveOutcome::Unwakeable) => return DriveStop::Unwakeable,
            Err(t) => return DriveStop::Trap(t.kind.name().to_string()),
        }
    }
}

fn snapshot_envelope(snap: &RunSnapshot) -> String {
    envelope::run_result(&envelope::RunEnvelope {
        lines: &snap.lines,
        trap: snap.trap.as_deref(),
        err: snap.err.as_deref(),
        fuel_used: snap.fuel_used,
        heap_bytes: snap.heap_bytes,
        pending: snap.pending,
        next_deadline: snap.next_deadline,
    })
}

fn idle_envelope() -> String {
    snapshot_envelope(&RunSnapshot::default())
}

fn not_runnable_envelope() -> String {
    snapshot_envelope(&RunSnapshot {
        trap: Some("NotRunnable".to_string()),
        ..RunSnapshot::default()
    })
}

fn policy_for(grants: &[Capability]) -> ProviderPolicy {
    let mut policy = ProviderPolicy::new();
    policy
        .set_browser_grants(grants)
        .expect("engine grants are validated browser capabilities");
    policy
}

#[wasm_bindgen]
impl RutEngine {
    #[wasm_bindgen(constructor)]
    pub fn new() -> RutEngine {
        let engine_id = NEXT_ENGINE_ID.fetch_add(1, Ordering::Relaxed);
        let generation = SessionGeneration::new();
        let generation_value = generation.bump();
        #[cfg(target_arch = "wasm32")]
        {
            wake::set_generation(engine_id, generation_value);
            let cap: Arc<dyn CapabilityHost> =
                Arc::new(BrowserCapabilityHost::new(generation.clone(), engine_id));
            RutEngine::construct(engine_id, generation, cap)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = generation_value;
            let cap: Arc<dyn CapabilityHost> = Arc::new(HeadlessCapabilityHost);
            RutEngine::construct(engine_id, generation, cap)
        }
    }

    /// String source compile (no manifest): the offered lib names default
    /// the root declaration host-side.
    pub fn compile(&self, src: &str) -> String {
        self.compile_inner(src, None)
    }

    /// The manifest lane: the caller supplies the root's consumer manifest
    /// (JSONC). Root `host.providers` are rejected (no root provider
    /// bytes); providers ride mounted package zips.
    pub fn compile_manifest(&self, src: &str, manifest: &str) -> String {
        self.compile_inner(src, Some(manifest))
    }

    /// Mount one source zip (source + manifest + declared provider
    /// artifacts + embedded deps). Idle-only; exact `(name,Spec)` is
    /// idempotent first-wins; same name different Spec coexists; success
    /// invalidates the current compiled state.
    pub fn mount_package(&self, zip: &[u8]) -> String {
        let mut inner = self.inner.borrow_mut();
        if inner.session.as_ref().is_some_and(|s| s.pending) {
            return envelope::mount_failure("busy");
        }
        let mounted = match inner.world.mount_zip(zip) {
            Ok(v) => v,
            Err(e) => return envelope::mount_failure(&e),
        };
        self.teardown_session(&mut inner, true);
        inner.compiled = None;
        envelope::mount_success(&mounted.0, &mounted.1)
    }

    /// Replace the browser capability grants (JSON array of catalog v1
    /// browser capability names). Idle-only; success tears down any
    /// completed session, reloads providers and invalidates compiled
    /// state (next compile validates under the new grants).
    pub fn set_capabilities(&self, grants_json: &str) -> String {
        let names = match envelope::parse_string_array(grants_json) {
            Ok(n) => n,
            Err(e) => return envelope::set_capabilities_result(Err(&e)),
        };
        let mut grants = Vec::with_capacity(names.len());
        for name in &names {
            let Some(cap) = Capability::from_name(name) else {
                let msg = format!("unknown capability `{name}` (catalog v1)");
                return envelope::set_capabilities_result(Err(&msg));
            };
            if !cap.is_browser() {
                let msg = format!("capability `{name}` is not a browser capability");
                return envelope::set_capabilities_result(Err(&msg));
            }
            if !grants.contains(&cap) {
                grants.push(cap);
            }
        }
        let mut inner = self.inner.borrow_mut();
        if inner.session.as_ref().is_some_and(|s| s.pending) {
            return envelope::set_capabilities_result(Err("busy"));
        }
        self.teardown_session(&mut inner, true);
        inner.grants = grants;
        inner.compiled = None;
        envelope::set_capabilities_result(Ok(()))
    }

    /// Store the JS wake callback (`null` clears). The callback is held in
    /// the outer engine's thread-local slot, never inside Send+Sync host
    /// closures; promise resolution invokes it only for the current
    /// generation.
    pub fn set_wake(&self, callback: Option<js_sys::Function>) {
        #[cfg(target_arch = "wasm32")]
        {
            wake::set_callback(
                self.engine_id,
                self.generation.get(),
                callback.map(wasm_bindgen::JsValue::from),
            );
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = (callback, self.engine_id);
        }
    }

    /// Run the compiled `"main"` offer in a fresh session at the given
    /// budgets (`0` = uncapped). Returns the pinned `RunResult` envelope.
    pub fn run(&self, fuel: u64, heap_bytes: u64) -> String {
        let mut inner = self.inner.borrow_mut();
        self.teardown_session(&mut inner, true);
        let Some(compiled) = inner.compiled.clone() else {
            return not_runnable_envelope();
        };
        let limits = Limits {
            fuel,
            cancel_fuel: DEFAULT_CANCEL_FUEL,
            heap_limit_bytes: if heap_bytes == 0 {
                None
            } else {
                Some(heap_bytes)
            },
        };
        let policy = policy_for(&inner.grants);
        let mut engine = match rut_wasmi::Engine::builder(compiled.input.clone())
            .provider_policy(policy)
            .limits(limits)
            .capability_host(self.cap.clone())
            .build()
        {
            Ok(e) => e,
            Err(t) => {
                let snapshot = RunSnapshot {
                    trap: Some(t.kind.name().to_string()),
                    ..RunSnapshot::default()
                };
                inner.session = Some(Session {
                    engine: None,
                    snapshot,
                    pending: false,
                });
                return snapshot_envelope(
                    &inner.session.as_ref().expect("session just set").snapshot,
                );
            }
        };
        engine.clock_mode(ClockMode::Virtual);
        engine.set_now(clock_ms());
        // Flush the wall clock into the runtime before `main` runs so a
        // `sleep(ms)` armed inside main uses the same Date.now epoch.
        let _ = engine.drive(Wait::NonBlock);

        let (snapshot, pending) = run_main_session(&mut engine, compiled.main_is_err_pair);
        let response = snapshot_envelope(&snapshot);
        inner.session = Some(Session {
            engine: Some(engine),
            snapshot,
            pending,
        });
        response
    }

    /// Drive one pending host/timer leg (never adds fuel). With no
    /// pending/last session returns the idle envelope; after a completed
    /// session returns its last envelope unchanged.
    pub fn resume(&self) -> String {
        let mut inner = self.inner.borrow_mut();
        let Some(session) = inner.session.as_mut() else {
            return idle_envelope();
        };
        if !session.pending {
            return snapshot_envelope(&session.snapshot);
        }
        let Some(engine) = session.engine.as_mut() else {
            return snapshot_envelope(&session.snapshot);
        };
        let mut snapshot = session.snapshot.clone();
        let mut pending = false;
        let mut captured = false;
        match drive_to_block(engine) {
            DriveStop::Done => {}
            DriveStop::Pending(deadline) => {
                pending = true;
                snapshot.next_deadline = deadline;
            }
            DriveStop::Unwakeable => {
                snapshot.trap = Some("UnwakeablePending".to_string());
                snapshot.err = None;
                capture_runtime(engine, &mut snapshot);
                captured = true;
                let _ = engine.reset();
            }
            DriveStop::Trap(t) => {
                snapshot.trap = Some(t);
                snapshot.err = None;
                capture_runtime(engine, &mut snapshot);
                captured = true;
                let _ = engine.reset();
            }
        }
        if !captured {
            capture_runtime(engine, &mut snapshot);
        }
        snapshot.pending = pending;
        if !pending && snapshot.trap.is_none() {
            snapshot.next_deadline = None;
        }
        session.snapshot = snapshot.clone();
        session.pending = pending;
        snapshot_envelope(&snapshot)
    }

    /// Gracefully cancel any pending tasks/timers/host futures with the
    /// fresh cancel-fuel allowance (dropped async state tears down inline;
    /// there is no guest drain), bump the session generation and discard
    /// the session. Traps during cancel are reported in the JSON result.
    pub fn abandon(&self) -> String {
        let mut inner = self.inner.borrow_mut();
        let mut ok = true;
        let mut trap: Option<String> = None;
        if let Some(mut session) = inner.session.take() {
            if let Some(engine) = session.engine.as_mut() {
                match engine.cancel_all() {
                    Ok(()) => {}
                    Err(t) => {
                        ok = false;
                        trap = Some(t.kind.name().to_string());
                    }
                }
                let _ = engine.reset();
            }
            drop(session);
        }
        self.bump_generation();
        envelope::abandon_result(ok, trap.as_deref())
    }
}

impl RutEngine {
    fn construct(
        engine_id: u64,
        generation: SessionGeneration,
        cap: Arc<dyn CapabilityHost>,
    ) -> RutEngine {
        let mut world = World::default();
        for zip in [INK_ZIP, HTTP_ZIP, FLOW_ZIP, JSON_ZIP] {
            world.mount_embedded(zip);
        }
        RutEngine {
            engine_id,
            generation,
            cap,
            inner: RefCell::new(Inner {
                world,
                compiled: None,
                session: None,
                grants: vec![Capability::BrowserConsole, Capability::BrowserFetch],
            }),
        }
    }

    /// Native embedder constructor: use a caller-supplied capability host
    /// (the real non-wasm headless default is [`RutEngine::new`]).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_capability_host<H: CapabilityHost + 'static>(host: H) -> RutEngine {
        let engine_id = NEXT_ENGINE_ID.fetch_add(1, Ordering::Relaxed);
        let generation = SessionGeneration::new();
        let _ = generation.bump();
        RutEngine::construct(engine_id, generation, Arc::new(host))
    }

    fn compile_inner(&self, src: &str, manifest: Option<&str>) -> String {
        let mut inner = self.inner.borrow_mut();
        self.teardown_session(&mut inner, true);
        inner.compiled = None;
        let policy = policy_for(&inner.grants);
        let outcome: CompileOutcome =
            compile_world(&inner.world, src, manifest, self.cap.clone(), &policy);
        if let Some(state) = outcome.state {
            inner.compiled = Some(state);
        }
        envelope::compile_result(
            &outcome.diags,
            outcome.ast_json.as_deref(),
            &outcome.dump,
            outcome.runnable,
            outcome.error.as_deref(),
        )
    }

    fn bump_generation(&self) {
        let g = self.generation.bump();
        #[cfg(target_arch = "wasm32")]
        wake::set_generation(self.engine_id, g);
        #[cfg(not(target_arch = "wasm32"))]
        let _ = g;
        self.cap.reset();
        #[cfg(target_arch = "wasm32")]
        {
            let latest = self.generation.get();
            wake::set_generation(self.engine_id, latest);
        }
    }

    /// Ordered teardown of the current session (graceful cancel when
    /// pending, provider reset final sweep, guest/runtime dropped) then a
    /// session-generation bump.
    fn teardown_session(&self, inner: &mut Inner, cancel_pending: bool) {
        if let Some(mut session) = inner.session.take() {
            if let Some(engine) = session.engine.as_mut() {
                if cancel_pending && session.pending {
                    let _ = engine.cancel_all();
                }
                let _ = engine.reset();
            }
            drop(session);
        }
        self.bump_generation();
    }
}

impl Default for RutEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for RutEngine {
    fn drop(&mut self) {
        // Provider reset/drop cancels pending fetch ids: clear this
        // engine's fetch table and abort its in-flight controllers.
        self.cap.reset();
        #[cfg(target_arch = "wasm32")]
        wake::remove_engine(self.engine_id);
    }
}

fn capture_runtime(engine: &mut rut_wasmi::Engine, snapshot: &mut RunSnapshot) {
    snapshot.lines.extend(engine.take_output_lines());
    snapshot.fuel_used = engine.fuel_used();
    snapshot.heap_bytes = engine.heap_used();
}

fn run_main_session(engine: &mut rut_wasmi::Engine, main_is_err_pair: bool) -> (RunSnapshot, bool) {
    let mut snapshot = RunSnapshot::default();
    let mut captured = false;
    match engine.call_offer_value("main", &[]) {
        Ok(value) => {
            snapshot.err = decode_err(main_is_err_pair, &value);
            match drive_to_block(engine) {
                DriveStop::Done => {}
                DriveStop::Pending(deadline) => {
                    snapshot.pending = true;
                    snapshot.next_deadline = deadline;
                }
                DriveStop::Unwakeable => {
                    snapshot.trap = Some("UnwakeablePending".to_string());
                    snapshot.err = None;
                    capture_runtime(engine, &mut snapshot);
                    captured = true;
                    let _ = engine.reset();
                }
                DriveStop::Trap(t) => {
                    snapshot.trap = Some(t);
                    snapshot.err = None;
                    capture_runtime(engine, &mut snapshot);
                    captured = true;
                    let _ = engine.reset();
                }
            }
        }
        Err(t) => {
            snapshot.trap = Some(t.kind.name().to_string());
            snapshot.err = None;
            capture_runtime(engine, &mut snapshot);
            captured = true;
            let _ = engine.reset();
        }
    }
    if !captured {
        capture_runtime(engine, &mut snapshot);
    }
    let pending = snapshot.pending;
    (snapshot, pending)
}

#[cfg(target_arch = "wasm32")]
fn clock_ms() -> u64 {
    js_sys::Date::now() as u64
}

#[cfg(not(target_arch = "wasm32"))]
fn clock_ms() -> u64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static START: OnceLock<Instant> = OnceLock::new();
    let start = START.get_or_init(Instant::now);
    start.elapsed().as_millis() as u64
}
