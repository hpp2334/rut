//! the `fmt` face: the clap args and the exact summary rendering — the
//! operation lives in `logic::fmt`.

use rut_cli::logic;

/// the `fmt` arg surface.
#[derive(clap::Args)]
pub(crate) struct FmtArgs {
    /// the `.rut` file or directory tree to format
    path: String,
    /// write nothing; exit 1 when anything would change
    #[arg(long)]
    check: bool,
}

/// `rut fmt <file.rut | dir> [--check]` — drive the format operation
/// and render its summary: the formatted/unformatted lines, or the
/// count when nothing changed. `--check` drift exits 1.
pub(crate) fn fmt(args: &FmtArgs) {
    let req = logic::fmt::Request {
        path: &args.path,
        check: args.check,
    };
    match logic::fmt::execute(&req) {
        Ok(report) => {
            if args.check {
                if report.changed.is_empty() {
                    println!("fmt: {} file(s) already formatted", report.files);
                } else {
                    for c in &report.changed {
                        println!("unformatted: {c}");
                    }
                    std::process::exit(1);
                }
            } else if report.changed.is_empty() {
                println!("fmt: {} file(s) already formatted", report.files);
            } else {
                for c in &report.changed {
                    println!("formatted: {c}");
                }
            }
        }
        Err(e) => super::fail(e),
    }
}
