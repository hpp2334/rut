//! Standalone sync-only fixture provider with a browser console capability
//! row (web-wasm artifact imports `rut:console.log`).

use rut_provider::{console, fetch, provider, sync_row, RowOutcome, RutStringHandle};

pub fn say(s: RutStringHandle) -> RowOutcome<RutStringHandle> {
    console::log(s.as_str());
    let mut out = String::from("say:");
    out.push_str(s.as_str());
    RowOutcome::Ok(RutStringHandle::from(out))
}

pub fn log(s: RutStringHandle) -> RowOutcome<()> {
    #[cfg(target_os = "wasi")]
    {
        use std::io::Write;
        let mut out = std::io::stdout();
        let _ = writeln!(out, "{}", s.as_str());
    }
    #[cfg(not(target_os = "wasi"))]
    {
        let _ = &s;
    }
    RowOutcome::Ok(())
}

pub fn probe_fetch() -> RowOutcome<i32> {
    RowOutcome::Ok(fetch::start("GET", "https://example.invalid/", &[], &[]))
}

provider!(
    package = "console_fixture",
    rows = [
        sync_row!(module = "index.rut", say: (string) -> string),
        sync_row!(module = "index.rut", log: (string) -> ()),
        sync_row!(module = "index.rut", probe_fetch: () -> int32),
    ]
);
