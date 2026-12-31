//! The section walkers: top-level keys, the dep tables, `style` — plus
//! the located-tree spellings and the `_`-key retirement.

use super::descriptor::{check_dep_key, parse_deps_descriptor, parse_dev_descriptor};
use super::{valid_registry_origin, Manifest, ManifestError, Version};
use crate::jsonc::{JMember, JNode};

// ---- the typed values: the laws the manifest itself owns. A type
// mismatch names the key's path (the plan's `entry: expected a string
// for 'lib'` shape); the JSON spellings are the parser's business,
// not the laws'. ----

/// A top-level `key = "string"` value — the key IS the path.
pub(super) fn expect_string(path: &str, value: &JNode) -> Result<String, ManifestError> {
    match value.as_str() {
        Some(s) => Ok(s.to_string()),
        None => Err(ManifestError::new(format!(
            "{path}: expected a string, found {}",
            value.raw()
        ))),
    }
}

/// A string field inside a table — the diagnostic names the TABLE's
/// path and the key (`style: expected a string for 'indent'`).
pub(super) fn expect_field_string(
    table: &str,
    key: &str,
    value: &JNode,
) -> Result<String, ManifestError> {
    match value.as_str() {
        Some(s) => Ok(s.to_string()),
        None => Err(ManifestError::new(format!(
            "{table}: expected a string for '{key}'"
        ))),
    }
}

/// The value as spelled — the "found X" text of the type refusals,
/// compact JSON like serde_json's own `Value::to_string`.
pub(super) fn raw(value: &JNode) -> String {
    value.raw()
}

/// A table value must be an object — `{table}: expected an object`.
pub(super) fn expect_object<'a>(
    table: &str,
    value: &'a JNode,
) -> Result<&'a [JMember], ManifestError> {
    value.as_object().ok_or_else(|| {
        ManifestError::new(format!("{table}: expected an object, found {}", raw(value)))
    })
}

/// The `_`-prefixed prose lane RETIRED with the JSONC cutover: the
/// manifest speaks comments now (`// …`, `/* … */`), so an `_`-key
/// (`"_comment"`, any `_`-prefixed name) refuses loudly naming the fix
/// — an old manifest keeps failing LOUDLY instead of silently
/// dropping its prose. `path` is the key's walk path (`deps.gen`,
/// `style.indent`, …) — the value laws' targeting.
pub(crate) fn underscore_refused(path: &str, key: &str) -> ManifestError {
    ManifestError::new(format!(
        "{path}: `{key}` — the `_`-prefixed prose lane retired; JSONC comments are the prose now (write a `//` comment above the key)"
    ))
}

// ---- the sections ----

/// Top-level keys. The grammar carries NO unknown keys — anything
/// unnamed refuses loudly, naming the key (the no-forward-compat law:
/// a typo or a retired key is a manifest error, never a silent
/// ignore); the retired keys (`type`, `entry`, `host_scope`) keep
/// their dedicated retirement refusals.
pub(super) fn walk_top_lane(
    key: &str,
    value: &JNode,
    m: &mut Manifest,
) -> Result<(), ManifestError> {
    match key {
        "name" => {
            // the bare-name law is `check_pkg_name`'s single home,
            // enforced by the parse lane after the tree walk
            m.name = Some(expect_string(key, value)?);
        }
        "version" => {
            let version = expect_string(key, value)?;
            let parsed = Version::parse(&version)
                .map_err(|e| ManifestError::new(format!("version: {e}")))?;
            m.version = Some(parsed);
        }
        "registry" => {
            let origin = expect_string(key, value)?;
            if !valid_registry_origin(&origin) {
                return Err(ManifestError::new(format!(
                    "registry: '{origin}' is not a canonical http(s) origin — scheme://host[:port], no path, query, fragment, or trailing slash"
                )));
            }
            m.registry = Some(origin);
        }
        // the declared package kind RETIRED: there is ONE package kind
        // — a `host function` row rides any package's file set — so the
        // key refuses loudly naming the law (shape-blind, the retired
        // keys' treatment: the value never reaches a type law)
        "type" => {
            return Err(ManifestError::new(
                "type: retired — there is one package kind; a `host function` row rides \
                 any package's file set",
            ));
        }
        // the entry override RETIRED: the root module is `src/index.rut`
        // under the package; a file joins the package when an import
        // names it — the key refuses loudly naming the fix (shape-blind,
        // like `type`)
        "entry" => {
            return Err(ManifestError::new(
                "entry: retired — the root module is `src/index.rut` under the package; \
                 a file joins the package when an import names it",
            ));
        }
        // `host_scope` (the retired registration-prefix override)
        // refuses LOUDLY: the key was load-bearing for
        // registration names, so a silent ignore would surface as
        // a confusing boot panic later — the error names the fix
        // (the registration scope is the package name)
        "host_scope" => {
            return Err(ManifestError::new(
                "host_scope: retired — the registration scope is the package name; delete the key (rename the pkg if its scope must change)",
            ));
        }
        // `namespace` (the qualified-access head) refuses LOUDLY: the
        // mechanism died — namespaces (`import { math } from "calc"`)
        // and `export … from` re-exports are the grammar's own spellings
        // now. A silent ignore would strand an old manifest's meaning
        // at some call site far from the manifest.
        "namespace" => {
            return Err(ManifestError::new(
                "namespace: retired — namespaces (`import { math } from \"calc\"`) and \
                 `export … from` re-exports are the spellings now; delete the key",
            ));
        }
        // the host body's constants table RETIRED, and the
        // host-surface const lane it fed died with `calc_host`: a host
        // surface declares `export host function` rows only (constants
        // live in a lib module as ordinary module consts). The key
        // refuses loudly, everywhere (no discard-by-decree lane)
        "consts" => {
            return Err(ManifestError::new(
                "consts: retired — a host surface declares `export host function` rows only; \
                 delete the key",
            ));
        }
        "deps" => walk_deps(value, m)?,
        "dev-deps" => walk_dev_table(value, m)?,
        "style" => walk_style(value, m)?,
        "builtin" => walk_builtin(value, m)?,
        "host" => super::providers::walk_host(value, &mut m.host)?,
        other => {
            // the strict-keys law: the manifest grammar carries no
            // unknown keys — an old or mistyped key refuses LOUDLY,
            // naming the key (a silent ignore would strand retired
            // manifests' meaning)
            return Err(ManifestError::new(format!(
                "manifest: unknown key '{other}'"
            )));
        }
    }
    Ok(())
}

