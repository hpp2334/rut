//! The manifest DATA — the pure half of the manifest grammar. A
//! parsed manifest ([`Manifest`]) is the STRUCTURAL form every
//! producer stamps: the walk's `rut.jsonc` read, a bundle group's
//! in-archive manifest, a hand pkg's builder stamp. The dep tables
//! (`deps`, `dev-deps`) are read off it, never off pkg fields.
//!
//! This module is the types: [`Builtin`], [`Manifest`],
//! [`ManifestError`], and the bare-name law ([`valid_spec`]). They
//! live in the compiler because the staged rows ([`crate::Mounted`])
//! carry them and the mount table reads the dep tables off them. The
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
//! Strict keys are exactly `name`, `deps`, `dev-deps`, `style`,
//! `builtin` — there is one package kind and one root: the body is
//! `src/mod.rut` beside the manifest (the package's root module), its
//! `mod` declarations mount the child tree, and a `host fn` row rides
//! any package's module tree. The retired `type`/`entry` keys refuse
//! loudly at the grammar (rut-driver's walk), never a silent ignore.
//!
//! A consumer mounts modules by exact name → directory:
//!
//! ```json
//! { "deps": { "gen": { "path": "dep/gen" } } }
//! ```
//!
//! Resolution is exact and single-step: a use path resolves only if a
//! module with that `name` is mounted — nothing is derived. Package
//! names are bare `[a-zA-Z0-9_]+` identifiers; a miss points at the
//! consumer manifest (the `deps` object).

use std::collections::BTreeMap;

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
    /// `deps` — exact specifier → descriptor: exactly one source key,
    /// `path` (a directory) or `url` (a remote source zip — the url's
    /// path must end `.zip`). The old `sha256` pin key is retired from
    /// the grammar (pins live in `rut.lock`): the grammar refuses it.
    /// Kept for the host to resolve; the run does not read the
    /// filesystem or the network.
    pub deps: BTreeMap<String, BTreeMap<String, String>>,
    /// `dev-deps` — mounted ONLY when building/testing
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
pub struct ManifestError(pub String);

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ManifestError {}

/// A bare package name: `[a-zA-Z0-9_]+`, non-empty. The same charset
/// governs manifest `name` values and dep-table keys.
pub fn valid_spec(spec: &str) -> bool {
    !spec.is_empty() && spec.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}
