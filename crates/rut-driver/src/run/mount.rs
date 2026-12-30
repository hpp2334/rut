//! The source-zip staging — the Bundle-reading half of the staging act.
//! Archive entries go in, the engine's staged rows
//! ([`rut_compiler::StagedPkg`]) come out: the row vocabulary is the
//! compiler's public input face, and this module is the load lane that
//! stages it. Nothing compiles here.

use std::collections::{BTreeMap, BTreeSet};

use crate::provider::ProviderFileRecord;
use rut_compiler::StagedPkg;
use rut_compiler::{ModuleEdges, ModuleSource, Spec, SpecLookup};

/// one zip entry's text, decoded — `None` when the name is absent
/// (a missing module is the caller's loud error to name)
fn zip_text(entries: &[(String, Vec<u8>)], rel: &str) -> Option<String> {
    entries
        .iter()
        .find(|(n, _)| n == rel)
        .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
}

/// The specifier-driven file set over the archive: every own-package
/// specifier in `root_text` resolves against the zip's two module paths
/// — `{stem}.rut` and `{stem}/index.rut`, FILE FIRST — both present is
/// the loader's loud ambiguity, either alone mounts, neither the loud
/// miss. The stem resolves from the importing file's module path
/// ([`rut_compiler::ModuleEdges::resolve`], the module path's own
/// directory), so a file at `src/m/a.rut` probes `src/m/b.rut`, never
/// `src/b.rut`. The walk rides
/// [`rut_compiler::ModuleEdges::stage_children`]; each file is visited
/// once (a diamond); a file import cycle is the loader's G7 error. The
/// rows key by module path, root first.
fn srczip_mods(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    root_rel: &str,
    root_text: &str,
) -> Result<BTreeMap<String, ModuleSource>, String> {
    let base = format!("{prefix}src/");
    let mut read = |from_module_path: &str, spec: &str| -> Result<SpecLookup, String> {
        let rows = ModuleEdges::probe_rows(from_module_path, spec).map_err(|why| {
            let stem = ModuleEdges::resolve(from_module_path, spec).unwrap_or_default();
            rut_compiler::refusal_msg(spec, &stem, why)
        })?;
        let physical = |module_path: &str| -> String { format!("{base}{module_path}") };
        match rows.as_slice() {
            // the root row — the barrel the walk opened with
            [only] if only == "index.rut" => match zip_text(entries, &physical(only)) {
                Some(text) => Ok(SpecLookup::Found {
                    text,
                    canon: physical(only),
                    file: only.clone(),
                }),
                None => Ok(SpecLookup::Missing),
            },
            [file_rec, barrel_rec] => {
                let file_text = zip_text(entries, &physical(file_rec));
                let barrel_text = zip_text(entries, &physical(barrel_rec));
                match (file_text, barrel_text) {
                    (Some(_), Some(_)) => Ok(SpecLookup::Ambiguous),
                    (Some(text), None) => Ok(SpecLookup::Found {
                        text,
                        canon: physical(file_rec),
                        file: file_rec.clone(),
                    }),
                    (None, Some(text)) => Ok(SpecLookup::Found {
                        text,
                        canon: physical(barrel_rec),
                        file: barrel_rec.clone(),
                    }),
                    (None, None) => Ok(SpecLookup::Missing),
                }
            }
            _ => Ok(SpecLookup::Missing),
        }
    };
    // the source-zip wire lane: no ledger rides it (a parsed srczip
    // cannot carry the pack-time ledger) — an unresolved specifier
    // stages childless, the compile's unresolved head is the loud half.
    // The AMBIGUITY is the exception: both spellings present is
    // undecidable at the bytes, so the parse refuses loudly (R2)
    let mut misses: Vec<rut_compiler::MidMiss> = Vec::new();
    let staged = ModuleEdges::stage_children(
        root_text,
        &format!("{prefix}{root_rel}"),
        &mut read,
        &mut |m| misses.push(m),
    )?;
    if let Some(m) = misses.iter().find(|m| m.expected.starts_with("both ")) {
        return Err(m.expected.clone());
    }
    Ok(staged)
}

