#[cfg(not(all(target_os = "wasi", target_env = "p3")))]
use rut_provider::AsyncPoll;
use rut_provider::{async_row, provider, RowOutcome, Trap, TrapKind};

fn split_arg(u: &str) -> (String, u64) {
    match u.rsplit_once(':') {
        Some((k, ms)) => (k.to_string(), ms.parse().unwrap_or(0)),
        None => (u.to_string(), 0),
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn probe(u: String) -> AsyncPoll<String> {
    let fut = rut_provider::current_fut_id();
    let (key, ms) = split_arg(&u);
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(ms));
        let _ = rut_provider::resolve_async(fut, RowOutcome::Ok(format!("done:{key}")));
    });
    AsyncPoll::Pending
}

#[cfg(all(
    target_arch = "wasm32",
    not(all(target_os = "wasi", target_env = "p3"))
))]
pub fn probe(u: String) -> RowOutcome<String> {
    let (key, _ms) = split_arg(&u);
    RowOutcome::Ok(format!("done:{key}"))
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
pub async fn probe(u: String) -> RowOutcome<String> {
    let (key, _ms) = split_arg(&u);
    RowOutcome::Ok(format!("done:{key}"))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn boom(u: String) -> AsyncPoll<String> {
    let fut = rut_provider::current_fut_id();
    let (key, ms) = split_arg(&u);
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(ms));
        let _ = rut_provider::resolve_async::<String>(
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
pub fn boom(u: String) -> RowOutcome<String> {
    let (key, _ms) = split_arg(&u);
    RowOutcome::Failed(Trap::new(TrapKind::Panic, format!("kaboom:{key}")))
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
pub async fn boom(u: String) -> RowOutcome<String> {
    let (key, _ms) = split_arg(&u);
    RowOutcome::Failed(Trap::new(TrapKind::Panic, format!("kaboom:{key}")))
}

#[cfg(not(all(target_os = "wasi", target_env = "p3")))]
pub fn hang(_u: String) -> AsyncPoll<String> {
    AsyncPoll::Pending
}

#[cfg(all(target_os = "wasi", target_env = "p3"))]
pub async fn hang(_u: String) -> RowOutcome<String> {
    std::future::pending().await
}

provider!(
    package = "async_fixture",
    rows = [
        async_row!(module = "index.rut", probe: (str) -> str),
        async_row!(module = "index.rut", boom: (str) -> str),
        async_row!(module = "index.rut", hang: (str) -> str),
    ]
);
