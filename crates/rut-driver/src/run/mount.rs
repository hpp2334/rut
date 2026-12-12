//! The source-zip staging — the Bundle-reading half of the mount act.
//! Archive entries go in, the engine's staged rows
//! ([`rut_compiler::Mounted`]) come out: the row vocabulary is the
//! compiler's public input face (`rut_compiler::{Mounted, MountedBody}`),
//! and this module is the load lane that stages it. Nothing compiles
//! here.

use std::collections::BTreeMap;

use rut_ast::parser::Mode;

use rut_compiler::mods::{child_dir, child_probes, mount_mod_children, ChildLookup, ModSource};
use rut_compiler::{Mounted, MountedBody};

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
/// file's directory has one home, [`rut_compiler::mods::child_dir`] (the
/// parent's root-relative record), so a single-file parent
/// `src/m/a.rut` probes `src/m/b/…`, never `src/m/a/b/…`. The read
/// closure remembers each mounted child's record by mod path (the root
/// seeded with its own `src/`-relative name) — the record is also what
/// it lays down for the display law. [`rut_compiler::mods::mount_mod_children`]
/// with the archive lookup; `root_rel` (prefix-joined) is the root's
/// file identity for the cycle guard.
fn srczip_mods(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    root_rel: &str,
    root_text: &str,
    mode: Mode,
    child_file: &str,
) -> Result<BTreeMap<String, ModSource>, String> {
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
    // directory: `tool/mod.d.rut` under a root at `src/app/mod.d.rut`,
    // `mod.rut`'s own directory empty for the default root)
    let root_dir = child_dir(&root_record).to_string();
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
        let (dir_rel, file_rel) = child_probes(parent_file, child, child_file);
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
    mount_mod_children(
        root_text,
        &format!("{prefix}{root_rel}"),
        mode,
        child_file,
        &mut read,
        &mut |_| {},
    )
}

/// Mount one package under `prefix` — the source-zip root (`""`), or an
/// embedded `deps/<name>@<fp16>/` group (`spec` then carries the
/// group's row key, `mounted_by` the declaring pkg). The tree mounts by
/// DECLARATION over the entries
/// ([`rut_compiler::mods::mount_mod_children`]
/// with a lookup resolving the two child spellings against the
/// archive), and the embedded groups' identities are VERIFIED —
/// `fp16_of_tree` over the group's own files must equal the directory's
/// spelling (the packer's half of the law). The archive's groups stage
/// LEVEL BY LEVEL: a package's own dep rows mount before any
/// grandchild's, so first-mount-wins resolves a duplicate key at the
/// shallowest declaring package.
pub(crate) fn stage_srczip(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    spec: Option<String>,
    mounted_by: Option<String>,
    pkgs: &mut Vec<Mounted>,
) -> Result<(), String> {
    let mut queue: Vec<(String, Option<String>, Option<String>)> =
        vec![(prefix.to_string(), spec, mounted_by)];
    let mut cursor = 0;
    while cursor < queue.len() {
        let (at, key, by) = queue[cursor].clone();
        cursor += 1;
        // first mount wins: a row key already mounted in this archive does
        // not mount twice (and its subtree was queued from the first row)
        if let Some(key) = &key {
            if pkgs.iter().any(|p| p.spec == *key) {
                continue;
            }
        }
        let (my_spec, groups) = stage_package(entries, &at, key, by, pkgs)?;
        for (group, group_prefix) in groups {
            queue.push((group_prefix, Some(group), Some(my_spec.clone())));
        }
    }
    Ok(())
}

