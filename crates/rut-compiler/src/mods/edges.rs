//! The pure specifier resolver: module path → name, a specifier's stem and
//! its probe rows. No fs, no net, no `Path`, and no source parsing here —
//! the loader's discovery/staging lives in the package model.

use rut_ast::parser::{spec_kind, SpecKind};

use super::SpecRefused;

/// The normalized stem an own-package specifier names from
/// `from_module_path`. The `@` family starts at the package root; the `./`/
/// `../` family at the importing file's directory, a `..` popping one
/// segment — a pop past the root refuses (Escapes). A bare name is a
/// dependency's barrel, never a file of this package (Bare).
pub(crate) fn resolve(from_module_path: &str, spec: &str) -> Result<String, SpecRefused> {
    let Ok(kind) = spec_kind(spec) else {
        // the grammar refuses a malformed spelling at the literal
        // (P8); the resolver's only caller with an odd text is the
        // completion lane offering a prefix — the escape sentence is
        // the honest fork
        return Err(SpecRefused::Escapes);
    };
    match kind {
        SpecKind::Bare => Err(SpecRefused::Bare),
        SpecKind::Root | SpecKind::FromRoot => {
            let rest = spec.strip_prefix('@').unwrap_or("");
            let rest = rest.strip_prefix('/').unwrap_or(rest);
            join_from("", rest)
        }
        SpecKind::Relative => {
            // the whole specifier from the importing file's directory:
            // `./` stays here, a leading `../` run pops segments (a pop
            // past the root refuses)
            let dir = from_module_path
                .rsplit_once('/')
                .map(|(dir, _)| dir)
                .unwrap_or("");
            join_from(dir, spec)
        }
    }
}

/// the segment walk: `base`'s segments, then `rest`'s — each `..`
/// pops one, a pop past `base`'s own root refuses. Empty segments
/// (`@/`, a trailing `/`) name the directory's own barrel and join
/// nothing.
fn join_from(base: &str, rest: &str) -> Result<String, SpecRefused> {
    let mut parts: Vec<&str> = if base.is_empty() {
        Vec::new()
    } else {
        base.split('/').collect()
    };
    for seg in rest.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            if parts.pop().is_none() {
                return Err(SpecRefused::Escapes);
            }
            continue;
        }
        parts.push(seg);
    }
    Ok(parts.join("/"))
}

/// The module paths an own-package specifier probes from
/// `from_module_path`, in node order — the empty stem (the `@` root)
/// is the root row, `index.rut`, probed alone.
pub(crate) fn probe_rows(from_module_path: &str, spec: &str) -> Result<Vec<String>, SpecRefused> {
    let stem = resolve(from_module_path, spec)?;
    Ok(rows_of_stem(&stem))
}

/// the module paths a stem probes — the root row alone, else
/// file-then-barrel
fn rows_of_stem(stem: &str) -> Vec<String> {
    if stem.is_empty() {
        vec!["index.rut".to_string()]
    } else {
        vec![format!("{stem}.rut"), format!("{stem}/index.rut")]
    }
}
