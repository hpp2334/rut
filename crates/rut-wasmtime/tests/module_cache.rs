//! The `ModuleCache` seam: trait object-safety, shared in-memory cache across
//! engines and threads, reset without recompile, one-shot default cache, and
//! the hook contract through a local counting wrapper.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use common::*;
use rut_abi::shape::Shape;
use rut_host::{EngineInput, HostEngine};
use rut_wasmtime::module_cache_api::{
    module_cache_config_fingerprint, WasmEngine, WasmModule, WASMTIME_VERSION,
};
use rut_wasmtime::{Engine, MemoryModuleCache, ModuleCache};

fn simple_offer_guest() -> Vec<u8> {
    let wat = r#"
(module
  (import "rut:memory" "memory" (memory 0))
  (import "rut:table" "table" (table 2 2 funcref))
  (import "rut:runtime" "rut_runtime_packet_alloc" (func $packet_alloc (param i32) (result i32)))
  (import "rut:runtime" "rut_runtime_fuel_exhausted" (func $fuel_exhausted))
  (import "rut:runtime" "__fuel" (global $fuel (mut i64)))
  (import "rut:runtime" "__fuel_used" (global $fuel_used (mut i64)))
  (export "memory" (memory 0))
  (func (export "main") (param i32 i32) (result i32)
    (local $p i32)
    (local.set $p (call $packet_alloc (i32.const 28)))
    (i32.store (local.get $p) (i32.const 0x5254504b))
    (i32.store (i32.add (local.get $p) (i32.const 4)) (i32.const 1))
    (i32.store (i32.add (local.get $p) (i32.const 8)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 12)) (i32.const 4))
    (i32.store (i32.add (local.get $p) (i32.const 16)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 20)) (i32.const 0))
    (i32.store (i32.add (local.get $p) (i32.const 24)) (i32.const 42))
    (local.get $p))
  (func (export "rut_poll") (param i32 i32 i32) (result i32) (i32.const 0)))
"#;
    wat::parse_str(wat).unwrap()
}

fn input_with(module: Vec<u8>) -> EngineInput {
    base_input(
        module,
        vec![offer(
            "main",
            "main",
            vec![],
            Shape::elem(rut_abi::shape::TY_INT32),
        )],
        vec![],
        vec![],
    )
}

fn main_input() -> EngineInput {
    input_with(simple_offer_guest())
}

#[test]
fn shared_memory_cache_serves_two_engines_and_resets() {
    let cache: Arc<dyn ModuleCache> = Arc::new(MemoryModuleCache::new().expect("cache"));
    let input = main_input();
    let mut first = Engine::builder(input.clone())
        .module_cache(cache.clone())
        .build()
        .expect("engine 1");
    let mut second = Engine::builder(input)
        .module_cache(cache)
        .build()
        .expect("engine 2");

    let out: i32 = first.call_offer("main", ()).expect("main 1");
    assert_eq!(out, 42);
    let out: i32 = second.call_offer("main", ()).expect("main 2");
    assert_eq!(out, 42);

    for _ in 0..8 {
        first.reset().expect("reset");
        let out: i32 = first.call_offer("main", ()).expect("main after reset");
        assert_eq!(out, 42);
    }
    let out: i32 = second.call_offer("main", ()).expect("main still");
    assert_eq!(out, 42);
}

#[test]
fn shared_cache_is_send_sync_across_threads() {
    let cache: Arc<dyn ModuleCache> = Arc::new(MemoryModuleCache::new().expect("cache"));
    let input = main_input();
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let cache = cache.clone();
            let input = input.clone();
            std::thread::spawn(move || {
                let mut engine = Engine::builder(input)
                    .module_cache(cache)
                    .build()
                    .expect("engine");
                let out: i32 = engine.call_offer("main", ()).expect("main");
                assert_eq!(out, 42);
            })
        })
        .collect();
    for handle in handles {
        handle.join().expect("thread");
    }
}

#[test]
fn no_injected_cache_builds_with_one_shot_memory_cache() {
    let input = main_input();
    let mut engine = Engine::builder(input).build().expect("engine");
    let out: i32 = engine.call_offer("main", ()).expect("main");
    assert_eq!(out, 42);
}

#[test]
fn clear_leaves_existing_engines_usable_and_new_engine_runs() {
    let cache: Arc<dyn ModuleCache> = Arc::new(MemoryModuleCache::new().expect("cache"));
    let input = main_input();
    let mut first = Engine::builder(input.clone())
        .module_cache(cache.clone())
        .build()
        .expect("engine");
    let out: i32 = first.call_offer("main", ()).expect("main");
    assert_eq!(out, 42);

    cache.clear();

    let out: i32 = first.call_offer("main", ()).expect("main after clear");
    assert_eq!(out, 42);
    let mut second = Engine::builder(input)
        .module_cache(cache)
        .build()
        .expect("engine after clear");
    let out: i32 = second.call_offer("main", ()).expect("main after clear");
    assert_eq!(out, 42);
}

