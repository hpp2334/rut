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
//! comments, and trailing commas are all legal — parsed by the one
//! located parser (`jsonc`): syntax and duplicate-key errors carry the
//! file path, 1-based line and 1-based column (`path:line:column: message`)
//! for the named door and `line:column: message` for the unnamed in-memory
//! door. Duplicate object keys are refused everywhere at the second key
//! span (`duplicate key \`key\` in path`); no last-wins or first-wins
//! policy exists. Everything above the syntax is PATH-TARGETED — a
//! value-law error names the key's path (`deps.gen: unknown key
//! 'feats'`), never a line. The old `_`-prefixed prose lane
//! (`"_comment"`) RETIRED with the JSONC cutover — an `_`-key refuses
//! loudly naming the fix.
//!
//! The DATA ([`Manifest`], [`Builtin`], [`HostProviders`],
//! [`ProviderDecl`], [`DepDescriptor`], [`Version`], [`VersionRequest`])
//! and its governance live here in the package model; this module is the
//! grammar that parses jsonc into those types. ONE grammar, every lane:
//! the directory door, the source-zip boundary — the same value laws
//! everywhere, no compat parameter, nothing grandfathered.

mod data;
mod descriptor;
mod providers;
mod render;
mod validators;
mod version;
pub(crate) mod walk;

use crate::jsonc::{self, JNode};
use walk::{underscore_refused, walk_top_lane};

// the manifest DATA — one home in the package model; the grammar's
// siblings (walk, descriptor) import these through `super::`, and the
// crate root re-exports the data and the parse doors
pub use crate::package::identity::valid_pkg_name;
pub use data::{Builtin, DepDescriptor, HostProviders, Manifest, ProviderDecl, ProviderKind};
pub use render::render_manifest;
pub use validators::{url_origin, valid_registry_origin};
pub use version::{
    valid_version, valid_version_request, version_satisfies, Version, VersionRequest,
};

pub(crate) use providers::{validate_decl_imports, validate_provider_artifact_path};

/// A malformed manifest — a load error, never a runtime trap. It carries
/// one diagnostic: an optional file `path`, optional 1-based `line` and
/// `column` (present for syntax and duplicate-key refusals), and the
/// message. The display has one shape: `path:line:column: message` for a named
/// located error, `line:column: message` for an unnamed located error,
/// `path: message` for a named path-targeted value law, and `message` otherwise.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestError {
    pub path: Option<String>,
    pub line: Option<usize>,
    pub column: Option<usize>,
    pub message: String,
}

impl ManifestError {
    /// Build a path-targeted manifest error (no location).
    pub fn new(msg: impl Into<String>) -> ManifestError {
        ManifestError {
            path: None,
            line: None,
            column: None,
            message: msg.into(),
        }
    }

    fn located(path: Option<&str>, text: &str, err: jsonc::JsoncError) -> ManifestError {
        let (line, column) = jsonc::line_col(text, err.offset);
        ManifestError {
            path: path.map(str::to_string),
            line: Some(line),
            column: Some(column),
            message: err.message,
        }
    }

    fn with_path(mut self, path: Option<&str>) -> ManifestError {
        if self.path.is_none() {
            self.path = path.map(str::to_string);
        }
        self
    }
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&jsonc::render_diagnostic(
            self.path.as_deref(),
            self.line,
            self.column,
            &self.message,
        ))
    }
}

impl std::error::Error for ManifestError {}

/// The package-name law: valid `[a-zA-Z0-9_]+`, non-empty, and never the
/// reserved engine name `builtin`. One home for manifest parsing and the
/// CLI's scaffold.
pub fn check_pkg_name(name: &str) -> Result<(), ManifestError> {
    if name == rut_ast::sym::ENGINE_PKG {
        return Err(ManifestError::new(format!(
            "`{}` is reserved — it names the language's engine package; choose another package name",
            rut_ast::sym::ENGINE_PKG
        )));
    }
    if !valid_pkg_name(name) {
        return Err(ManifestError::new(format!(
            "`{name}` is not a legal package name — [a-zA-Z0-9_]+, non-empty"
        )));
    }
    Ok(())
}

/// Parse an in-memory manifest: **JSONC** syntax through the located
/// parser, then this format's value laws. Syntax errors render
/// `line:column: message`; value laws are path-targeted.
pub fn parse_manifest(text: &str) -> Result<Manifest, ManifestError> {
    parse_manifest_lane(text, false, None)
}

