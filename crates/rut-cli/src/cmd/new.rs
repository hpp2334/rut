//! the `new` face: the clap args and the three success lines — the
//! operation lives in `logic::new`.

use rut_cli::logic;

/// the `new` arg surface.
#[derive(clap::Args)]
pub(crate) struct NewArgs {
    /// the module directory to scaffold (the package name is its basename)
    dir: String,
}

/// `rut new <dir>` — scaffold a hello-world module directory and print
/// the created files, the install step, and the run step.
pub(crate) fn new(args: &NewArgs) {
    let req = logic::new::Request { dir: &args.dir };
    match logic::new::execute(&req) {
        Ok(report) => {
            let dir = report.dir;
            println!("created {dir} — rut.jsonc + rut.lock + src/index.rut (the five packages as per-package registry version rows, pinned by rut.lock, the ink hello)");
            println!("install first: rut install {dir} — fetches the 5 package source zips at their immutable registry versions into the global dep store at $RUT_HOME/deps (run and pack never download)");
            println!("then run it: rut run {dir} — after a dep edit, rut install re-pins rut.lock; rut install --locked re-warms the store without writing it");
        }
        Err(e) => super::fail(e),
    }
}
