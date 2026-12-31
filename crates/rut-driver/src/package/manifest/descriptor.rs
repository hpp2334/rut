//! The dep tables' descriptor grammars: `deps` (one source — `path`,
//! `url`, or `version`) and `dev-deps` (`path` only). All diagnostics
//! are PATH-TARGETED: the descriptor's path (`deps.gen`) prefixes
//! every refusal.

use super::walk::expect_field_string;
use super::walk::expect_object;
use super::{valid_pkg_name, DepDescriptor, ManifestError, VersionRequest};
use crate::jsonc::JNode;

/// A dep-table key is a bare package name — the same charset law as the
/// manifest `name`.
pub(super) fn check_dep_key(table: &str, key: &str) -> Result<(), ManifestError> {
    if !valid_pkg_name(key) {
        return Err(ManifestError::new(format!(
            "{table}: '{key}' is not a bare package name — expected [a-zA-Z0-9_]+"
        )));
    }
    Ok(())
}

/// A `deps` descriptor: exactly ONE source — `path` (a directory),
/// `url` (a remote source zip: its path must end `.zip`), or `version`
/// (a registry package request: `x.y.z`, `x.y`, `x`, or `latest`),
/// never two, never none. The `sha256` pin is RETIRED from the grammar
/// — pins live in `rut.lock` — so the key refuses loudly (the
/// `host_scope` treatment: a silent ignore would surface as an
/// unpinned fetch later). `optional` is rejected (not a deps key — the
/// strict-keys law); any other key is the table strictness — a
/// path-targeted error.
pub(super) fn parse_deps_descriptor(
    table: &str,
    spec: &str,
    value: &JNode,
) -> Result<DepDescriptor, ManifestError> {
    let path = format!("{table}.{spec}");
    let obj = expect_object(&path, value)?;
    let mut out = DepDescriptor::default();
    for member in obj {
        let k = &member.key;
        let v = &member.value;
        if k.starts_with('_') {
            // the retired prose lane — loud, never a silent ignore
            return Err(super::walk::underscore_refused(&path, k));
        }
        match k.as_str() {
            "path" => out.path = Some(expect_field_string(&path, k, v)?),
            "url" => out.url = Some(expect_field_string(&path, k, v)?),
            "version" => {
                let request = expect_field_string(&path, k, v)?;
                let parsed = VersionRequest::parse(&request).map_err(|_| {
                    ManifestError::new(format!(
                        "{path}: 'version' must be x.y.z, x.y, x, or latest, found '{request}'"
                    ))
                })?;
                out.version = Some(parsed);
            }
            "sha256" => {
                return Err(ManifestError::new(format!(
                    "{path}: 'sha256' retired — pins live in rut.lock (run `rut install`)"
                )));
            }
            "optional" => {
                return Err(ManifestError::new(format!(
                    "{path}: 'optional' is not a deps-descriptor key"
                )));
            }
            other => {
                return Err(ManifestError::new(format!("{path}: unknown key '{other}'")));
            }
        }
    }
    let sources: Vec<&str> = ["path", "url", "version"]
        .into_iter()
        .filter(|k| match *k {
            "path" => out.path.is_some(),
            "url" => out.url.is_some(),
            "version" => out.version.is_some(),
            _ => false,
        })
        .collect();
    match sources.as_slice() {
        ["path", "url"] => {
            return Err(ManifestError::new(format!(
                "{path}: 'path' and 'url' are both set — one descriptor, one source: a directory or a remote url, never both"
            )));
        }
        [first, second] => {
            return Err(ManifestError::new(format!(
                "{path}: '{first}' and '{second}' are both set — one descriptor, one source: a directory, a remote url, or a registry version, never both"
            )));
        }
        [first, second, third] => {
            return Err(ManifestError::new(format!(
                "{path}: '{first}', '{second}', and '{third}' are all set — one descriptor, one source: a directory, a remote url, or a registry version, never more"
            )));
        }
        [] => {
            return Err(ManifestError::new(format!(
                "{path}: the descriptor has no source — 'path' for a directory, 'url' for a remote artifact, or 'version' for a registry package"
            )));
        }
        [_] => {}
        _ => unreachable!("three source keys are enumerated"),
    }
    if let Some(url) = &out.url {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(ManifestError::new(format!(
                "{path}: 'url' must be an http(s) url, found '{url}'"
            )));
        }
        // the one transport is a source zip: the url's path (query and
        // fragment stripped) must end `.zip`, ASCII-case-insensitively
        let file = url.split(['?', '#']).next().unwrap_or("");
        if !file.to_ascii_lowercase().ends_with(".zip") {
            return Err(ManifestError::new(format!(
                "{path}: 'url' must name a source zip ending .zip"
            )));
        }
    }
    Ok(out)
}

/// A `dev-deps` descriptor: `path` is the one key — dev presence is
/// name-based at the root (the dev pass mounts the table it sees), so
/// the descriptor carries no flags and no group key (`lib`/`optional`
/// were the peer machinery's bits and died with `peer-deps`). Any
/// other key is the table strictness — a path-targeted error.
pub(super) fn parse_dev_descriptor(
    table: &str,
    spec: &str,
    value: &JNode,
) -> Result<DepDescriptor, ManifestError> {
    let path = format!("{table}.{spec}");
    let obj = expect_object(&path, value)?;
    let mut out = DepDescriptor::default();
    for member in obj {
        let k = &member.key;
        let v = &member.value;
        if k.starts_with('_') {
            // the retired prose lane — loud, never a silent ignore
            return Err(super::walk::underscore_refused(&path, k));
        }
        match k.as_str() {
            "path" => out.path = Some(expect_field_string(&path, k, v)?),
            other => {
                return Err(ManifestError::new(format!("{path}: unknown key '{other}'")));
            }
        }
    }
    Ok(out)
}
