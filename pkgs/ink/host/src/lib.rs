//! The `ink` provider: package-local implementation of the `ink` host rows.
//! Two target rows ship from one crate: `wasi` (a WASI 0.3 component whose
//! stdout log lines ride `wasi:cli`) and `web-wasm` (`rut:console.log`
//! through browser:console). No static host-injection door exists.

use rut_provider::{opaque, provider, sync_row, Opaque, RowOutcome, RutStrHandle};

pub fn create_logger(_name: RutStrHandle) -> RowOutcome<Opaque> {
    RowOutcome::Ok(opaque())
}

pub fn logger_log(_log: Opaque, _level: i32, msg: RutStrHandle) -> RowOutcome<()> {
    #[cfg(target_os = "wasi")]
    {
        use std::io::Write as _;
        let mut out = std::io::stdout();
        let _ = writeln!(out, "{}", msg.as_str());
        let _ = out.flush();
    }
    #[cfg(all(target_arch = "wasm32", not(target_os = "wasi")))]
    {
        rut_provider::console::log(msg.as_str());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = msg.as_str();
    }
    RowOutcome::Ok(())
}

provider!(
    package = "ink",
    rows = [
        sync_row!(module = "index.rut", create_logger: (str) -> opaque),
        sync_row!(module = "index.rut", logger_log: (opaque, i32, str) -> ()),
    ]
);