/// The expectation a queued group verifies against its directory
/// spelling: the parent's prefix and row key (for the refusal text),
/// and the identity halves the directory names.
#[derive(Clone)]
struct GroupExpect {
    parent_prefix: String,
    row_key: String,
    dname: String,
    fp: String,
}

/// One queued package to stage under `prefix`.
#[derive(Clone)]
struct Queued {
    prefix: String,
    row_key: Option<String>,
    declared_by: Option<Spec>,
    expect: Option<GroupExpect>,
}

/// A group declared by a staged package's manifest — validated at the
/// parent's stage, verified and keyed at its own.
struct PendingGroup {
    group_prefix: String,
    row_key: String,
    expect: GroupExpect,
}

/// Mount one package under `prefix` — the source-zip root (`""`), or an
/// embedded `deps/<name>@<fp16>/` group (`row_key` then carries the
/// group's row key, `declared_by` the declaring pkg). The tree stages by
/// DECLARATION over the entries
/// ([`rut_compiler::ModuleEdges::children`]
/// with a lookup resolving the two child spellings against the
/// archive), and the embedded groups' identities are VERIFIED —
/// `pkg_fp` over the group's riding set must equal the directory's
/// spelling (the packer's half of the law), and is the package's key.
/// The archive's groups stage LEVEL BY LEVEL: a package's own dep rows
/// mount before any grandchild's, so first-mount-wins resolves a
/// duplicate key at the shallowest declaring package.
pub(crate) fn stage_srczip(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    key: Option<String>,
    declared_by: Option<Spec>,
    pkgs: &mut Vec<StagedPkg>,
) -> Result<(Spec, BTreeMap<Spec, Vec<ProviderFileRecord>>), String> {
    let mut providers: BTreeMap<Spec, Vec<ProviderFileRecord>> = BTreeMap::new();
    let mut queue = vec![Queued {
        prefix: prefix.to_string(),
        row_key: key,
        declared_by,
        expect: None,
    }];
    let mut root: Option<Spec> = None;
    let mut mounted_row_keys: BTreeSet<String> = BTreeSet::new();
    let mut cursor = 0;
    while cursor < queue.len() {
        let item = queue[cursor].clone();
        cursor += 1;
        // first mount wins by ROW KEY: a queued group whose row key is
        // already in `mounted_row_keys` does not mount twice (and its
        // subtree was queued from the first row). The root has no row
        // key; a package's bare name is never the comparison.
        let Queued {
            prefix: at,
            row_key,
            declared_by,
            expect,
        } = item;
        if let Some(key) = &row_key {
            if mounted_row_keys.contains(key) {
                continue;
            }
        }
        let (spec, groups, provider_files) =
            stage_package(entries, &at, declared_by, expect, pkgs)?;
        if !provider_files.is_empty() {
            providers.insert(spec.clone(), provider_files);
        }
        if let Some(key) = row_key {
            mounted_row_keys.insert(key);
        }
        if root.is_none() {
            root = Some(spec.clone());
        }
        for group in groups {
            queue.push(Queued {
                prefix: group.group_prefix,
                row_key: Some(group.row_key),
                declared_by: Some(spec.clone()),
                expect: Some(group.expect),
            });
        }
    }
    let root = root.ok_or_else(|| format!("{prefix}: the archive mounted no package"))?;
    Ok((root, providers))
}

