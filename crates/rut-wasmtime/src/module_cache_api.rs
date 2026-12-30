//! Public wasmtime-facing interface for [`crate::ModuleCache`]
//! implementations.
//!
//! A cache implementation compiles against the exact `wasmtime` crate this
//! adapter links, through the aliases below — no separate direct dependency
//! on `wasmtime` is required. Cache implementations must build their engine
//! exclusively through [`new_module_cache_engine`] so every engine shares the
//! fixed `wt_config` feature set, and the fingerprint/key helpers here are
//! the only stable names for that configuration.

pub use wasmtime::{Engine as WasmEngine, Module as WasmModule};

use rut_host::Trap;

use crate::{trap, wt_config, CORE_FEATURE_FLAGS};

/// The exact locked `wasmtime` crate version (`RUT_WASMTIME_VERSION` emitted
/// by the crate's build script from the workspace `Cargo.lock`).
pub const WASMTIME_VERSION: &str = env!("RUT_WASMTIME_VERSION");

/// Build the one configured wasmtime engine every cache implementation and
/// compiled-module artifact must share: `wt_config`'s fixed feature table
/// plus `concurrency_support(false)`.
pub fn new_module_cache_engine() -> Result<WasmEngine, Trap> {
    let cfg = wt_config()?;
    WasmEngine::new(&cfg).map_err(|e| trap(format!("engine config: {e}")))
}

/// The explicit `Config` settings `wt_config` applies outside
/// `CORE_FEATURE_FLAGS`, in the same spelling the fingerprint emits.
const WT_CONFIG_EXPLICIT: &[(&str, &str)] = &[
    ("cranelift_opt_level", "none"),
    ("parallel_compilation", "true"),
    ("concurrency_support", "false"),
];

/// The fingerprint schema tag; bump whenever the explicit settings table or
/// its spelling changes.
const WT_CONFIG_FINGERPRINT_TAG: &str = "wt-config=v2";

/// A stable, explicit fingerprint of the exact effective engine configuration:
/// the ordered `CORE_FEATURE_FLAGS` names and booleans, the explicit
/// `WT_CONFIG_EXPLICIT` settings, and [`WASMTIME_VERSION`].
///
/// It is built from the same table `wt_config` consumes — never from the
/// opaque `Config` debug output. Any future explicit `Config` setting added
/// to `wt_config` must be added to `WT_CONFIG_EXPLICIT` (and the tag bumped)
/// in the same change.
pub fn module_cache_config_fingerprint() -> String {
    let mut out = format!("wasmtime={WASMTIME_VERSION};{WT_CONFIG_FINGERPRINT_TAG}");
    for (name, value) in WT_CONFIG_EXPLICIT {
        out.push(';');
        out.push_str(name);
        out.push('=');
        out.push_str(value);
    }
    out.push_str(";features=");
    for (i, (name, _, enabled)) in CORE_FEATURE_FLAGS.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(name);
        out.push('=');
        out.push_str(if *enabled { "true" } else { "false" });
    }
    out
}

/// The embedded runtime artifact bytes a cache implementation keys its
/// runtime module entry on.
pub fn runtime_wasm() -> &'static [u8] {
    rut_runtime::RUNTIME_WASM
}
