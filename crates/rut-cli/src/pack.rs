//! the `pack` subcommand: a package directory → one deterministic
//! artifact. `--mode source` (the default) packs the SOURCE ZIP —
//! `rut.jsonc` + `src/` + the whole closure embedded under `deps/`;
//! `--mode bin` packs the `.rutbundle` — the compiled wire (the root
//! and every linkable dep as `.rutc`, host surfaces as source), with
//! the optional sidecar symbol table. Both ride the driver's packer
//! over the DEPOT (`Packer::builder(&fs, &depot)` — the store's reads
//! through `FileDepot::entry`): pack never downloads (the
//! install-first law: `rut install` fills the store).

use crate::cache;
use rut_driver::FileDepot;

/// what to pack the directory into.
#[derive(clap::ValueEnum, Clone, Copy, Debug, PartialEq, Eq)]
enum PackMode {
    /// the source zip — `rut.jsonc` + `src/` + the closure embedded
    /// under `deps/<name>@<fp16>/` (the default)
    Source,
    /// the compiled `.rutbundle` — the root as IR, groups at
    /// `deps/<name>@<fp16>/`
    Bin,
}

/// the `pack` arg surface.
#[derive(clap::Args)]
pub(crate) struct PackArgs {
    /// the package directory to pack
    dir: String,
    /// write the archive here (default: beside the directory —
    /// `<dir>.zip` for source, `<dir>.rutbundle` for bin)
    #[arg(short = 'o', value_name = "out")]
    out: Option<String>,
    /// the artifact kind: `source` (the default) or `bin`
    #[arg(long, value_enum, default_value_t = PackMode::Source)]
    mode: PackMode,
    /// strip private symbols into the sibling `.rutsym` sidecar —
    /// a bin-mode lane (a source zip carries source, not symbols)
    #[arg(long)]
    strip: bool,
}

/// `rut pack <dir> [-o out] [--mode source|bin] [--strip]`.
pub(crate) fn pack(args: &PackArgs) {
    let dir = args.dir.as_str();
    let out = args.out.as_deref();
    let mode = args.mode;
    let strip = args.strip;
    let p = std::path::Path::new(dir);
    if strip && mode != PackMode::Bin {
        eprintln!(
            "pack: --strip is a --mode bin lane — a source zip carries source, not symbols; \
             drop the flag or pass --mode bin"
        );
        std::process::exit(2);
    }
    let closure = cache::closure_of(p);
    if let Err(e) = cache::ensure_deps_cached("pack", &closure) {
        eprintln!("{e}");
        std::process::exit(2);
    }
    // the packer over the two seams: the real filesystem reads the
    // project, the depot (the global store) serves the url rows — the
    // walk, the dev tables, the compile, and the emission are the
    // driver's (the STATELESS-MEDIA law: a reader and a depot pass
    // TWO `Disk` instances — a second `Disk` IS the same medium)
    let fs = rut_native::Disk::new();
    let mut depot_fs = rut_native::Disk::new();
    let depot = FileDepot::at(&mut depot_fs, &rut_native::rut_home());
    let builder = rut_driver::Packer::builder(&fs, &depot).mode(match mode {
        PackMode::Source => rut_driver::PackMode::Source,
        PackMode::Bin => rut_driver::PackMode::Bin,
    });
    let packed = match builder.strip(strip).build().pack(&p.to_string_lossy()) {
        Ok(packed) => packed,
        Err(e) => pack_failed(p, e),
    };
    let bytes = packed.bytes();
    let symtab = packed.symtab();
    let out = out.map(std::path::PathBuf::from).unwrap_or_else(|| {
        let m = match mode {
            PackMode::Source => rut_driver::PackMode::Source,
            PackMode::Bin => rut_driver::PackMode::Bin,
        };
        rut_native::default_out_path(p, m)
    });
    if let Err(e) = std::fs::write(&out, bytes) {
        eprintln!("pack: cannot write {}: {e}", out.display());
        std::process::exit(1);
    }
    print!(
        "packed {} -> {} ({} bytes)",
        p.display(),
        out.display(),
        bytes.len()
    );
    if let Some(sym) = symtab {
        let sym_path = out.with_extension("rutsym");
        if let Err(e) = std::fs::write(&sym_path, sym) {
            eprintln!("pack: cannot write {}: {e}", sym_path.display());
            std::process::exit(1);
        }
        print!(
            " + symbol table {} ({} bytes, keep PRIVATE)",
            sym_path.display(),
            sym.len()
        );
    }
    println!();
}

/// A pack failure: the message, the poisoned-cache eviction when the
/// pin law names one, exit 2. The project dir rides so the eviction
/// can read the lock row that names the poisoned entry.
fn pack_failed(dir: &std::path::Path, e: rut_driver::pack::PackError) -> ! {
    eprintln!("{e}");
    cache::evict_poisoned_cache(dir, &e.to_string());
    std::process::exit(2);
}
