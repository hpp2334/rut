//! The packer's FS half — the directory's reads and the SOURCE ZIP
//! emission (moved home from rut-native's `pack.rs`, rewritten over the
//! [`Fs`](crate::Fs) and [`Depot`](crate::Depot) seams). The manifest
//! bytes read, the group-source collection, the source-lane tree
//! collection, and the tree gates. Every key is a string; the joins are
//! [`crate::fs::join`]. Same input directory ⇒ byte-identical artifact.

use std::collections::BTreeMap;

use crate::bundle::{
    identity, is_identity, parse_manifest_named, pkg_fp_with_providers, rewrite_for_zip,
    write_srczip, Manifest, MANIFEST_NAME,
};
use crate::depot::Depot;
use crate::fs::{join, normalize, Fs, FsError};
use crate::pack::graph::VisitGuard;
use crate::pack::walk::{
    collect_src_files, provider_files_of, read_lock, walk_dir, EdgeTarget, Loc, World,
};
use crate::pack::{rewrite_dev_deps_for_zip, PackError};
use rut_compiler::{Spec, StagedPkg};

// ---------------------------------------------------------------------
// the seam reads
// ---------------------------------------------------------------------

/// Read one file's bytes through the seam — the pack lane's own error
/// mapping (the `pack: cannot read` shape; the Io arm's one home).
fn fs_read(fs: &dyn Fs, key: &str) -> Result<Vec<u8>, PackError> {
    fs.read(key).map_err(|e| match e {
        FsError::Io(io) => PackError::io(key, io),
        FsError::Other(t) => PackError::law(format!("pack: cannot read {key}: {t}")),
    })
}

/// Map a seam failure to the pack error at `key` (the same shape as
/// [`fs_read`], for the reads that branch on absence first).
fn fs_err(key: &str, e: FsError) -> PackError {
    match e {
        FsError::Io(io) => PackError::io(key, io),
        FsError::Other(t) => PackError::law(format!("pack: cannot read {key}: {t}")),
    }
}

/// The root manifest's bytes.
fn manifest_bytes_of(fs: &dyn Fs, dir: &str) -> Result<Vec<u8>, PackError> {
    let key = join(dir, MANIFEST_NAME);
    fs.read(&key).map_err(|e| fs_err(&key, e))
}

/// The root manifest, parsed + name-gated — the lane's head.
fn root_manifest_of(fs: &dyn Fs, dir: &str) -> Result<(Manifest, String), PackError> {
    let manifest_bytes = manifest_bytes_of(fs, dir)?;
    let manifest_key = join(dir, MANIFEST_NAME);
    let manifest_text = String::from_utf8(manifest_bytes)
        .map_err(|_| PackError::law(format!("pack: {manifest_key}: not UTF-8")))?;
    let manifest = parse_manifest_named(&manifest_key, &manifest_text)?;
    if manifest.name.is_none() {
        return Err(PackError::law(format!(
            "pack: {manifest_key} has no `name`"
        )));
    }
    Ok((manifest, manifest_text))
}

/// The walked root: the world (drained by the caller) and the root's
/// key — the root's manifest gates have already run.
type WalkedRoot<'a> = (World<'a>, Spec);

/// The pack lane's shared head: the manifest gates, then the closure
/// walk over the depot — the root's key answers, name-checked.
fn walked_root<'a>(
    fs: &'a dyn Fs,
    depot: &'a dyn Depot,
    dir: &str,
) -> Result<WalkedRoot<'a>, PackError> {
    let (manifest, _text) = root_manifest_of(fs, dir)?;
    let lock = read_lock(fs, dir).map_err(|e| PackError::law(format!("pack: {e}")))?;
    let mut world = World::new(depot);
    let root =
        walk_dir(&mut world, fs, dir, &lock).map_err(|e| PackError::law(format!("pack: {e}")))?;
    let manifest_key = join(dir, MANIFEST_NAME);
    if root.pkg() != manifest.name.as_deref().unwrap_or_default() {
        return Err(PackError::law(format!(
            "pack: {manifest_key} names itself `{}` — expected `{}`",
            root.pkg(),
            manifest.name.as_deref().unwrap_or_default(),
        )));
    }
    Ok((world, root))
}

