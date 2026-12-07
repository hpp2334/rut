//! the `run` subcommand: ONE execution lane — a package directory packs
//! into a source zip in memory, a packed source zip is read as-is, and
//! both compile through the host chain, verify, and drive. There is no
//! run cache: every run compiles the sources it was given.

mod door;
mod drive;
mod entry;

use crate::cache;
use rut_driver::FileDepot;

/// the `run` arg surface.
#[derive(clap::Args)]
pub(crate) struct RunArgs {
    /// the package directory (`rut.jsonc`) or packed source zip (`.zip`)
    /// to run — omitted, the working directory (`.`)
    #[arg(default_value = ".")]
    path: String,
    /// name the `entry fn` to run — with several, the CLI refuses to guess
    #[arg(long, value_name = "FN")]
    entry: Option<String>,
    /// cap the op budget per turn (absent = uncapped)
    #[arg(long, value_name = "N")]
    fuel: Option<u64>,
}

pub(crate) fn run(args: &RunArgs) {
    let path = args.path.as_str();
    let p = door::admit(path);
    let bytes = if p.is_dir() {
        // the directory lane: the install-first gate (run never
        // networks — a missing url dep is one aggregated refusal),
        // then the driver's packer (the walk, the dev tables, the
        // source-zip emission — the directory's only door) over the
        // store-as-depot. The packed source is what this run executes.
        let closure = cache::closure_of(p);
        if let Err(e) = cache::ensure_deps_cached("run", &closure) {
            eprintln!("{e}");
            std::process::exit(2);
        }
        let fs = rut_native::Disk::new();
        let mut depot_fs = rut_native::Disk::new();
        let depot = FileDepot::at(&mut depot_fs, &rut_native::rut_home());
        match rut_driver::Packer::builder(&fs, &depot)
            .build()
            .pack(&p.to_string_lossy())
        {
            Ok(packed) => packed.bytes().to_vec(),
            Err(e) => {
                eprintln!("run: {e}");
                cache::evict_poisoned_cache(p, &e.to_string());
                std::process::exit(1);
            }
        }
    } else {
        // the packed lane: the zip's bytes decode straight into the
        // program value (the source-zip grammar is the only one)
        match std::fs::read(p) {
            Ok(bytes) => bytes,
            Err(e) => {
                eprintln!("run: cannot read {path}: {e}");
                std::process::exit(2);
            }
        }
    };
    let archive = match rut_driver::Bundle::parse(&bytes) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("run: {path}: {e}");
            std::process::exit(2);
        }
    };
    door::refuse_host(&archive, path);
    run_program(archive, args.entry.clone(), args.fuel);
}

/// The one program lane: a decoded source program compiles through the
/// host chain — a compile with diagnostics dies here (the rustc-style
/// render over the program's own sources) — then the entry fn runs.
fn run_program(archive: rut_driver::Bundle, entry: Option<String>, fuel: Option<u64>) {
    // the program's own source pkgs back the diag renderer's file
    // labels (source bodies carry text) — read before the program moves
    // into the chain
    let sources = program_sources(&archive);
    let root = archive.root().to_string();
    let mut chain = rut_driver::Session::builder().bundle(archive);
    for pkg in [
        rut_std::bench_cross::pkg(),
        rut_std::async_host::pkg(),
        rut_std::strbuild::pkg(),
        rut_std::http::pkg(),
    ] {
        chain = chain.host(pkg);
    }
    chain = chain.host(rut_std::logger::pkg(|s| println!("{s}")));
    let compiled = match chain.entrypoint(&root).build().compile() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    if !compiled.graph.diags.is_empty() {
        let borrowed: std::collections::BTreeMap<String, &str> = sources
            .iter()
            .map(|(k, v)| (k.clone(), v.as_str()))
            .collect();
        eprint!(
            "{}",
            rut_lexer::diag::render_diags_grouped(&compiled.graph.diags, &borrowed, None)
        );
        std::process::exit(1);
    }
    if compiled.graph.program.is_none() {
        eprintln!("no program emitted");
        std::process::exit(1);
    }
    if let Err(e) = rut_vm::verify::verify(compiled.graph.program.as_ref().unwrap()) {
        eprintln!("verify: {e}");
        std::process::exit(1);
    }
    let prog = compiled
        .graph
        .program
        .clone()
        .expect("a verified run carries its program");
    let entry_name = entry::designate(entry, &prog);
    drive::run_entry(compiled, &entry_name, fuel);
}

/// The diag renderer's file → text map over a program's source pkgs —
/// the root body plus every mod-tree file.
fn program_sources(program: &rut_driver::Bundle) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    for pkg in program.pkgs() {
        let src = pkg.src();
        if !src.is_empty() {
            out.insert(pkg.name().to_string(), src.to_string());
        }
        for (path, m) in pkg.children() {
            out.insert(format!("{}/{}", pkg.name(), path), m.text.clone());
        }
    }
    out
}
