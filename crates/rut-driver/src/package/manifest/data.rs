//! The manifest DATA — the structural form every producer stamps: the
//! walk's `rut.jsonc` read, a bundle group's in-archive manifest, a hand
//! pkg's builder stamp. The dep tables (`deps`, `dev-deps`) are read off
//! it, never off pkg fields.

use std::collections::BTreeMap;

pub use rut_abi::provider::ProviderKind;

use super::version::{Version, VersionRequest};

/// One manifest-declared provider row (`host.providers[]`). Artifact rows
/// (`wasi`/`native`/`web-wasm`) carry `target`/`artifact`/`imports`; the
/// in-process Rust host row (`kind: "rust"`) has the exact closed shape
/// `{ "kind": "rust", "abi": 1 }` and leaves `target`/`artifact`/`imports`
/// empty.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderDecl {
    pub kind: ProviderKind,
    pub target: String,
    pub artifact: String,
    pub abi: u32,
    pub imports: Vec<String>,
}

impl ProviderDecl {
    /// The canonical in-process Rust host declaration
    /// `{ "kind": "rust", "abi": 1 }` — no artifact, target, or imports.
    pub fn rust() -> ProviderDecl {
        ProviderDecl {
            kind: ProviderKind::Rust,
            target: String::new(),
            artifact: String::new(),
            abi: rut_abi::provider::RUST_PROVIDER_ABI,
            imports: Vec::new(),
        }
    }
}

impl Default for ProviderDecl {
    fn default() -> Self {
        ProviderDecl {
            kind: ProviderKind::Wasi,
            target: String::new(),
            artifact: String::new(),
            abi: 1,
            imports: Vec::new(),
        }
    }
}

/// The manifest `host` table — only `providers` is defined.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostProviders {
    pub providers: Vec<ProviderDecl>,
}

/// The `builtin` table — the engine capabilities' participation
/// contract, two ends and ONE spelling: `builtin: { reflect: true }`
/// means "this pkg participates in the `reflect` capability". For the
/// provider (the engine core) the module named by the key IS the
/// gated surface — the engine's own manifest declares which of its
/// modules are gated; for a taker, the line grants the import right
/// (`use builtin::reflect::..`). The declaration does not travel —
/// being reflected *by* a pkg is not using reflect. `reflect`
/// (default false) gates `builtin::reflect`: the reflection surface
/// reads the linked program's whole table, so a pkg declares the
/// capability explicitly (one manifest diff, reviewable); the
/// undeclared spelling is the name-resolution miss. Source-compile
/// only — never the wire (a compiled artifact already carries the
/// calls).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Builtin {
    /// `builtin: { reflect: true }` — the pkg may `use builtin::reflect::..`
    pub reflect: bool,
}

impl Builtin {
    /// The full key set the grammar carries — the data half's
    /// enumeration, once (the grammar half's `walk_builtin` arms are
    /// its mirror; a second key grows both together).
    pub const ALL_KEYS: &[&str] = &["reflect"];

    /// Does this manifest declare the capability `key`?
    pub fn declares(&self, key: &str) -> bool {
        match key {
            "reflect" => self.reflect,
            _ => false,
        }
    }

    /// The keys this manifest spells true — [`Builtin::ALL_KEYS`]
    /// filtered by [`Builtin::declares`], derived, never stored.
    pub fn declared_keys(&self) -> Vec<&'static str> {
        Self::ALL_KEYS
            .iter()
            .copied()
            .filter(|k| self.declares(k))
            .collect()
    }
}

/// One dep table descriptor: exactly one source — `path` (a directory),
/// `url` (a remote source zip ending `.zip`), or `version` (a parsed
/// registry request). The grammar enforces the one-source law; `Manifest::lib`
/// builds presence-only descriptors (all fields absent).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DepDescriptor {
    pub path: Option<String>,
    pub url: Option<String>,
    pub version: Option<VersionRequest>,
}