struct CountingCache {
    inner: MemoryModuleCache,
    runtime_loads: AtomicUsize,
    runtime_stores: AtomicUsize,
    guest_loads: AtomicUsize,
    guest_stores: AtomicUsize,
}

impl CountingCache {
    fn new() -> CountingCache {
        CountingCache {
            inner: MemoryModuleCache::new().expect("cache"),
            runtime_loads: AtomicUsize::new(0),
            runtime_stores: AtomicUsize::new(0),
            guest_loads: AtomicUsize::new(0),
            guest_stores: AtomicUsize::new(0),
        }
    }
}

impl ModuleCache for CountingCache {
    fn engine(&self) -> &WasmEngine {
        self.inner.engine()
    }

    fn load_runtime(&self) -> Option<WasmModule> {
        self.runtime_loads.fetch_add(1, Ordering::SeqCst);
        self.inner.load_runtime()
    }

    fn store_runtime(&self, module: &WasmModule) {
        self.runtime_stores.fetch_add(1, Ordering::SeqCst);
        self.inner.store_runtime(module);
    }

    fn load_guest(&self, input: &EngineInput) -> Option<WasmModule> {
        self.guest_loads.fetch_add(1, Ordering::SeqCst);
        self.inner.load_guest(input)
    }

    fn store_guest(&self, input: &EngineInput, module: &WasmModule) {
        self.guest_stores.fetch_add(1, Ordering::SeqCst);
        self.inner.store_guest(input, module);
    }

    fn clear(&self) {
        self.inner.clear();
    }
}

#[test]
fn cache_hook_contract_records_misses_and_hits() {
    let cache = Arc::new(CountingCache::new());
    let input = main_input();

    let mut first = Engine::builder(input.clone())
        .module_cache(cache.clone())
        .build()
        .expect("engine 1");
    assert_eq!(cache.guest_loads.load(Ordering::SeqCst), 1);
    assert_eq!(
        cache.guest_stores.load(Ordering::SeqCst),
        1,
        "a guest miss compiles and stores through the hook"
    );
    assert_eq!(cache.runtime_loads.load(Ordering::SeqCst), 1);
    assert_eq!(cache.runtime_stores.load(Ordering::SeqCst), 0);
    let out: i32 = first.call_offer("main", ()).expect("main");
    assert_eq!(out, 42);

    let mut second = Engine::builder(input.clone())
        .module_cache(cache.clone())
        .build()
        .expect("engine 2");
    assert_eq!(cache.guest_loads.load(Ordering::SeqCst), 2);
    assert_eq!(
        cache.guest_stores.load(Ordering::SeqCst),
        1,
        "a cache hit reuses the stored module without another store"
    );
    let out: i32 = second.call_offer("main", ()).expect("main");
    assert_eq!(out, 42);

    // A preloaded module hits without recompiling or storing.
    let preloaded = Arc::new(CountingCache::new());
    let guest_module =
        WasmModule::new(preloaded.engine(), &input.module).expect("compile guest for preload");
    preloaded.store_guest(&input, &guest_module);
    assert_eq!(preloaded.guest_stores.load(Ordering::SeqCst), 1);
    assert_eq!(preloaded.guest_loads.load(Ordering::SeqCst), 0);

    let mut third = Engine::builder(input)
        .module_cache(preloaded.clone())
        .build()
        .expect("engine 3");
    assert_eq!(preloaded.guest_loads.load(Ordering::SeqCst), 1);
    assert_eq!(
        preloaded.guest_stores.load(Ordering::SeqCst),
        1,
        "preloaded hit must not recompile or re-store"
    );
    let out: i32 = third.call_offer("main", ()).expect("main preloaded");
    assert_eq!(out, 42);
}

#[test]
fn config_fingerprint_names_version_and_shared_table() {
    let fp = module_cache_config_fingerprint();
    assert!(!fp.is_empty());
    assert!(
        fp.starts_with(&format!("wasmtime={WASMTIME_VERSION};wt-config=v2;")),
        "fingerprint names the locked wasmtime version and bumped schema tag: {fp}"
    );
    assert!(fp.contains("cranelift_opt_level=none"), "{fp}");
    assert!(fp.contains("parallel_compilation=true"), "{fp}");
    assert!(fp.contains("concurrency_support=false"), "{fp}");
    assert!(fp.contains("mutable_global=true"), "{fp}");
    assert!(fp.contains("component_model=false"), "{fp}");
    assert!(!fp.contains("wt-config=v1"), "{fp}");
}