/// Parse a manifest read from `path`: identical to [`parse_manifest`]
/// except every diagnostic prefixes `path:`, and located syntax errors
/// carry the file's 1-based line and column (`path:line:column: message`).
pub fn parse_manifest_named(path: &str, text: &str) -> Result<Manifest, ManifestError> {
    parse_manifest_lane(text, false, Some(path))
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
    parse_manifest_lane(text, true, None)
}

/// The one parse lane behind the doors: `engine_own` lifts only the
/// reserved-name refusal (the user reservation stays byte-identical).
fn parse_manifest_lane(
    text: &str,
    engine_own: bool,
    path: Option<&str>,
) -> Result<Manifest, ManifestError> {
    let tree = jsonc::parse(text, "manifest").map_err(|e| ManifestError::located(path, text, e))?;
    parse_manifest_tree(&tree, path, engine_own)
}

/// Parse a manifest while also answering its located JSONC tree — the
/// publication rewrites consume the same tree's member spans.
pub(crate) fn parse_manifest_tree_named(
    path: &str,
    text: &str,
) -> Result<(Manifest, JNode), ManifestError> {
    let tree =
        jsonc::parse(text, "manifest").map_err(|e| ManifestError::located(Some(path), text, e))?;
    let manifest = parse_manifest_tree(&tree, Some(path), false)?;
    Ok((manifest, tree))
}

fn parse_manifest_tree(
    tree: &JNode,
    path: Option<&str>,
    engine_own: bool,
) -> Result<Manifest, ManifestError> {
    let Some(root) = tree.as_object() else {
        return Err(ManifestError::new("manifest: expected a JSON object").with_path(path));
    };
    let mut m = Manifest::default();
    for member in root {
        let key = &member.key;
        let value = &member.value;
        if key.starts_with('_') {
            // the retired prose lane — loud, never a silent ignore
            return Err(underscore_refused_top(key).with_path(path));
        }
        match walk_top_lane(key, value, &mut m) {
            Ok(()) => {}
            Err(e) => return Err(e.with_path(path)),
        }
    }
    // a registry descriptor requires the manifest's top-level origin
    for (spec, desc) in &m.deps {
        if desc.version.is_some() && m.registry.is_none() {
            return Err(ManifestError::new(format!(
                "deps.{spec}: a `version` descriptor requires a top-level `registry` origin"
            ))
            .with_path(path));
        }
    }
    // THE RESERVED NAME: `builtin` names the language's engine package.
    // It rides every world by law; a user manifest cannot name it or
    // declare a dep under it (first-mount-wins would otherwise let a
    // user tree shadow the engine surface). The engine's OWN record is
    // exempt — it IS the reserved package (see `parse_manifest_engine`).
    if let Some(name) = &m.name {
        if let Err(e) = check_pkg_name(name) {
            if name == rut_ast::sym::ENGINE_PKG {
                if !engine_own {
                    return Err(e.with_path(path));
                }
            } else {
                return Err(ManifestError::new(format!(
                    "name: '{name}' is not a bare package name — expected [a-zA-Z0-9_]+"
                ))
                .with_path(path));
            }
        }
    }
    for (table, rows) in [("deps", &m.deps), ("dev-deps", &m.dev_deps)] {
        if rows.contains_key(rut_ast::sym::ENGINE_PKG) {
            return Err(ManifestError::new(format!(
                "`{}` is reserved — the engine package rides every world; a `[{table}]` row cannot name it",
                rut_ast::sym::ENGINE_PKG
            ))
            .with_path(path));
        }
    }
    // D4: `deps` beside `dev-deps` under the same name is the
    // collision — a manifest error naming both rows — a pkg is either
    // pulled transitively or held for development, never both.
    for name in m.deps.keys() {
        if m.dev_deps.contains_key(name) {
            return Err(ManifestError::new(format!(
                "`{name}` appears in both `[deps]` and `[dev-deps]` — a package is either pulled transitively or held for development, never both"
            ))
            .with_path(path));
        }
    }
    Ok(m)
}

/// The top-level shape of the `_`-key retirement: the path IS the key.
fn underscore_refused_top(key: &str) -> ManifestError {
    underscore_refused("manifest", key)
}
