//! the `rut` binary — run / new / install / publish / pack / fmt / dump.

mod cmd;

use clap::Parser;
/// the rut toolchain's temporary-run lane: run, scaffold, install,
/// publish, format, pack, inspect.
#[derive(Parser)]
#[command(
    name = "rut",
    version = env!("CARGO_PKG_VERSION"),
    subcommand_required = true,
    arg_required_else_help = true
)]
enum Cli {
    /// compile and run a package directory or a packed source zip (`.zip`)
    Run(cmd::run::RunArgs),
    /// scaffold a hello-world module directory (the five packages as deps)
    New(cmd::new::NewArgs),
    /// resolve the url deps and pin them in rut.lock
    Install(cmd::install::InstallArgs),
    /// publish one package version to the registries (reads RUT_OIDC_TOKEN)
    Publish(cmd::publish::PublishArgs),
    /// the source formatter — canonical house layout, rewrite in place
    Fmt(cmd::fmt::FmtArgs),
    /// pack a package directory into a deterministic source zip
    /// (`<dir>.zip`)
    Pack(cmd::pack::PackArgs),
    /// build/check package-local provider artifacts (wasm/native)
    Provider(cmd::provider::ProviderArgs),
    /// the AST + IR readbacks for one file
    Dump(cmd::dump::DumpArgs),
}

fn main() {
    match Cli::parse() {
        Cli::Run(a) => cmd::run::run(&a),
        Cli::New(a) => cmd::new::new(&a),
        Cli::Install(a) => cmd::install::install(&a),
        Cli::Publish(a) => cmd::publish::publish(&a),
        Cli::Fmt(a) => cmd::fmt::fmt(&a),
        Cli::Pack(a) => cmd::pack::pack(&a),
        Cli::Provider(a) => cmd::provider::provider(&a),
        Cli::Dump(a) => cmd::dump::dump(&a),
    }
}