// ---------------------------------------------------------------------
// the source lane (the source zip)
// ---------------------------------------------------------------------

/// Pack the directory at `dir` into a deterministic SOURCE ZIP — the
/// directory grammar over the wire: `rut.jsonc` (rewritten: every dep
/// row points inside at `deps/<name>@<fp16>`) + `src/**` + every dep
/// embedded under `deps/` as its own self-contained tree. Url bytes
/// ride the DEPOT (pack never downloads); the closure walk runs first,
/// so a tree that cannot mount refuses here too.
pub(super) fn pack_source(
    fs: &dyn Fs,
    depot: &dyn Depot,
    dir: &str,
) -> Result<super::Packed, PackError> {
    let (manifest, manifest_text) = root_manifest_of(fs, dir)?;
    let name = manifest.name.clone().unwrap_or_default();
    let (mut world, root) = walked_root(fs, depot, dir)?;
    let manifest_key = join(dir, MANIFEST_NAME);
    if root.pkg() != name {
        return Err(PackError::law(format!(
            "pack: {manifest_key} names itself `{}` — expected `{name}`",
            root.pkg(),
        )));
    }
    // the post-order collector — a node's fingerprint covers its
    // REWRITTEN manifest, which embeds its deps' identities, so deps
    // fingerprint first
    let mut memo: BTreeMap<String, StagedNode> = BTreeMap::new();
    let mut visiting = VisitGuard::new();
    let mut node = collect_tree(
        fs,
        &world,
        dir,
        &manifest_text,
        &root,
        &manifest,
        &mut visiting,
        &mut memo,
    )?;
    // the ROOT's dev-deps ride the archive (the self-build's closure —
    // the walk's law: the dev table mounts for the root only, and the
    // source zip IS the root's own build input); a dep's dev-deps
    // refuse in collect_tree, so only the root's ever arrive here
    let mut dev_rows: BTreeMap<String, String> = BTreeMap::new();
    let root_name = manifest.name.as_deref().unwrap_or_default().to_string();
    for spec in manifest.dev_deps.keys() {
        let target = world.edge(&root, spec).cloned().ok_or_else(|| {
            PackError::law(format!("pack: dev-dep `{spec}` has no walked target"))
        })?;
        let staged = match target {
            EdgeTarget::Missed => continue,
            EdgeTarget::Pkg(target_spec) => {
                visiting
                    .enter(dir, &root_name)
                    .map_err(|m| PackError::law(format!("pack: {m}")))?;
                let result = collect_world_node(fs, &world, &target_spec, &mut visiting, &mut memo);
                visiting.leave();
                result?
            }
        };
        dev_rows.insert(spec.clone(), format!("deps/{}", staged.ident));
        for (n, b) in staged.entries {
            node.entries
                .push((format!("deps/{}/{}", staged.ident, n), b));
        }
    }
    if !dev_rows.is_empty() {
        // the manifest inside the archive points its dev rows inside
        let staged_manifest = String::from_utf8(
            node.entries
                .iter()
                .find(|(n, _)| n == MANIFEST_NAME)
                .expect("the staged manifest rides the node")
                .1
                .clone(),
        )
        .expect("the manifest is UTF-8");
        let manifest_with_dev = rewrite_dev_deps_for_zip(&staged_manifest, &dev_rows)
            .map_err(|e| PackError::law(format!("pack: {e}")))?;
        for entry in node.entries.iter_mut() {
            if entry.0 == MANIFEST_NAME {
                entry.1 = manifest_with_dev.clone().into_bytes();
            }
        }
    }
    // the entry order: `rut.jsonc` first, everything else sorted —
    // the deterministic face of the archive
    let mut entries = node.entries;
    entries.sort_by(|a, b| {
        let a_root = a.0 == MANIFEST_NAME;
        let b_root = b.0 == MANIFEST_NAME;
        b_root.cmp(&a_root).then_with(|| a.0.cmp(&b.0))
    });
    let bytes = write_srczip(&entries).map_err(|e| PackError::law(format!("pack: {e}")))?;
    Ok(super::Packed::new(
        bytes,
        std::mem::take(&mut world.missing),
        std::mem::take(&mut world.origins),
    ))
}

