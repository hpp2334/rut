//! The `host.providers` grammar: package-local provider rows — artifact
//! declarations (`wasi`/`native`/`web-wasm`) and the in-process Rust host
//! declaration (`rust`). Strict keys, exact channel placement, catalog-v2
//! capability names and kind/target validation — completed when the owning
//! package's files are staged (a source tree, directory walk, or
//! provider-build discovery).

use rut_abi::capabilities::Capability;
use rut_abi::provider::{
    ProviderKind, RUST_PROVIDER_ABI, RUST_PROVIDER_ROW_KEYS, WASI_TARGET, WEB_WASM_TARGET,
};

use super::expect::expect_field_string;
use super::jsonc::JNode;
use super::walk::{expect_object, raw, underscore_refused};
use super::{HostProviders, ManifestError, ProviderDecl};

/// Walk the top-level `host` table: only `providers` is defined.
pub(super) fn walk_host(value: &JNode, out: &mut HostProviders) -> Result<(), ManifestError> {
    let table = expect_object("host", value)?;
    for member in table {
        let key = &member.key;
        if key.starts_with('_') {
            return Err(underscore_refused("host", key));
        }
        match key.as_str() {
            "providers" => walk_providers(&member.value, out)?,
            other => {
                return Err(ManifestError::new(format!("host: unknown key '{other}'")));
            }
        }
    }
    Ok(())
}

