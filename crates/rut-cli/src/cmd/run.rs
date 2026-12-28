//! the `run` face: the clap args, the input-shape door, the stream
//! lines, the program-stdout callback, and the exit code — the operation
//! lives in `logic::run`.

use std::path::Path;

use rut_cli::logic::{self, Event, Sink};

/// the `run` arg surface.
#[derive(clap::Args)]
pub(crate) struct RunArgs {
    /// the package directory (`rut.jsonc`) or packed source zip (`.zip`)
    /// to run — omitted, the working directory (`.`)
    #[arg(default_value = ".")]
    path: String,
    /// name the `offer function` to run — with several, the CLI refuses to guess
    #[arg(long, value_name = "FN")]
    offer: Option<String>,
    /// cap the checkpoint budget per top-level invocation (absent = uncapped)
    #[arg(long, value_name = "N")]
    fuel: Option<u64>,
    /// allow this package's native provider artifact (repeatable; exact
    /// Spec/sha resolved from the bundle)
    #[arg(long = "allow-native-provider", value_name = "PACKAGE")]
    allow_native_provider: Vec<String>,
}

/// The run face's streams: a run streams no events of its own (the
/// program's stdout rides the `log` callback, and there is no cache to
/// re-pack); the trait is the operation's uniform output seam.
struct Printer;

impl Sink for Printer {
    fn event(&mut self, _event: Event) {}
}

/// Admit the input shape or refuse (exit 2); the operation re-derives
/// its path from the same string. The allowlist is exactly two shapes:
/// a package directory carrying `rut.jsonc`, or a packed source zip
/// (`.zip`).
fn admit(path: &str) {
    let p = Path::new(path);
    if p.is_dir() {
        // a directory without its manifest is not a runnable unit —
        // the manifest read is the packer's first gate, and its refusal
        // is a load-stage refusal (exit 2), not a compile failure
        if !p.join(rut_driver::bundle::MANIFEST_NAME).is_file() {
            eprintln!(
                "run: {} is not a runnable unit — no `rut.jsonc` manifest (a package directory \
                 needs one with a `name`, and the `src/index.rut` body beside it; or run a packed \
                 source zip)",
                p.join(rut_driver::bundle::MANIFEST_NAME).display()
            );
            std::process::exit(2);
        }
        return;
    }
    if p.is_file() && p.extension().is_some_and(|e| e == "zip") {
        return;
    }
    // every program is a manifest'd dir or its packed source zip — a
    // loose file has no shape to fall back to
    eprintln!(
        "run: {path} is not a runnable unit — give a package directory (it needs a `rut.jsonc` \
         manifest with a `name`, and the `src/index.rut` body beside it) or a packed source zip \
         (`.zip`)"
    );
    std::process::exit(2);
}

/// `rut run <path>` — admit the input shape, drive the operation, and
/// map a refusal through the recovery door.
pub(crate) fn run(args: &RunArgs) {
    admit(&args.path);
    let req = logic::run::Request {
        path: &args.path,
        offer: args.offer.clone(),
        fuel: args.fuel,
        allow_native_provider: args.allow_native_provider.clone(),
    };
    let mut sink = Printer;
    if let Err(e) = logic::run::execute(&req, &mut sink, |s| println!("{s}")) {
        super::fail_with_recovery(Path::new(&args.path), e);
    }
}
