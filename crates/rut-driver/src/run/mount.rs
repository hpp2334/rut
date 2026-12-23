//! The source-zip staging — the Bundle-reading half of the staging act.
//! Archive entries go in, the engine's staged rows
//! ([`rut_compiler::StagedPkg`]) come out: the row vocabulary is the
//! compiler's public input face, and this module is the load lane that
//! stages it. Nothing compiles here.

use std::collections::{BTreeMap, BTreeSet};

use rut_compiler::StagedPkg;
use rut_compiler::{ChildLookup, ModuleEdges, ModuleSource, Spec};

/// one zip entry's text, decoded — `None` when the name is absent
/// (a missing module is the caller's loud error to name)
fn zip_text(entries: &[(String, Vec<u8>)], rel: &str) -> Option<String> {
    entries
        .iter()
        .find(|(n, _)| n == rel)
        .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
}

/// The declaration-driven mod tree over the archive: every
/// `mod NAME;` in `root_text` resolves against the zip's two child
/// spellings BESIDE THE DECLARING FILE — `<parent dir>/NAME/<child_file>`
/// and `<parent dir>/NAME.rut` — both present is the loader's loud
/// ambiguity, either alone mounts, neither the loud miss. The parent
/// file's directory has one home, [`rut_compiler::ModuleEdges::child_dir`] (the
/// parent's root-relative record), so a single-file parent
/// `src/m/a.rut` probes `src/m/b/…`, never `src/m/a/b/…`. The read
/// closure remembers each mounted child's record by mod path (the root
/// seeded with its own `src/`-relative name) — the record is also what
/// it lays down for the display law. [`rut_compiler::ModuleEdges::children`]
/// with the archive lookup; `root_rel` (prefix-joined) is the root's
/// file identity for the cycle guard.
fn srczip_mods(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    root_rel: &str,
    root_text: &str,
    child_file: &str,
) -> Result<BTreeMap<String, ModuleSource>, String> {
    let base = format!("{prefix}src/");
    // the parents' records by mod path — the root's `src/`-relative
    // name, each child's entry key stripped of `{prefix}src/`. This
    // map is the PROBE chain (a parent's file, as `child_probes` reads
    // it), so it stays `src/`-relative; the DISPLAY record handed back
    // to the mount is this key minus the root's own directory.
    let root_record = root_rel
        .strip_prefix("src/")
        .unwrap_or(root_rel)
        .to_string();
    // THE ROOT'S OWN DIRECTORY — the display law's prefix (the FS
    // lane's record is the found file relative to the ROOT FILE's
    // directory: `tool/mod.rut` under a root at `src/app/mod.rut`,
    // `mod.rut`'s own directory empty for the default root)
    let root_dir = ModuleEdges::child_dir(&root_record).to_string();
    let display = |rel: &str| -> String {
        // the subtraction is a no-op for the default root (the prefix
        // is empty), so the flat-root records stay byte-identical
        match rel.strip_prefix(&format!("{root_dir}/")) {
            Some(rest) => rest.to_string(),
            None => rel.to_string(),
        }
    };
    let mut records: BTreeMap<String, String> =
        BTreeMap::from([(String::new(), root_record.clone())]);
    let mut read = |parent: &str, child: &str| -> Result<ChildLookup, String> {
        let parent_file = records
            .get(parent)
            .map_or(root_record.as_str(), String::as_str);
        let (dir_rel, file_rel) = ModuleEdges::child_probes(parent_file, child, child_file);
        let dir_form = format!("{base}{dir_rel}");
        let file_form = format!("{base}{file_rel}");
        let child_path = if parent.is_empty() {
            child.to_string()
        } else {
            format!("{parent}/{child}")
        };
        match (zip_text(entries, &dir_form), zip_text(entries, &file_form)) {
            (Some(_), Some(_)) => Ok(ChildLookup::Ambiguous),
            (Some(text), None) => {
                records.insert(child_path, dir_rel.clone());
                Ok(ChildLookup::Found {
                    text,
                    canon: dir_form,
                    file: display(&dir_rel),
                })
            }
            (None, Some(text)) => {
                records.insert(child_path, file_rel.clone());
                Ok(ChildLookup::Found {
                    text,
                    canon: file_form,
                    file: display(&file_rel),
                })
            }
            (None, None) => Ok(ChildLookup::Missing),
        }
    };
    // the source-zip wire lane: no ledger rides it (a parsed srczip
    // cannot carry the pack-time ledger) — a declared-but-missing child
    // mounts childless, the compile's use-site miss is the loud half
    ModuleEdges::children(
        root_text,
        &format!("{prefix}{root_rel}"),
        child_file,
        &mut rut_ir::Interner::new(),
        &mut read,
        &mut |_| {},
    )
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
) -> Result<Spec, String> {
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
        let (spec, groups) = stage_package(entries, &at, declared_by, expect, pkgs)?;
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
    root.ok_or_else(|| format!("{prefix}: the archive mounted no package"))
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
) -> Result<(Spec, Vec<PendingGroup>), String> {
    let manifest_key = format!("{prefix}rut.jsonc");
    let manifest_bytes = entries
        .iter()
        .find(|(n, _)| n == &manifest_key)
        .map(|(_, b)| b.as_slice())
        .ok_or_else(|| format!("{prefix}: the archive carries no rut.jsonc"))?;
    let manifest_text = String::from_utf8_lossy(manifest_bytes);
    // the zip boundary parses on the ONE grammar (the manifest grammar
    // has no wire pair)
    let manifest = crate::bundle::parse_manifest(&manifest_text)
        .map_err(|e| format!("{prefix}rut.jsonc: {e}"))?;
    let name = manifest
        .name
        .clone()
        .ok_or_else(|| format!("{prefix}rut.jsonc: no `name`"))?;
    // the entry mount — ONE shape: `src/mod.rut` is the root module
    // (its declared `host fn` rows ride beside ordinary source, the
    // compile lowers them); its `mod` declarations mount the child
    // tree (`NAME/mod.rut` beside the declaring file, or the
    // single-file `NAME.rut`)
    let root_rel = "src/mod.rut";
    let root_text = zip_text(entries, &format!("{prefix}{root_rel}"))
        .ok_or_else(|| format!("{prefix}: no {root_rel} — the root module the manifest names"))?;
    let mods = srczip_mods(entries, prefix, root_rel, &root_text, "mod.rut")?;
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
    let fp = crate::bundle::identity::pkg_fp(manifest_bytes, &src_rows);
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
    Ok((spec, staged))
}
