//! The section walkers: top-level keys, `entry`, the dep tables,
//! `style` — plus the syntax boundary (serde_json's diagnostics become
//! the module's single-line `line N:` shape; value laws are
//! path-targeted instead) and the `_`-key retirement.

use serde_json::{Map, Value};

use super::descriptor::{check_dep_key, parse_deps_descriptor, parse_dev_descriptor};
use super::expect::{expect_field_string, expect_string, expect_u64};
use super::{valid_spec, Manifest, ManifestError, PkgType};

// ---- the syntax boundary: serde_json's diagnostics become the
// module's single-line `line N:` shape. serde_json's Display appends
// `at line L column C` to its message; the location moves into the
// prefix, the parser's own wording carries the rest. ----

/// A JSON syntax error as one `line N: <message>` diagnostic.
/// Crate-visible: the lock file parses through the same JSONC front
/// stage and keeps the same error shape.
pub(crate) fn syntax_error(err: &serde_json::Error) -> ManifestError {
    let line = err.line().max(1);
    let raw = err.to_string();
    let message = strip_location(&raw).unwrap_or(raw.as_str());
    ManifestError(format!("line {line}: {message}"))
}

/// Drop serde_json's `at line L column C` tail (it is already the
/// prefix); a message that merely ends with a similar phrase (a url in
/// an error?) keeps its text whole.
fn strip_location(message: &str) -> Option<&str> {
    let at = message.rfind(" at line ")?;
    let rest = &message[at + " at line ".len()..];
    let (line, column) = rest.split_once(" column ")?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if digits(line) && digits(column) {
        Some(&message[..at])
    } else {
        None
    }
}

/// The value as spelled — the "found X" text of the type refusals,
/// JSON-spelled by serde_json's own Display.
pub(super) fn raw(value: &Value) -> String {
    value.to_string()
}

/// A table value must be an object — `{table}: expected an object`.
pub(super) fn expect_object<'a>(
    table: &str,
    value: &'a Value,
) -> Result<&'a Map<String, Value>, ManifestError> {
    value
        .as_object()
        .ok_or_else(|| ManifestError(format!("{table}: expected an object, found {}", raw(value))))
}

/// The `_`-prefixed prose lane RETIRED with the JSONC cutover: the
/// manifest speaks comments now (`// …`, `/* … */`), so an `_`-key
/// (`"_comment"`, any `_`-prefixed name) refuses loudly naming the fix
/// — an old manifest keeps failing LOUDLY instead of silently
/// dropping its prose. `path` is the key's walk path (`entry`,
/// `deps.gen`, …) — the value laws' targeting.
pub(crate) fn underscore_refused(path: &str, key: &str) -> ManifestError {
    ManifestError(format!(
        "{path}: `{key}` — the `_`-prefixed prose lane retired; JSONC comments are the prose now (write a `//` comment above the key)"
    ))
}

// ---- the sections ----

/// Top-level keys. The grammar carries NO unknown keys — anything
/// unnamed refuses loudly, naming the key (the no-forward-compat law:
/// a typo or a retired key is a manifest error, never a silent
/// ignore); `host_scope` keeps its dedicated retirement refusal. The
/// bundle wire pair (`format`/`format_version`) is the one
/// legal-optional pair — the packer stamps it, the bundle reader gates
/// on it.
pub(super) fn walk_top_lane(
    key: &str,
    value: &Value,
    declared_type: &mut bool,
    m: &mut Manifest,
) -> Result<(), ManifestError> {
    match key {
        "name" => {
            let name = expect_string(key, value)?;
            if !valid_spec(&name) {
                return Err(ManifestError(format!(
                    "name: '{name}' is not a bare package name — expected [a-zA-Z0-9_]+"
                )));
            }
            m.name = Some(name);
        }
        // the declared kind: `lib` (the ordinary source package)
        // or `host` (a pure declaration surface). Absent ⇒ lib —
        // a host pkg SPELLS itself
        "type" => {
            *declared_type = true;
            match expect_string(key, value)?.as_str() {
                "lib" => m.pkg_type = PkgType::Lib,
                "host" => m.pkg_type = PkgType::Host,
                other => {
                    return Err(ManifestError(format!(
                        "type: expected 'lib' or 'host', found '{other}'"
                    )));
                }
            }
        }
        // the bundle WIRE pair: the packer stamps it into every packed
        // manifest and the bundle reader gates on it — legal-optional
        // on the one grammar (a directory manifest carrying it is
        // unusual but harmless and legal)
        "format" => m.format = Some(expect_string(key, value)?),
        "format_version" => m.format_version = Some(expect_u64(key, value)?),
        // `host_scope` (the retired registration-prefix override)
        // refuses LOUDLY: the key was load-bearing for
        // registration names, so a silent ignore would surface as
        // a confusing boot panic later — the error names the fix
        // (the registration scope is the package name)
        "host_scope" => {
            return Err(ManifestError(
                "host_scope: retired — the registration scope is the package name; delete the key (rename the pkg if its scope must change)"
                    .into(),
            ));
        }
        // `namespace` (the qualified-access head) refuses LOUDLY: the
        // mechanism died — module paths (`use calc::{ math }` +
        // `math::sqrt(x)`) and `pub use` re-exports are the grammar's
        // own spellings now. A silent ignore would strand an old
        // manifest's meaning at some call site far from the manifest.
        "namespace" => {
            return Err(ManifestError(
                "namespace: retired — module paths (`use calc::{ math }`) and `pub use` \
                 re-exports are the spellings now; delete the key"
                    .into(),
            ));
        }
        // the host body's constants table RETIRED, and the
        // host-surface const lane it fed died with `calc_host`: a host
        // surface declares `pub host fn` rows only (constants live in
        // a lib module as ordinary module consts). The key refuses
        // loudly, everywhere (no discard-by-decree lane)
        "consts" => {
            return Err(ManifestError(
                "consts: retired — a host surface declares `pub host fn` rows only; \
                 delete the key"
                    .into(),
            ));
        }
        "entry" => walk_entry(value, m)?,
        "deps" => walk_deps(value, m)?,
        "dev-deps" => walk_dev_table(value, m)?,
        "style" => walk_style(value, m)?,
        "builtin" => walk_builtin(value, m)?,
        other => {
            // the strict-keys law: the manifest grammar carries no
            // unknown keys — an old or mistyped key refuses LOUDLY,
            // naming the key (a silent ignore would strand retired
            // manifests' meaning)
            return Err(ManifestError(format!("manifest: unknown key '{other}'")));
        }
    }
    Ok(())
}

