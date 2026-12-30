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

use std::io::Write;
use std::path::{Component, Path, PathBuf};

use crate::logic::Failure;

/// Why a scaffold refused. Every arm is usage (exit 2).
#[derive(Debug, thiserror::Error)]
pub enum NewError {
    #[error("new: {message}")]
    Name { message: String },
    #[error(
        "new: cannot derive a package name from `{target}` — pass a directory path with a final name"
    )]
    NoName { target: String },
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
/// `src/index.rut` (the ink hello). The name comes from the resolved
/// target's basename and obeys the one manifest name law — refused,
/// never sanitized; an existing `rut.jsonc`, `src/index.rut`, or
/// `rut.lock` is never clobbered; other pre-existing files are left
/// alone. The whole scaffold is transactional: a failure removes every
/// temporary file, written file, and directory this invocation created.
pub fn execute(req: &Request<'_>) -> Result<Report, NewError> {
    let dir = req.dir;
    let target = if dir.is_empty() { "." } else { dir };
    let abs = lexical_absolute(dir).map_err(|source| NewError::Create {
        path: target.to_string(),
        source,
    })?;
    let name = abs
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .ok_or_else(|| NewError::NoName {
            target: target.to_string(),
        })?;
    // the one shared manifest name law: [a-zA-Z0-9_]+ and reserved names
    // such as `builtin` refuse up front — create nothing.
    if let Err(e) = rut_driver::bundle::check_pkg_name(&name) {
        return Err(NewError::Name {
            message: e.to_string(),
        });
    }
    // preflight every existing path component: the target and its `src`
    // child must be directories (or absent) before anything is written.
    preflight_components(&abs).map_err(|(path, source)| NewError::Create {
        path: path.display().to_string(),
        source,
    })?;
    let src_dir = abs.join("src");
    preflight_components(&src_dir).map_err(|(path, source)| NewError::Create {
        path: path.display().to_string(),
        source,
    })?;
    // refuse to clobber: a dir that already carries any file of the
    // trio keeps it — other pre-existing files are fine
    for file in ["rut.jsonc", "src/index.rut", "rut.lock"] {
        if std::fs::symlink_metadata(abs.join(file)).is_ok() {
            return Err(NewError::Exists {
                dir: dir.to_string(),
                file,
            });
        }
    }

    let mut created_dirs = Vec::new();
    let mut staged: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut written: Vec<PathBuf> = Vec::new();

    let result = (|| -> Result<(), NewError> {
        ensure_dir(&abs, &mut created_dirs).map_err(|(path, source)| NewError::Create {
            path: path.display().to_string(),
            source,
        })?;
        ensure_dir(&src_dir, &mut created_dirs).map_err(|(path, source)| NewError::Create {
            path: path.display().to_string(),
            source,
        })?;
        let manifest = manifest_text(&name);
        let files = [
            ("rut.jsonc", manifest.as_str()),
            ("rut.lock", LOCK_TEMPLATE),
            ("src/index.rut", INDEX_RUT),
        ];
        for (file, text) in files {
            let dest = abs.join(file);
            stage_file(&dest, text, &mut staged)?;
        }
        for (tmp, dest) in &staged {
            if let Err(source) = std::fs::rename(tmp, dest) {
                return Err(NewError::Write {
                    path: dest.display().to_string(),
                    source,
                });
            }
            written.push(dest.clone());
        }
        Ok(())
    })();

    if let Err(err) = result {
        rollback(&staged, &written, &created_dirs);
        return Err(err);
    }
    Ok(Report {
        dir: dir.to_string(),
    })
}

/// Resolve the target to an absolute lexical path: `.` and `..` resolve
/// against the current directory, repeated separators and trailing
/// slashes disappear, and no filesystem probe is needed.
fn lexical_absolute(target: &str) -> std::io::Result<PathBuf> {
    let raw = Path::new(target);
    let mut out = if raw.is_absolute() {
        PathBuf::new()
    } else {
        std::env::current_dir()?
    };
    for component in raw.components() {
        match component {
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            Component::RootDir => out.push(std::path::MAIN_SEPARATOR_STR),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(part) => out.push(part),
        }
    }
    Ok(out)
}

