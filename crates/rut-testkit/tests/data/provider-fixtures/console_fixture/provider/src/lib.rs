//! Standalone sync-only fixture provider with a browser console capability
//! row (web-wasm artifact imports `rut:console.log`).

use rut_provider::{console, fetch, provider, sync_row, RowOutcome, RutStrHandle};

pub fn say(s: RutStrHandle) -> RowOutcome<RutStrHandle> {
    console::log(s.as_str());
    let mut out = String::from("say:");
    out.push_str(s.as_str());
    RowOutcome::Ok(RutStrHandle::from(out))
}

pub fn log(s: RutStrHandle) -> RowOutcome<()> {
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
        sync_row!(module = "index.rut", say: (str) -> str),
        sync_row!(module = "index.rut", log: (str) -> ()),
        sync_row!(module = "index.rut", probe_fetch: () -> i32),
    ]
);
