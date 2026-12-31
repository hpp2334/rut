//! rust-embed-host — the Rust half that supplies a rut package's `kind:
//! "rust"` host rows in-process (no artifact, no VM).

use std::sync::{Arc, Mutex};

use rut_driver::{Bundle, CompiledRun, Session};
use rut_host::rust::{RustFuture, RustPoll, RustProvider, RustWake};
use rut_host::{HostOpaque, HostValue, Limits, RutStringHandle};

/// A sink receiving each async `load` answer when the future becomes ready.
pub type Sink = Arc<Mutex<Vec<String>>>;

/// Load this example's rut project: its own directory packed over the one
/// packer and an empty closed-world depot (the only dep is the local
/// `rust_host` path row).
pub fn load_project() -> Result<Bundle, String> {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let fs = rut_native::Disk::new();
    let depot = rut_native::MemDepot::new();
    let root = rut_native::resolve_cwd(base).map_err(|e| e.to_string())?;
    let packed = rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&root)
        .map_err(|e| e.to_string())?;
    Bundle::parse(packed.bytes()).map_err(|e| e.to_string())
}

/// Compile the example program through the normal `Session` path.
pub fn compile() -> Result<CompiledRun, String> {
    let bundle = load_project()?;
    let compiled = Session::builder()
        .bundle(bundle)
        .build()
        .compile()
        .map_err(|e| e.to_string())?;
    if !compiled.diags().is_empty() {
        return Err(compiled.render_diags());
    }
    Ok(compiled)
}

/// The example's session budget.
pub fn limits() -> Limits {
    Limits {
        fuel: 1_000_000,
        cancel_fuel: 1_000_000,
        heap_limit_bytes: Some(4 * 1024 * 1024),
    }
}

struct LoadFuture {
    doc: String,
    sink: Option<Sink>,
    done: bool,
}

impl RustFuture for LoadFuture {
    fn poll(&mut self, _wake: &RustWake) -> RustPoll {
        if self.done {
            return RustPoll::Cancelled;
        }
        self.done = true;
        if let Some(sink) = &self.sink {
            sink.lock().expect("load sink lock").push(self.doc.clone());
        }
        RustPoll::Ready(Ok(HostValue::String(RutStringHandle::from(
            self.doc.clone(),
        ))))
    }

    fn cancel(&mut self) {
        self.done = true;
    }
}

/// The in-process Rust provider for the local `rust_host` package.
pub fn provider(sink: Option<Sink>) -> RustProvider {
    RustProvider::new("rust_host")
        .sync_row::<(i32,), i32, _>("index.rut", "ping", |(x,)| Ok(x + 1))
        .async_row::<(RutStringHandle,), RutStringHandle, _>("index.rut", "load", move |(url,)| {
            Box::new(LoadFuture {
                doc: format!("loaded:{}", url.as_str()),
                sink: sink.clone(),
                done: false,
            })
        })
        .sync_row::<(i32,), HostOpaque, _>("index.rut", "box_new", |(v,)| Ok(HostOpaque::new(v)))
        .sync_row::<(HostOpaque,), i32, _>("index.rut", "box_get", |(b,)| {
            let v = b.downcast::<i32>()?;
            Ok(*v)
        })
        .build()
        .expect("valid rust_host example provider")
}