/// The `deps` object: exact specifier → descriptor; the descriptor
/// laws are [`parse_deps_descriptor`]'s.
pub(super) fn walk_deps(value: &JNode, m: &mut Manifest) -> Result<(), ManifestError> {
    let table = expect_object("deps", value)?;
    for member in table {
        let spec = &member.key;
        if spec.starts_with('_') {
            return Err(underscore_refused("deps", spec));
        }
        check_dep_key("deps", spec)?;
        m.deps.insert(
            spec.clone(),
            parse_deps_descriptor("deps", spec, &member.value)?,
        );
    }
    Ok(())
}

/// The `dev-deps` object: exact specifier → descriptor; the descriptor
/// laws are [`parse_dev_descriptor`]'s (`path` only — dev presence is
/// name-based at the root, and the peer machinery's `lib`/`optional`
/// keys died with `peer-deps`).
pub(super) fn walk_dev_table(value: &JNode, m: &mut Manifest) -> Result<(), ManifestError> {
    let table = expect_object("dev-deps", value)?;
    for member in table {
        let spec = &member.key;
        if spec.starts_with('_') {
            return Err(underscore_refused("dev-deps", spec));
        }
        check_dep_key("dev-deps", spec)?;
        let desc = parse_dev_descriptor("dev-deps", spec, &member.value)?;
        m.dev_deps.insert(spec.clone(), desc);
    }
    Ok(())
}

/// The `style` object: `key: "value"` rows, string-typed, schema-free
/// — the fmt crate validates keys and parses values (the manifest
/// stays schema-free, the deps-table law); unknown keys ride, refused
/// only by the tool that knows its schema.
pub(super) fn walk_style(value: &JNode, m: &mut Manifest) -> Result<(), ManifestError> {
    let table = expect_object("style", value)?;
    for member in table {
        let key = &member.key;
        if key.starts_with('_') {
            return Err(underscore_refused("style", key));
        }
        m.style.insert(
            key.clone(),
            expect_field_string("style", key, &member.value)?,
        );
    }
    Ok(())
}

/// The `builtin` object: the manifest-declared engine capabilities.
/// Strict keys (the grammar carries no unknown capability — a typo
/// refuses loudly, naming the key) and boolean values; an absent
/// table spells the all-false default.
pub(super) fn walk_builtin(value: &JNode, m: &mut Manifest) -> Result<(), ManifestError> {
    let table = expect_object("builtin", value)?;
    for member in table {
        let key = &member.key;
        let v = &member.value;
        if key.starts_with('_') {
            return Err(underscore_refused("builtin", key));
        }
        match key.as_str() {
            "reflect" => {
                let Some(b) = v.as_bool() else {
                    return Err(ManifestError::new(format!(
                        "builtin.reflect: expected a boolean, found {}",
                        raw(v)
                    )));
                };
                m.builtin.reflect = b;
            }
            other => {
                return Err(ManifestError::new(format!(
                    "builtin: unknown key '{other}'"
                )));
            }
        }
    }
    Ok(())
}