fn walk_providers(value: &JNode, out: &mut HostProviders) -> Result<(), ManifestError> {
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
        let mut target: Option<&JNode> = None;
        let mut artifact: Option<&JNode> = None;
        let mut abi: Option<u32> = None;
        let mut imports_value: Option<&JNode> = None;
        for member in obj {
            let key = &member.key;
            let v = &member.value;
            if key.starts_with('_') {
                return Err(underscore_refused(&path, key));
            }
            match key.as_str() {
                "kind" => {
                    let text = expect_field_string(&path, key, v)?;
                    let parsed = ProviderKind::from_name(&text).ok_or_else(|| {
                        ManifestError::new(format!(
                            "{path}: kind must be \"wasi\", \"native\", \"web-wasm\", or \"rust\", found '{text}'"
                        ))
                    })?;
                    kind = Some(parsed);
                }
                "target" => target = Some(v),
                "artifact" => artifact = Some(v),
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
                "imports" => imports_value = Some(v),
                other => {
                    return Err(ManifestError::new(format!("{path}: unknown key '{other}'")));
                }
            }
        }
        let kind =
            kind.ok_or_else(|| ManifestError::new(format!("{path}: missing required key 'kind'")))?;
        if kind == ProviderKind::Rust {
            // exact closed shape: { "kind": "rust", "abi": 1 } — any other
            // key is refused shape-blind, whatever its value
            if let Some(field) = obj
                .iter()
                .map(|m| m.key.as_str())
                .find(|field| !RUST_PROVIDER_ROW_KEYS.contains(field))
            {
                return Err(ManifestError::new(format!(
                    "{path}: a rust provider row has the exact shape {{\"kind\":\"rust\",\"abi\":1}} — '{field}' is not allowed"
                )));
            }
            let _abi = abi
                .ok_or_else(|| ManifestError::new(format!("{path}: missing required key 'abi'")))?;
            if out.providers.iter().any(|p| p.kind == ProviderKind::Rust) {
                return Err(ManifestError::new(
                    "host.providers: duplicate row for kind 'rust'",
                ));
            }
            reject_rust_mix(out, &path, kind)?;
            out.providers.push(ProviderDecl::rust());
            continue;
        }
        let target = match target {
            Some(v) => expect_field_string(&path, "target", v)?,
            None => {
                return Err(ManifestError::new(format!(
                    "{path}: missing required key 'target'"
                )))
            }
        };
        let artifact = match artifact {
            Some(v) => expect_field_string(&path, "artifact", v)?,
            None => {
                return Err(ManifestError::new(format!(
                    "{path}: missing required key 'artifact'"
                )))
            }
        };
        let _abi =
            abi.ok_or_else(|| ManifestError::new(format!("{path}: missing required key 'abi'")))?;
        let imports = match imports_value {
            Some(v) => parse_imports(&path, v)?,
            None => Vec::new(),
        };
        // exact kind/target law; no wasip1 (preview1) old target or typos
        if !kind.accepts_target(&target) {
            let expected = match kind {
                ProviderKind::Wasi => WASI_TARGET,
                ProviderKind::WebWasm => WEB_WASM_TARGET,
                ProviderKind::Native => "a canonical rustc target triple",
                ProviderKind::Rust => unreachable!("rust rows returned above"),
            };
            return Err(ManifestError::new(format!(
                "{path}: target '{target}' is not accepted for kind '{}' — expected {expected}",
                kind.name()
            )));
        }
        // capability family matches the provider kind; native declares none
        validate_decl_imports(kind, &imports, &path).map_err(ManifestError::new)?;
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
        reject_rust_mix(out, &path, kind)?;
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

fn parse_imports(path: &str, value: &JNode) -> Result<Vec<String>, ManifestError> {
    let Some(arr) = value.as_array() else {
        return Err(ManifestError::new(format!(
            "{path}: imports must be an array of capability names, found {}",
            raw(value)
        )));
    };
    let mut imports = Vec::new();
    for (i, item) in arr.iter().enumerate() {
        let Some(name) = item.as_str() else {
            return Err(ManifestError::new(format!(
                "{path}.imports[{i}]: expected a string, found {}",
                raw(item)
            )));
        };
        if Capability::from_name(name).is_none() {
            return Err(ManifestError::new(format!(
                "{path}.imports[{i}]: unknown capability '{name}' (catalog v2)"
            )));
        }
        if imports.iter().any(|existing| existing == name) {
            return Err(ManifestError::new(format!(
                "{path}.imports[{i}]: duplicate capability '{name}'"
            )));
        }
        imports.push(name.to_string());
    }
    Ok(imports)
}

/// Refuse a capability name outside its provider kind's catalog family:
/// `wasi` rows declare catalog-v2 WASI package groups only, `web-wasm`
/// rows browser groups only, and `native`/`rust` rows no imports.
fn validate_decl_imports(kind: ProviderKind, imports: &[String], path: &str) -> Result<(), String> {
    for name in imports {
        let cap = Capability::from_name(name)
            .ok_or_else(|| format!("{path}: unknown capability '{name}' (catalog v2)"))?;
        let ok = match kind {
            ProviderKind::Wasi => cap.is_wasi(),
            ProviderKind::WebWasm => cap.is_browser(),
            ProviderKind::Native => false,
            ProviderKind::Rust => false,
        };
        if !ok {
            let what = match kind {
                ProviderKind::Native => "native providers must not declare imports",
                ProviderKind::Wasi => "a wasi provider declares wasi capabilities only",
                ProviderKind::WebWasm => "a web-wasm provider declares browser capabilities only",
                ProviderKind::Rust => "a rust provider declares no imports",
            };
            return Err(format!(
                "{path}: capability '{name}' is not valid for kind '{}' — {what}",
                kind.name()
            ));
        }
    }
    Ok(())
}

/// A `rust` row may coexist with `web-wasm` rows (native in-process host +
/// browser artifact host) but never with `wasi`/`native` artifacts: native
/// selection would be ambiguous. The refusal names both rows.
fn reject_rust_mix(
    out: &HostProviders,
    path: &str,
    kind: ProviderKind,
) -> Result<(), ManifestError> {
    let conflicts = |other: ProviderKind| {
        matches!(
            (kind, other),
            (
                ProviderKind::Rust,
                ProviderKind::Wasi | ProviderKind::Native
            ) | (
                ProviderKind::Wasi | ProviderKind::Native,
                ProviderKind::Rust
            )
        )
    };
    if let Some((j, prev)) = out
        .providers
        .iter()
        .enumerate()
        .find(|(_, p)| conflicts(p.kind))
    {
        return Err(ManifestError::new(format!(
            "{path}: kind '{}' cannot coexist with host.providers[{j}] kind '{}' in the same package manifest — a rust in-process host row may coexist with web-wasm rows only",
            kind.name(),
            prev.kind.name()
        )));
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
        ProviderKind::Wasi | ProviderKind::WebWasm => kind.artifact_channel().to_string(),
        ProviderKind::Native => format!("host/native/{target}"),
        ProviderKind::Rust => return Err("kind 'rust' carries no artifact path".into()),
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
        if decl.kind == ProviderKind::Rust {
            if decl.abi != RUST_PROVIDER_ABI {
                return Err(format!(
                    "package `{package}`: rust provider row abi {} (want {RUST_PROVIDER_ABI})",
                    decl.abi
                ));
            }
            if !decl.target.is_empty() || !decl.artifact.is_empty() || !decl.imports.is_empty() {
                return Err(format!(
                    "package `{package}`: rust provider row host.providers[{i}] has the exact shape {{\"kind\":\"rust\",\"abi\":1}} — no target, artifact, or imports"
                ));
            }
            if declared[..i]
                .iter()
                .any(|prev| prev.kind == ProviderKind::Rust)
            {
                return Err(format!(
                    "package `{package}`: duplicate row for kind 'rust'"
                ));
            }
            if let Some(j) = declared
                .iter()
                .position(|p| matches!(p.kind, ProviderKind::Wasi | ProviderKind::Native))
            {
                return Err(format!(
                    "package `{package}`: provider row host.providers[{i}] kind 'rust' cannot coexist with host.providers[{j}] kind '{}' — a rust in-process host row may coexist with web-wasm rows only",
                    declared[j].kind.name()
                ));
            }
            // rust is a declaration, not an artifact: no provider file record
            continue;
        }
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
        validate_decl_imports(
            decl.kind,
            &decl.imports,
            &format!("package `{package}`: host.providers[{i}]"),
        )?;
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
            if declared
                .iter()
                .any(|d| d.kind != ProviderKind::Rust && d.artifact == *path)
            {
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
    rel.starts_with(&format!("{}/", ProviderKind::Wasi.artifact_channel()))
        // The retired preview1 channel is still recognized as a channel so
        // any file left there is refused as undeclared, never packed inert.
        || rel.starts_with("host/wasi/wasm32-wasip1/")
        || rel.starts_with("host/web-wasm/")
        || rel.starts_with("host/native/")
        || rel.starts_with("host/rust/")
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
        .filter(|d| d.kind != ProviderKind::Rust)
        .map(|d| d.artifact.as_str())
        .collect();
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for decl in &manifest.host.providers {
        if decl.kind == ProviderKind::Rust {
            continue;
        }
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
