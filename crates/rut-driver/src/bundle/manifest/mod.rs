//! The manifest grammar — a module manifest (`name`, `type`, +
//! `entry`) or a consumer manifest (`deps`, `dev-deps`), or both,
//! parsed into [`Manifest`].
//!
//! **One directory is one module.** Its manifest names the exact
//! package it answers to and how to reach its surface:
//!
//! ```json
//! {
//!   "name": "calc",
//!   "type": "host",
//!   "entry": { "type": "./calc.d.rut" }
//! }
//! ```
//!
//! (`entry.type` is the surface — the ONLY entry key left. On a host
//! pkg it is OPTIONAL: `mod.d.rut` beside the manifest is the
//! auto-discovered default root, lib-parity with a body's `mod.rut`,
//! and a spelled `entry.type` still wins. The body is `mod.rut` beside
//! the manifest, the package's root module; its `mod` declarations
//! mount the child tree. The repealed `entry.lib` / `entry.libs` keys
//! refuse loudly everywhere, naming the fix — no lane grandfathered.)
//!
//! The declared kind: `"type": "lib"` (the default) is the ordinary
//! source package; `"type": "host"` is a pure declaration surface the
//! embedding Rust binds at run time — a host pkg SPELLS itself, the
//! kind is never inferred.
//!
//! A consumer mounts modules by exact name → directory:
//!
//! ```json
//! { "deps": { "gen": { "path": "dep/gen" } } }
//! ```
//!
//! or by url — a remote artifact fetched over http(s), routed by the
//! url's own extension (`.zip` unpacks a source-zip transport — the
//! lane the std set ships; anything else loads as a compiled
//! `.rutbundle`):
//!
//! ```json
//! { "deps": { "gen": { "url": "https://example.com/gen.zip" } } }
//! ```
//!
//! The url row carries NO pin: the old `sha256` key is RETIRED — pins
//! live in `rut.lock` beside the walk root's manifest (written by
//! `rut install`). The grammar refuses the key loudly, naming the fix.
//! The same loud refusal governs the retired `consts` table; the ONE
//! exception is the bundle wire pair itself (`format`/
//! `format_version`), which is legal-optional on the ONE grammar — the
//! packer stamps it into every packed manifest and the bundle reader
//! gates on it (a directory manifest carrying the pair is unusual but
//! harmless and legal).
//!
//! Resolution is exact and single-step: a use path resolves only if a
//! module with that `name` is mounted — nothing is derived. Package
//! names are bare `[a-zA-Z0-9_]+` identifiers; a miss points at the
//! consumer manifest (the `deps` object).
//!
//! The dep kinds: `deps` is today's transitively-mounted table;
//! `dev-deps` mounts only while building the pkg itself (the loader's
//! law — the run never sees a dev table). The grammar carries only
//! these two dep tables: `peer-deps` (the presence-mounted peer kind)
//! and `inline` are RETIRED — a manifest carrying either refuses as
//! the unknown key it now is (the strict-keys law).
//!
//! The strict-keys law: the manifest grammar carries NO unknown keys.
//! Every top-level key beyond the known set refuses loudly naming the
//! key (`manifest: unknown key 'whatever'`) — no forward-compat lane,
//! never a silent ignore.
//!
//! The manifest text is **JSONC** — `//` line comments, `/* */` block
//! comments, and trailing commas are all legal — parsed by
//! `serde_json` behind a syntax-stripping front stage
//! (`jsonc::strip`, the position law lives there): the comment and
//! comma bytes become spaces, `serde_json` sees plain JSON, and a
//! malformed file's error keeps the parser's own wording under a
//! `line N:` prefix that names the ORIGINAL file's line. Everything
//! above the syntax is PATH-TARGETED — a value-law error names the
//! key's path (`deps.gen: unknown key 'feats'`, `entry: expected a
//! string for 'lib'`), never a line. The old `_`-prefixed prose lane
//! (`"_comment"`) RETIRED with the JSONC cutover — an `_`-key refuses
//! loudly naming the fix; and duplicate keys are last-wins (standard
//! JSON semantics — the grammar adds no machinery).

