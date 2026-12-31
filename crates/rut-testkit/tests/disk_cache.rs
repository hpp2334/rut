#![cfg(feature = "disk-cache")]

//! The test-side `DiskModuleCache`: cross-process round-trips, corrupt-entry
//! fallback, concurrent writes over one root, `clear()`, and layout/module
//! key sensitivity.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rut_host::{EngineInput, HostEngine};
use rut_testkit::{DiskModuleCache, Scratch};
use rut_wasmtime::module_cache_api::WasmModule;
use rut_wasmtime::{Engine, ModuleCache};

const SRC: &str = "offer function main() -> int32 { return 42; }\n";

fn engine_input() -> EngineInput {
    let pkg = rut_driver::Pkg::builder("app", SRC)
        .manifest(rut_driver::Manifest::lib("app", &[]))
        .build();
    let compiled = rut_driver::Session::builder()
        .bundle(rut_driver::Bundle::builder().pkg(pkg).root("app").build())
        .build()
        .compile()
        .expect("compile");
    assert!(compiled.diags().is_empty(), "{}", compiled.render_diags());
    compiled.into_engine_input().expect("engine input")
}

fn build_engine(input: &EngineInput, cache: Arc<DiskModuleCache>) -> Engine {
    Engine::builder(input.clone())
        .module_cache(cache)
        .build()
        .expect("engine")
}

fn run_main(input: &EngineInput, cache: Arc<DiskModuleCache>) -> i32 {
    let mut engine = build_engine(input, cache);
    engine.call_offer("main", ()).expect("call main")
}

fn all_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    collect_files(dir, &mut out);
    out.sort();
    out
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn wtmod_files(root: &Path) -> Vec<PathBuf> {
    all_files(root)
        .into_iter()
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("wtmod"))
        .collect()
}

#[test]
fn disk_cache_round_trips_across_engines() {
    let scratch = Scratch::new("disk-cache-roundtrip");
    let root = scratch.join("cache");
    let input = engine_input();

    let first = Arc::new(DiskModuleCache::with_root(&root).expect("cache 1"));
    assert_eq!(
        run_main(&input, first),
        42,
        "cold engine compiles and stores"
    );

    let files = wtmod_files(&root);
    assert!(
        files.len() >= 2,
        "runtime and guest entries are written: {files:?}"
    );
    for file in &files {
        let meta = std::fs::metadata(file).expect("metadata");
        assert!(meta.len() > 0, "{} is non-empty", file.display());
    }

    let second = Arc::new(DiskModuleCache::with_root(&root).expect("cache 2"));
    assert!(
        second.load_runtime().is_some(),
        "runtime deserializes on hit"
    );
    assert!(
        second.load_guest(&input).is_some(),
        "guest deserializes on hit"
    );
    assert_eq!(
        run_main(&input, second),
        42,
        "a second cache on the same root runs from deserialized entries"
    );
}

fn corrupt_garbage(path: &Path) {
    std::fs::write(path, b"not a wasmtime module cache entry").expect("write garbage");
}

fn corrupt_truncate(path: &Path) {
    let data = std::fs::read(path).expect("read");
    let cut = data.len() / 2;
    std::fs::write(path, &data[..cut]).expect("truncate");
}

fn corrupt_header(path: &Path) {
    let mut data = std::fs::read(path).expect("read");
    assert!(data.len() > 16);
    data[8] ^= 0xff;
    data[12] ^= 0xff;
    std::fs::write(path, &data).expect("corrupt header");
}

fn assert_corruption_recovers(tag: &str, corrupt: fn(&Path)) {
    let scratch = Scratch::new(tag);
    let root = scratch.join("cache");
    let input = engine_input();

    let first = Arc::new(DiskModuleCache::with_root(&root).expect("cache"));
    assert_eq!(run_main(&input, first), 42);
    let files = wtmod_files(&root);
    assert!(!files.is_empty());
    let target = files[0].clone();
    corrupt(&target);

    let second = Arc::new(DiskModuleCache::with_root(&root).expect("cache 2"));
    assert_eq!(
        run_main(&input, second),
        42,
        "a corrupt entry is a miss and the engine still runs"
    );
    let data = std::fs::read(&target).expect("read rewritten entry");
    assert!(data.len() >= 96, "rewritten entry has a full header");
    assert_eq!(
        &data[..8],
        b"RUTWTMD\0".as_slice(),
        "corrupt entry was rewritten as a valid cache file"
    );
}

