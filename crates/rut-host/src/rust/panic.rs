//! Panic confinement for the Rust-provider invocation boundary: no unwind
//! enters an engine, guest, or wasm frame; a panic maps to `TrapKind::Panic`.

use rut_abi::packet::TrapKind;

use crate::Trap;

// wasm32 has no unwinding runtime (panics abort the instance), so there is no
// unwind to catch on that target; the native boundary confines with
// `catch_unwind` below.
#[cfg(target_arch = "wasm32")]
pub(crate) fn confine<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    Ok(f())
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn confine<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(value) => Ok(value),
        Err(payload) => Err(panic_detail(payload.as_ref())),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn panic_detail(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_owned()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unknown panic payload".to_owned()
    }
}

pub(crate) fn panic_trap(context: &str, detail: String) -> Trap {
    Trap::new(TrapKind::Panic, format!("{context} panicked: {detail}"))
}
