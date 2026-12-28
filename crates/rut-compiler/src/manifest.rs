//! The manifest DATA — the pure half of the manifest grammar. A
//! parsed manifest ([`Manifest`]) is the STRUCTURAL form every
//! producer stamps: the walk's `rut.jsonc` read, a bundle group's
//! in-archive manifest, a hand pkg's builder stamp. The dep tables
//! (`deps`, `dev-deps`) are read off it, never off pkg fields.
//!
//! This module is the types: [`Builtin`], [`Manifest`],
//! [`ManifestError`], and the bare-name law ([`valid_pkg_name`]). They
//! live in the compiler because the staged rows ([`crate::StagedPkg`])
//! carry them and the package table reads the dep tables off them. The
//! TEXT half — the JSONC grammar, `parse_manifest` — needs serde_json
//! and stays in rut-driver's `bundle::manifest` (one grammar, every
//! lane; this module stays schema-free data it parses into).
//!
//! **One directory is one module.** Its manifest names the exact
//! package it answers to:
//!
//! ```json
//! {
//!   "name": "calc"
//! }
//! ```
//!
//! Strict keys are exactly `name`, `version`, `registry`, `deps`,
//! `dev-deps`, `style`, `builtin` — there is one package kind and one
//! root: the body is `src/index.rut` beside the manifest (the package's
//! root module), its `mod` declarations stage the child tree, and a
//! `host fn` row rides any package's module tree. The retired
//! `type`/`entry` keys refuse loudly at the grammar (rut-driver's
//! walk), never a silent ignore.
//!
//! A consumer loads modules by exact name → directory:
//!
//! ```json
//! { "deps": { "gen": { "path": "dep/gen" } } }
//! ```
//!
//! Resolution is exact and single-step: a use path resolves only if a
//! module with that `name` is loaded — nothing is derived. Package
//! names are bare `[a-zA-Z0-9_]+` identifiers; a miss points at the
//! consumer manifest (the `deps` object).

use std::collections::BTreeMap;

pub use rut_abi::provider::ProviderKind;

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

/// A parsed manifest — either a module manifest (`name`) or a
/// consumer manifest (`deps`), or both.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manifest {
    pub name: Option<String>,
    /// `version` — the package release version: strict canonical `x.y.z`
    /// (three non-negative decimal integers in `0..=4294967295`, no
    /// leading zeros). Absent on local-only packages; required by
    /// `rut publish`.
    pub version: Option<String>,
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
    pub deps: BTreeMap<String, BTreeMap<String, String>>,
    /// `dev-deps` — loaded ONLY when building/testing
    /// the pkg itself (the program root), never in a consumer's world.
    /// Descriptors: `path` (string) — nothing else (dev presence is
    /// name-based at the root).
    pub dev_deps: BTreeMap<String, BTreeMap<String, String>>,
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
    /// `deps` — an empty descriptor map. This bypasses the json
    /// grammar, so the empty map is legal HERE only: `rut.jsonc` text
    /// still refuses a pathless descriptor (the grammar's own law,
    /// untouched). The row says "this pkg declares that head" —
    /// nothing more; a walked dep's rows keep their source
    /// descriptors.
    pub fn lib(name: &str, deps: &[&str]) -> Manifest {
        Manifest {
            name: Some(name.to_string()),
            deps: deps
                .iter()
                .map(|d| (d.to_string(), BTreeMap::new()))
                .collect(),
            ..Default::default()
        }
    }
}

/// A malformed manifest — a load error, never a runtime trap. The
/// message IS the diagnostic (the grammar's own wording rides inside).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestError(String);

impl ManifestError {
    /// Build a manifest error from its diagnostic text.
    pub fn new(msg: impl Into<String>) -> ManifestError {
        ManifestError(msg.into())
    }
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ManifestError {}

/// A bare package name: `[a-zA-Z0-9_]+`, non-empty. The same charset
/// governs manifest `name` values and dep-table keys.
pub fn valid_pkg_name(spec: &str) -> bool {
    !spec.is_empty() && spec.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A strict canonical release version: exactly `x.y.z`, three
/// non-negative decimal integers in `0..=4294967295` with no leading
/// zeros (the registry's version grammar).
pub fn valid_version(version: &str) -> bool {
    let mut parts = version.split('.');
    let (Some(major), Some(minor), Some(patch), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    valid_version_component(major)
        && valid_version_component(minor)
        && valid_version_component(patch)
}

/// A manifest dependency version request: exact `x.y.z`, partial `x.y`
/// or `x`, or `latest`. Numeric canonical components only (no leading
/// zeros), no ranges, prefixes, prereleases, or build metadata.
pub fn valid_version_request(request: &str) -> bool {
    if request == "latest" {
        return true;
    }
    let parts: Vec<&str> = request.split('.').collect();
    (1..=3).contains(&parts.len()) && parts.iter().all(|p| valid_version_component(p))
}

/// Does an exact release version satisfy a requested `x.y.z` / `x.y` /
/// `x` / `latest` alias? Both inputs must already be canonical.
pub fn version_satisfies(request: &str, exact: &str) -> bool {
    if !valid_version(exact) || !valid_version_request(request) {
        return false;
    }
    if request == "latest" {
        return true;
    }
    let req: Vec<&str> = request.split('.').collect();
    let have: Vec<&str> = exact.split('.').collect();
    req.iter().zip(have.iter()).all(|(r, h)| r == h)
}

/// A canonical registry / package origin: `http(s)://host[:port]` with
/// no path, query, fragment, userinfo, or trailing slash.
pub fn valid_registry_origin(origin: &str) -> bool {
    let authority = match origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"))
    {
        Some(authority) => authority,
        None => return false,
    };
    if authority.is_empty()
        || authority.contains(['/', '?', '#', '@'])
        || authority
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
    {
        return false;
    }
    match authority.rsplit_once(':') {
        Some((host, port)) => {
            !host.is_empty()
                && !port.is_empty()
                && port.bytes().all(|b| b.is_ascii_digit())
                && port.parse::<u16>().is_ok()
        }
        None => true,
    }
}

/// The `scheme://host[:port]` origin of an http(s) URL, if any — the
/// comparison key the locked registry constraint lane uses (a lock
/// row's canonical URL must belong to the manifest's declared registry
/// origin).
pub fn url_origin(url: &str) -> Option<&str> {
    let scheme_end = url.find("://")?;
    let scheme = &url[..scheme_end];
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority_start = scheme_end + 3;
    let rest = &url[authority_start..];
    let authority_len = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    if authority_len == 0 {
        return None;
    }
    Some(&url[..authority_start + authority_len])
}

fn valid_version_component(part: &str) -> bool {
    if part.is_empty() || part.len() > 10 {
        return false;
    }
    if part.len() > 1 && part.starts_with('0') {
        return false;
    }
    part.bytes().all(|b| b.is_ascii_digit()) && part.parse::<u32>().is_ok()
}
