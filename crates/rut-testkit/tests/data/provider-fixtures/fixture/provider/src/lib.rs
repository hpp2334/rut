//! Standalone fixture provider for the Phase 1 rut-provider/rut-host/engine
//! tests. Built by `scripts/build-fixture-providers.sh` (the fixture provider lane).

#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Mutex, OnceLock};

#[cfg(not(all(target_os = "wasi", target_env = "p3")))]
use rut_provider::AsyncPoll;
use rut_provider::{
    async_row, opaque, provider, sync_row, Opaque, RowOutcome, RutBytesHandle, RutStringHandle,
    Trap, TrapKind,
};

#[cfg(not(target_arch = "wasm32"))]
fn threads() -> &'static Mutex<Vec<std::thread::JoinHandle<()>>> {
    static THREADS: OnceLock<Mutex<Vec<std::thread::JoinHandle<()>>>> = OnceLock::new();
    THREADS.get_or_init(|| Mutex::new(Vec::new()))
}

#[cfg(not(target_arch = "wasm32"))]
fn join_workers() {
    let handles: Vec<std::thread::JoinHandle<()>> = std::mem::take(&mut *threads().lock().unwrap());
    for h in handles {
        let _ = h.join();
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn ensure_reset_hook() {
    static HOOKED: AtomicBool = AtomicBool::new(false);
    if !HOOKED.swap(true, Ordering::SeqCst) {
        rut_provider::on_reset(join_workers);
    }
}

pub fn ping(x: i32) -> RowOutcome<i32> {
    RowOutcome::Ok(x + 1)
}

pub fn echo_str(s: RutStringHandle) -> RowOutcome<RutStringHandle> {
    let mut out = String::from("hi:");
    out.push_str(s.as_str());
    RowOutcome::Ok(RutStringHandle::from(out))
}

pub fn echo_bytes(b: RutBytesHandle) -> RowOutcome<RutBytesHandle> {
    let mut out = b.to_vec();
    out.push(7);
    RowOutcome::Ok(RutBytesHandle::from(out))
}

pub fn opaque_new() -> RowOutcome<Opaque> {
    RowOutcome::Ok(opaque())
}

pub fn opaque_echo(o: Opaque) -> RowOutcome<Opaque> {
    RowOutcome::Ok(o)
}

pub fn boom(_x: i32) -> RowOutcome<i32> {
    RowOutcome::Failed(Trap::new(TrapKind::Panic, "boom"))
}

pub fn cancelled() -> RowOutcome<i32> {
    RowOutcome::Cancelled
}

pub fn net_ping(x: i32) -> RowOutcome<i32> {
    RowOutcome::Ok(x * 2)
}

pub fn pick(_ty: u32, x: i32) -> RowOutcome<i32> {
    RowOutcome::Ok(x)
}

#[cfg(not(all(target_os = "wasi", target_env = "p3")))]
pub fn async_ready(x: i32) -> RowOutcome<i32> {
    RowOutcome::Ok(x + 5)
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
pub async fn async_ready(x: i32) -> RowOutcome<i32> {
    RowOutcome::Ok(x + 5)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn async_pending(x: i32) -> AsyncPoll<i32> {
    let fut = rut_provider::current_fut_id();
    ensure_reset_hook();
    let handle = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(2));
        let _ = rut_provider::resolve_async(fut, RowOutcome::Ok(x * 3));
    });
    threads().lock().unwrap().push(handle);
    AsyncPoll::Pending
}

#[cfg(all(
    target_arch = "wasm32",
    not(all(target_os = "wasi", target_env = "p3"))
))]
pub fn async_pending(x: i32) -> RowOutcome<i32> {
    RowOutcome::Ok(x * 3)
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
struct YieldOnce(bool);

#[cfg(all(target_os = "wasi", target_env = "p3"))]
impl std::future::Future for YieldOnce {
    type Output = ();

    fn poll(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<()> {
        if self.0 {
            std::task::Poll::Ready(())
        } else {
            self.0 = true;
            cx.waker().wake_by_ref();
            std::task::Poll::Pending
        }
    }
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
pub async fn async_pending(x: i32) -> RowOutcome<i32> {
    YieldOnce(false).await;
    RowOutcome::Ok(x * 3)
}

#[cfg(not(all(target_os = "wasi", target_env = "p3")))]
pub fn async_cancel(_x: i32) -> AsyncPoll<i32> {
    AsyncPoll::PendingUnwakeable
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
pub async fn async_cancel(_x: i32) -> RowOutcome<i32> {
    std::future::pending().await
}

#[cfg(all(target_arch = "wasm32", not(target_os = "wasi")))]
pub fn async_fetch(_x: i32) -> AsyncPoll<i32> {
    let id = rut_provider::fetch::start("GET", "https://example.invalid/", &[], &[]);
    let _ = id;
    AsyncPoll::Pending
}

#[cfg(not(target_arch = "wasm32"))]
pub fn async_fetch(_x: i32) -> AsyncPoll<i32> {
    AsyncPoll::PendingUnwakeable
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
pub async fn async_fetch(_x: i32) -> RowOutcome<i32> {
    std::future::pending().await
}

provider!(
    package = "fixture",
    rows = [
        sync_row!(module = "index.rut", ping: (int32) -> int32),
        sync_row!(module = "index.rut", echo_str: (string) -> string),
        sync_row!(module = "index.rut", echo_bytes: (bytes) -> bytes),
        sync_row!(module = "index.rut", opaque_new: () -> opaque),
        sync_row!(module = "index.rut", opaque_echo: (opaque) -> opaque),
        sync_row!(module = "index.rut", boom: (int32) -> int32),
        sync_row!(module = "index.rut", cancelled: () -> int32),
        sync_row!(module = "net/index.rut", net_ping: (int32) -> int32),
        sync_row!(module = "net/index.rut", type_params = 1, pick: (uint32, int32) -> int32),
        async_row!(module = "index.rut", async_ready: (int32) -> int32),
        async_row!(module = "index.rut", async_pending: (int32) -> int32),
        async_row!(module = "index.rut", async_cancel: (int32) -> int32),
        async_row!(module = "index.rut", async_fetch: (int32) -> int32),
    ]
);
