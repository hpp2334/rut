//! the `publish` face: the clap args and the outcome line — the
//! operation lives in `logic::publish`; the OIDC token rides only the
//! environment (`RUT_OIDC_TOKEN`), never argv or output.

use rut_cli::logic;

/// the `publish` arg surface.
#[derive(clap::Args)]
pub(crate) struct PublishArgs {
    /// the package directory to publish (its rut.jsonc declares name + version)
    dir: String,
    /// the registry public origin (`https://host[:port]`, no path)
    #[arg(long)]
    registry: String,
    /// the release tag to verify — `<name>@v<version>` (the workflow passes
    /// `$GITHUB_REF_NAME`)
    #[arg(long)]
    tag: Option<String>,
}

/// `rut publish <dir> --registry <origin> [--tag <name>@v<version>]` —
/// drive the operation and render its outcome line; a refusal or server
/// error maps through the failure door.
pub(crate) fn publish(args: &PublishArgs) {
    let req = logic::publish::Request {
        dir: &args.dir,
        registry: &args.registry,
        tag: args.tag.as_deref(),
    };
    match logic::publish::execute(&req) {
        Ok(report) => match report.outcome {
            logic::publish::Outcome::Published => {
                println!("publish: {}@{} published", report.name, report.version);
            }
            logic::publish::Outcome::Unchanged => {
                println!(
                    "publish: {}@{} unchanged (already published)",
                    report.name, report.version
                );
            }
        },
        Err(e) => super::fail(e),
    }
}