/// One collected package's staged shape: its entries relative to the
/// package root (`rut.jsonc`, `src/**`, `deps/<ident>/…`) and its tree
/// fingerprint — the REWRITTEN manifest plus the `src/` sources, so
/// the same closure content lands at the same identity wherever it
/// embeds.
#[derive(Clone)]
struct StagedNode {
    entries: Vec<(String, Vec<u8>)>,
    ident: String,
}

/// Collect one package's staged tree, post-order: its deps first
/// (the rewritten manifest embeds their identities), then the
/// rewrite, the fingerprint, the validation gates.
#[allow(clippy::too_many_arguments)] // the staged walk threads exactly this state
fn collect_tree(
    fs: &dyn Fs,
    world: &World<'_>,
    dir_key: &str,
    manifest_text: &str,
    mount_key: &Spec,
    manifest: &Manifest,
    visiting: &mut VisitGuard,
    memo: &mut BTreeMap<String, StagedNode>,
) -> Result<StagedNode, PackError> {
    // the cycle guard's identity: the lexically normalized key (the
    // walk never descends links, so the lexical identity is sound)
    let canon = normalize(dir_key);
    let name = mount_key.pkg();
    if let Some(msg) = visiting.cycle_if_active(&canon, name) {
        return Err(PackError::law(format!("pack: {msg}")));
    }
    if let Some(hit) = memo.get(&canon) {
        return Ok(StagedNode {
            entries: hit.entries.clone(),
            ident: hit.ident.clone(),
        });
    }
    visiting
        .enter(&canon, name)
        .map_err(|m| PackError::law(format!("pack: {m}")))?;
    let out = collect_tree_body(
        fs,
        world,
        dir_key,
        &canon,
        manifest_text,
        mount_key,
        manifest,
        visiting,
        memo,
    );
    visiting.leave();
    out
}

/// The body of [`collect_tree`] under the active visiting frame.
#[allow(clippy::too_many_arguments)] // the staged walk threads exactly this state
fn collect_tree_body(
    fs: &dyn Fs,
    world: &World<'_>,
    dir_key: &str,
    canon: &str,
    manifest_text: &str,
    mount_key: &Spec,
    manifest: &Manifest,
    visiting: &mut VisitGuard,
    memo: &mut BTreeMap<String, StagedNode>,
) -> Result<StagedNode, PackError> {
    // the deps, post-order — each row stages the target the walk
    // mounted (never a fresh manifest/path read)
    let mut rows: BTreeMap<String, String> = BTreeMap::new();
    let mut embedded: Vec<(String, Vec<u8>)> = Vec::new();
    for spec in manifest.deps.keys() {
        let target = world
            .edge(mount_key, spec)
            .cloned()
            .ok_or_else(|| PackError::law(format!("pack: dep `{spec}` has no walked target")))?;
        let node = match target {
            EdgeTarget::Missed => continue,
            EdgeTarget::Pkg(target_spec) => {
                collect_world_node(fs, world, &target_spec, visiting, memo)?
            }
        };
        rows.insert(spec.clone(), format!("deps/{}", node.ident));
        for (n, b) in node.entries {
            embedded.push((format!("deps/{}/{}", node.ident, n), b));
        }
    }
    // the tree files: everything under `src/`, dot entries skipped
    let src_files =
        collect_src_files(fs, dir_key).map_err(|e| PackError::law(format!("pack: {e}")))?;
    // source diagnostics precede the tree gates: parse, doubled
    // module spellings, and specifier refusals first
    crate::pack::check::check_sources(fs, dir_key, &src_files)?;
    // the declared provider artifacts (channel placement validated at the
    // manifest grammar; existence/regular-file/undeclared-channel files
    // validated here)
    let provider_files = provider_files_of(fs, dir_key, manifest)
        .map_err(|e| PackError::law(format!("pack: {e}")))?;
    // the validation gates: no `.rut` outside `src/`; nothing under
    // `src/` the mount never reads
    let mounted = world
        .pkg(mount_key)
        .expect("the walk mounted every staged spec");
    validate_tree(fs, dir_key, mounted)?;
    // the rewrite: every collected row points inside, the wire rows
    // drop; a recorded miss keeps its url spelling (the partial
    // closure's honest manifest)
    let missed: Vec<String> = world.missing.iter().map(|m| m.url().to_string()).collect();
    let rewritten = rewrite_for_zip(manifest_text, &rows, &missed)
        .map_err(|e| PackError::law(format!("pack: {e}")))?;
    // the publication identity: the rewritten manifest + every `src/`
    // file + every declared provider artifact path+bytes
    let fp = pkg_fp_with_providers(rewritten.as_bytes(), &src_files, &provider_files);
    // the staged dir's spelling: the mount key, content-fingerprinted
    // — UNLESS the row already spells an identity (a committed tree's
    // rewritten rows): the identity IS the content-derived pointer, so
    // it rides as-is
    let base = canon.rsplit('/').next().unwrap_or_default();
    let ident = if is_identity(base) {
        base.to_string()
    } else {
        identity(mount_key.pkg(), &format!("{fp:016x}"))
    };
    let mut entries = vec![(MANIFEST_NAME.to_string(), rewritten.into_bytes())];
    entries.extend(src_files);
    entries.extend(provider_files);
    entries.extend(embedded);
    let node = StagedNode { entries, ident };
    memo.insert(canon.to_string(), node.clone());
    Ok(node)
}