/// Preflight the existing components of `path`: each one that exists
/// must be a directory, and a missing component ends the probe (no
/// child can exist under a missing parent).
fn preflight_components(path: &Path) -> Result<(), (PathBuf, std::io::Error)> {
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component.as_os_str());
        if matches!(
            component,
            Component::RootDir | Component::Prefix(_) | Component::CurDir
        ) {
            continue;
        }
        match std::fs::metadata(&current) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err((current, exists_error())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err((current, e)),
        }
    }
    Ok(())
}

/// The OS's own "already exists" error (EEXIST) for a non-directory path
/// component found during preflight.
fn exists_error() -> std::io::Error {
    std::io::Error::from_raw_os_error(17)
}

/// Ensure `path` is a directory, recording each directory this
/// invocation creates so a later failure can roll it back.
fn ensure_dir(path: &Path, created: &mut Vec<PathBuf>) -> Result<(), (PathBuf, std::io::Error)> {
    let mut missing = Vec::new();
    let mut current = path.to_path_buf();
    loop {
        match std::fs::metadata(&current) {
            Ok(meta) if meta.is_dir() => break,
            Ok(_) => return Err((current, exists_error())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                missing.push(current.clone());
                match current.parent() {
                    Some(parent) if !parent.as_os_str().is_empty() => {
                        current = parent.to_path_buf();
                    }
                    _ => break,
                }
            }
            Err(e) => return Err((current, e)),
        }
    }
    for dir in missing.into_iter().rev() {
        match std::fs::create_dir(&dir) {
            Ok(()) => created.push(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && dir.is_dir() => {}
            Err(e) => return Err((dir, e)),
        }
    }
    Ok(())
}

/// Stage one scaffold file beside its destination through a fresh temp
/// file; the caller renames it into place once every file is staged.
fn stage_file(
    dest: &Path,
    text: &str,
    staged: &mut Vec<(PathBuf, PathBuf)>,
) -> Result<(), NewError> {
    let parent = dest.parent().unwrap_or_else(|| Path::new("."));
    let stem = dest.file_name().and_then(|s| s.to_str()).unwrap_or("file");
    let pid = std::process::id();
    for n in 0u32..1024 {
        let tmp = parent.join(format!(".{stem}.tmp.{pid}.{n}"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(mut file) => {
                staged.push((tmp, dest.to_path_buf()));
                if let Err(source) = file.write_all(text.as_bytes()) {
                    return Err(NewError::Write {
                        path: dest.display().to_string(),
                        source,
                    });
                }
                return Ok(());
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(source) => {
                return Err(NewError::Write {
                    path: dest.display().to_string(),
                    source,
                });
            }
        }
    }
    Err(NewError::Write {
        path: dest.display().to_string(),
        source: std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "could not create a temporary file",
        ),
    })
}

/// Remove every temp file, renamed file, and directory this invocation
/// created (in reverse order, leaving pre-existing entries alone).
fn rollback(staged: &[(PathBuf, PathBuf)], written: &[PathBuf], created_dirs: &[PathBuf]) {
    for (tmp, _) in staged {
        let _ = std::fs::remove_file(tmp);
    }
    for path in written {
        let _ = std::fs::remove_file(path);
    }
    for dir in created_dirs.iter().rev() {
        let _ = std::fs::remove_dir(dir);
    }
}

/// The scaffolded manifest: the template with `__NAME__` substituted —
/// the name is the law-checked basename, so the substitution can only
/// produce what the manifest grammar accepts.
fn manifest_text(name: &str) -> String {
    MANIFEST_TEMPLATE.replace("__NAME__", name)
}
