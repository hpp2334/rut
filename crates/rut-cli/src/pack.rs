//! the `pack` subcommand: a package directory → one deterministic
//! SOURCE ZIP — `rut.jsonc` + `src/` + the whole closure embedded under
//! `deps/`. The source zip is the only package artifact (the compiled
//! lanes are gone). It rides the driver's packer over the DEPOT
//! (`Packer::builder(&fs, &depot)` — the store's reads through
//! `FileDepot::entry`): pack never downloads (the install-first law:
//! `rut install` fills the store).

use crate::cache;
use rut_driver::FileDepot;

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

/// `rut pack <dir> [-o out]` — one source zip out.
pub(crate) fn pack(args: &PackArgs) {
    let dir = args.dir.as_str();
    let p = std::path::Path::new(dir);
    let closure = cache::closure_of(p);
    if let Err(e) = cache::ensure_deps_cached("pack", &closure) {
        eprintln!("{e}");
        std::process::exit(2);
    }
    // the packer over the two seams: the real filesystem reads the
    // project, the depot (the global store) serves the url rows — the
    // walk, the dev tables, and the source-zip emission are the
    // driver's (the STATELESS-MEDIA law: a reader and a depot pass
    // TWO `Disk` instances — a second `Disk` IS the same medium)
    let fs = rut_native::Disk::new();
    let mut depot_fs = rut_native::Disk::new();
    let depot = FileDepot::at(&mut depot_fs, &rut_native::rut_home());
    let packed = match rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&p.to_string_lossy())
    {
        Ok(packed) => packed,
        Err(e) => pack_failed(p, e),
    };
    let bytes = packed.bytes();
    let out = args
        .out
        .as_deref()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| rut_native::default_out_path(p));
    if let Err(e) = std::fs::write(&out, bytes) {
        eprintln!("pack: cannot write {}: {e}", out.display());
        std::process::exit(1);
    }
    println!(
        "packed {} -> {} ({} bytes)",
        p.display(),
        out.display(),
        bytes.len()
    );
}

/// A pack failure: the message, the poisoned-cache eviction when the
/// pin law names one, exit 2. The project dir rides so the eviction
/// can read the lock row that names the poisoned entry.
fn pack_failed(dir: &std::path::Path, e: rut_driver::pack::PackError) -> ! {
    eprintln!("{e}");
    cache::evict_poisoned_cache(dir, &e.to_string());
    std::process::exit(2);
}
