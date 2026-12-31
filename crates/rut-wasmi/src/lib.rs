//! `rut-wasmi` — the browser wasmi engine adapter for rut runtime/guest core
//! wasm and web-wasm providers.

mod provider;

use std::sync::{Arc, Mutex};

use rut_abi::layout::{initial_pages, max_pages, MAX_POINTER, TRAP_SCRATCH_BYTES};
use rut_abi::packet::{TrapKind, TrapPacket};
use rut_abi::provider::write_binding_field;
use rut_abi::runtime::values::{FLOAT_EXPORTS, VALUES};
use rut_abi::runtime::IntrinsicTable;
use rut_abi::runtime::RUNTIME_EXPORTS;
use rut_host::{
    CapabilityHost, ClockMode, DenyAllCapabilityHost, DriveOutcome, EngineInput, FuelError,
    GuestMemory, GuestRuntime, HostCore, HostEngine, HostValue, Limits, OutputCapture,
    ProviderDriver, ProviderPolicy, Trap, TrapSignals, Wait,
};
use wasmi::{
    Caller, Config, Engine as WasmiEngine, Instance, Linker, Memory, MemoryType, Module, Ref,
    RefType, Store, Table, TableType, Val,
};

use provider::WasmiProviderFactory;

pub use rut_abi::shape::Shape;

struct HostState {
    driver: Arc<Mutex<ProviderDriver>>,
    signals: Arc<Mutex<TrapSignals>>,
}

struct GuestRt {
    store: Store<HostState>,
    memory: Memory,
    runtime: Instance,
    guest: Instance,
    signals: Arc<Mutex<TrapSignals>>,
}

fn trap(msg: impl Into<String>) -> Trap {
    Trap::new(TrapKind::Invalid, msg)
}

fn host_trap_error(signals: &Arc<Mutex<TrapSignals>>, t: Trap) -> wasmi::Error {
    signals.lock().unwrap().pending_host_trap = Some(t);
    wasmi::Error::new("host trap")
}

fn call_export<A: wasmi::WasmParams, R: wasmi::WasmResults>(
    instance: Instance,
    store: &mut Store<HostState>,
    name: &str,
    args: A,
) -> Result<R, wasmi::Error> {
    let f = instance.get_typed_func::<A, R>(&*store, name)?;
    f.call(store, args)
}

fn wasmi_config() -> Config {
    let mut cfg = Config::default();
    cfg.wasm_mutable_global(true)
        .wasm_sign_extension(true)
        .wasm_multi_value(true)
        .wasm_bulk_memory(true)
        // wasmi's Config has no standalone CALL_INDIRECT_OVERLONG toggle, and
        // wasm_reference_types(true) is the only way to accept rustc's
        // overlong zero table-index LEB on call_indirect. The authoritative
        // rut-wasmcheck feature allowlist still refuses reference-types
        // semantics before Module::new.
        .wasm_reference_types(true)
        .wasm_saturating_float_to_int(false)
        .wasm_multi_memory(false)
        .wasm_tail_call(false)
        .wasm_extended_const(false)
        .wasm_memory64(false)
        .wasm_custom_page_sizes(false)
        .wasm_wide_arithmetic(false)
        .allow_start_fn(false);
    cfg
}

