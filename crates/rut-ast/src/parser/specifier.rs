//! The import specifier — the one spelling check (`spec_kind`) and
//! the four shapes it answers, asked by the grammar and by any tool
//! that offers or resolves a specifier.

/// The four shapes an import specifier may spell (the specifier law).
/// `Root`/`FromRoot` are the package's own `src/` (`@`, `@/a/b`),
/// `Relative` runs from the IMPORTING FILE's directory (`./a`,
/// `../a/c`), `Bare` names a dependency's barrel (`ink`, `builtin`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecKind {
    /// `@` — the package root's barrel (`src/index.rut`)
    Root,
    /// `@/a/b/c` — a path under the package's `src/`
    FromRoot,
    /// `./a`, `../a/c`, `./`, `../` — from the importing file's
    /// directory
    Relative,
    /// `ink`, `builtin` — a dependency's barrel (its `src/index.rut`)
    Bare,
}

const SPEC_HELP: &str =
    "an import specifier is `@/a/b`, `./a/b`, `../a/b` or a dependency's name (`ink`, `builtin`)";

/// Validate an import specifier's DECODED text — the one spelling
/// check, asked by the grammar (at the literal, P8) and by any tool
/// that offers or resolves one. Segments are `[A-Za-z0-9_]+` (`..`
/// only inside the `.` family — the `@` family cannot climb).
pub fn spec_kind(text: &str) -> Result<SpecKind, &'static str> {
    if let Some(rest) = text.strip_prefix('@') {
        // the package's own `src/`: `@` (or `@/`) names the root
        // barrel, `@/a/b` descends; `..` belongs to the `.` family
        // only — a `@`-family `..` is a specifier-format error
        check_spec_segs(rest, false)?;
        return Ok(if rest.is_empty() {
            SpecKind::Root
        } else {
            SpecKind::FromRoot
        });
    }
    if text == "./" || text == "../" {
        return Ok(SpecKind::Relative);
    }
    if let Some(rest) = text.strip_prefix("./") {
        check_spec_segs(rest, true)?;
        return Ok(SpecKind::Relative);
    }
    if let Some(rest) = text.strip_prefix("../") {
        check_spec_segs(rest, true)?;
        return Ok(SpecKind::Relative);
    }
    // a bare name — a dependency's barrel
    if is_dep_name(text) {
        return Ok(SpecKind::Bare);
    }
    Err(SPEC_HELP)
}

/// the segment run after a `@`/`./`/`../` prefix — empty segments
/// (`@/`, a trailing `/`) are the directory's own barrel; `..` climbs
/// in the `.` family only (`allow_dotdot`) — a `@`-family `..` is
/// refused as a specifier-format error
fn check_spec_segs(rest: &str, allow_dotdot: bool) -> Result<(), &'static str> {
    for seg in rest.split('/') {
        if seg.is_empty() {
            continue;
        }
        if seg == ".." {
            if allow_dotdot {
                continue;
            }
            return Err(SPEC_HELP);
        }
        if !seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err(SPEC_HELP);
        }
    }
    Ok(())
}

/// a dependency's name — the identifier shape (`ink`, `builtin`)
fn is_dep_name(s: &str) -> bool {
    let mut ch = s.chars();
    match ch.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}
