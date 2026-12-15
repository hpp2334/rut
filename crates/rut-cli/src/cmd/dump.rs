//! the `dump` face: the clap args and the readback print — the
//! operation lives in `logic::dump`.

use rut_cli::logic;

/// the `dump` arg surface.
#[derive(clap::Args)]
pub(crate) struct DumpArgs {
    /// the `.rut` file to dump
    path: String,
}

/// `rut dump <file.rut>` — drive the dump operation and print its AST +
/// IR readback.
pub(crate) fn dump(args: &DumpArgs) {
    let req = logic::dump::Request { path: &args.path };
    match logic::dump::execute(&req) {
        Ok(report) => print!("{}", report.text),
        Err(e) => super::fail(e),
    }
}