fn add_engine_hooks(linker: &mut Linker<HostState>, memory: Memory) {
    let _ = linker.func_wrap(
        "rut:engine",
        "fuel_exhausted",
        move |caller: Caller<'_, HostState>| {
            caller.data().signals.lock().unwrap().fuel_exhausted = true;
        },
    );
    let _ = linker.func_wrap(
        "rut:engine",
        "fatal_trap",
        move |caller: Caller<'_, HostState>, kind: i32| {
            caller.data().signals.lock().unwrap().fatal_kind =
                Some(TrapKind::from_u32(kind as u32));
        },
    );
    let _ = linker.func_wrap(
        "rut:engine",
        "opaque_retain",
        move |caller: Caller<'_, HostState>, handle: i32| -> i32 {
            caller.data().driver.lock().unwrap().opaque_retain(handle)
        },
    );
    let _ = linker.func_wrap(
        "rut:engine",
        "opaque_drop",
        move |caller: Caller<'_, HostState>, handle: i32| -> i32 {
            caller.data().driver.lock().unwrap().opaque_drop(handle)
        },
    );
    let _ = linker.func_wrap(
        "rut:engine",
        "host_future_cancel",
        move |caller: Caller<'_, HostState>, handle: i32| -> Result<i32, wasmi::Error> {
            let driver = caller.data().driver.clone();
            let res = driver.lock().unwrap().host_future_cancel(handle);
            match res {
                Ok(v) => Ok(v),
                Err(t) => {
                    let signals = caller.data().signals.clone();
                    Err(host_trap_error(&signals, t))
                }
            }
        },
    );
    let _ = linker.func_wrap(
        "rut:engine",
        "host_future_status",
        move |caller: Caller<'_, HostState>, handle: i32| -> i32 {
            caller
                .data()
                .driver
                .lock()
                .unwrap()
                .host_future_status(handle)
        },
    );
    let _ = linker.func_wrap(
        "rut:engine",
        "host_future_len",
        move |caller: Caller<'_, HostState>, handle: i32| -> i64 {
            caller.data().driver.lock().unwrap().host_future_len(handle)
        },
    );
    let _ = linker.func_wrap(
        "rut:engine",
        "host_future_read",
        move |mut caller: Caller<'_, HostState>, handle: i32, dst: i32, len: i32| -> i32 {
            if dst <= 0 || (dst as u32) > MAX_POINTER {
                return -1;
            }
            let driver = caller.data().driver.clone();
            let mut d = driver.lock().unwrap();
            d.host_future_read(handle, len, &mut |bytes| {
                memory.write(&mut caller, dst as usize, bytes).is_ok()
            })
        },
    );
    let _ = linker.func_wrap(
        "rut:engine",
        "host_future_release",
        move |caller: Caller<'_, HostState>, handle: i32| -> Result<(), wasmi::Error> {
            let driver = caller.data().driver.clone();
            let res = driver.lock().unwrap().host_future_release(handle);
            match res {
                Ok(()) => Ok(()),
                Err(t) => {
                    let signals = caller.data().signals.clone();
                    Err(host_trap_error(&signals, t))
                }
            }
        },
    );
    let _ = linker.func_wrap(
        "rut:engine",
        "host_result_status",
        move |caller: Caller<'_, HostState>, token: i32| -> i32 {
            caller
                .data()
                .driver
                .lock()
                .unwrap()
                .host_result_status(token)
        },
    );
    let _ = linker.func_wrap(
        "rut:engine",
        "host_result_len",
        move |caller: Caller<'_, HostState>, token: i32| -> i64 {
            caller.data().driver.lock().unwrap().host_result_len(token)
        },
    );
    let _ = linker.func_wrap(
        "rut:engine",
        "host_result_read",
        move |mut caller: Caller<'_, HostState>, token: i32, dst: i32, len: i32| -> i32 {
            if dst <= 0 || (dst as u32) > MAX_POINTER {
                return -1;
            }
            let driver = caller.data().driver.clone();
            let mut d = driver.lock().unwrap();
            d.host_result_read(token, len, &mut |bytes| {
                memory.write(&mut caller, dst as usize, bytes).is_ok()
            })
        },
    );
    let _ = linker.func_wrap(
        "rut:engine",
        "host_result_release",
        move |caller: Caller<'_, HostState>, token: i32| -> Result<(), wasmi::Error> {
            let driver = caller.data().driver.clone();
            let res = driver.lock().unwrap().host_result_release(token);
            match res {
                Ok(()) => Ok(()),
                Err(t) => {
                    let signals = caller.data().signals.clone();
                    Err(host_trap_error(&signals, t))
                }
            }
        },
    );
}

fn add_runtime_host_imports(
    linker: &mut Linker<HostState>,
    runtime: Instance,
    store: &Store<HostState>,
) {
    for name in RUNTIME_EXPORTS.iter().map(|e| e.name) {
        if let Some(f) = runtime.get_func(store, name) {
            let _ = linker.define("rut:runtime", name, f);
        }
    }
    for name in VALUES.iter().map(|e| e.name) {
        if let Some(f) = runtime.get_func(store, name) {
            let _ = linker.define("rut:runtime", name, f);
        }
    }
    for name in FLOAT_EXPORTS.iter().map(|e| e.name) {
        if let Some(f) = runtime.get_func(store, name) {
            let _ = linker.define("rut:runtime", name, f);
        }
    }
    for row in IntrinsicTable::get().rows() {
        let Some(name) = row.runtime_export() else {
            continue;
        };
        if let Some(f) = runtime.get_func(store, name) {
            let _ = linker.define("rut:runtime", name, f);
        }
    }
    for g in [
        rut_abi::runtime::FUEL_GLOBAL,
        rut_abi::runtime::FUEL_USED_GLOBAL,
    ] {
        if let Some(global) = runtime.get_global(store, g) {
            let _ = linker.define("rut:runtime", g, global);
        }
    }
}

