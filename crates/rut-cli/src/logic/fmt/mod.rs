//! The fmt domain: canonical house layout over the AST reprint —
//! comments recovered and reattached verbatim, style from the nearest
//! ancestor `rut.jsonc`'s `[style]` block. Default: rewrite in place.
//! `--check`: write nothing and report the drift. The operation answers
//! `Result<Report, FmtError>`; the face owns the summary lines and the
//! drift exit code.

use std::path::{Path, PathBuf};

use crate::logic::Failure;

/// Why a format run refused: a read/write/no-file refusal is usage; a
/// style/readback/parse refusal is runtime.
#[derive(Debug, thiserror::Error)]
pub(crate) enum FmtError {
    #[error("fmt: no .rut files under {path}")]
    NoFiles { path: String },
    #[error("fmt: cannot read {path}: {source}")]
    Read {
        path: String,
        source: std::io::Error,
    },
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
        let usage = matches!(
            &e,
            FmtError::NoFiles { .. } | FmtError::Read { .. } | FmtError::Write { .. }
        );
        let text = e.to_string();
        if usage {
            Failure::usage(text)
        } else {
            Failure::runtime(text)
        }
    }
}

/// One format request: the file or directory tree and the check switch.
pub(crate) struct Request<'a> {
    pub(crate) path: &'a str,
    pub(crate) check: bool,
}

/// What one format run saw: every file visited and the ones that were
/// (or, under `--check`, would be) changed.
pub(crate) struct Report {
    pub(crate) files: usize,
    pub(crate) changed: Vec<String>,
}

/// `rut fmt <file.rut | dir> [--check]` — walk the tree, format each
/// file, rewrite in place (or only report, under `--check`).
pub(crate) fn execute(req: &Request<'_>) -> Result<Report, FmtError> {
    let path = req.path;
    let check = req.check;
    let p = Path::new(path);
    let mut files: Vec<PathBuf> = Vec::new();
    if p.is_dir() {
        let mut stack = vec![p.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for e in entries.flatten() {
                let ep = e.path();
                if ep.is_dir() {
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

    let mut changed: Vec<String> = Vec::new();
    for f in &files {
        let src = match std::fs::read_to_string(f) {
            Ok(s) => s,
            Err(e) => {
                return Err(FmtError::Read {
                    path: f.display().to_string(),
                    source: e,
                });
            }
        };
        let style = match style_for(f) {
            Ok(s) => s,
            Err(e) => {
                return Err(FmtError::Style {
                    path: f.display().to_string(),
                    why: e,
                });
            }
        };
        let mode = if f.to_string_lossy().ends_with(".d.rut") {
            rut_ast::parser::Mode::Decl
        } else {
            rut_ast::parser::Mode::Impl
        };
        match rut_fmt::format(&src, mode, &style) {
            Ok(out) => {
                if out != src {
                    changed.push(f.display().to_string());
                    if !check {
                        if let Err(why) = readback(&out, mode) {
                            return Err(FmtError::Readback {
                                path: f.display().to_string(),
                                why,
                            });
                        }
                        if let Err(e) = std::fs::write(f, &out) {
                            return Err(FmtError::Write {
                                path: f.display().to_string(),
                                source: e,
                            });
                        }
                    }
                }
            }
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
        }
    }
    Ok(Report {
        files: files.len(),
        changed,
    })
}

/// The write door: rut fmt never writes what it cannot read back —
/// the formatted text is re-parsed and must come back clean before
/// anything lands on disk. `Err` is the refusal line's tail; the
/// caller labels it `fmt: <file>: ` and exits non-zero, so the file
/// stays untouched.
fn readback(out: &str, mode: rut_ast::parser::Mode) -> Result<(), &'static str> {
    let doc = rut_ast::parser::parse_with_recover(out.to_string(), mode);
    if doc.ast().is_clean() {
        Ok(())
    } else {
        Err("the formatted text does not parse clean")
    }
}

/// the style for a file: the nearest ancestor `rut.jsonc`'s `[style]`
/// block, parsed and validated by the fmt crate; no manifest → defaults
fn style_for(f: &Path) -> Result<rut_fmt::Style, String> {
    let mut dir = f.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    loop {
        let manifest = dir.join("rut.jsonc");
        if manifest.is_file() {
            let text = std::fs::read_to_string(&manifest).map_err(|e| e.to_string())?;
            let m = rut_driver::bundle::parse_manifest(&text).map_err(|e| e.to_string())?;
            return rut_fmt::style::from_manifest(&m.style);
        }
        if !dir.pop() {
            return Ok(rut_fmt::Style::default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::readback;
    use rut_ast::parser::Mode;

    /// law 5 at the door: a printer output that does not parse clean
    /// is refused — the caller exits non-zero before any write, so the
    /// file stays untouched. The bad shape is the plan's own founding
    /// bug: the bare struct-literal field access the paren lane must
    /// never emit again.
    #[test]
    fn the_write_door_refuses_what_does_not_read_back() {
        assert_eq!(
            readback("fn f() {\n    let x = P { a: 1 }.a;\n}\n", Mode::Impl),
            Err("the formatted text does not parse clean")
        );
        assert_eq!(readback("fn f() {}\n", Mode::Impl), Ok(()));
    }
}
