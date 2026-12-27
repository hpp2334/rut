//! Specifier modules — the file-is-the-module resolution. A package's
//! module set is the files its import edges REACH from `src/index.rut`
//! (nothing declares a module), and every cross-file name rides one
//! `from "<specifier>"`. This module is the PURE half of that law; its
//! public face is [`ModuleEdges`]:
//!
//! - [`ModuleEdges::name_of`] — THE module path → name law: the only
//!   function that maps a module path to a module name (`index.rut` →
//!   `""`, `a/b.rut` → `"a/b"`, `a/b/index.rut` → `"a/b"`).
//! - [`ModuleEdges::resolve`] / [`ModuleEdges::probes`] — the stem an
//!   own-package specifier names from a file, and the two module paths it
//!   probes (`{stem}.rut` first, `{stem}/index.rut` second; both
//!   present is the loud ambiguity).
//! - [`ModuleEdges::resolve_graph`] — the pure reachability walk the
//!   editor's dep walk rides: depth-first from the root file's own
//!   edges, every edge resolved through a caller-supplied
//!   lookup, each file visited once (the visited set answers a
//!   diamond). A private-import back edge reports G7 to the visitor —
//!   the loader refuses, the editor hints; a RE-export cycle is still
//!   the error it is today, refused by the compile.
//! - [`ModuleEdges::stage_children`] — the compile's recording door
//!   over the walk: parses the root and stages every reached file's
//!   [`ModuleSource`] row, turning a lookup miss into a recorded
//!   [`MidMiss`] row (the doors apply the policy; only a file import
//!   cycle and a failing read are an Err).
//!
//! No fs, no net, no `Path` — the crate purity law. The FS probes
//! live in the pack flow's walk; the source-zip reads in the driver's
//! staging lane, one crate up.

mod edges;

use std::collections::BTreeMap;

use rut_ir::Interner;

/// One module file of a package: its text and its module path — the
/// file's path relative to the package's `src/` shell (`index.rut`,
/// `a/b.rut`, `a/b/index.rut`). The module path IS the module's
/// identity; its name is [`ModuleEdges::name_of`] of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleSource {
    /// the file's text
    pub text: String,
    /// the module path — root-relative under `src/`
    pub module_path: String,
}

impl ModuleSource {
    /// The root row — the one constructor spelling the root's
    /// conventions: the module path `index.rut`.
    pub fn root(text: String) -> ModuleSource {
        ModuleSource {
            text,
            module_path: "index.rut".to_string(),
        }
    }
}

/// What the FS/archive lane answers for one import specifier's lookup
/// over the package's rows. The four cases ARE the diagnostics: found
/// (with the file's canonical identity for the visited set and its
/// module path — `{stem}.rut` or `{stem}/index.rut`), both module paths
/// present (the loud ambiguity), a directory without its barrel, and
/// nothing there at all.
pub enum SpecLookup {
    /// a file read; `canon` is its canonical identity (the visited
    /// set's alias-proof key — a symlinked alias repeats it) and
    /// `file` the found module path
    Found {
        text: String,
        canon: String,
        file: String,
    },
    /// both `{stem}.rut` and `{stem}/index.rut` exist — the spelling
    /// is ambiguous, named loudly
    Ambiguous,
    /// the directory exists but carries no `index.rut`
    NoIndexRut,
    /// nothing there under either module path
    Missing,
}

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

/// THE four sentences of the specifier table — the one home the
/// graph's `Head::Unresolved` and the loader's [`MidMiss`] both ask.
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

/// One recorded import miss — the row the ledger door receives (the
/// driver's mid-edit payload, spelled here so the resolver stays
/// program-free). The walk's ledger stores it; the doors render it.
pub struct MidMiss {
    /// the specifier that missed
    pub spec: String,
    /// the importing file's module path (`src/index.rut` shape)
    pub declaring: String,
    /// the expectation, in the refusal's own spelling
    pub expected: String,
}

