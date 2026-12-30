//! The compiled-module cache seam (`ModuleCache`) and the production
//! in-memory implementation (`MemoryModuleCache`).

use std::sync::Mutex;

use rut_host::{EngineInput, Trap};

use crate::module_cache_api::{self, WasmEngine, WasmModule};
use crate::trap;

/// The bounded number of guest modules a [`MemoryModuleCache`] retains.
const GUEST_CACHE_CAPACITY: usize = 16;

/// A cache of compiled wasmtime modules for one engine configuration.
///
/// Implementations must be `Send + Sync` and object-safe. Every module they
/// return must have been compiled for the engine returned by [`Self::engine`]
/// (a `Module` is bound to its `Engine`); an implementation may therefore
/// cache only `engine`-bound `Module` values, never raw bytes, and must never
/// turn untrusted bytes into a module. [`Self::clear`] drops cached artifacts;
/// a store may retain its mandatory runtime module.
pub trait ModuleCache: Send + Sync {
    /// The engine these cached modules are compiled for.
    fn engine(&self) -> &WasmEngine;

    /// The cached runtime module, if present.
    fn load_runtime(&self) -> Option<WasmModule>;

    /// Store the runtime module compiled for this cache's engine.
    fn store_runtime(&self, module: &WasmModule);

    /// The cached guest module matching the exact `input.module` bytes,
    /// `static_end`, and `table_size`, if present.
    fn load_guest(&self, input: &EngineInput) -> Option<WasmModule>;

    /// Store a guest module compiled for this cache's engine, keyed by the
    /// exact `input.module` bytes, `static_end`, and `table_size`.
    fn store_guest(&self, input: &EngineInput, module: &WasmModule);

    /// Drop cached artifacts. A store may keep a mandatory runtime module.
    fn clear(&self);
}

struct GuestEntry {
    module_bytes: Vec<u8>,
    static_end: u32,
    table_size: u32,
    module: WasmModule,
}

impl GuestEntry {
    fn matches(&self, input: &EngineInput) -> bool {
        self.module_bytes == input.module
            && self.static_end == input.static_end
            && self.table_size == input.table_size
    }
}

/// The production in-memory cache: one shared engine, one retained runtime
/// module, and a bounded guest-module cache. No disk I/O and no serialized
/// artifacts.
pub struct MemoryModuleCache {
    engine: WasmEngine,
    runtime: WasmModule,
    guests: Mutex<Vec<GuestEntry>>,
}

impl MemoryModuleCache {
    /// Build the fixed-config engine, validate and compile the embedded
    /// runtime artifact once, and start with an empty guest cache.
    pub fn new() -> Result<MemoryModuleCache, Trap> {
        let engine = module_cache_api::new_module_cache_engine()?;
        validate_runtime_artifact()?;
        let runtime = compile_runtime(&engine)?;
        Ok(MemoryModuleCache {
            engine,
            runtime,
            guests: Mutex::new(Vec::new()),
        })
    }
}

impl ModuleCache for MemoryModuleCache {
    fn engine(&self) -> &WasmEngine {
        &self.engine
    }

    fn load_runtime(&self) -> Option<WasmModule> {
        Some(self.runtime.clone())
    }

    fn store_runtime(&self, _module: &WasmModule) {
        // The runtime module is compiled and retained at construction.
    }

    fn load_guest(&self, input: &EngineInput) -> Option<WasmModule> {
        let guests = self.guests.lock().unwrap();
        guests
            .iter()
            .find(|entry| entry.matches(input))
            .map(|entry| entry.module.clone())
    }

    fn store_guest(&self, input: &EngineInput, module: &WasmModule) {
        let mut guests = self.guests.lock().unwrap();
        if let Some(entry) = guests.iter_mut().find(|entry| entry.matches(input)) {
            entry.module = module.clone();
            return;
        }
        if guests.len() >= GUEST_CACHE_CAPACITY {
            guests.remove(0);
        }
        guests.push(GuestEntry {
            module_bytes: input.module.clone(),
            static_end: input.static_end,
            table_size: input.table_size,
            module: module.clone(),
        });
    }

    fn clear(&self) {
        self.guests.lock().unwrap().clear();
    }
}

fn validate_runtime_artifact() -> Result<(), Trap> {
    rut_wasmcheck::validate_runtime(module_cache_api::runtime_wasm())
        .map_err(|e| trap(format!("runtime artifact validation failed: {e}")))?;
    Ok(())
}

fn compile_runtime(engine: &WasmEngine) -> Result<WasmModule, Trap> {
    WasmModule::new(engine, module_cache_api::runtime_wasm())
        .map_err(|e| trap(format!("runtime module compile failed: {e}")))
}

fn validate_guest_artifact(input: &EngineInput) -> Result<(), Trap> {
    rut_wasmcheck::validate_guest(
        &input.module,
        rut_wasmcheck::GuestExpectations::new(input.static_end, input.table_size),
    )
    .map_err(|e| trap(format!("guest module validation failed: {e}")))?;
    Ok(())
}

fn compile_guest(engine: &WasmEngine, input: &EngineInput) -> Result<WasmModule, Trap> {
    WasmModule::new(engine, &input.module)
        .map_err(|e| trap(format!("guest module compile failed: {e}")))
}

/// Return the runtime module from `cache`, or validate, compile, store, and
/// return it on a miss.
pub(crate) fn resolve_runtime_module(cache: &dyn ModuleCache) -> Result<WasmModule, Trap> {
    if let Some(module) = cache.load_runtime() {
        return Ok(module);
    }
    validate_runtime_artifact()?;
    let module = compile_runtime(cache.engine())?;
    cache.store_runtime(&module);
    Ok(module)
}

/// Validate the guest expectations, then return the guest module from `cache`
/// or compile, store, and return it on a miss.
pub(crate) fn resolve_guest_module(
    cache: &dyn ModuleCache,
    input: &EngineInput,
) -> Result<WasmModule, Trap> {
    validate_guest_artifact(input)?;
    if let Some(module) = cache.load_guest(input) {
        return Ok(module);
    }
    let module = compile_guest(cache.engine(), input)?;
    cache.store_guest(input, &module);
    Ok(module)
}
