//! the `pack` face: the clap args, the artifact lines, and the exit
//! code — the operation lives in `logic::pack`.

use std::path::Path;

use rut_cli::logic;

/// the `pack` arg surface.
#[derive(clap::Args)]
pub(crate) struct PackArgs {
    /// the package directory to pack
    dir: String,
    /// write the archive here (default: beside the directory —
    /// `<dir>.zip`)
    #[arg(short = 'o', value_name = "out")]
    out: Option<String>,
}

/// `rut pack <dir> [-o out]` — drive the operation and render its
/// artifact line; a refusal maps through the recovery door.
pub(crate) fn pack(args: &PackArgs) {
    let req = logic::pack::Request {
        dir: &args.dir,
        out: args.out.as_deref(),
    };
    match logic::pack::execute(&req) {
        Ok(report) => {
            println!(
                "packed {} -> {} ({} bytes)",
                report.dir,
                report.out.display(),
                report.bytes
            );
        }
        Err(e) => super::fail_with_recovery("pack", Path::new(&args.dir), e),
    }
}
