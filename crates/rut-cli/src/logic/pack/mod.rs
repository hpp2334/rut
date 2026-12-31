//! The pack domain: a package directory → one deterministic SOURCE
//! ZIP — `rut.jsonc` + `src/` + the whole closure embedded under
//! `deps/`. The source zip is the only package artifact. It rides the
//! driver's packer over the DEPOT (`Packer::builder(&fs, &depot)` —
//! the store's reads through `FileDepot::entry`): pack never downloads
//! (the install-first law: `rut install` fills the store).
//!
//! The operation answers `Result<Report, PackError>`; the face owns every
//! stream line and the exit code. Every refusal text here is
//! unprefixed; the face adds its one `<cmd>: ` prefix.

use std::path::{Path, PathBuf};

use crate::logic::deps;
use crate::logic::{Failure, FailureKind};

/// Why a pack refused. Source diagnostics are the one runtime-class
/// (exit 1) block rendered without a command prefix; input/tree/
/// manifest refusals are usage-class (exit 2) and the pack output write
/// failures are runtime-class (exit 1) with `pack: ` added by the face.
#[derive(Debug, thiserror::Error)]
pub enum PackError {
    /// the install-first gate's refusal (unprefixed)
    #[error("{0}")]
    Gate(String),
    /// the packer refused the directory (input/tree/manifest, unprefixed)
    #[error("{0}")]
    Packer(String),
    /// source diagnostics rendered through the shared Doc renderer —
    /// raw block, exit 1, never a pack refusal prefix
    #[error("{0}")]
    Source(String),
    /// the artifact could not be written
    #[error("cannot write {path}: {source}")]
    Write {
        path: String,
        source: std::io::Error,
    },
    /// the output path is a symbolic link — refuse and touch nothing
    #[error("refusing to write through symbolic link {out}")]
    Symlink { out: String },
}

impl PackError {
    /// The failure class: source blocks and output-write refusals are
    /// runtime (exit 1); input/tree/manifest/gate refusals are usage
    /// (exit 2).
    pub(crate) fn kind(&self) -> FailureKind {
        match self {
            PackError::Source(_) | PackError::Write { .. } | PackError::Symlink { .. } => {
                FailureKind::Runtime
            }
            PackError::Gate(_) | PackError::Packer(_) => FailureKind::Usage,
        }
    }

    pub(crate) fn is_source(&self) -> bool {
        matches!(self, PackError::Source(_))
    }
}

/// The driver's pack errors already carry the `pack: ` stage prefix in
/// their long-tail texts; the CLI face owns the one command prefix, so
/// this is the one place the stage's prefix is stripped and the source
/// class preserved.
pub(crate) fn from_driver(e: rut_driver::PackError) -> PackError {
    match e {
        rut_driver::PackError::Source(text) => PackError::Source(text),
        rut_driver::PackError::Io { path, source } => {
            PackError::Packer(format!("cannot read {path}: {source}"))
        }
        rut_driver::PackError::Manifest(err) => PackError::Packer(err.to_string()),
        rut_driver::PackError::Law(text) => PackError::Packer(strip_stage_prefix(&text)),
    }
}

fn strip_stage_prefix(text: &str) -> String {
    let mut rest = text;
    while let Some(stripped) = rest.strip_prefix("pack: ") {
        rest = stripped;
    }
    rest.to_string()
}

impl From<PackError> for Failure {
    fn from(e: PackError) -> Failure {
        let kind = e.kind();
        let text = e.to_string();
        match kind {
            FailureKind::Usage => Failure::usage(format!("pack: {text}")),
            FailureKind::Runtime if e.is_source() => Failure::runtime(text),
            FailureKind::Runtime => Failure::runtime(format!("pack: {text}")),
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
/// Run's directory lane rides the same doors.
pub(crate) fn pack_bytes(p: &Path, _cmd: &str) -> Result<Vec<u8>, PackError> {
    let closure = deps::walk::UrlDepClosure::of(p);
    if let Err(e) = deps::store::ensure_cached(&closure) {
        return Err(PackError::Gate(deps::store::ensure_refusal(&e)));
    }
    // the packer over the two seams: the real filesystem reads the
    // project, the depot (the global store) serves the url rows — the
    // walk, the dev tables, and the source-zip emission are the
    // driver's (the STATELESS-MEDIA law: a reader and a depot pass
    // TWO `Disk` instances — a second `Disk` IS the same medium)
    let root = rut_native::resolve_cwd(p)
        .map_err(|e| PackError::Packer(format!("cannot resolve {}: {e}", p.display())))?;
    let fs = rut_native::Disk::new();
    let mut depot_fs = rut_native::Disk::new();
    let depot = deps::store::depot(&mut depot_fs).map_err(PackError::Packer)?;
    let packed = rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&root)
        .map_err(from_driver)?;
    Ok(packed.bytes().to_vec())
}

/// Write the artifact atomically: refuse a symlink output before
/// touching anything, otherwise land a sibling temp and rename it over
/// the destination (an existing regular output is replaced whole; a
/// write/rename failure leaves the old bytes untouched and cleans the
/// temp).
fn write_atomic(out: &Path, bytes: &[u8]) -> Result<(), PackError> {
    let shown = out.display().to_string();
    match std::fs::symlink_metadata(out) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(PackError::Symlink { out: shown });
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(PackError::Write {
                path: shown,
                source,
            })
        }
    }
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = out
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "out".to_string());
    let tmp = parent.join(format!(".{name}.tmp.{}", std::process::id()));
    if let Err(source) = std::fs::write(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(PackError::Write {
            path: shown,
            source,
        });
    }
    if let Err(source) = std::fs::rename(&tmp, out) {
        let _ = std::fs::remove_file(&tmp);
        return Err(PackError::Write {
            path: shown,
            source,
        });
    }
    Ok(())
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
    write_atomic(&out, &bytes)?;
    Ok(Report {
        dir: p.display().to_string(),
        out,
        bytes: bytes.len(),
    })
}
