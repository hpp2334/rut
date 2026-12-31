//! Provider-file collection and validation — the ONE home for the
//! declared artifact rows' file checks, channel-path classification, and
//! the undeclared-provider-file message. The manifest grammar reads
//! declaration rows only; the directory tree adapter (`pack::tree`) and
//! the archive-entries adapter (`provider_files_from_entries`) feed the
//! same validator and the same message helper.

use rut_abi::provider::{ProviderKind, RUST_PROVIDER_ABI};

use super::manifest::{
    validate_decl_imports, validate_provider_artifact_path, Manifest, ProviderDecl,
};

/// One package-relative provider artifact file (path + bytes) supplied for
/// a hand-built package or read from a source tree/zip. Paths are validated
/// against the package manifest's `host.providers` rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderFileRecord {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// The channel roots a package's provider artifacts may live under; any
/// undeclared file beneath one is a source-tree violation. The retired
/// preview1 channel stays listed so any file left there is refused as
/// undeclared, never packed inert; `host/rust` is scanned too because a
/// rust row is declaration-only (any artifact there is undeclared).
pub(crate) const PROVIDER_CHANNELS: &[&str] = &[
    "host/wasi/wasm32-wasip3",
    "host/wasi/wasm32-wasip1",
    "host/web-wasm",
    "host/native",
    "host/rust",
];

/// The channel directories a package's provider artifacts may live under;
/// any undeclared file beneath one is a source-tree violation.
pub(crate) fn is_provider_channel_path(rel: &str) -> bool {
    PROVIDER_CHANNELS.iter().any(|channel| {
        rel.strip_prefix(channel)
            .is_some_and(|rest| rest.starts_with('/'))
    })
}

/// The one undeclared-provider-file message (both the directory and the
/// archive-entries lane speak it; a `host/rust` artifact is refused by the
/// same message because a rust row carries no artifact).
pub(crate) fn undeclared_provider_file_error(package: &str, rel: &str) -> String {
    format!(
        "package `{package}`: undeclared provider file '{rel}' under a provider channel directory (declare it in manifest host.providers or delete it)"
    )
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

/// Collect and validate the provider files for one package tree staged as
/// archive entries under `prefix` (`""` at the source-zip root, or a
/// `deps/<identity>/` group). `entries` names are archive-relative; the
/// returned records are package-relative and in declared order.
pub(crate) fn provider_files_from_entries(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    package: &str,
    manifest: &Manifest,
) -> Result<Vec<ProviderFileRecord>, String> {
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
            return Err(undeclared_provider_file_error(package, rel));
        }
    }
    validate_provider_files(package, &manifest.host.providers, &files)?;
    Ok(files
        .into_iter()
        .map(|(path, bytes)| ProviderFileRecord { path, bytes })
        .collect())
}