/// The pure resolver: specifier probes, the reachability walk, and
/// the compile's recording door over it.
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

    /// The pure, source-free segments of [`ModuleEdges::name_of`] of a
    /// module path (`""` the root; `a/b.rut` and `a/b/index.rut` both
    /// `["a", "b"]`) — the registration renderer reads this.
    pub fn name_segments(module_path: &str) -> Vec<&str> {
        let p = module_path.strip_suffix(".rut").unwrap_or(module_path);
        let p = if p == "index" || p.is_empty() {
            ""
        } else if let Some(rest) = p.strip_suffix("/index") {
            rest
        } else {
            p
        };
        p.split('/').filter(|s| !s.is_empty()).collect()
    }

    /// The directory a relative specifier in `from_module_path` starts
    /// from — the importing FILE's directory (its module path up to the
    /// last `/`).
    pub fn spec_dir(from_module_path: &str) -> &str {
        edges::spec_dir(from_module_path)
    }

    /// The normalized stem an own-package specifier names from
    /// `from_module_path` — the segment walk the probes spell. `Err`
    /// carries the refusal: a bare name is a dependency, a `..` past
    /// the root escapes `src/`.
    pub fn resolve(from_module_path: &str, spec: &str) -> Result<String, SpecRefused> {
        edges::resolve(from_module_path, spec)
    }

    /// The two module paths a stem probes, in node order: the FILE first
    /// (`{stem}.rut`), the directory's barrel second
    /// (`{stem}/index.rut`). The empty stem IS the root row — never
    /// probed; [`ModuleEdges::probe_rows`] answers it as
    /// `index.rut` alone.
    pub fn probes(stem: &str) -> (String, String) {
        edges::probes(stem)
    }

    /// The module paths an own-package specifier probes from
    /// `from_module_path`, in node order — one entry for the root stem
    /// (`@` names `index.rut` directly), file-then-barrel otherwise.
    /// `Err` is the specifier's own refusal (bare, escaping).
    pub fn probe_rows(from_module_path: &str, spec: &str) -> Result<Vec<String>, SpecRefused> {
        edges::probe_rows(from_module_path, spec)
    }

    /// One parsed file's own-package edges, source order — the reachability
    /// walk's seeds (the specifier text beside its kind). THE shared door:
    /// the loader's staging lane and the editor's dep walk both read it,
    /// never a per-crate copy.
    pub fn own_edges(ast: &rut_ast::Ast) -> Vec<SpecEdge> {
        edges::own_edges_of(ast)
    }

    /// The pure reachability walk the editor's dep walk rides:
    /// depth-first from the root file's own edges (`root_specs` — the
    /// seeds [`ModuleEdges::own_edges`] spells), every edge resolved
    /// through `read` (the caller probes
    /// [`ModuleEdges::probe_rows`] and answers [`SpecLookup`]), each
    /// file visited once — the visited set answers a diamond. `visit`
    /// sees each outcome and answers the found file's OWN seeds and
    /// whether to keep walking; a private-import back edge arrives as
    /// [`SpecEdge::Cycle`] (G7) and the walk carries on — the doors
    /// apply the policy. The only `Err` is a failing `read`.
    pub fn resolve_graph(
        root_specs: Vec<SpecEdge>,
        read: &mut dyn FnMut(&str, &str) -> Result<SpecLookup, String>,
        visit: &mut dyn FnMut(SpecEdge) -> (Vec<SpecEdge>, bool),
    ) -> Result<(), String> {
        edges::resolve_graph(root_specs, read, visit)
    }

    /// The compile's recording door over the walk: parse `root_text`,
    /// stage every file its own-package import edges reach through
    /// `read` — a lookup miss is recorded through `miss` and stages
    /// childless; nothing is an `Err` but a failing read. Answers the
    /// staged rows keyed by module path.
    pub fn stage_children(
        root_text: &str,
        root_canon: &str,
        names: &mut Interner,
        read: &mut dyn FnMut(&str, &str) -> Result<SpecLookup, String>,
        miss: &mut dyn FnMut(MidMiss),
    ) -> Result<BTreeMap<String, ModuleSource>, String> {
        edges::stage_children(root_text, root_canon, names, read, miss)
    }
}

pub use edges::SpecEdge;
