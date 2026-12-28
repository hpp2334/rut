//! The `host.providers` grammar: package-local provider artifact rows.
//! Strict keys, exact channel placement, catalog-v1 capability names and
//! kind/target validation — completed when the owning package's files are
//! staged (a source tree, directory walk, or provider-build discovery).

use rut_abi::capabilities::Capability;
use rut_abi::provider::ProviderKind;
use serde_json::Value;

use super::expect::expect_field_string;
use super::walk::{expect_object, raw, underscore_refused};
use super::{HostProviders, ManifestError, ProviderDecl};

/// Walk the top-level `host` table: only `providers` is defined.
pub(super) fn walk_host(value: &Value, out: &mut HostProviders) -> Result<(), ManifestError> {
    let table = expect_object("host", value)?;
    for (key, v) in table {
        if key.starts_with('_') {
            return Err(underscore_refused("host", key));
        }
        match key.as_str() {
            "providers" => walk_providers(v, out)?,
            other => {
                return Err(ManifestError::new(format!("host: unknown key '{other}'")));
            }
        }
    }
    Ok(())
}

fn walk_providers(value: &Value, out: &mut HostProviders) -> Result<(), ManifestError> {
    let rows = value.as_array().ok_or_else(|| {
        ManifestError::new(format!(
            "host.providers: expected an array, found {}",
            raw(value)
        ))
    })?;
    for (idx, row) in rows.iter().enumerate() {
        let path = format!("host.providers[{idx}]");
        let obj = expect_object(&path, row)?;
        let mut kind: Option<ProviderKind> = None;
        let mut target: Option<String> = None;
        let mut artifact: Option<String> = None;
        let mut abi: Option<u32> = None;
        let mut imports: Vec<String> = Vec::new();
        for (key, v) in obj {
            if key.starts_with('_') {
                return Err(underscore_refused(&path, key));
            }
            match key.as_str() {
                "kind" => {
                    let text = expect_field_string(&path, key, v)?;
                    let parsed = ProviderKind::from_name(&text).ok_or_else(|| {
                        ManifestError::new(format!(
                            "{path}: kind must be \"wasi\", \"native\", or \"web-wasm\", found '{text}'"
                        ))
                    })?;
                    kind = Some(parsed);
                }
                "target" => {
                    target = Some(expect_field_string(&path, key, v)?);
                }
                "artifact" => {
                    artifact = Some(expect_field_string(&path, key, v)?);
                }
                "abi" => {
                    let Some(n) = v.as_u64() else {
                        return Err(ManifestError::new(format!(
                            "{path}: abi must be the integer 1, found {}",
                            raw(v)
                        )));
                    };
                    if n != 1 {
                        return Err(ManifestError::new(format!(
                            "{path}: abi must be 1 (the only provider ABI version), found {n}"
                        )));
                    }
                    abi = Some(1);
                }
                "imports" => {
                    let Some(arr) = v.as_array() else {
                        return Err(ManifestError::new(format!(
                            "{path}: imports must be an array of capability names, found {}",
                            raw(v)
                        )));
                    };
                    for (i, item) in arr.iter().enumerate() {
                        let Some(name) = item.as_str() else {
                            return Err(ManifestError::new(format!(
                                "{path}.imports[{i}]: expected a string, found {}",
                                raw(item)
                            )));
                        };
                        if Capability::from_name(name).is_none() {
                            return Err(ManifestError::new(format!(
                                "{path}.imports[{i}]: unknown capability '{name}' (catalog v1)"
                            )));
                        }
                        if imports.iter().any(|existing| existing == name) {
                            return Err(ManifestError::new(format!(
                                "{path}.imports[{i}]: duplicate capability '{name}'"
                            )));
                        }
                        imports.push(name.to_string());
                    }
                }
                other => {
                    return Err(ManifestError::new(format!("{path}: unknown key '{other}'")));
                }
            }
        }
        let kind =
            kind.ok_or_else(|| ManifestError::new(format!("{path}: missing required key 'kind'")))?;
        let target = target
            .ok_or_else(|| ManifestError::new(format!("{path}: missing required key 'target'")))?;
        let artifact = artifact.ok_or_else(|| {
            ManifestError::new(format!("{path}: missing required key 'artifact'"))
        })?;
        let _abi =
            abi.ok_or_else(|| ManifestError::new(format!("{path}: missing required key 'abi'")))?;
        // exact kind/target law; no wasip2/3 conflation or typos
        if !kind.accepts_target(&target) {
            let expected = match kind {
                ProviderKind::Wasi => "wasm32-wasip1",
                ProviderKind::WebWasm => "wasm32-unknown-unknown",
                ProviderKind::Native => "a canonical rustc target triple",
            };
            return Err(ManifestError::new(format!(
                "{path}: target '{target}' is not accepted for kind '{}' — expected {expected}",
                kind.name()
            )));
        }
        // capability family matches the provider kind; native declares none
        for name in &imports {
            let cap = Capability::from_name(name).expect("validated above");
            let ok = match kind {
                ProviderKind::Wasi => cap.is_wasi(),
                ProviderKind::WebWasm => cap.is_browser(),
                ProviderKind::Native => false,
            };
            if !ok {
                let what = match kind {
                    ProviderKind::Native => "native providers must not declare imports",
                    ProviderKind::Wasi => "a wasi provider declares wasi capabilities only",
                    ProviderKind::WebWasm => {
                        "a web-wasm provider declares browser capabilities only"
                    }
                };
                return Err(ManifestError::new(format!(
                    "{path}: capability '{name}' is not valid for kind '{}' — {what}",
                    kind.name()
                )));
            }
        }
        // canonical package-relative channel placement
        validate_provider_artifact_path(kind, &target, &artifact).map_err(|why| {
            ManifestError::new(format!(
                "{path}: artifact '{artifact}' is not a canonical channel path — {why}"
            ))
        })?;
        if out
            .providers
            .iter()
            .any(|p| p.kind == kind && p.target == target)
        {
            return Err(ManifestError::new(format!(
                "host.providers: duplicate row for kind '{}' target '{target}'",
                kind.name()
            )));
        }
        out.providers.push(ProviderDecl {
            kind,
            target,
            artifact,
            abi: 1,
            imports,
        });
    }
    Ok(())
}

