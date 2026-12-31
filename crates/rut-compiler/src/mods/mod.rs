//! Specifier modules — the file-is-the-module resolution's PURE language
//! law. The package model owns source discovery/staging (parsed docs in,
//! parsed docs out); this module keeps only the specifier arithmetic:
//!
//! - [`ModuleEdges::name_of`] — THE module path → name law: the only
//!   function that maps a module path to a module name (`index.rut` →
//!   `""`, `a/b.rut` → `"a/b"`, `a/b/index.rut` → `"a/b"`).
//! - [`ModuleEdges::resolve`] / [`ModuleEdges::probe_rows`] — the stem an
//!   own-package specifier names from a file, and the two module paths it
//!   probes (`{stem}.rut` first, `{stem}/index.rut` second; both
//!   present is the loud ambiguity).
//! - [`SpecRefused`] / [`refusal_msg`] — the refusal vocabulary and the
//!   four sentences of the specifier table.
//!
//! No fs, no net, no `Path`, no parser — the crate purity law. The FS
//! probes and the loader's staging live in rut-driver's package model.

mod edges;

/// Why an own-package specifier refused to resolve to a row — the
/// four sentences of the specifier table's fork ([`refusal_msg`] is
/// the one home of the words).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpecRefused {
    /// a bare specifier names a dependency — never a file of this
    /// package
    Bare,
    /// the specifier climbs out of `src/` (a `..` past the root)
    Escapes,
    /// both module paths exist
    Ambiguous,
    /// the directory exists without its barrel
    NoIndexRut,
    /// nothing there under either module path
    Missing,
}

/// THE four sentences of the specifier table — the one home the graph's
/// `Head::Unresolved` and the loader's miss row both ask.
pub fn refusal_msg(spec: &str, stem: &str, why: SpecRefused) -> String {
    match why {
        SpecRefused::Bare => format!(
            "`{spec}` names a dependency — a bare specifier is a dependency's barrel, never a file"
        ),
        SpecRefused::Escapes => {
            format!("`{spec}` leaves the package's `src/` — a dependency is imported by its name")
        }
        SpecRefused::Ambiguous => format!(
            "both `{stem}.rut` and `{stem}/index.rut` exist; the spelling is ambiguous — keep one"
        ),
        SpecRefused::NoIndexRut => format!("`{stem}/` has no `index.rut`"),
        SpecRefused::Missing => {
            format!("no `{stem}.rut` or `{stem}/index.rut` resolves `{spec}`")
        }
    }
}

/// The pure resolver: specifier probes and the module path → name law.
pub struct ModuleEdges;

impl ModuleEdges {
    /// THE module path → name law — the only function that maps a
    /// module path to a module name: strip `.rut`, then a trailing
    /// `/index`; `index.rut` → `""`.
    pub fn name_of(module_path: &str) -> String {
        let stem = module_path.strip_suffix(".rut").unwrap_or(module_path);
        if stem == "index" {
            return String::new();
        }
        stem.strip_suffix("/index").unwrap_or(stem).to_string()
    }

    /// The normalized stem an own-package specifier names from
    /// `from_module_path` — the segment walk the probes spell. `Err`
    /// carries the refusal: a bare name is a dependency, a `..` past
    /// the root escapes `src/`.
    pub fn resolve(from_module_path: &str, spec: &str) -> Result<String, SpecRefused> {
        edges::resolve(from_module_path, spec)
    }

    /// The module paths an own-package specifier probes from
    /// `from_module_path`, in node order — one entry for the root stem
    /// (`@` names `index.rut` directly), file-then-barrel otherwise.
    /// `Err` is the specifier's own refusal (bare, escaping).
    pub fn probe_rows(from_module_path: &str, spec: &str) -> Result<Vec<String>, SpecRefused> {
        edges::probe_rows(from_module_path, spec)
    }
}
