//! the `provider` face: `rut provider build [--check] [--workspace]
//! [--root <dir>] [<package-dir>...]`.

use rut_cli::logic;

/// the `provider` arg surface.
#[derive(clap::Args)]
pub(crate) struct ProviderArgs {
    #[command(subcommand)]
    cmd: ProviderCmd,
}

#[derive(clap::Subcommand)]
pub(crate) enum ProviderCmd {
    /// build committed provider artifacts (or --check reproducible drift)
    Build(ProviderBuildArgs),
}

#[derive(clap::Args)]
pub(crate) struct ProviderBuildArgs {
    /// verify committed artifacts instead of writing them
    #[arg(long)]
    check: bool,
    /// discover every package dir with host.providers under --root
    #[arg(long)]
    workspace: bool,
    /// repository/workspace root (default: cwd)
    #[arg(long, value_name = "DIR")]
    root: Option<String>,
    /// package directories to build
    #[arg(value_name = "package-dir")]
    dirs: Vec<String>,
}

pub(crate) fn provider(args: &ProviderArgs) {
    match &args.cmd {
        ProviderCmd::Build(b) => build(b),
    }
}

fn build(args: &ProviderBuildArgs) {
    let req = logic::provider::BuildRequest {
        check: args.check,
        workspace: args.workspace,
        root: args.root.as_deref(),
        package_dirs: &args.dirs,
    };
    match logic::provider::build(&req) {
        Ok(report) => {
            for line in &report.artifacts {
                println!("provider: {line}");
            }
            println!(
                "provider build{}: {} artifact(s) across {} package(s)",
                if report.checked { " --check" } else { "" },
                report.artifacts.len(),
                report.packages.len()
            );
        }
        Err(e) => super::fail(e),
    }
}
