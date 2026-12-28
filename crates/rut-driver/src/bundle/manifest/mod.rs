//! The manifest grammar — a package manifest (`name`, optional
//! `version` and the `deps`/`dev-deps`/`style`/`builtin` tables),
//! parsed into [`Manifest`].
//!
//! **One directory is one module.** Its manifest names the exact
//! package it answers to:
//!
//! ```json
//! { "name": "calc" }
//! ```
//!
//! The root module is `src/index.rut` under the package — there is no
//! `type` key, no `entry` key, no `.d.rut` surface: ONE package kind,
//! and any module of any package may declare `host fn` rows beside
//! ordinary source. The retired `type` and `entry` keys refuse loudly
//! at the walk, naming the law (no silent ignore, no compat lane).
//!
//! A consumer mounts modules by exact name → directory:
//!
//! ```json
//! { "deps": { "gen": { "path": "dep/gen" } } }
//! ```
//!
//! or by url — a remote source zip fetched over http(s); the url's
//! path must end `.zip` (the one transport the packages ship):
//!
//! ```json
//! { "deps": { "gen": { "url": "https://example.com/gen.zip" } } }
//! ```
//!
//! The url row carries NO pin: the old `sha256` key is RETIRED — pins
//! live in `rut.lock` beside the walk root's manifest (written by
//! `rut install`). The grammar refuses the key loudly, naming the fix.
//! The same loud refusal governs the retired `consts` table.
//!
//! Resolution is exact and single-step: a use path resolves only if a
//! module with that `name` is mounted — nothing is derived. Package
//! names are bare `[a-zA-Z0-9_]+` identifiers; a miss points at the
//! consumer manifest (the `deps` object).
//!
//! The dep kinds: `deps` is today's transitively-mounted table;
//! `dev-deps` mounts only while building/testing
//! the pkg itself (the loader's law — the run never sees a dev table).
//! The grammar carries only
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
//! key's path (`deps.gen: unknown key 'feats'`), never a line. The old
//! `_`-prefixed prose lane
//! (`"_comment"`) RETIRED with the JSONC cutover — an `_`-key refuses
//! loudly naming the fix; and duplicate keys are last-wins (standard
//! JSON semantics — the grammar adds no machinery).
//!
//! The DATA lives in the pure compiler ([`rut_compiler::Manifest`] and
//! [`rut_compiler::Builtin`] — the staged rows carry it and the mount
//! table reads the dep tables off it); this module is the TEXT half —
//! the one grammar that
//! parses jsonc into those types (serde_json stays driver-side; the
//! compiler's dependency line is exactly `rut-ast` + `rut-ir`).
//! ONE grammar, every lane: the directory door, the source-zip
//! boundary — the same value laws everywhere, no compat parameter,
//! nothing grandfathered.

mod descriptor;
mod expect;
mod providers;
// crate-visible: the lock file parses through the same JSONC front
// stage (strip) and keeps the same syntax-error shape (syntax_error)
pub(crate) mod jsonc;
mod render;
pub(crate) mod walk;

use serde_json::Value;
use walk::{syntax_error, underscore_refused, walk_top_lane};

// the manifest DATA — one home in the pure compiler; the grammar's
// siblings (walk, descriptor, expect) import these through `super::`,
// and the crate's `bundle::…` spellings re-export through here
pub use render::render_manifest;
pub use rut_compiler::{
    url_origin, valid_pkg_name, valid_registry_origin, valid_version, valid_version_request,
    version_satisfies, Builtin, HostProviders, Manifest, ManifestError, ProviderDecl, ProviderKind,
};

pub(crate) use providers::{provider_files_from_entries, validate_provider_files};

/// Parse the manifest: **JSONC** syntax (comments + trailing commas,
/// stripped by `jsonc::strip` before the parser sees them — the
/// positions never move), then standard JSON (`serde_json`), then this
/// format's value laws — top-level `name` and the dep objects `deps` /
/// `dev-deps` whose values are descriptor objects. Unknown top-level
/// keys refuse loudly naming the key (the retired `type`/`entry` keys
/// keep their dedicated retirement refusals). Syntax errors keep the
/// `line N:` prefix (the ORIGINAL file's line); value laws are
/// path-targeted.
pub fn parse_manifest(text: &str) -> Result<Manifest, ManifestError> {
    parse_manifest_lane(text, false)
}

/// The engine's own door: parse the ENGINE's embedded manifest
/// (`crates/rut-driver/builtin/rut.jsonc` — the provider's capability line is the
/// FILE, and the engine eats its own dog food). Identical to
/// [`parse_manifest`] except the reserved-NAME refusal: the
/// reservation keeps USER manifests from naming the engine package
/// (first-mount-wins would let a user tree shadow the engine
/// surface); the engine's own record IS that package, so its name is
/// exactly what it must spell. Every other value law rides unchanged.
pub fn parse_manifest_engine(text: &str) -> Result<Manifest, ManifestError> {
    parse_manifest_lane(text, true)
}

/// The one parse lane behind both doors: `engine_own` lifts only the
/// reserved-name refusal (the user reservation stays byte-identical).
fn parse_manifest_lane(text: &str, engine_own: bool) -> Result<Manifest, ManifestError> {
    let plain = jsonc::strip(text);
    let root: Value = serde_json::from_str(&plain).map_err(|e| syntax_error(&e))?;
    let Some(root) = root.as_object() else {
        return Err(ManifestError::new("manifest: expected a JSON object"));
    };
    let mut m = Manifest::default();
    for (key, value) in root {
        if key.starts_with('_') {
            // the retired prose lane — loud, never a silent ignore
            return Err(underscore_refused_top(key));
        }
        walk_top_lane(key, value, &mut m)?;
    }
    // a registry descriptor requires the manifest's top-level origin
    for (spec, desc) in &m.deps {
        if desc.contains_key("version") && m.registry.is_none() {
            return Err(ManifestError::new(format!(
                "deps.{spec}: a `version` descriptor requires a top-level `registry` origin"
            )));
        }
    }
    // THE RESERVED NAME: `builtin` names the language's engine package.
    // It rides every world by law; a user manifest cannot name it or
    // declare a dep under it (first-mount-wins would otherwise let a
    // user tree shadow the engine surface). The engine's OWN record is
    // exempt — it IS the reserved package (see `parse_manifest_engine`).
    if !engine_own && m.name.as_deref() == Some(rut_ir::sym::ENGINE_PKG) {
        return Err(ManifestError::new(format!(
            "`{}` is reserved — it names the language's engine package; choose another package name",
            rut_ir::sym::ENGINE_PKG
        )));
    }
    for (table, rows) in [("deps", &m.deps), ("dev-deps", &m.dev_deps)] {
        if rows.contains_key(rut_ir::sym::ENGINE_PKG) {
            return Err(ManifestError::new(format!(
                "`{}` is reserved — the engine package rides every world; a `[{table}]` row cannot name it",
                rut_ir::sym::ENGINE_PKG
            )));
        }
    }
    // D4: `deps` beside `dev-deps` under the same name is the
    // collision — a manifest error naming both rows — a pkg is either
    // pulled transitively or held for development, never both.
    for name in m.deps.keys() {
        if m.dev_deps.contains_key(name) {
            return Err(ManifestError::new(format!(
                "`{name}` appears in both `[deps]` and `[dev-deps]` — a package is either pulled transitively or held for development, never both"
            )));
        }
    }
    Ok(m)
}

/// The top-level shape of the `_`-key retirement: the path IS the key.
fn underscore_refused_top(key: &str) -> ManifestError {
    underscore_refused("manifest", key)
}