/// Collect the staged node for one walked target package: directory
/// packages recurse through [`collect_tree`]; staged source-zip roots
/// ride their depot entries verbatim.
fn collect_world_node(
    fs: &dyn Fs,
    world: &World<'_>,
    spec: &Spec,
    visiting: &mut VisitGuard,
    memo: &mut BTreeMap<String, StagedNode>,
) -> Result<StagedNode, PackError> {
    match world.locs.get(spec) {
        Some(Loc::Staged) => collect_staged_node(spec, world),
        Some(Loc::Dir) | None => {
            let source = world
                .dir_source(spec)
                .ok_or_else(|| PackError::law(format!("pack: `{spec}` has no directory source")))?;
            let pkg = world
                .pkg(spec)
                .ok_or_else(|| PackError::law(format!("pack: `{spec}` is not mounted")))?;
            collect_tree(
                fs,
                world,
                &source.dir,
                &source.manifest_text,
                spec,
                &pkg.manifest,
                visiting,
                memo,
            )
        }
    }
}

/// A pinned url dep's staged node — the walk's staged entries read back
/// (the same tree the walk mounted; the ledger's miss gate skipped the
/// row, so a miss never reaches here). A source zip's tree rides
/// VERBATIM (its own rewritten rows resolve inside its subtree), its
/// fingerprint over its own `rut.jsonc` + `src/` sources.
fn collect_staged_node(spec: &Spec, world: &World<'_>) -> Result<StagedNode, PackError> {
    let entries = world
        .staged_tree(spec)
        .ok_or_else(|| PackError::law(format!("pack: `{spec}` has no staged tree")))?;
    let pkg = world
        .pkg(spec)
        .ok_or_else(|| PackError::law(format!("pack: `{spec}` is not mounted")))?;
    let manifest_bytes = entries
        .iter()
        .find(|(n, _)| n == MANIFEST_NAME)
        .map(|(_, b)| b.as_slice())
        .ok_or_else(|| {
            PackError::law(format!(
                "pack: `{spec}`: no `{MANIFEST_NAME}` at the source-zip root"
            ))
        })?;
    let pkg_name = pkg.manifest.name.as_deref().unwrap_or_else(|| spec.pkg());
    let src_rows: Vec<(String, Vec<u8>)> = entries
        .iter()
        .filter(|(n, _)| n.starts_with("src/"))
        .cloned()
        .collect();
    let provider_files =
        crate::bundle::manifest::provider_files_from_entries(entries, "", pkg_name, &pkg.manifest)
            .map_err(|e| PackError::law(format!("pack: `{spec}`: {e}")))?;
    let provider_rows: Vec<(String, Vec<u8>)> = provider_files
        .into_iter()
        .map(|p| (p.path, p.bytes))
        .collect();
    let fp = pkg_fp_with_providers(manifest_bytes, &src_rows, &provider_rows);
    Ok(StagedNode {
        entries: entries.to_vec(),
        ident: identity(pkg_name, &format!("{fp:016x}")),
    })
}