#[test]
fn corrupt_entries_are_misses_and_rewritten() {
    assert_corruption_recovers("disk-cache-garbage", corrupt_garbage);
    assert_corruption_recovers("disk-cache-truncated", corrupt_truncate);
    assert_corruption_recovers("disk-cache-header", corrupt_header);
}

#[test]
fn concurrent_caches_share_one_root_without_partials() {
    let scratch = Scratch::new("disk-cache-concurrent");
    let root = scratch.join("cache");
    let input = engine_input();

    let handles: Vec<_> = (0..4)
        .map(|_| {
            let root = root.clone();
            let input = input.clone();
            std::thread::spawn(move || {
                let cache = Arc::new(DiskModuleCache::with_root(&root).expect("cache"));
                assert_eq!(run_main(&input, cache), 42);
            })
        })
        .collect();
    for handle in handles {
        handle.join().expect("thread");
    }

    let files = all_files(&root);
    assert!(!files.is_empty(), "cache entries exist");
    for file in &files {
        assert!(
            !file.to_string_lossy().ends_with(".tmp"),
            "no partial temp file remains: {}",
            file.display()
        );
    }
    let entries = wtmod_files(&root);
    assert!(
        entries.len() >= 2,
        "runtime and guest entries exist: {entries:?}"
    );
    for entry in &entries {
        let data = std::fs::read(entry).expect("read entry");
        assert!(data.len() >= 96, "{} is complete", entry.display());
        assert_eq!(
            &data[..8],
            b"RUTWTMD\0".as_slice(),
            "{} is not a partial file",
            entry.display()
        );
    }

    let cache = DiskModuleCache::with_root(&root).expect("cache after threads");
    assert!(cache.load_runtime().is_some(), "runtime entry is valid");
    assert!(cache.load_guest(&input).is_some(), "guest entry is valid");
}

#[test]
fn clear_removes_entries_and_later_engine_runs() {
    let scratch = Scratch::new("disk-cache-clear");
    let root = scratch.join("cache");
    let input = engine_input();

    let cache = Arc::new(DiskModuleCache::with_root(&root).expect("cache"));
    let mut first = build_engine(&input, cache.clone());
    let out: i32 = first.call_offer("main", ()).expect("main");
    assert_eq!(out, 42);
    assert!(!wtmod_files(&root).is_empty());

    cache.clear();
    assert!(wtmod_files(&root).is_empty(), "clear removes every .wtmod");

    let out: i32 = first.call_offer("main", ()).expect("main after clear");
    assert_eq!(out, 42, "an existing engine keeps its retained modules");

    assert_eq!(
        run_main(&input, cache),
        42,
        "a later engine recompiles and runs after clear"
    );
    assert!(
        !wtmod_files(&root).is_empty(),
        "the later engine repopulated entries"
    );
}

#[test]
fn guest_cache_key_covers_layout_and_module_bytes() {
    let scratch = Scratch::new("disk-cache-key");
    let cache = DiskModuleCache::with_root(scratch.join("cache")).expect("cache");
    let input = engine_input();
    assert!(cache.load_guest(&input).is_none(), "fresh key misses");

    let module = WasmModule::new(cache.engine(), &input.module).expect("compile guest");
    cache.store_guest(&input, &module);
    assert!(cache.load_guest(&input).is_some(), "same key hits");

    let mut other_static = input.clone();
    other_static.static_end += 0x10;
    assert!(
        cache.load_guest(&other_static).is_none(),
        "static_end is part of the key"
    );

    let mut other_table = input.clone();
    other_table.table_size += 1;
    assert!(
        cache.load_guest(&other_table).is_none(),
        "table_size is part of the key"
    );

    let mut other_module = input.clone();
    other_module.module.push(0);
    assert!(
        cache.load_guest(&other_module).is_none(),
        "module bytes are part of the key"
    );
}
