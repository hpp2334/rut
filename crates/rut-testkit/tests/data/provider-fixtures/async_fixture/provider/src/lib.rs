#[cfg(not(all(target_os = "wasi", target_env = "p3")))]
use rut_provider::AsyncPoll;
use rut_provider::{async_row, provider, RowOutcome, RutStringHandle, Trap, TrapKind};

fn split_arg(u: &str) -> (String, u64) {
    match u.rsplit_once(':') {
        Some((k, ms)) => (k.to_string(), ms.parse().unwrap_or(0)),
        None => (u.to_string(), 0),
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn probe(u: RutStringHandle) -> AsyncPoll<RutStringHandle> {
    let fut = rut_provider::current_fut_id();
    let (key, ms) = split_arg(u.as_str());
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(ms));
        let _ = rut_provider::resolve_async(
            fut,
            RowOutcome::Ok(RutStringHandle::from(format!("done:{key}"))),
        );
    });
    AsyncPoll::Pending
}

#[cfg(all(
    target_arch = "wasm32",
    not(all(target_os = "wasi", target_env = "p3"))
))]
pub fn probe(u: RutStringHandle) -> RowOutcome<RutStringHandle> {
    let (key, _ms) = split_arg(u.as_str());
    RowOutcome::Ok(RutStringHandle::from(format!("done:{key}")))
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
pub async fn probe(u: RutStringHandle) -> RowOutcome<RutStringHandle> {
    let (key, _ms) = split_arg(u.as_str());
    RowOutcome::Ok(RutStringHandle::from(format!("done:{key}")))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn boom(u: RutStringHandle) -> AsyncPoll<RutStringHandle> {
    let fut = rut_provider::current_fut_id();
    let (key, ms) = split_arg(u.as_str());
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(ms));
        let _ = rut_provider::resolve_async::<RutStringHandle>(
            fut,
            RowOutcome::Failed(Trap::new(TrapKind::Panic, format!("kaboom:{key}"))),
        );
    });
    AsyncPoll::Pending
}

#[cfg(all(
    target_arch = "wasm32",
    not(all(target_os = "wasi", target_env = "p3"))
))]
pub fn boom(u: RutStringHandle) -> RowOutcome<RutStringHandle> {
    let (key, _ms) = split_arg(u.as_str());
    RowOutcome::Failed(Trap::new(TrapKind::Panic, format!("kaboom:{key}")))
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
pub async fn boom(u: RutStringHandle) -> RowOutcome<RutStringHandle> {
    let (key, _ms) = split_arg(u.as_str());
    RowOutcome::Failed(Trap::new(TrapKind::Panic, format!("kaboom:{key}")))
}

#[cfg(not(all(target_os = "wasi", target_env = "p3")))]
pub fn hang(_u: RutStringHandle) -> AsyncPoll<RutStringHandle> {
    AsyncPoll::Pending
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
pub async fn hang(_u: RutStringHandle) -> RowOutcome<RutStringHandle> {
    std::future::pending().await
}

provider!(
    package = "async_fixture",
    rows = [
        async_row!(module = "index.rut", probe: (string) -> string),
        async_row!(module = "index.rut", boom: (string) -> string),
        async_row!(module = "index.rut", hang: (string) -> string),
    ]
);