fn collect_files_under(
    fs: &dyn Fs,
    at: &str,
    root: &str,
    out: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), PackError> {
    let entries = fs.list(at).map_err(|e| fs_err(at, e))?;
    for stat in entries {
        let child = join(at, stat.name());
        // a link to a DIRECTORY never enters the source tree: the
        // unfollowed read fails with the opaque `Is a directory`, so
        // refuse it by name. A link to a FILE is read like the file it
        // names (the mount's cycle guard relies on the aliasing).
        if stat.is_symlink() {
            if let Err(FsError::Io(e)) = fs.read(&child) {
                if e.kind() == std::io::ErrorKind::IsADirectory {
                    return Err(PackError::law(format!(
                        "pack: {child}: a symbolic link to a directory never enters the source tree \
                         — replace it with a real directory or delete it"
                    )));
                }
            }
        }
        if stat.is_dir() {
            collect_files_under(fs, &child, root, out)?;
        } else {
            let prefix = if root.is_empty() || root.ends_with('/') {
                root.to_string()
            } else {
                format!("{root}/")
            };
            let rel = child.strip_prefix(&prefix).unwrap_or(&child).to_string();
            let bytes = fs_read(fs, &child)?;
            out.push((rel, bytes));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------
// the tree gates
// ---------------------------------------------------------------------

/// The pack-time tree laws (one gate): no `.rut` file outside the `src/`
/// shell (a nested package root — a dir with its own `rut.jsonc` — is
/// not this pkg's code and skips), and nothing under `src/` the mount
/// never reads — an undeclared `.rut` is either dead (delete it) or a
/// mistake (declare it), never a silent ride-along.
fn validate_tree(fs: &dyn Fs, dir: &str, mounted: &StagedPkg) -> Result<(), PackError> {
    // every file under the dir, dot entries skipped
    let mut all = Vec::new();
    collect_files_under(fs, dir, dir, &mut all)?;
    // nested package roots (a dir with its own `rut.jsonc`) are their
    // own business — their trees drop from this pkg's gates entirely
    let nested: Vec<String> = all
        .iter()
        .filter_map(|(rel, _)| {
            rel.strip_suffix(MANIFEST_NAME)
                .filter(|prefix| !prefix.is_empty())
                .map(str::to_string)
        })
        .collect();
    let own: Vec<&(String, Vec<u8>)> = all
        .iter()
        .filter(|(rel, _)| {
            rel == MANIFEST_NAME || !nested.iter().any(|prefix| rel.starts_with(prefix))
        })
        .collect();
    // gate A — no `.rut` outside the `src/` shell
    for (rel, _) in &own {
        if rel.ends_with(".rut") && !rel.starts_with("src/") {
            return Err(PackError::law(format!(
                "pack: {}: rut code rides only under a `src/` shell — move it under `src/` or delete it",
                join(dir, rel)
            )));
        }
    }
    // gate B — every `src/**.rut` is mounted: the root file, or a
    // file an import edge staged. The mount's rows carry the module
    // path (root-relative under `src/`) — the gate compares module
    // paths, never a name re-derived from the file's shape.
    for (rel, _) in &own {
        if !rel.starts_with("src/") || !rel.ends_with(".rut") {
            continue;
        }
        let src_rel = &rel["src/".len()..];
        let declared = mounted
            .files
            .iter()
            .any(|m| m.module_path.as_str() == src_rel);
        if !declared {
            return Err(PackError::law(format!(
                "pack: {}: nothing imports this module — import it (`import {{ .. }} from \"...\"`) or delete it",
                join(dir, rel)
            )));
        }
    }
    Ok(())
}