fn create_guest(
    engine: &WasmiEngine,
    input: &EngineInput,
    limits: Limits,
    driver: Arc<Mutex<ProviderDriver>>,
    signals: Arc<Mutex<TrapSignals>>,
) -> Result<GuestRt, Trap> {
    let runtime_module = Module::new(engine, rut_runtime::RUNTIME_WASM)
        .map_err(|e| trap(format!("runtime module compile failed: {e}")))?;
    let guest_module = Module::new(engine, &input.module)
        .map_err(|e| trap(format!("guest module compile failed: {e}")))?;
    let mut store = Store::new(
        engine,
        HostState {
            driver,
            signals: signals.clone(),
        },
    );
    let initial = initial_pages(input.static_end);
    let max = max_pages(input.static_end, limits.heap_limit_bytes);
    let memory = Memory::new(&mut store, MemoryType::new(initial, Some(max)))
        .map_err(|e| trap(format!("memory creation failed: {e}")))?;
    let table = Table::new(
        &mut store,
        TableType::new(RefType::Func, input.table_size, Some(input.table_size)),
        Ref::default_for_ty(RefType::Func),
    )
    .map_err(|e| trap(format!("table creation failed: {e}")))?;

    let mut runtime_linker: Linker<HostState> = Linker::new(engine);
    runtime_linker
        .define("rut:memory", "memory", memory)
        .map_err(|e| trap(format!("runtime linker memory: {e}")))?;
    runtime_linker
        .define("rut:table", "table", table)
        .map_err(|e| trap(format!("runtime linker table: {e}")))?;
    add_engine_hooks(&mut runtime_linker, memory);
    let runtime = runtime_linker
        .instantiate_and_start(&mut store, &runtime_module)
        .map_err(|e| trap(format!("runtime instantiation failed: {e}")))?;

    let mut guest_linker: Linker<HostState> = Linker::new(engine);
    guest_linker
        .define("rut:memory", "memory", memory)
        .map_err(|e| trap(format!("guest linker memory: {e}")))?;
    guest_linker
        .define("rut:table", "table", table)
        .map_err(|e| trap(format!("guest linker table: {e}")))?;
    add_runtime_host_imports(&mut guest_linker, runtime, &store);
    for demand in &input.demands {
        let mut buf = [0u8; 9];
        let field = write_binding_field(demand.binding_id, &mut buf).to_owned();
        let binding_id = demand.binding_id;
        let mem = memory;
        guest_linker
            .func_wrap(
                "rut:host",
                &field,
                move |caller: Caller<'_, HostState>,
                      args_ptr: i32,
                      args_len: i32|
                      -> Result<i32, wasmi::Error> {
                    let signals = caller.data().signals.clone();
                    if args_ptr <= 0 || args_len < 0 || (args_ptr as u32) > MAX_POINTER {
                        return Err(host_trap_error(
                            &signals,
                            Trap::new(TrapKind::InvalidPacket, "host row args pointer invalid"),
                        ));
                    }
                    let mut buf = vec![0u8; args_len as usize];
                    if mem.read(&caller, args_ptr as usize, &mut buf).is_err() {
                        return Err(host_trap_error(
                            &signals,
                            Trap::new(TrapKind::InvalidPacket, "host row args read failed"),
                        ));
                    }
                    let driver = caller.data().driver.clone();
                    let res = {
                        let mut driver = driver.lock().unwrap();
                        driver.handle_host_row(binding_id, buf)
                    };
                    match res {
                        Ok(v) => Ok(v),
                        Err(t) => Err(host_trap_error(&signals, t)),
                    }
                },
            )
            .map_err(|e| trap(format!("host row linker {field}: {e}")))?;
    }
    let guest = guest_linker
        .instantiate_and_start(&mut store, &guest_module)
        .map_err(|e| trap(format!("guest instantiation failed: {e}")))?;
    Ok(GuestRt {
        store,
        memory,
        runtime,
        guest,
        signals,
    })
}

