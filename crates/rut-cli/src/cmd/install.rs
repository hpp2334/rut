//! the `install` face: the clap args, the progress/result lines, and the
//! exit code — the operation lives in `logic::install`.

use rut_cli::logic::{self, Event, Sink};

/// the `install` arg surface.
#[derive(clap::Args)]
pub(crate) struct InstallArgs {
    /// the module directory whose url deps to resolve and pin
    /// — omitted, the working directory (`.`)
    #[arg(default_value = ".")]
    dir: String,
    /// verify the closure against the existing rut.lock — any drift
    /// refuses (exit 2) and nothing is written
    #[arg(long)]
    locked: bool,
}

/// The install face's streams: progress on stderr, summaries on stdout.
struct Printer;

impl Sink for Printer {
    fn event(&mut self, event: Event) {
        match event {
            Event::DepHit { spec, bytes } => {
                eprintln!("install: {spec} — cache hit ({bytes} bytes)");
            }
            Event::DepDownloading { spec, url } => {
                eprintln!("install: {spec} — downloading {url}");
            }
            Event::DepDownloaded { spec, bytes } => {
                eprintln!("install: {spec} — downloaded ({bytes} bytes)");
            }
            Event::Resolved {
                rows,
                downloaded,
                hits,
                bytes,
            } => {
                println!(
                    "install: {rows} url deps resolved — {downloaded} downloaded, {hits} cache hits ({bytes} bytes total)"
                );
            }
            Event::LockWaiting { holder } => {
                eprintln!("rut: waiting — another install holds this project ({holder})");
            }
            Event::LockWritten {
                rows,
                added,
                changed,
                dropped,
            } => {
                println!(
                    "rut.lock written: {rows} rows ({added} added, {changed} changed, {dropped} dropped)"
                );
            }
            Event::LockUnchanged { rows } => {
                println!("rut.lock unchanged ({rows} rows, no drift)");
            }
            Event::Verified {
                rows,
                downloaded,
                hits,
            } => {
                println!(
                    "install: {rows} url deps verified against rut.lock — {downloaded} downloaded, {hits} cache hits, 0 drift"
                );
            }
            Event::CleanupRemoved { path } => {
                println!(
                    "install: removed the legacy unpack area {path} (deps mount from the global store now)"
                );
            }
            Event::CleanupLeft { dir, entries } => {
                eprintln!("install: {dir} holds other content ({entries}) — left untouched");
            }
            Event::Lockless => {
                println!("install: 0 url deps resolved — nothing to verify (no rut.lock needed)");
            }
            Event::Warning { text } => {
                eprintln!("{text}");
            }
        }
    }
}

/// `rut install <dir> [--locked]` — the face records the invoked command
/// (the lock's holder line advertises it), drives the operation, and maps
/// a refusal to its exit code. Unlike run/pack, install's failure block
/// already carries its own eviction line (only the validate pack evicts —
/// a failed GET is not a poisoned entry), so the plain door prints it.
pub(crate) fn install(args: &InstallArgs) {
    logic::install::record_command(std::env::args().collect::<Vec<_>>().join(" "));
    let req = logic::install::Request {
        dir: &args.dir,
        locked: args.locked,
    };
    let mut sink = Printer;
    if let Err(e) = logic::install::execute(&req, &mut sink) {
        super::fail(e);
    }
}