mod descriptor;
mod expect;
// crate-visible: the lock file parses through the same JSONC front
// stage (strip) and keeps the same syntax-error shape (syntax_error)
pub(crate) mod jsonc;
pub(crate) mod walk;

use std::collections::BTreeMap;

use serde_json::Value;
use walk::{syntax_error, underscore_refused, walk_top_lane};

use thiserror::Error;

/// A module's entry: the `.d.rut` surface path, relative to the module
/// directory — the ONLY entry key the grammar keeps. The body is
/// `mod.rut` beside the manifest (the root module), never a manifest
/// key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// `.d.rut` surface path — the declaration/type half
    pub type_path: Option<String>,
}

/// The pkg's kind. `lib` is the ordinary rut package (a source body,
/// deps allowed, no host rows); `host` is a pure declaration surface
/// the embedding Rust binds at run time. Absent `type` ⇒ `lib` —
/// a host pkg SPELLS itself (refuse, never guess).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PkgType {
    #[default]
    Lib,
    Host,
}

/// The `builtin` table — the manifest-declared engine capabilities.
/// `reflect` (default false) gates `core::reflect`: the reflection
/// surface reads the linked program's whole table, so a pkg declares
/// the capability explicitly (one manifest diff, reviewable); the
/// undeclared spelling is the name-resolution miss. Source-compile
/// only — never the wire (a compiled artifact already carries the
/// calls).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Builtin {
    /// `builtin: { reflect: true }` — the pkg may `use core::reflect::..`
    pub reflect: bool,
}

/// A parsed manifest — either a module manifest (`name` + `entry`) or
/// a consumer manifest (`deps`), or both.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manifest {
    pub name: Option<String>,
    /// `type = "lib" | "host"` — the declared kind; absent ⇒ [`PkgType::Lib`]
    pub pkg_type: PkgType,
    /// was `type` spelled? The no-inference law keys on it: an
    /// `entry.type`-only pkg with no declared kind and no `mod.rut`
    /// body is the ambiguity (the loader lanes refuse, naming both
    /// fixes — the manifest text alone cannot see the file)
    pub type_declared: bool,
    pub entry: Entry,
    /// `format = "rutbundle"` — the bundle WIRE stamp, legal-optional
    /// on the one grammar: the packer writes it (`rut pack --mode
    /// bin` stamps the pair at the pack door — the only writer) and
    /// the bundle reader gates on it
    pub format: Option<String>,
    /// `format_version` — the bundle LAYOUT version (see [`format`]):
    /// the reader refuses an archive whose version is not the one it
    /// knows
    pub format_version: Option<u64>,
    /// `deps` — exact specifier → descriptor: exactly one source key,
    /// `path` (a directory) or `url` (a remote artifact — the url's
    /// extension routes the lane: `.zip` source transport, anything
    /// else the compiled `.rutbundle`). The old
    /// `sha256` pin key is retired from the grammar (pins live in
    /// `rut.lock`): the grammar refuses it. Kept for the host to
    /// resolve; the run does not read the filesystem or the network.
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
    /// hosts building a world in memory): a `type = "lib"` manifest
    /// named `name` whose `deps` table carries one PRESENCE-ONLY row
    /// per entry of `deps` — an empty descriptor map. This bypasses
    /// the json grammar, so the empty map is legal HERE only:
    /// `rut.jsonc` text still refuses a pathless descriptor (the
    /// grammar's own law, untouched). The row says "this pkg declares
    /// that head" — nothing more; a walked dep's rows keep their
    /// source descriptors.
    pub fn lib(name: &str, deps: &[&str]) -> Manifest {
        Manifest {
            name: Some(name.to_string()),
            pkg_type: PkgType::Lib,
            deps: deps
                .iter()
                .map(|d| (d.to_string(), BTreeMap::new()))
                .collect(),
            ..Default::default()
        }
    }
}

