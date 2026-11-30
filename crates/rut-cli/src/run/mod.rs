//! the `run` subcommand: cache-first for a package directory, direct
//! load for a packed archive — ONE execution lane either way: the
//! driven artifact is always the packed archive (the miss packs fresh,
//! the hit mounts the cached bytes), compiled through the host chain,
//! verified, driven. Run 1 and run 2 cannot differ.

mod door;
mod drive;
mod entry;
mod symbols;

use crate::cache;
use rut_driver::FileDepot;

/// the `run` arg surface.
#[derive(clap::Args)]
pub(crate) struct RunArgs {
    /// the package directory (`rut.jsonc`) or packed archive (`.rutbundle`) to
    /// run — omitted, the working directory (`.`)
    #[arg(default_value = ".")]
    path: String,
    /// name the `entry fn` to run — with several, the CLI refuses to guess
    #[arg(long, value_name = "FN")]
    entry: Option<String>,
    /// cap the op budget per turn (absent = uncapped)
    #[arg(long, value_name = "N")]
    fuel: Option<u64>,
    /// restore a stripped archive's private symbol table (compiled `.rutbundle` only)
    #[arg(long, value_name = "FILE")]
    symbols: Option<String>,
    /// force the miss path — recompile the whole program from source
    /// even on a cache hit; the fresh archive still refreshes the run
    /// cache entry
    #[arg(long, visible_alias = "repack")]
    no_cache: bool,
}

const MOUNT_REFUSED: &str =
    "the cached archive's mount refused — the cached bytes are not loadable";

pub(crate) fn run(args: &RunArgs) {
    let path = args.path.as_str();
    let fuel = args.fuel;
    let symbols = args.symbols.clone();
    let entry = args.entry.clone();
    let p = door::admit(path, symbols.as_deref());
    if p.extension().is_some_and(|e| e == "rutbundle") {
        // a packed archive: decode once, restore on the handle, offer
        let bytes = match std::fs::read(p) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("run: cannot read {path}: {e}");
                std::process::exit(2);
            }
        };
        run_archive(bytes, symbols.as_deref(), entry, fuel, path);
        return;
    }
    // a package directory: cache-first. A hit mounts the cached
    // archive exactly like a direct `.rutbundle`; a miss packs a fresh
    // archive and drives it through the same lane. `None` here covers
    // the uncachable shapes too: an unkeyable closure (no manifest —
    // the walk diagnoses) and a `<uncached>` key (never written —
    // cache.rs)
    let cache_entry = if args.no_cache {
        None
    } else {
        match cache::run_cache_path(p) {
            Ok(Some(cached)) if cached.is_file() => Some(cached),
            _ => None,
        }
    };
    if let Some(cached) = cache_entry {
        match std::fs::read(&cached)
            .map_err(|e| e.to_string())
            .and_then(|b| {
                rut_driver::Bundle::parse(&b)
                    .map_err(|e| e.to_string())
                    .map(|a| (b, a))
            }) {
            Ok((_, archive)) => {
                let label = cached.display().to_string();
                // defense-in-depth: a host archive never lands in the
                // cache, but the hit lane holds the decoded handle — it
                // refuses exactly like the direct `.rutbundle` lane
                door::refuse_host_archive(&archive, &label);
                // the law — stale bytes re-pack, they never load back: an
                // entry whose mount this toolchain refuses (a scope
                // ledger its numbering cannot fit, a group's ledger row
                // disagreeing with its binary) is a MISS, never a failed
                // run — the read face of the deferred-offer law (a
                // refused mount answers no pkgs); the miss path below
                // rewrites the entry
                if archive.pkgs().is_empty() {
                    eprintln!("run: {label}: {MOUNT_REFUSED}; re-packing");
                } else {
                    run_archive_bytes(archive, entry, fuel, &label);
                    return;
                }
            }
            Err(_) => {
                // a corrupt or half-written entry: fall through to the
                // miss path; the fresh compile rewrites it below
            }
        }
    }
    // the miss path — the install-first gate (run never networks — a
    // missing url dep is one aggregated refusal), then THE ONE LANE:
    // the driver's packer (the walk, the dev tables, the compile, and
    // the emission — the directory's only door) over the store-as-depot,
    // then the packed archive driven exactly like a cache hit — the
    // exact bytes the cache stores, through the same lane a cache hit
    // replays. Run 1 and run 2 execute identically by construction; a
    // bundle-lane bug crashes the FIRST run, never only the cache hit.
    // (A closure that cannot compile refuses at the pack — the pack
    // lane's own gate, its messages flattened to one line by design.)
    let closure = cache::closure_of(p);
    if let Err(e) = cache::ensure_deps_cached("run", &closure) {
        eprintln!("{e}");
        std::process::exit(2);
    }
    let fs = rut_native::Disk::new();
    let mut depot_fs = rut_native::Disk::new();
    let depot = FileDepot::at(&mut depot_fs, &rut_native::rut_home());
    let bytes = match rut_driver::Packer::builder(&fs, &depot)
        .mode(rut_driver::PackMode::Bin)
        .build()
        .pack(&p.to_string_lossy())
    {
        Ok(packed) => packed.bytes().to_vec(),
        Err(e) => {
            eprintln!("run: {e}");
            cache::evict_poisoned_cache(p, &e.to_string());
            std::process::exit(1);
        }
    };
    let archive = match rut_driver::Bundle::parse(&bytes) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("run: {path}: {e}");
            std::process::exit(2);
        }
    };
    // defense-in-depth: a host archive never lands in the cache, but
    // the miss lane holds the decoded handle — it refuses exactly like
    // the direct `.rutbundle` lane
    door::refuse_host_archive(&archive, path);
    run_archive_bytes(archive, entry, fuel, path);
    // the run succeeded: the archive that JUST RAN is the cache entry.
    // `None` = the closure cannot be cached honestly (unkeyable, or a
    // `<uncached>` url key — dead by construction); the entry is
    // skipped rather than written where no run can hit it
    if let Ok(Some(cache_path)) = cache::run_cache_path(p) {
        cache::store_run_cache(&cache_path, &bytes);
    }
}

