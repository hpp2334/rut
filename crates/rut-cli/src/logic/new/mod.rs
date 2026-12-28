//! The new domain: scaffold a runnable hello-world module dir.
//!
//! The scaffold IS the template — three real files under
//! `crates/rut-cli/template/`, embedded at compile time so the binary
//! stays self-contained and the templates stay editable as normal
//! files (no string-literal escaping, no generated rows):
//!
//! - `template/rut.jsonc` — the manifest; `__NAME__` is the target's
//!   basename, substituted twice (the header comment and the `name`
//!   row). The dep rows are registry `version` descriptors against the
//!   canonical placeholder origin `https://registry.example`.
//! - `template/rut.lock` — the pins, written verbatim: byte-identical
//!   to what `rut install` writes for that manifest (canonical — rows
//!   sorted by url, columns aligned; `render_lock` is the normalizer),
//!   lock format version 2.
//! - `template/src/index.rut` — the root module, the book's first program
//!   byte-for-byte (docs/src/quick-start/first-program.md).
//!
//! LOCKSTEP: the template manifest and lock are the carriers (`tests/
//! new_lane.rs` checks their agreement and canonical render — no
//! duplicate pin table anywhere).

use std::path::Path;

use crate::logic::Failure;

/// Why a scaffold refused. Every arm is usage (exit 2).
#[derive(Debug, thiserror::Error)]
pub enum NewError {
    #[error("new: `{name}` is not a legal package name — [a-zA-Z0-9_]+, non-empty")]
    BadName { name: String },
    #[error("new: `{dir}` already has a `{file}` — refusing to overwrite")]
    Exists { dir: String, file: &'static str },
    #[error("new: cannot create {path}: {source}")]
    Create {
        path: String,
        source: std::io::Error,
    },
    #[error("new: cannot write {path}: {source}")]
    Write {
        path: String,
        source: std::io::Error,
    },
}

impl From<NewError> for Failure {
    fn from(e: NewError) -> Failure {
        Failure::usage(e.to_string())
    }
}

/// The scaffolded manifest — `__NAME__` rides twice (header + name row).
const MANIFEST_TEMPLATE: &str = include_str!("../../../template/rut.jsonc");

/// The scaffolded lock — the template bytes, verbatim.
pub const LOCK_TEMPLATE: &str = include_str!("../../../template/rut.lock");

/// The scaffolded root module — the book's hello.
const INDEX_RUT: &str = include_str!("../../../template/src/index.rut");

/// One scaffold request: the target directory (the package name is its
/// basename).
pub struct Request<'a> {
    pub dir: &'a str,
}

/// What the scaffold created: the directory as spelled.
pub struct Report {
    pub dir: String,
}

/// The `--version` string: the binary's own Cargo version, nothing else.
pub fn full_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// `rut new <dir>` — scaffold a hello-world module directory: a
/// `rut.jsonc` (the derived name + the five repo packages as
/// UNPINNED url deps — the pins live in rut.lock), a `rut.lock` (the
/// packages' pins, exactly what `rut install` would write), and a
/// `src/index.rut` (the ink hello). The name comes from the target's
/// basename and obeys the manifest law — refused, never sanitized; an
/// existing `rut.jsonc`, `src/index.rut`, or `rut.lock` is never
/// clobbered; other pre-existing files are left alone.
pub fn execute(req: &Request<'_>) -> Result<Report, NewError> {
    let dir = req.dir;
    let p = Path::new(dir);
    let name = p
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    // the manifest law: [a-zA-Z0-9_]+, non-empty — the same charset as
    // dep keys (`rut_driver::bundle::valid_pkg_name`). Refuse, never sanitize.
    if !rut_driver::bundle::valid_pkg_name(&name) {
        return Err(NewError::BadName { name });
    }
    // refuse to clobber: a dir that already carries any file of the
    // trio keeps it — other pre-existing files are fine
    for file in ["rut.jsonc", "src/index.rut", "rut.lock"] {
        if p.join(file).exists() {
            return Err(NewError::Exists {
                dir: dir.to_string(),
                file,
            });
        }
    }
    if let Err(e) = std::fs::create_dir_all(p) {
        return Err(NewError::Create {
            path: dir.to_string(),
            source: e,
        });
    }
    for (file, text) in [
        ("rut.jsonc", manifest_text(&name)),
        ("rut.lock", LOCK_TEMPLATE.to_string()),
        ("src/index.rut", INDEX_RUT.to_string()),
    ] {
        let path = p.join(file);
        if let Some(parent) = path.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                return Err(NewError::Create {
                    path: parent.display().to_string(),
                    source: e,
                });
            }
        }
        if let Err(e) = std::fs::write(&path, text) {
            return Err(NewError::Write {
                path: path.display().to_string(),
                source: e,
            });
        }
    }
    Ok(Report {
        dir: dir.to_string(),
    })
}

/// The scaffolded manifest: the template with `__NAME__` substituted —
/// the name is the law-checked basename, so the substitution can only
/// produce what the manifest grammar accepts.
fn manifest_text(name: &str) -> String {
    MANIFEST_TEMPLATE.replace("__NAME__", name)
}