impl GuestMemory for GuestRt {
    fn read(&mut self, ptr: u32, dst: &mut [u8]) -> Result<(), Trap> {
        if ptr > MAX_POINTER {
            return Err(trap("guest memory pointer exceeds 2 GiB"));
        }
        self.memory
            .read(&self.store, ptr as usize, dst)
            .map_err(|e| trap(format!("guest memory read failed: {e}")))
    }

    fn write(&mut self, ptr: u32, src: &[u8]) -> Result<(), Trap> {
        if ptr > MAX_POINTER {
            return Err(trap("guest memory pointer exceeds 2 GiB"));
        }
        self.memory
            .write(&mut self.store, ptr as usize, src)
            .map_err(|e| trap(format!("guest memory write failed: {e}")))
    }

    fn size(&self) -> usize {
        self.memory.data_size(&self.store)
    }
}

impl GuestRt {
    fn classify_error(&mut self, err: wasmi::Error) -> Trap {
        let (pending, fatal, fuel) = {
            let mut s = self.signals.lock().unwrap();
            let pending = s.pending_host_trap.take();
            let fatal = s.fatal_kind;
            let fuel = s.fuel_exhausted;
            (pending, fatal, fuel)
        };
        if let Some(t) = pending {
            return t;
        }
        // Read the fixed terminal trap scratch before teardown resets it.
        let take = call_export::<(), i32>(
            self.runtime,
            &mut self.store,
            "rut_runtime_terminal_trap_take",
            (),
        );
        let len = call_export::<(), i32>(
            self.runtime,
            &mut self.store,
            "rut_runtime_terminal_trap_len",
            (),
        );
        if let (Ok(ptr), Ok(len)) = (take, len) {
            if ptr > 0 && len > 0 && len as u32 <= TRAP_SCRATCH_BYTES && (ptr as u32) <= MAX_POINTER
            {
                let mut buf = vec![0u8; len as usize];
                if self
                    .memory
                    .read(&self.store, ptr as usize, &mut buf)
                    .is_ok()
                {
                    if let Some(tp) = TrapPacket::decode(&buf) {
                        return Trap::from_packet(&tp);
                    }
                }
            }
        }
        if fuel {
            return Trap::new(TrapKind::OutOfFuel, "out of fuel");
        }
        if let Some(kind) = fatal {
            return Trap::new(kind, format!("terminal fault {}", kind.name()));
        }
        Trap::new(TrapKind::Invalid, format!("wasm trap: {err}"))
    }

    fn rt_call<A: wasmi::WasmParams, R: wasmi::WasmResults>(
        &mut self,
        name: &str,
        args: A,
    ) -> Result<R, Trap> {
        let res = call_export::<A, R>(self.runtime, &mut self.store, name, args);
        match res {
            Ok(v) => Ok(v),
            Err(e) => Err(self.classify_error(e)),
        }
    }

    fn global_i64(&self, name: &str) -> Result<i64, Trap> {
        let g = self
            .runtime
            .get_global(&self.store, name)
            .ok_or_else(|| trap(format!("missing runtime global {name}")))?;
        match g.get(&self.store) {
            Val::I64(v) => Ok(v),
            _ => Err(trap(format!("runtime global {name} is not i64"))),
        }
    }

    fn set_global_i64(&mut self, name: &str, v: i64) -> Result<(), Trap> {
        let g = self
            .runtime
            .get_global(&self.store, name)
            .ok_or_else(|| trap(format!("missing runtime global {name}")))?;
        g.set(&mut self.store, Val::I64(v))
            .map_err(|e| trap(format!("set runtime global {name}: {e}")))
    }
}