/// A malformed manifest — a load error, never a runtime trap.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct ManifestError(pub String);

/// A bare package name: `[a-zA-Z0-9_]+`, non-empty. The same charset
/// governs manifest `name` values and dep-table keys.
pub fn valid_spec(spec: &str) -> bool {
    !spec.is_empty() && spec.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The top-level shape of the `_`-key retirement: the path IS the key.
fn underscore_refused_top(key: &str) -> ManifestError {
    underscore_refused("manifest", key)
}

/// Parse the manifest: **JSONC** syntax (comments + trailing commas,
/// stripped by `jsonc::strip` before the parser sees them — the
/// positions never move), then standard JSON (`serde_json`), then this
/// format's value laws — top-level `name`, `type` (the declared kind),
/// the `entry` object, and the dep objects `deps` / `dev-deps` whose
/// values are descriptor objects. Unknown top-level keys refuse loudly
/// naming the key. Syntax errors keep the `line N:` prefix (the
/// ORIGINAL file's line); value laws are path-targeted.
///
/// ONE grammar, every lane: the directory door, the bundle reader, the
/// zip boundary — the same value laws everywhere, no compat parameter,
/// nothing grandfathered.
pub fn parse_manifest(text: &str) -> Result<Manifest, ManifestError> {
    let plain = jsonc::strip(text);
    let root: Value = serde_json::from_str(&plain).map_err(|e| syntax_error(&e))?;
    let Some(root) = root.as_object() else {
        return Err(ManifestError("manifest: expected a JSON object".into()));
    };
    let mut m = Manifest::default();
    // was `type` spelled? (the no-inference law keys on it: an absent
    // kind with an `entry.type`-only pkg is the ambiguity)
    let mut declared_type = false;
    for (key, value) in root {
        if key.starts_with('_') {
            // the retired prose lane — loud, never a silent ignore
            return Err(underscore_refused_top(key));
        }
        walk_top_lane(key, value, &mut declared_type, &mut m)?;
    }
    m.type_declared = declared_type;
    // D4: `deps` beside `dev-deps` under the same name is the
    // collision — a manifest error naming both rows — a pkg is either
    // pulled transitively or held for development, never both.
    for name in m.deps.keys() {
        if m.dev_deps.contains_key(name) {
            return Err(ManifestError(format!(
                "`{name}` appears in both `[deps]` and `[dev-deps]` — a package is either pulled transitively or held for development, never both"
            )));
        }
    }
    // The declared kind's rules. Host-pkg-ness is DECLARED (`type =
    // "host"`), never inferred: a host pkg is pure surface, so deps of
    // any kind are refused. (The body refusal is the mount doors' law
    // — they probe `mod.rut`/`mod.d.rut`; the repealed entry keys
    // already refuse at the walk, so a manifest cannot spell a body.)
    if m.pkg_type == PkgType::Host {
        // deps of any kind — name the table AND the row (D4 style):
        // a host pkg is pure surface; the wrapper lib declares the
        // dep, never the host pkg
        for (table, rows) in [("deps", &m.deps), ("dev-deps", &m.dev_deps)] {
            if let Some(spec) = rows.keys().next() {
                return Err(ManifestError(format!(
                    "`{spec}` appears in `[{table}]` of a `type = \"host\"` pkg — \
                     a host pkg is pure surface; the wrapper lib declares the dep, \
                     never the host pkg"
                )));
            }
        }
        // `entry.type` is OPTIONAL on a host pkg: `mod.d.rut`
        // beside the manifest is the default root (lib parity with
        // a body's `mod.rut`). The manifest cannot see files, so
        // the BOTH-missing refusal is the mount doors' law — they
        // probe `mod.d.rut` and name both spellings.
    }
    // the no-inference law: the manifest cannot see `mod.rut` (a
    // file), so an `entry.type`-only pkg with no declared kind is the
    // ambiguity — the MOUNT DOORS refuse it, naming both fixes (the
    // manifest text alone cannot see the file)
    Ok(m)
}
