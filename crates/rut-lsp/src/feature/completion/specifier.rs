//! The specifier completion slot — the candidates the world's stamped
//! records offer behind `import { .. } from "⏐"`. The candidates come
//! off the world's stamps (the loader's child spellings, the mount
//! law's one home is `ModuleEdges`): a file `x.rut` and a directory
//! holding `index.rut` both offer `x` — offered ONCE, the analysis
//! reporting the ambiguity (the R2 sentence the walk and the compile
//! name) — plus the direct deps and `builtin` for a bare prefix.

use crate::resolve::mods::own_module_names;
use crate::world::{FileId, World};

/// one specifier candidate — the label (what the slot inserts) and
/// the detail line
pub(crate) struct SpecCandidate {
    /// the specifier to insert: `@/a/b` (an own record), or the bare
    /// dep name
    pub spec: String,
    pub detail: String,
}

/// the specifier slot's answer — the world's stamped records for the
/// open document's own package (the `@/` spellings, the root barrel
/// `@` first), plus the direct deps and `builtin` when the typed
/// prefix is bare. An ambiguous stem (both `{name}.rut` and
/// `{name}/index.rut` stamped) offers ONCE, its detail naming the
/// R2 sentence.
pub(crate) fn specifier_candidates(
    w: &World,
    file: FileId,
    prefix: &str,
    direct_deps: &std::collections::HashSet<String>,
) -> Vec<SpecCandidate> {
    let doc = w.file(file);
    let mut out: Vec<SpecCandidate> = Vec::new();
    // the prefix's family: `@`/`.` spellings offer the own records, a
    // bare (or empty) prefix adds the deps and the prelude
    let bare_prefix = prefix.is_empty() || is_bare_prefix(prefix);
    if prefix.is_empty() || prefix.starts_with('@') || prefix.starts_with('.') {
        // the doc's own package's records — the `@/` spellings
        let pkg = doc.stamp.package.as_deref();
        for (stem, ambiguous) in own_module_names(w, file) {
            let spec = format!("@/{stem}");
            if !prefix.is_empty() && !spec.starts_with(prefix) && !stem.starts_with(prefix) {
                continue;
            }
            let detail = if ambiguous {
                let pkg_label = pkg.unwrap_or("");
                format!("rut: {pkg_label} — both {stem}.rut and {stem}/index.rut exist; keep one")
            } else {
                format!("{spec} — own package")
            };
            out.push(SpecCandidate { spec, detail });
        }
        // the root barrel spells `@`
        if prefix.is_empty() || "@".starts_with(prefix) {
            out.push(SpecCandidate {
                spec: "@".to_string(),
                detail: "@ — the package root's barrel".to_string(),
            });
        }
    }
    if bare_prefix {
        // the direct deps + `builtin` — the bare spellings
        let mut deps: Vec<&String> = direct_deps.iter().collect();
        deps.sort();
        for dep in &deps {
            if !prefix.is_empty() && !dep.starts_with(prefix) {
                continue;
            }
            out.push(SpecCandidate {
                spec: (*dep).clone(),
                detail: format!("{dep} — dependency"),
            });
        }
        let builtin = rut_driver::BUILTIN_PKG;
        if (prefix.is_empty() || builtin.starts_with(prefix))
            && !deps.iter().any(|d| d.as_str() == builtin)
        {
            out.push(SpecCandidate {
                spec: builtin.to_string(),
                detail: format!("{builtin} — the prelude"),
            });
        }
    }
    out
}

/// is the typed prefix a bare-name prefix so far? (identifier
/// characters only — `./` and `@/` spellings never ride the dep lane)
fn is_bare_prefix(prefix: &str) -> bool {
    if prefix.starts_with('@') || prefix.starts_with('.') {
        return false;
    }
    prefix
        .chars()
        .all(|c| c == '_' || c.is_ascii_alphanumeric())
}
