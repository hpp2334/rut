//! Standalone sync-only fixture provider with a browser console capability
//! row (web-wasm artifact imports `rut:console.log`).

use rut_provider::{console, fetch, provider, sync_row, RowOutcome};

pub fn say(s: String) -> RowOutcome<String> {
    console::log(&s);
    let mut out = String::from("say:");
    out.push_str(&s);
    RowOutcome::Ok(out)
}

pub fn log(s: String) -> RowOutcome<()> {
    #[cfg(target_os = "wasi")]
    {
        use std::io::Write;
        let mut out = std::io::stdout();
        let _ = writeln!(out, "{s}");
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
