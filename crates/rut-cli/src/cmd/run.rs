//! the `run` face: the clap args, the stream lines, the program-stdout
//! callback, and the exit code — the operation lives in `logic::run`
//! (whose probe owns input-shape admission and reports IO failures as
//! IO).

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

/// `rut run <path>` — probe the input shape inside the operation, drive
/// it, and map a refusal through the recovery door.
pub(crate) fn run(args: &RunArgs) {
    let req = logic::run::Request {
        path: &args.path,
        offer: args.offer.clone(),
        fuel: args.fuel,
        allow_native_provider: args.allow_native_provider.clone(),
    };
    let mut sink = Printer;
    if let Err(e) = logic::run::execute(&req, &mut sink, |s| println!("{s}")) {
        super::fail_with_recovery("run", Path::new(&args.path), e);
    }
}
