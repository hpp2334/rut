//! The pack domain: a package directory → one deterministic SOURCE
//! ZIP — `rut.jsonc` + `src/` + the whole closure embedded under
//! `deps/`. The source zip is the only package artifact. It rides the
//! driver's packer over the DEPOT (`Packer::builder(&fs, &depot)` —
//! the store's reads through `FileDepot::entry`): pack never downloads
//! (the install-first law: `rut install` fills the store).
//!
//! The operation answers `Result<Report, Failure>`; the face owns every
//! stream line and the exit code.

use std::path::{Path, PathBuf};

use crate::logic::deps;
use crate::logic::Failure;

/// One pack request: the package directory and the optional output
/// path.
pub(crate) struct Request<'a> {
    pub(crate) dir: &'a str,
    pub(crate) out: Option<&'a str>,
}

/// What one pack wrote: the directory as spelled, the artifact path and
/// size.
pub(crate) struct Report {
    pub(crate) dir: String,
    pub(crate) out: PathBuf,
    pub(crate) bytes: usize,
}

/// `rut pack <dir> [-o out]` — the install-first gate, then the packer
/// over the two seams, then one source zip on disk.
pub(crate) fn execute(req: &Request<'_>) -> Result<Report, Failure> {
    let dir = req.dir;
    let p = Path::new(dir);
    let closure = deps::walk::UrlDepClosure::of(p);
    if let Err(e) = deps::store::ensure_cached(&closure) {
        return Err(Failure::usage(deps::store::ensure_refusal("pack", &e)));
    }
    // the packer over the two seams: the real filesystem reads the
    // project, the depot (the global store) serves the url rows — the
    // walk, the dev tables, and the source-zip emission are the
    // driver's (the STATELESS-MEDIA law: a reader and a depot pass
    // TWO `Disk` instances — a second `Disk` IS the same medium)
    let fs = rut_native::Disk::new();
    let mut depot_fs = rut_native::Disk::new();
    let depot = deps::store::depot(&mut depot_fs);
    let packed = rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&p.to_string_lossy())
        .map_err(|e| Failure::usage(format!("{e}")))?;
    let bytes = packed.bytes();
    let out = req
        .out
        .map(PathBuf::from)
        .unwrap_or_else(|| rut_native::default_out_path(p));
    if let Err(e) = std::fs::write(&out, bytes) {
        return Err(Failure::runtime(format!(
            "pack: cannot write {}: {e}",
            out.display()
        )));
    }
    Ok(Report {
        dir: p.display().to_string(),
        out,
        bytes: bytes.len(),
    })
}