impl GuestRuntime for GuestRt {
    fn runtime_init(&mut self, static_end: u32, heap_limit: i64) -> Result<(), Trap> {
        self.rt_call("rut_runtime_init", (static_end as i32, heap_limit))
    }
    fn fuel_get(&mut self) -> Result<i64, Trap> {
        self.global_i64(rut_abi::runtime::FUEL_GLOBAL)
    }
    fn fuel_set(&mut self, value: i64) -> Result<(), Trap> {
        self.set_global_i64(rut_abi::runtime::FUEL_GLOBAL, value)
    }
    fn fuel_used_get(&mut self) -> Result<i64, Trap> {
        self.global_i64(rut_abi::runtime::FUEL_USED_GLOBAL)
    }
    fn fuel_used_set(&mut self, value: i64) -> Result<(), Trap> {
        self.set_global_i64(rut_abi::runtime::FUEL_USED_GLOBAL, value)
    }
    fn ready(&mut self) -> Result<i32, Trap> {
        self.rt_call("rut_runtime_ready", ())
    }
    fn task_poll_fn(&mut self, task: i32) -> Result<i32, Trap> {
        self.rt_call("rut_runtime_task_poll_fn", (task,))
    }
    fn task_fut(&mut self, task: i32) -> Result<i32, Trap> {
        self.rt_call("rut_runtime_task_fut", (task,))
    }
    fn task_state_ptr(&mut self, task: i32) -> Result<i32, Trap> {
        self.rt_call("rut_runtime_task_state_ptr", (task,))
    }
    fn complete_poll(&mut self, task: i32, status: i32) -> Result<(), Trap> {
        self.rt_call("rut_runtime_complete_poll", (task, status))
    }
    fn poll_selector(&mut self, poll_fn: i32, fut: i32, state: i32) -> Result<i32, Trap> {
        let res = call_export::<(i32, i32, i32), i32>(
            self.guest,
            &mut self.store,
            rut_abi::thunks::POLL_SELECTOR_EXPORT,
            (poll_fn, fut, state),
        );
        match res {
            Ok(v) => Ok(v),
            Err(e) => Err(self.classify_error(e)),
        }
    }
    fn pending(&mut self) -> Result<i32, Trap> {
        self.rt_call("rut_runtime_pending", ())
    }
    fn next_deadline(&mut self) -> Result<i64, Trap> {
        self.rt_call("rut_runtime_next_deadline", ())
    }
    fn advance(&mut self, now_ms: i64) -> Result<i32, Trap> {
        self.rt_call("rut_runtime_advance", (now_ms,))
    }
    fn cancel_all(&mut self) -> Result<i32, Trap> {
        self.rt_call("rut_runtime_cancel_all", ())
    }
    fn temp_alloc(&mut self, len: i32) -> Result<i32, Trap> {
        self.rt_call("rut_runtime_temp_alloc", (len,))
    }
    fn temp_free(&mut self, ptr: i32) -> Result<i32, Trap> {
        self.rt_call("rut_runtime_temp_free", (ptr,))
    }
    fn packet_free(&mut self, ptr: i32) -> Result<i32, Trap> {
        self.rt_call("rut_runtime_packet_free", (ptr,))
    }
    fn host_buffer(&mut self, len: i32) -> Result<i32, Trap> {
        self.rt_call("rut_runtime_host_buffer", (len,))
    }
    fn host_future_settle(&mut self, handle: i32, ptr: i32, len: i32) -> Result<i32, Trap> {
        self.rt_call("rut_runtime_host_future_settle", (handle, ptr, len))
    }
    fn heap_used(&mut self) -> Result<i64, Trap> {
        self.rt_call("rut_runtime_heap_used", ())
    }
    fn terminal_trap_take(&mut self) -> Result<i32, Trap> {
        self.rt_call("rut_runtime_terminal_trap_take", ())
    }
    fn terminal_trap_len(&mut self) -> Result<i32, Trap> {
        self.rt_call("rut_runtime_terminal_trap_len", ())
    }
    fn call_offer_export(
        &mut self,
        symbol: &str,
        args_ptr: i32,
        args_len: i32,
    ) -> Result<i32, Trap> {
        let res = call_export::<(i32, i32), i32>(
            self.guest,
            &mut self.store,
            symbol,
            (args_ptr, args_len),
        );
        match res {
            Ok(v) => Ok(v),
            Err(e) => Err(self.classify_error(e)),
        }
    }
    fn fault_pending(&mut self) -> Result<i32, Trap> {
        self.rt_call("rut_runtime_fault_pending", ())
    }
    fn fault_take(&mut self) -> Result<i32, Trap> {
        self.rt_call("rut_runtime_fault_take", ())
    }
    fn fault_raise(&mut self, handle: i32) -> Result<(), Trap> {
        self.rt_call("rut_runtime_fault_raise", (handle,))
    }
    fn terminal_trap(&mut self, handle: i32) -> Result<(), Trap> {
        self.rt_call("rut_runtime_terminal_trap", (handle,))
    }
}