/// Mount one package's own pkg at `prefix` and answer its key plus its
/// declared groups — identity-verified when the package rides under a
/// group directory; [`stage_srczip`] queues the groups.
fn stage_package(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    declared_by: Option<Spec>,
    expect: Option<GroupExpect>,
    pkgs: &mut Vec<StagedPkg>,
) -> Result<(Spec, Vec<PendingGroup>, Vec<ProviderFileRecord>), String> {
    let manifest_key = format!("{prefix}rut.jsonc");
    let manifest_bytes = entries
        .iter()
        .find(|(n, _)| n == &manifest_key)
        .map(|(_, b)| b.as_slice())
        .ok_or_else(|| format!("{prefix}: the archive carries no rut.jsonc"))?;
    let manifest_text = String::from_utf8_lossy(manifest_bytes);
    // the zip boundary parses on the ONE grammar (the manifest grammar
    // has no wire pair), named by the archive entry path so its
    // syntax/duplicate diagnostics carry path:line:col
    let manifest = crate::bundle::parse_manifest_named(&manifest_key, &manifest_text)
        .map_err(|e| e.to_string())?;
    let name = manifest
        .name
        .clone()
        .ok_or_else(|| format!("{manifest_key}: no `name`"))?;
    // the entry mount — ONE shape: `src/index.rut` is the root module
    // (its declared `host function` rows ride beside ordinary source,
    // the compile lowers them); its own-package import edges stage the
    // child files (`{stem}.rut` beside the importing file, or the
    // stem's `index.rut` barrel)
    let root_rel = "src/index.rut";
    let root_text = zip_text(entries, &format!("{prefix}{root_rel}"))
        .ok_or_else(|| format!("{prefix}: no {root_rel} — the root module the manifest names"))?;
    let mods = srczip_mods(entries, prefix, root_rel, &root_text)?;
    // the riding set: this package's manifest bytes + its `src/` entries
    // (relative to the package's prefix) — the one fingerprint every
    // lane hashes
    let src_rows: Vec<(String, Vec<u8>)> = entries
        .iter()
        .filter_map(|(n, b)| {
            n.strip_prefix(prefix)
                .filter(|rel| rel.starts_with("src/"))
                .map(|rel| (rel.to_string(), b.clone()))
        })
        .collect();
    let provider_files =
        crate::bundle::manifest::provider_files_from_entries(entries, prefix, &name, &manifest)
            .map_err(|e| format!("{prefix}rut.jsonc: {e}"))?;
    let provider_rows: Vec<(String, Vec<u8>)> = provider_files
        .iter()
        .map(|p| (p.path.clone(), p.bytes.clone()))
        .collect();
    let fp =
        crate::bundle::identity::pkg_fp_with_providers(manifest_bytes, &src_rows, &provider_rows);
    if let Some(ex) = &expect {
        let computed = format!("{fp:016x}");
        if computed != ex.fp {
            return Err(format!(
                "{}: dep `{}` — the identity {}@{} does not match the group's bytes (@{computed})",
                ex.parent_prefix, ex.row_key, ex.dname, ex.fp
            ));
        }
    }
    let spec = Spec::of(&name, fp).map_err(|e| format!("{prefix}rut.jsonc: {e}"))?;
    // the embedded groups the manifest's rewritten rows name — the
    // `deps` closure, PLUS the root's own `dev-deps` (a dev-dep's rows
    // only ever ride the archive's ROOT manifest — a packed dep's
    // dev-deps refuse at the pack — so mounting them here is the
    // self-build law: the dev table mounts for the root only)
    let groups: Vec<(String, String)> = manifest
        .deps
        .iter()
        .chain(manifest.dev_deps.iter())
        .filter_map(|(key, desc)| {
            desc.get("path")
                .filter(|p| p.starts_with("deps/"))
                .map(|p| (key.clone(), p.clone()))
        })
        .collect();
    let mut files = Vec::with_capacity(1 + mods.len());
    files.push(ModuleSource::root(root_text));
    files.extend(mods.into_values());
    pkgs.push(StagedPkg {
        spec: spec.clone(),
        files,
        manifest,
        declared_by,
        engine_builtin: false,
    });
    let mut staged = Vec::new();
    for (key, path) in groups {
        // identity is the directory's own spelling — read, never
        // hand-typed — and the group's bytes must vouch for it (the
        // child's own stage verifies the same riding set against this
        // expectation)
        let id = path.rsplit('/').next().unwrap_or_default();
        let Some((dname, fp16)) = crate::bundle::identity::parse_identity(id) else {
            return Err(format!(
                "{prefix}: dep `{key}` names {path} — not an identity spelling"
            ));
        };
        let group_prefix = format!("{prefix}{path}/");
        if !entries.iter().any(|(n, _)| n.starts_with(&group_prefix)) {
            return Err(format!(
                "{prefix}: dep `{key}` names {path} — the archive carries no such group"
            ));
        }
        let expect = GroupExpect {
            parent_prefix: prefix.to_string(),
            row_key: key.clone(),
            dname: dname.to_string(),
            fp: fp16.to_string(),
        };
        staged.push(PendingGroup {
            group_prefix,
            row_key: key,
            expect,
        });
    }
    Ok((spec, staged, provider_files))
}
