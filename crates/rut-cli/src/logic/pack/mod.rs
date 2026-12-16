//! The pack domain: a package directory → one deterministic SOURCE
//! ZIP — `rut.jsonc` + `src/` + the whole closure embedded under
//! `deps/`. The source zip is the only package artifact. It rides the
//! driver's packer over the DEPOT (`Packer::builder(&fs, &depot)` —
//! the store's reads through `FileDepot::entry`): pack never downloads
//! (the install-first law: `rut install` fills the store).
//!
//! The operation answers `Result<Report, PackError>`; the face owns every
//! stream line and the exit code.

use std::path::{Path, PathBuf};

use crate::logic::deps;
use crate::logic::Failure;

/// Why a pack refused.
#[derive(Debug, thiserror::Error)]
pub enum PackError {
    /// the install-first gate's preformatted block
    #[error("{0}")]
    Gate(String),
    /// the packer refused the directory
    #[error("{0}")]
    Packer(String),
    /// the artifact could not be written
    #[error("pack: cannot write {path}: {source}")]
    Write {
        path: String,
        source: std::io::Error,
    },
}

impl From<PackError> for Failure {
    fn from(e: PackError) -> Failure {
        let usage = matches!(&e, PackError::Gate(_) | PackError::Packer(_));
        let text = e.to_string();
        if usage {
            Failure::usage(text)
        } else {
            Failure::runtime(text)
        }
    }
}

/// One pack request: the package directory and the optional output
/// path.
pub struct Request<'a> {
    pub dir: &'a str,
    pub out: Option<&'a str>,
}

/// What one pack wrote: the directory as spelled, the artifact path and
/// size.
pub struct Report {
    pub dir: String,
    pub out: PathBuf,
    pub bytes: usize,
}

/// The install-first gate, then the driver's one packer over the two
/// seams — the source zip's bytes. Shared by `pack` (writes a file) and
/// `publish` (uploads the bytes): one gate, one packer, one artifact.
pub(crate) fn pack_bytes(p: &Path, cmd: &str) -> Result<Vec<u8>, PackError> {
    let closure = deps::walk::UrlDepClosure::of(p);
    if let Err(e) = deps::store::ensure_cached(&closure) {
        return Err(PackError::Gate(deps::store::ensure_refusal(cmd, &e)));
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
        .map_err(|e| PackError::Packer(e.to_string()))?;
    Ok(packed.bytes().to_vec())
}

/// `rut pack <dir> [-o out]` — the install-first gate, then the packer
/// over the two seams, then one source zip on disk.
pub fn execute(req: &Request<'_>) -> Result<Report, PackError> {
    let dir = req.dir;
    let p = Path::new(dir);
    let bytes = pack_bytes(p, "pack")?;
    let out = req
        .out
        .map(PathBuf::from)
        .unwrap_or_else(|| rut_native::default_out_path(p));
    if let Err(e) = std::fs::write(&out, &bytes) {
        return Err(PackError::Write {
            path: out.display().to_string(),
            source: e,
        });
    }
    Ok(Report {
        dir: p.display().to_string(),
        out,
        bytes: bytes.len(),
    })
}