/// The `rut-wasmi` engine builder.
pub struct Builder {
    input: EngineInput,
    policy: ProviderPolicy,
    limits: Limits,
    capability_host: Arc<dyn CapabilityHost>,
}

/// The wasmi engine implementing `HostEngine`.
pub struct Engine {
    wasmi_engine: WasmiEngine,
    core: HostCore,
    rt: Option<GuestRt>,
    driver: Arc<Mutex<ProviderDriver>>,
    signals: Arc<Mutex<TrapSignals>>,
    capability_host: Arc<dyn CapabilityHost>,
    input: EngineInput,
    limits: Limits,
    cached_pending: u32,
    cached_next_deadline: Option<u64>,
}

impl Engine {
    pub fn builder(input: EngineInput) -> Builder {
        Builder {
            input,
            policy: ProviderPolicy::new(),
            limits: Limits::default(),
            capability_host: Arc::new(DenyAllCapabilityHost),
        }
    }

    fn refresh_cache(&mut self) {
        if let Some(rt) = self.rt.as_mut() {
            if let Ok(p) = rt.pending() {
                self.cached_pending = p.max(0) as u32;
            }
            if let Ok(d) = rt.next_deadline() {
                self.cached_next_deadline = if d >= 0 { Some(d as u64) } else { None };
            }
        } else {
            self.cached_pending = 0;
            self.cached_next_deadline = None;
        }
    }

    fn recreate_guest(&mut self) -> Result<(), Trap> {
        let mut rt = create_guest(
            &self.wasmi_engine,
            &self.input,
            self.limits,
            self.driver.clone(),
            self.signals.clone(),
        )?;
        self.core.boot(&mut rt)?;
        self.rt = Some(rt);
        self.refresh_cache();
        Ok(())
    }

    fn hard_reset(&mut self, explicit: bool) -> Result<(), Trap> {
        if let Some(mut rt) = self.rt.take() {
            if explicit {
                self.core.clear_fuel_counters();
            } else {
                self.core.snapshot_fuel_used(&mut rt);
            }
            drop(rt);
        } else if explicit {
            self.core.clear_fuel_counters();
        }
        if explicit {
            self.core.reset_fuel_default();
        }
        self.signals.lock().unwrap().clear();
        let provider_res = self.core.ordered_provider_reset();
        self.capability_host.reset();
        let recreate_res = self.recreate_guest();
        provider_res?;
        recreate_res
    }
}

impl Builder {
    pub fn provider_policy(mut self, policy: ProviderPolicy) -> Builder {
        self.policy = policy;
        self
    }

    pub fn limits(mut self, limits: Limits) -> Builder {
        self.limits = limits;
        self
    }

    pub fn capability_host<H: CapabilityHost + 'static>(mut self, host: H) -> Builder {
        self.capability_host = Arc::new(host);
        self
    }

    pub fn build(self) -> Result<Engine, Trap> {
        if self.limits.heap_limit_bytes == Some(0) {
            return Err(trap("Limits.heap_limit_bytes Some(0) is refused loud"));
        }
        rut_wasmcheck::validate_runtime(rut_runtime::RUNTIME_WASM)
            .map_err(|e| trap(format!("runtime artifact validation failed: {e}")))?;
        rut_wasmcheck::validate_guest(
            &self.input.module,
            rut_wasmcheck::GuestExpectations::new(self.input.static_end, self.input.table_size),
        )
        .map_err(|e| trap(format!("guest module validation failed: {e}")))?;
        let cfg = wasmi_config();
        let wasmi_engine = WasmiEngine::new(&cfg);
        let output = Arc::new(OutputCapture::new());
        let factory: Arc<dyn rut_host::ProviderFactory> = Arc::new(WasmiProviderFactory::new(
            wasmi_engine.clone(),
            self.capability_host.clone(),
            output.clone(),
        ));
        // Ensure the `output` is shared through HostCore; provider factory
        // pushes into the same capture.
        let driver = ProviderDriver::load_browser(&self.input, self.policy, factory)?;
        // HostCore hands the same single-threaded driver cell to the engine hooks.
        #[allow(clippy::arc_with_non_send_sync)]
        let driver = Arc::new(Mutex::new(driver));
        let signals = Arc::new(Mutex::new(TrapSignals::default()));
        let mut core = HostCore::new(&self.input, self.limits, driver.clone(), output)?;
        let mut rt = create_guest(
            &wasmi_engine,
            &self.input,
            self.limits,
            driver.clone(),
            signals.clone(),
        )?;
        core.boot(&mut rt)?;
        let mut engine = Engine {
            wasmi_engine,
            core,
            rt: Some(rt),
            driver,
            signals,
            capability_host: self.capability_host,
            input: self.input,
            limits: self.limits,
            cached_pending: 0,
            cached_next_deadline: None,
        };
        engine.refresh_cache();
        Ok(engine)
    }
}