/// Mount one package's own pkg at `prefix` and answer its declared
/// groups as `(row key, absolute group prefix)` — identity-verified,
/// not yet mounted; [`stage_srczip`] queues them.
fn stage_package(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    spec: Option<String>,
    mounted_by: Option<String>,
    pkgs: &mut Vec<Mounted>,
) -> Result<(String, Vec<(String, String)>), String> {
    let manifest_text = zip_text(entries, &format!("{prefix}rut.jsonc"))
        .ok_or_else(|| format!("{prefix}: the archive carries no rut.jsonc"))?;
    // the zip boundary parses on the ONE grammar (the manifest grammar
    // has no wire pair)
    let manifest = crate::bundle::parse_manifest(&manifest_text)
        .map_err(|e| format!("{prefix}rut.jsonc: {e}"))?;
    let name = manifest
        .name
        .clone()
        .ok_or_else(|| format!("{prefix}rut.jsonc: no `name`"))?;
    // the entry mount, by pkg type — the dir lane's own dispatch: a
    // HOST pkg's surface is a `.d.rut` (a spelled `entry.type` wins,
    // `src/mod.d.rut` the default root), LOWERED to host rows — the
    // rows are `pub host fn` only (a surface `pub const` refuses at
    // the lowering; the host-surface const lane is gone); a LIB
    // pkg's body is `src/mod.rut` (a spelled decl surface on a lib
    // is the dir lane's law — refused here, named)
    let pkg = match manifest.pkg_type {
        crate::bundle::PkgType::Host => {
            let rel = match &manifest.entry.type_path {
                Some(tp) => tp.trim_start_matches("./").to_string(),
                None => "mod.d.rut".to_string(),
            };
            let root_rel = format!("src/{rel}");
            let root_text = zip_text(entries, &format!("{prefix}{root_rel}")).ok_or_else(|| {
                format!("{prefix}: no {root_rel} — the entry surface the manifest names")
            })?;
            let mods = srczip_mods(
                entries,
                prefix,
                &root_rel,
                &root_text,
                Mode::Decl,
                "mod.d.rut",
            )?;
            let mut m = rut_compiler::decl::lower_decl_module(
                &root_text,
                &mods,
                &format!("{prefix}{root_rel}"),
            )
            .map_err(|e| format!("{prefix}{root_rel}: {e}"))?;
            m.entry = manifest.entry.clone();
            m
        }
        crate::bundle::PkgType::Lib => {
            // the dir lane's own mount law: `src/mod.rut` is the root
            // body when it exists (a spelled `entry.type` beside it is
            // the surface, never the root); no `mod.rut` with a
            // spelled `entry.type` is the surface-only dev state; a
            // lib with neither refuses
            let body_rel = "src/mod.rut";
            let body_text = zip_text(entries, &format!("{prefix}{body_rel}"));
            let (root_rel, root_text, is_decl) = if let Some(text) = body_text {
                ("src/mod.rut".to_string(), text, false)
            } else if let Some(tp) = &manifest.entry.type_path {
                let rel = format!("src/{}", tp.trim_start_matches("./"));
                let text = zip_text(entries, &format!("{prefix}{rel}")).ok_or_else(|| {
                    format!("{prefix}: no {rel} — the entry surface the manifest names")
                })?;
                (rel, text, true)
            } else {
                return Err(format!(
                    "{prefix}: no {body_rel} — the entry module the manifest names"
                ));
            };
            let mods = if is_decl {
                // the surface-only dev state mounts no children (the
                // compile refuses a decl-mode pkg carrying mods — the
                // dir lane's law)
                Default::default()
            } else {
                srczip_mods(
                    entries,
                    prefix,
                    &root_rel,
                    &root_text,
                    Mode::Impl,
                    "mod.rut",
                )?
            };
            Mounted {
                spec: String::new(),
                entry: manifest.entry.clone(),
                body: MountedBody::Source {
                    text: root_text,
                    is_decl,
                },
                mods,
                manifest: crate::bundle::Manifest::default(),
                mounted_by: None,
                engine_core: false,
            }
        }
    };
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
    let my_spec = spec.unwrap_or_else(|| name.clone());
    let pkg = Mounted {
        manifest,
        mounted_by,
        ..pkg.named(&my_spec)
    };
    pkgs.push(pkg);
    let mut staged = Vec::new();
    for (key, path) in groups {
        // identity is the directory's own spelling — read, never
        // hand-typed — and the group's bytes must vouch for it: the
        // group's own files (the rewritten manifest + `src/` — the
        // group's embedded `deps/` subtree rides the archive but is not
        // part of the fingerprint) hash tree-flavored, exactly as the
        // packer staged them.
        let id = path.rsplit('/').next().unwrap_or_default();
        let Some((dname, fp)) = crate::bundle::identity::parse_identity(id) else {
            return Err(format!(
                "{prefix}: dep `{key}` names {path} — not an identity spelling"
            ));
        };
        let group_prefix = format!("{prefix}{path}/");
        let files: Vec<(String, Vec<u8>)> = entries
            .iter()
            .filter(|(n, _)| n.starts_with(&group_prefix))
            .map(|(n, b)| (n[group_prefix.len()..].to_string(), b.clone()))
            .collect();
        if files.is_empty() {
            return Err(format!(
                "{prefix}: dep `{key}` names {path} — the archive carries no such group"
            ));
        }
        let own: Vec<(String, Vec<u8>)> = files
            .iter()
            .filter(|(rel, _)| !rel.starts_with("deps/"))
            .cloned()
            .collect();
        let computed = crate::bundle::identity::fp16_of_tree(&own);
        if computed != fp {
            return Err(format!(
                "{prefix}: dep `{key}` — the identity {dname}@{fp} does not match the group's bytes (@{computed})"
            ));
        }
        staged.push((key, group_prefix));
    }
    Ok((my_spec, staged))
}