impl DepDescriptor {
    /// The path source, if this row is a directory row.
    pub fn path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    /// The url source, if this row is a remote source-zip row.
    pub fn url(&self) -> Option<&str> {
        self.url.as_deref()
    }

    /// The parsed registry request, if this row is a registry row.
    pub fn version(&self) -> Option<&VersionRequest> {
        self.version.as_ref()
    }

    /// Is this the presence-only descriptor (no source set)?
    pub fn is_empty(&self) -> bool {
        self.path.is_none() && self.url.is_none() && self.version.is_none()
    }

    /// Internal raw-field read kept for the source-zip transport's
    /// descriptor checks (`path`/`url` only — version rows never carry a
    /// raw string).
    pub(crate) fn get(&self, key: &str) -> Option<&String> {
        match key {
            "path" => self.path.as_ref(),
            "url" => self.url.as_ref(),
            _ => None,
        }
    }

    /// Number of set descriptor fields.
    pub(crate) fn len(&self) -> usize {
        usize::from(self.path.is_some())
            + usize::from(self.url.is_some())
            + usize::from(self.version.is_some())
    }
}

/// A parsed manifest — either a module manifest (`name`) or a
/// consumer manifest (`deps`), or both.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manifest {
    pub name: Option<String>,
    /// `version` — the package release version: a parsed strict canonical
    /// `x.y.z`. Absent on local-only packages; required by `rut publish`.
    pub version: Option<Version>,
    /// `registry` — the one registry origin this manifest's dependency
    /// descriptors resolve against: canonical `http(s)://host[:port]`
    /// with no path, query, fragment, or trailing slash. Optional on
    /// its own; required when any `deps` row carries a `version`
    /// descriptor.
    pub registry: Option<String>,
    /// `deps` — exact specifier → descriptor: exactly one source key,
    /// `path` (a directory), `url` (a remote source zip — the url's
    /// path must end `.zip`), or `version` (a registry package request
    /// — `x.y.z`, `x.y`, `x`, or `latest`; requires top-level
    /// `registry`). The old `sha256` pin key is retired from
    /// the grammar (pins live in `rut.lock`): the grammar refuses it.
    /// Kept for the host to resolve; the run does not read the
    /// filesystem or the network.
    pub deps: BTreeMap<String, DepDescriptor>,
    /// `dev-deps` — loaded ONLY when building/testing
    /// the pkg itself (the program root), never in a consumer's world.
    /// Descriptors: `path` (string) — nothing else (dev presence is
    /// name-based at the root).
    pub dev_deps: BTreeMap<String, DepDescriptor>,
    /// `style` — the pkg's formatter knobs (the rut-fmt batch): flat
    /// `"key": "value"` rows read by the fmt crate's consumer, which
    /// validates the keys and parses the values (the manifest layer
    /// stays schema-free like the deps tables). Unknown keys are
    /// ignored (the forward-compat rule); unknown VALUES trip the
    /// formatter tool, never the loader.
    pub style: BTreeMap<String, String>,
    /// `builtin` — the manifest-declared engine capabilities
    /// ([`Builtin`]; absent table ⇒ every flag false)
    pub builtin: Builtin,
    /// `host` — package-local provider artifact declarations.
    pub host: HostProviders,
}

impl Manifest {
    /// The structural constructor for hand worlds (tests, examples,
    /// hosts building a world in memory): a manifest named `name`
    /// whose `deps` table carries one PRESENCE-ONLY row per entry of
    /// `deps` — an empty descriptor. This bypasses the json
    /// grammar, so the empty descriptor is legal HERE only: `rut.jsonc` text
    /// still refuses a pathless descriptor (the grammar's own law,
    /// untouched). The row says "this pkg declares that head" —
    /// nothing more; a walked dep's rows keep their source
    /// descriptors.
    pub fn lib(name: &str, deps: &[&str]) -> Manifest {
        Manifest {
            name: Some(name.to_string()),
            deps: deps
                .iter()
                .map(|d| (d.to_string(), DepDescriptor::default()))
                .collect(),
            ..Default::default()
        }
    }
}