impl HostEngine for Engine {
    fn call_offer_value(&mut self, offer: &str, args: &[HostValue]) -> Result<HostValue, Trap> {
        self.signals.lock().unwrap().clear();
        let res = {
            let rt = match self.rt.as_mut() {
                Some(rt) => rt,
                None => {
                    return Err(Trap::new(
                        TrapKind::ProviderResetRequired,
                        "guest engine unavailable",
                    ))
                }
            };
            self.core.call_offer_value(rt, offer, args)
        };
        match res {
            Ok(v) => {
                self.refresh_cache();
                Ok(v)
            }
            Err(e) => {
                if e.terminal {
                    self.hard_reset(false)?;
                } else {
                    self.refresh_cache();
                }
                Err(e.trap)
            }
        }
    }

    fn drive(&mut self, wait: Wait) -> Result<DriveOutcome, Trap> {
        self.signals.lock().unwrap().clear();
        let res = {
            let rt = match self.rt.as_mut() {
                Some(rt) => rt,
                None => {
                    return Err(Trap::new(
                        TrapKind::ProviderResetRequired,
                        "guest engine unavailable",
                    ))
                }
            };
            self.core.drive(rt, wait)
        };
        match res {
            Ok(o) => {
                self.refresh_cache();
                Ok(o)
            }
            Err(e) => {
                if e.terminal {
                    self.hard_reset(false)?;
                } else {
                    self.refresh_cache();
                }
                Err(e.trap)
            }
        }
    }

    fn clock_mode(&mut self, mode: ClockMode) {
        self.core.clock_mode(mode);
    }

    fn pending(&self) -> u32 {
        self.cached_pending
    }

    fn next_deadline(&self) -> Option<u64> {
        self.cached_next_deadline
    }

    fn set_now(&mut self, now_ms: u64) {
        self.core.set_now(now_ms);
    }

    fn now_ms(&self) -> u64 {
        self.core.now_ms()
    }

    fn set_fuel(&mut self, fuel: u64) -> Result<(), FuelError> {
        let mut rt = self
            .rt
            .take()
            .ok_or_else(|| FuelError("guest engine unavailable".into()))?;
        let res = self.core.set_fuel(&mut rt, fuel);
        self.rt = Some(rt);
        self.refresh_cache();
        res
    }

    fn fuel_used(&self) -> u64 {
        self.core.fuel_used_cached()
    }

    fn heap_used(&self) -> u64 {
        self.core.heap_used_cached()
    }

    fn take_output_lines(&mut self) -> Vec<String> {
        self.core.take_output_lines()
    }

    fn cancel_all(&mut self) -> Result<(), Trap> {
        self.signals.lock().unwrap().clear();
        let res = {
            let rt = match self.rt.as_mut() {
                Some(rt) => rt,
                None => {
                    return Err(Trap::new(
                        TrapKind::ProviderResetRequired,
                        "guest engine unavailable",
                    ))
                }
            };
            self.core.cancel_all(rt)
        };
        match res {
            Ok(()) => {
                self.refresh_cache();
                Ok(())
            }
            Err(e) => {
                if e.terminal {
                    self.hard_reset(false)?;
                } else {
                    self.refresh_cache();
                }
                Err(e.trap)
            }
        }
    }

    fn reset(&mut self) -> Result<(), Trap> {
        self.hard_reset(true)
    }
}