/// The archive lane: a decoded `.rutbundle` — direct (`rut run
/// <bundle>`) or a cache hit — runs exactly the same way. Symbol
/// restore rides the handle, before any offer.
fn run_archive(
    bytes: Vec<u8>,
    symbols: Option<&str>,
    entry: Option<String>,
    fuel: Option<u64>,
    label: &str,
) {
    let mut archive = match rut_driver::Bundle::parse(&bytes) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("run: {label}: {e}");
            std::process::exit(2);
        }
    };
    door::refuse_host_archive(&archive, label);
    if let Some(sym) = symbols {
        let map = symbols::decode(sym);
        symbols::warn_absent(&archive, &map);
        archive.restore_symbols(&map);
    }
    run_archive_bytes(archive, entry, fuel, label);
}

/// The archive lane's compile gate: the decoded archive offers whole
/// through the run chain — a run dies on an archive its mount
/// refuses (the deferred-offer law) — then drive it.
fn run_archive_bytes(
    archive: rut_driver::Bundle,
    entry: Option<String>,
    fuel: Option<u64>,
    _label: &str,
) {
    // the program's own source pkgs back the diag renderer's file
    // labels (source bodies carry text; compiled bodies carry none) —
    // read before the program moves into the chain
    let sources = program_sources(&archive);
    let root = archive.root().to_string();
    let mut chain = rut_driver::Session::builder().bundle(archive);
    for pkg in [
        rut_std::math::pkg(),
        rut_std::nmap::pkg(),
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
/// the root body plus every mod-tree file (compiled bodies carry no
/// text and no tree, so a compiled group labels nothing).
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
