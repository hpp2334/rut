//! The fmt domain: canonical house layout over the AST reprint —
//! comments recovered and reattached verbatim, style from the nearest
//! ancestor `rut.jsonc`'s `[style]` block. Default: rewrite in place.
//! `--check`: write nothing and report the drift. The operation answers
//! `Result<Report, FmtError>`; the face owns the summary lines and the
//! drift exit code.

use rut_ast::Interner;
use std::path::{Path, PathBuf};

use crate::logic::Failure;

/// Why a format run refused: a read/no-file/manifest refusal is input
/// (exit 2); a parse/style/readback/symlink refusal and an output-write
/// failure are runtime (exit 1).
#[derive(Debug, thiserror::Error)]
pub enum FmtError {
    #[error("fmt: no .rut files under {path}")]
    NoFiles { path: String },
    #[error("fmt: cannot read {path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
    #[error("fmt: {path}: {why}")]
    Manifest { path: String, why: String },
    #[error(
        "fmt: {path}: a symbolic link never enters the formatted tree — replace it with a real file or directory"
    )]
    Symlink { path: String },
    #[error("fmt: {path}: {why}")]
    Style { path: String, why: String },
    #[error("fmt: {path}: {why}")]
    Readback { path: String, why: &'static str },
    #[error("fmt: cannot write {path}: {source}")]
    Write {
        path: String,
        source: std::io::Error,
    },
    #[error("{0}")]
    Refuses(String),
}

impl From<FmtError> for Failure {
    fn from(e: FmtError) -> Failure {
        let input = matches!(
            &e,
            FmtError::NoFiles { .. } | FmtError::Read { .. } | FmtError::Manifest { .. }
        );
        let text = e.to_string();
        if input {
            Failure::usage(text)
        } else {
            Failure::runtime(text)
        }
    }
}

/// The style lookup's two failure classes: a manifest read/parse
/// failure is input (exit 2); a bad style value is a formatter refusal
/// (exit 1). Both name the manifest they came from.
enum StyleError {
    Manifest { path: PathBuf, why: String },
    Value { path: PathBuf, why: String },
}

impl From<StyleError> for FmtError {
    fn from(e: StyleError) -> FmtError {
        match e {
            StyleError::Manifest { path, why } => FmtError::Manifest {
                path: path.display().to_string(),
                why,
            },
            StyleError::Value { path, why } => FmtError::Style {
                path: path.display().to_string(),
                why,
            },
        }
    }
}

/// One format request: the file or directory tree and the check switch.
pub struct Request<'a> {
    pub path: &'a str,
    pub check: bool,
}

/// What one format run saw: every file visited and the ones that were
/// (or, under `--check`, would be) changed.
pub struct Report {
    pub files: usize,
    pub changed: Vec<String>,
}

/// One validated file waiting for the write phase.
struct Planned {
    path: PathBuf,
    out: String,
    changed: bool,
}