/// Canonical channel placement for one provider artifact: `/`-separated
/// package-relative path with no empty/dot/`..` components, nested
/// directly under the exact channel directory for its kind and target.
pub(crate) fn validate_provider_artifact_path(
    kind: ProviderKind,
    target: &str,
    artifact: &str,
) -> Result<(), String> {
    let channel = match kind {
        ProviderKind::Wasi => "host/wasi/wasm32-wasip1".to_string(),
        ProviderKind::WebWasm => "host/web-wasm".to_string(),
        ProviderKind::Native => format!("host/native/{target}"),
    };
    if artifact.starts_with('/') || artifact.contains('\\') {
        return Err("must be a package-relative path with `/` separators".into());
    }
    for comp in artifact.split('/') {
        if comp.is_empty() || comp == "." || comp == ".." {
            return Err("no empty, dot, or `..` components are allowed".into());
        }
    }
    let prefix = format!("{channel}/");
    if !artifact.starts_with(&prefix) || artifact.len() == prefix.len() {
        return Err(format!(
            "kind '{}' target '{target}' artifacts live under '{prefix}'",
            kind.name()
        ));
    }
    Ok(())
}

/// Validate a manifest's declared provider rows against the exact provider
/// file records supplied for its package tree. Used by hand-built packages
/// (PkgBuilder/BundleBuilder) and by the source-zip packer.
pub(crate) fn validate_provider_files(
    package: &str,
    declared: &[ProviderDecl],
    files: &[(String, Vec<u8>)],
) -> Result<(), String> {
    let mut seen = vec![false; files.len()];
    for (i, decl) in declared.iter().enumerate() {
        if !decl.kind.accepts_target(&decl.target) {
            return Err(format!(
                "package `{package}`: provider artifact '{}' target '{}' is not accepted for kind '{}'",
                decl.artifact,
                decl.target,
                decl.kind.name()
            ));
        }
        validate_provider_artifact_path(decl.kind, &decl.target, &decl.artifact).map_err(|why| {
            format!(
                "package `{package}`: manifest provider artifact '{}' is not a canonical channel path — {why}",
                decl.artifact
            )
        })?;
        if decl.abi != 1 {
            return Err(format!(
                "package `{package}`: provider artifact '{}' abi {} (want 1)",
                decl.artifact, decl.abi
            ));
        }
        if declared[..i]
            .iter()
            .any(|prev| prev.kind == decl.kind && prev.target == decl.target)
        {
            return Err(format!(
                "package `{package}`: duplicate provider row for kind '{}' target '{}'",
                decl.kind.name(),
                decl.target
            ));
        }
        let mut found = None;
        for (i, (path, _)) in files.iter().enumerate() {
            if path == &decl.artifact {
                if found.is_some() {
                    return Err(format!(
                        "package `{package}`: duplicate provider file record for '{}'",
                        decl.artifact
                    ));
                }
                found = Some(i);
            }
        }
        let Some(idx) = found else {
            return Err(format!(
                "package `{package}`: manifest declares provider artifact '{}' (kind '{}' target '{}') but no provider file record supplies it",
                decl.artifact,
                decl.kind.name(),
                decl.target
            ));
        };
        seen[idx] = true;
    }
    for (i, (path, _)) in files.iter().enumerate() {
        if !seen[i] {
            if declared.iter().any(|d| d.artifact == *path) {
                continue;
            }
            return Err(format!(
                "package `{package}`: provider file '{path}' is not declared in manifest host.providers"
            ));
        }
    }
    Ok(())
}

