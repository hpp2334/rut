//! The `rust-host` fixture's in-process Rust provider rows: a sync `ping`,
//! an async `load`, and the `box_new`/`box_get` opaque pair. No artifact
//! file and no external provider SDK — Rust IS the host here.

use std::sync::{Arc, Mutex};

use rut_host::rust::{RustFuture, RustPoll, RustProvider, RustWake};
use rut_host::{HostOpaque, HostValue, RutStringHandle};

/// A sink receiving each async `load` answer when it first becomes ready.
pub type Sink = Arc<Mutex<Vec<String>>>;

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

/// The fixture package's provider rows without an observation sink.
pub fn provider() -> RustProvider {
    build(None)
}

/// The fixture package's provider rows, sharing each async `load` answer with
/// `sink` so an integration test can observe the future settle.
pub fn provider_with_sink(sink: Sink) -> RustProvider {
    build(Some(sink))
}

fn build(sink: Option<Sink>) -> RustProvider {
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
        .expect("valid rust_host fixture provider")
}