/// The `entry` object. The post-repeal grammar keeps only `type` (the
/// `.d.rut` surface): the root module is `mod.rut` beside the manifest
/// and the body keys refuse LOUDLY, naming the fix. Unknown keys are
/// refused (the entry strictness).
pub(super) fn walk_entry(value: &Value, m: &mut Manifest) -> Result<(), ManifestError> {
    let table = expect_object("entry", value)?;
    for (key, v) in table {
        if key.starts_with('_') {
            return Err(underscore_refused("entry", key));
        }
        match key.as_str() {
            "type" => m.entry.type_path = Some(expect_field_string("entry", "type", v)?),
            "lib" => {
                return Err(ManifestError(
                    "entry.lib: repealed — the root module is `mod.rut` beside the manifest: \
                     rename the file, drop the key"
                        .into(),
                ));
            }
            "libs" => {
                return Err(ManifestError(
                    "entry.libs: repealed — structure lives in `mod` directories: each file \
                     becomes `NAME/mod.rut` and the root declares `mod NAME;`"
                        .into(),
                ));
            }
            "ir" => {
                return Err(ManifestError(
                    "entry.ir: repealed — the compiled view derives from the surface \
                     `entry.type` at pack time: drop the key"
                        .into(),
                ));
            }
            other => {
                return Err(ManifestError(format!("entry: unknown key '{other}'")));
            }
        }
    }
    Ok(())
}

/// The `deps` object: exact specifier → descriptor; the descriptor
/// laws are [`parse_deps_descriptor`]'s.
pub(super) fn walk_deps(value: &Value, m: &mut Manifest) -> Result<(), ManifestError> {
    let table = expect_object("deps", value)?;
    for (spec, v) in table {
        if spec.starts_with('_') {
            return Err(underscore_refused("deps", spec));
        }
        check_dep_key("deps", spec)?;
        m.deps
            .insert(spec.clone(), parse_deps_descriptor("deps", spec, v)?);
    }
    Ok(())
}

/// The `dev-deps` object: exact specifier → descriptor; the descriptor
/// laws are [`parse_dev_descriptor`]'s (`path` only — dev presence is
/// name-based at the root, and the peer machinery's `lib`/`optional`
/// keys died with `peer-deps`).
pub(super) fn walk_dev_table(value: &Value, m: &mut Manifest) -> Result<(), ManifestError> {
    let table = expect_object("dev-deps", value)?;
    for (spec, v) in table {
        if spec.starts_with('_') {
            return Err(underscore_refused("dev-deps", spec));
        }
        check_dep_key("dev-deps", spec)?;
        let desc = parse_dev_descriptor("dev-deps", spec, v)?;
        m.dev_deps.insert(spec.clone(), desc);
    }
    Ok(())
}

/// The `style` object: `key: "value"` rows, string-typed, schema-free
/// — the fmt crate validates keys and parses values (the manifest
/// stays schema-free, the deps-table law); unknown keys ride, refused
/// only by the tool that knows its schema.
pub(super) fn walk_style(value: &Value, m: &mut Manifest) -> Result<(), ManifestError> {
    let table = expect_object("style", value)?;
    for (key, v) in table {
        if key.starts_with('_') {
            return Err(underscore_refused("style", key));
        }
        m.style
            .insert(key.clone(), expect_field_string("style", key, v)?);
    }
    Ok(())
}

/// The `builtin` object: the manifest-declared engine capabilities.
/// Strict keys (the grammar carries no unknown capability — a typo
/// refuses loudly, naming the key) and boolean values; an absent
/// table spells the all-false default.
pub(super) fn walk_builtin(value: &Value, m: &mut Manifest) -> Result<(), ManifestError> {
    let table = expect_object("builtin", value)?;
    for (key, v) in table {
        if key.starts_with('_') {
            return Err(underscore_refused("builtin", key));
        }
        match key.as_str() {
            "reflect" => {
                let Some(b) = v.as_bool() else {
                    return Err(ManifestError(format!(
                        "builtin.reflect: expected a boolean, found {}",
                        raw(v)
                    )));
                };
                m.builtin.reflect = b;
            }
            other => {
                return Err(ManifestError(format!("builtin: unknown key '{other}'")));
            }
        }
    }
    Ok(())
}