/// The channel directories a package's provider artifacts may live under;
/// any undeclared file beneath one is a source-tree violation.
pub(crate) fn is_provider_channel_path(rel: &str) -> bool {
    rel.starts_with("host/wasi/wasm32-wasip1/")
        || rel.starts_with("host/web-wasm/")
        || rel.starts_with("host/native/")
}

/// Collect and validate the provider files for one package tree staged as
/// archive entries under `prefix` (`""` at the source-zip root, or a
/// `deps/<identity>/` group). `entries` names are archive-relative; the
/// returned records are package-relative and in declared order.
pub(crate) fn provider_files_from_entries(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    package: &str,
    manifest: &super::Manifest,
) -> Result<Vec<crate::provider::ProviderFileRecord>, String> {
    let declared_paths: Vec<&str> = manifest
        .host
        .providers
        .iter()
        .map(|d| d.artifact.as_str())
        .collect();
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for decl in &manifest.host.providers {
        let key = format!("{prefix}{}", decl.artifact);
        let bytes = entries
            .iter()
            .find(|(n, _)| n == &key)
            .map(|(_, b)| b.clone())
            .ok_or_else(|| {
                format!(
                    "package `{package}`: manifest declares provider artifact '{}' but the tree carries no such file",
                    decl.artifact
                )
            })?;
        files.push((decl.artifact.clone(), bytes));
    }
    // reject undeclared files under provider channel dirs only (inert root
    // files / README stay legal)
    for (name, _) in entries {
        let Some(rel) = name.strip_prefix(prefix) else {
            continue;
        };
        if is_provider_channel_path(rel) && !declared_paths.contains(&rel) {
            return Err(format!(
                "package `{package}`: undeclared provider file '{rel}' under a provider channel directory (declare it in manifest host.providers or delete it)"
            ));
        }
    }
    validate_provider_files(package, &manifest.host.providers, &files)?;
    Ok(files
        .into_iter()
        .map(|(path, bytes)| crate::provider::ProviderFileRecord { path, bytes })
        .collect())
}
