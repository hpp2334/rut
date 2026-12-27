//! Package identity and file identity — the world facts the
//! import-graph gates read. [`matches_pkg`] decides which world files
//! speak for a package name (the FLAT sweeps' question — never a
//! mod-tree lookup's, which keys on the stamp); the file-identity key
//! the store maps origins through lives with the store itself
//! (`world::file_key`); [`import_map`] is the document's imported
//! (name, specifier) set (the
//! auto-import tier's dedup and typeDefinition's computed-head gate —
//! the file-scope lanes answer through the file scope instead).

use std::collections::HashMap;

use crate::world::File;

/// does this file speak for `pkg`? — the explicit manifest module
/// name FIRST (`Stamp::package`, the dep/prelude file's `Some`); on
/// `None` the old derivation verbatim: exact origin, a path segment
/// named `pkg` (…/gadgets/gadgets.rut), or the file stem
/// (…/gadgets/lib.rut for pkg `gadgets`). This is the FLAT sweeps'
/// question ("which unnamed files answer for this package name") —
/// never a mod-tree lookup's: a package-scoped module lookup keys on
/// the stamp ([`crate::resolve::mods::matches_mod`]), so an unstamped
/// file cannot land a package's root because its path happens to name
/// the package.
pub fn matches_pkg(f: &File, pkg: &str) -> bool {
    if let Some(m) = &f.stamp.package {
        return m == pkg;
    }
    let hay = f.stamp.src_path.as_deref().unwrap_or(&f.stamp.origin);
    if hay == pkg {
        return true;
    }
    hay.split(['/', '\\'])
        .any(|seg| seg.strip_suffix(".rut").unwrap_or(seg) == pkg)
}

/// a module const crosses NO ordinary package surface — the compiler's
/// own law (`program.rs`: "a module const does not cross package
/// surfaces; it binds only inside its own package") — the offer tiers'
/// gate: only a file of the ASKING file's own package answers a let.
/// The `Option<String>` stamp comparison: an unowned asking file keeps
/// only unowned rows. THE SURVIVING CROSSING the compiler itself
/// spells: the CORE package's declared `public const` is its import-gated
/// surface (`import { PI } from "builtin"` — law 3). Probed live under
/// the store guard: an ordinary pkg's module const import errors
/// naming the law above.
pub fn same_pkg(asking: Option<&str>, f: &File) -> bool {
    f.stamp.package.as_deref() == Some(rut_driver::BUILTIN_PKG)
        || f.stamp.package.as_deref() == asking
}

/// the document's import map: imported name id -> its edge's
/// SPECIFIER — the (name, specifier) set shape the auto-import tier
/// dedups against (and typeDefinition's computed-head gate restricts
/// by; the bare/type tiers offer through the file scope's own resolve,
/// `import_bound_scope`). An import names its locally-bound rows:
/// every entry is an explicit row beside the edge it rode, and an
/// already-imported name is imported. The keys are the rows' interner
/// ids (the ids compare — the same spelling in any file is one id).
pub(crate) fn import_map(doc: &File) -> HashMap<rut_ast::IdentId, String> {
    doc.imports()
        .into_iter()
        .map(|u| (u.ident(), u.spec().to_string()))
        .collect()
}