/// `rut fmt <file.rut | dir> [--check]` — walk the tree, validate every
/// file in memory, then write the changed ones atomically (or only
/// report, under `--check`). Any refusal leaves every file untouched.
pub fn execute(req: &Request<'_>) -> Result<Report, FmtError> {
    let path = req.path;
    let check = req.check;
    let p = Path::new(path);
    let mut files: Vec<PathBuf> = Vec::new();
    let meta = std::fs::symlink_metadata(p).map_err(|e| FmtError::Read {
        path: path.to_string(),
        source: e,
    })?;
    if meta.file_type().is_symlink() {
        return Err(FmtError::Symlink {
            path: path.to_string(),
        });
    }
    if meta.is_dir() {
        let mut stack = vec![p.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let read = std::fs::read_dir(&dir).map_err(|e| FmtError::Read {
                path: dir.display().to_string(),
                source: e,
            })?;
            let mut entries: Vec<_> =
                read.collect::<Result<Vec<_>, _>>()
                    .map_err(|e| FmtError::Read {
                        path: dir.display().to_string(),
                        source: e,
                    })?;
            entries.sort_by_key(|e| e.path());
            for e in entries {
                let ep = e.path();
                let em = std::fs::symlink_metadata(&ep).map_err(|err| FmtError::Read {
                    path: ep.display().to_string(),
                    source: err,
                })?;
                if em.file_type().is_symlink() {
                    return Err(FmtError::Symlink {
                        path: ep.display().to_string(),
                    });
                }
                if em.is_dir() {
                    stack.push(ep);
                } else if ep.extension().is_some_and(|x| x == "rut") {
                    files.push(ep);
                }
            }
        }
        files.sort();
        if files.is_empty() {
            return Err(FmtError::NoFiles {
                path: path.to_string(),
            });
        }
    } else {
        files.push(p.to_path_buf());
    }

    let mut planned: Vec<Planned> = Vec::new();
    let mut changed_names: Vec<String> = Vec::new();
    for f in &files {
        let src = std::fs::read_to_string(f).map_err(|e| FmtError::Read {
            path: f.display().to_string(),
            source: e,
        })?;
        let style = style_for(f)?;
        let out = match rut_fmt::format(&src, &style) {
            Ok(out) => out,
            Err(diags) => {
                let label = f.display().to_string();
                let mut sources = std::collections::BTreeMap::new();
                sources.insert(label.clone(), src.as_str());
                let mut text = format!(
                    "fmt: {} refuses — the source does not parse clean:\n",
                    f.display()
                );
                text.push_str(&rut_ast::lexer::diag::render_diags_grouped(
                    &diags,
                    &sources,
                    Some(&label),
                ));
                return Err(FmtError::Refuses(text));
            }
        };
        if let Err(why) = readback(&out) {
            return Err(FmtError::Readback {
                path: f.display().to_string(),
                why,
            });
        }
        let changed = out != src;
        if changed {
            changed_names.push(f.display().to_string());
        }
        planned.push(Planned {
            path: f.clone(),
            out,
            changed,
        });
    }

    if !check {
        for item in planned.into_iter().filter(|p| p.changed) {
            write_atomic(&item.path, &item.out).map_err(|source| FmtError::Write {
                path: item.path.display().to_string(),
                source,
            })?;
        }
    }
    Ok(Report {
        files: files.len(),
        changed: changed_names,
    })
}

/// A temp file in the target's own directory, then rename — the
/// half-written output never lands on the real path.
fn write_atomic(path: &Path, out: &str) -> std::io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path.file_name().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "path has no file name")
    })?;
    let tmp = parent.join(format!(
        ".{}.rut-fmt-{}.tmp",
        name.to_string_lossy(),
        std::process::id()
    ));
    let result = std::fs::write(&tmp, out.as_bytes()).and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// The write door: rut fmt never writes what it cannot read back —
/// the formatted text is re-parsed and must come back clean before
/// anything lands on disk. `Err` is the refusal line's tail; the
/// caller labels it `fmt: <file>: ` and exits non-zero, so the file
/// stays untouched.
pub fn readback(out: &str) -> Result<(), &'static str> {
    let doc = rut_ast::parser::parse_with_recover(out.to_string(), &mut Interner::new());
    if doc.ast().is_clean() {
        Ok(())
    } else {
        Err("the formatted text does not parse clean")
    }
}

/// the style for a file: the nearest ancestor `rut.jsonc`'s `[style]`
/// block, parsed and validated by the fmt crate; no manifest → defaults
fn style_for(f: &Path) -> Result<rut_fmt::Style, StyleError> {
    let mut dir = f.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    loop {
        let manifest = dir.join("rut.jsonc");
        if manifest.is_file() {
            let text = std::fs::read_to_string(&manifest).map_err(|e| StyleError::Manifest {
                path: manifest.clone(),
                why: format!("cannot read manifest: {e}"),
            })?;
            let m =
                rut_driver::bundle::parse_manifest(&text).map_err(|e| StyleError::Manifest {
                    path: manifest.clone(),
                    why: e.to_string(),
                })?;
            return rut_fmt::style::from_manifest(&m.style).map_err(|why| StyleError::Value {
                path: manifest.clone(),
                why,
            });
        }
        if !dir.pop() {
            return Ok(rut_fmt::Style::default());
        }
    }
}
