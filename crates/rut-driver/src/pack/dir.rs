//! The packer's FS half — the directory's reads and the SOURCE ZIP
//! emission (moved home from rut-native's `pack.rs`, rewritten over the
//! [`Fs`](crate::Fs) and [`Depot`](crate::Depot) seams). The manifest
//! bytes read (the retired-name refusal included), the group-source
//! collection, the source-lane tree collection, and the tree gates.
//! Every key is a string; the joins are [`crate::fs::join`]. Same input
//! directory ⇒ byte-identical artifact.

use std::collections::BTreeMap;

use crate::bundle::{
    fp16_of_tree, identity, parse_manifest, rewrite_for_zip, write_srczip, Manifest, PkgType,
    MANIFEST_NAME,
};
use crate::depot::Depot;
use crate::fs::{join, normalize, Fs, FsError};
use crate::pack::walk::{mount_key_for, read_lock, walk_dir, World, MANIFEST_RETIRED};
use crate::pack::{rewrite_dev_deps_for_zip, PackError};
use rut_compiler::Mounted;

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

/// The root manifest's bytes — the retired-name refusal rides the read
/// (no fallback lane reads `rut.json`).
fn manifest_bytes_of(fs: &dyn Fs, dir: &str) -> Result<Vec<u8>, PackError> {
    let key = join(dir, MANIFEST_NAME);
    match fs.read(&key) {
        Ok(bytes) => Ok(bytes),
        Err(_) if fs.read(&join(dir, MANIFEST_RETIRED)).is_ok() => {
            // the retired manifest name: the pointed cutover refusal —
            // no fallback lane reads it
            Err(PackError::law(format!(
                "pack: {} found — the manifest is `{}` (JSONC: comments and trailing commas legal) \
                 since wire 9; re-name the file or re-pack the directory",
                join(dir, MANIFEST_RETIRED),
                MANIFEST_NAME,
            )))
        }
        Err(e) => Err(fs_err(&key, e)),
    }
}

/// The root manifest, parsed + name-gated — the lane's head.
fn root_manifest_of(fs: &dyn Fs, dir: &str) -> Result<(Manifest, String), PackError> {
    let manifest_bytes = manifest_bytes_of(fs, dir)?;
    let manifest_key = join(dir, MANIFEST_NAME);
    let manifest_text = String::from_utf8(manifest_bytes)
        .map_err(|_| PackError::law(format!("pack: {manifest_key}: not UTF-8")))?;
    let manifest = parse_manifest(&manifest_text)?;
    if manifest.name.is_none() {
        return Err(PackError::law(format!(
            "pack: {manifest_key} has no `name`"
        )));
    }
    Ok((manifest, manifest_text))
}

/// The walked root: the world (drained by the caller), the root's
/// name, the pin map, the parsed manifest.
type WalkedRoot<'a> = (
    World<'a>,
    String,
    BTreeMap<String, (String, String)>,
    Manifest,
);

/// The pack lane's shared head: the manifest gates, then the closure
/// walk over the depot — the root's name answers, name-checked.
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
    if root != manifest.name.as_deref().unwrap_or_default() {
        return Err(PackError::law(format!(
            "pack: {manifest_key} names itself `{root}` — expected `{}`",
            manifest.name.as_deref().unwrap_or_default(),
        )));
    }
    Ok((world, root, lock, manifest))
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
    let (mut world, root, lock, _manifest) = walked_root(fs, depot, dir)?;
    let manifest_key = join(dir, MANIFEST_NAME);
    if root != name {
        return Err(PackError::law(format!(
            "pack: {manifest_key} names itself `{root}` — expected `{name}`",
        )));
    }
    // the post-order collector — a node's fingerprint covers its
    // REWRITTEN manifest, which embeds its deps' identities, so deps
    // fingerprint first
    let mut memo: BTreeMap<String, StagedNode> = BTreeMap::new();
    let mut node = collect_tree(
        fs,
        dir,
        &manifest_text,
        &name,
        &manifest,
        &world,
        &lock,
        &mut memo,
    )?;
    // the ROOT's dev-deps ride the archive (the self-build's closure —
    // the walk's law: the dev table mounts for the root only, and the
    // source zip IS the root's own build input); a dep's dev-deps
    // refuse in collect_tree, so only the root's ever arrive here
    let mut dev_rows: BTreeMap<String, String> = BTreeMap::new();
    for (spec, desc) in &manifest.dev_deps {
        if let Some(url) = desc.get("url") {
            // the walk recorded the miss — the dev dep stages nothing
            // (the row keeps its url spelling; the self-build's use
            // fails at compile, the doors' signal)
            if world.missed(url) {
                continue;
            }
            let (pkg, pin) = lock.get(url).ok_or_else(|| {
                PackError::law(format!(
                    "pack: dev-dep `{spec}` is declared by url ({url}) — it is not in the dep \
                     depot: run `rut install` first"
                ))
            })?;
            let staged = collect_url_node(spec, url, pkg, pin, &world)?;
            dev_rows.insert(spec.clone(), format!("deps/{}", staged.ident));
            for (n, b) in staged.entries {
                node.entries
                    .push((format!("deps/{}/{}", staged.ident, n), b));
            }
        } else if let Some(rel) = desc.get("path") {
            let dep_dir_key = join(dir, rel);
            let dep_manifest_key = join(&dep_dir_key, MANIFEST_NAME);
            let dep_text = String::from_utf8(fs_read(fs, &dep_manifest_key)?)
                .map_err(|_| PackError::law(format!("pack: {dep_manifest_key}: not UTF-8")))?;
            let dep_manifest = parse_manifest(&dep_text)?;
            let dep_mount_key = mount_key_for(&dep_dir_key, spec);
            let staged = collect_tree(
                fs,
                &dep_dir_key,
                &dep_text,
                &dep_mount_key,
                &dep_manifest,
                &world,
                &lock,
                &mut memo,
            )?;
            dev_rows.insert(spec.clone(), format!("deps/{}", staged.ident));
            for (n, b) in staged.entries {
                node.entries
                    .push((format!("deps/{}/{}", staged.ident, n), b));
            }
        } else {
            return Err(PackError::law(format!(
                "pack: dev-dep `{spec}` has no `path` or `url`"
            )));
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
    dir_key: &str,
    manifest_text: &str,
    mount_key: &str,
    manifest: &Manifest,
    world: &World<'_>,
    lock: &BTreeMap<String, (String, String)>,
    memo: &mut BTreeMap<String, StagedNode>,
) -> Result<StagedNode, PackError> {
    // the cycle guard's identity: the lexically normalized key (the
    // walk never descends links, so the lexical identity is sound)
    let canon = normalize(dir_key);
    if let Some(hit) = memo.get(&canon) {
        return Ok(StagedNode {
            entries: hit.entries.clone(),
            ident: hit.ident.clone(),
        });
    }
    // the deps, post-order
    let mut rows: BTreeMap<String, String> = BTreeMap::new();
    let mut embedded: Vec<(String, Vec<u8>)> = Vec::new();
    for (spec, desc) in &manifest.deps {
        let node = if let Some(url) = desc.get("url") {
            // the walk recorded the miss — the dep stages nothing (the
            // row keeps its url spelling in the rewritten manifest, so
            // the reader mounts no group for it and an unbound `use`
            // fails at compile: the doors' signal)
            if world.missed(url) {
                continue;
            }
            let (pkg, pin) = lock.get(url).ok_or_else(|| {
                PackError::law(format!(
                    "pack: dep `{spec}` is declared by url ({url}) — it is not in the dep depot: \
                     run `rut install` first"
                ))
            })?;
            collect_url_node(spec, url, pkg, pin, world)?
        } else if let Some(rel) = desc.get("path") {
            let dep_dir_key = join(dir_key, rel);
            let dep_manifest_key = join(&dep_dir_key, MANIFEST_NAME);
            let dep_text = String::from_utf8(fs_read(fs, &dep_manifest_key)?)
                .map_err(|_| PackError::law(format!("pack: {dep_manifest_key}: not UTF-8")))?;
            let dep_manifest = parse_manifest(&dep_text)?;
            let dep_mount_key = mount_key_for(&dep_dir_key, spec);
            collect_tree(
                fs,
                &dep_dir_key,
                &dep_text,
                &dep_mount_key,
                &dep_manifest,
                world,
                lock,
                memo,
            )?
        } else {
            return Err(PackError::law(format!(
                "pack: dep `{spec}` has no `path` or `url`"
            )));
        };
        rows.insert(spec.clone(), format!("deps/{}", node.ident));
        for (n, b) in node.entries {
            embedded.push((format!("deps/{}/{}", node.ident, n), b));
        }
    }
    // the tree files: everything under `src/`, dot entries skipped
    let src_files = collect_src_files(fs, dir_key)?;
    // the validation gates: no `.rut` outside `src/`; nothing under
    // `src/` the mount never reads
    let mounted = mounted_of(world, mount_key)?;
    validate_tree(fs, dir_key, mounted, manifest)?;
    // the rewrite: every collected row points inside, the wire rows
    // drop; a recorded miss keeps its url spelling (the partial
    // closure's honest manifest)
    let missed: Vec<String> = world.missing.iter().map(|m| m.url().to_string()).collect();
    let rewritten = rewrite_for_zip(manifest_text, &rows, &missed)
        .map_err(|e| PackError::law(format!("pack: {e}")))?;
    // the fingerprint: the rewritten manifest + the `src/` `.rut`
    // sources — content-derived, context-free
    let mut fp_files: Vec<(String, Vec<u8>)> =
        vec![(MANIFEST_NAME.to_string(), rewritten.clone().into_bytes())];
    for (rel, bytes) in &src_files {
        if rel.ends_with(".rut") {
            fp_files.push((rel.clone(), bytes.clone()));
        }
    }
    // the staged dir's spelling: the mount key, content-fingerprinted
    // — UNLESS the row already spells an identity (a committed tree's
    // rewritten rows): the identity IS the content-derived pointer, so
    // it rides as-is
    let ident = match crate::bundle::identity::parse_identity(mount_key) {
        Some(_) => mount_key.to_string(),
        None => format!("{mount_key}@{}", fp16_of_tree(&fp_files)),
    };
    let mut entries = vec![(MANIFEST_NAME.to_string(), rewritten.into_bytes())];
    entries.extend(src_files);
    entries.extend(embedded);
    let node = StagedNode { entries, ident };
    memo.insert(canon, node.clone());
    Ok(node)
}

/// A pinned url dep's staged node — read back through the DEPOT (the
/// same entry the walk mounted; the ledger's miss gate skipped the
/// row, so a miss never reaches here). A source zip's tree rides
/// VERBATIM (its own rewritten rows resolve inside its subtree), its
/// fingerprint over its own `rut.jsonc` + `src/` sources.
fn collect_url_node(
    spec: &str,
    url: &str,
    pkg: &str,
    pin: &str,
    world: &World<'_>,
) -> Result<StagedNode, PackError> {
    let entry = world.depot().entry(pkg, pin, url).ok_or_else(|| {
        PackError::law(format!(
            "pack: dep `{spec}` is declared by url ({url}) — it is not in the dep depot: \
             run `rut install` first"
        ))
    })?;
    let entries = entry.tree();
    let manifest_text = entries
        .iter()
        .find(|(n, _)| n == MANIFEST_NAME)
        .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
        .ok_or_else(|| {
            PackError::law(format!(
                "pack: {url}: no `{MANIFEST_NAME}` at the source-zip root"
            ))
        })?;
    let dm = parse_manifest(&manifest_text)?;
    let pkg_name = dm
        .name
        .ok_or_else(|| PackError::law(format!("pack: {url}: rut.jsonc has no `name`")))?;
    let own: Vec<(String, Vec<u8>)> = entries
        .iter()
        .filter(|(n, _)| n == MANIFEST_NAME || (n.starts_with("src/") && n.ends_with(".rut")))
        .cloned()
        .collect();
    let fp = fp16_of_tree(&own);
    Ok(StagedNode {
        entries: entries.to_vec(),
        ident: identity(&pkg_name, &fp),
    })
}

/// Every file under `dir/src/`, relative to `dir`, dot entries
/// skipped — the tree a source zip rides.
fn collect_src_files(fs: &dyn Fs, dir: &str) -> Result<Vec<(String, Vec<u8>)>, PackError> {
    let src = join(dir, "src");
    let mut out = Vec::new();
    collect_files_under(fs, &src, dir, &mut out)?;
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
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

/// The mount a walked pkg registered — the tree gates' ctx. A walk that
/// answers a name without mounting it is the closure/world disagreement:
/// loud, never a silent skip of a gate.
fn mounted_of<'w>(world: &'w World, key: &str) -> Result<&'w Mounted, PackError> {
    world.pkgs.get(key).ok_or_else(|| {
        PackError::law(format!(
            "pack: `{key}` walked but never mounted — the closure and the world disagree"
        ))
    })
}

/// The pack-time tree laws (one gate): no `.rut` file outside the `src/`
/// shell (a nested package root — a dir with its own `rut.jsonc` — is
/// not this pkg's code and skips), and nothing under `src/` the mount
/// never reads — an undeclared `.rut` is either dead (delete it) or a
/// mistake (declare it), never a silent ride-along.
fn validate_tree(
    fs: &dyn Fs,
    dir: &str,
    mounted: &Mounted,
    manifest: &Manifest,
) -> Result<(), PackError> {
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
                "pack: {}: rut code rides only under a `src/` shell — declare it (`mod …;`) and move \
                 it under `src/`, or delete it",
                join(dir, rel)
            )));
        }
    }
    // gate B — every `src/**.rut` is mounted: the root file, the
    // spelled surface, or a declared child's file. The child's answer
    // is the RECORD the mount laid down beside its declaring file
    // (`rut_compiler::mods::child_dir`) — never a mod path re-derived
    // from the file's shape, which reads `m/b.rut` as `m/b` and refuses
    // a single-file parent's child mounted at `m/a/b`
    let surface_rel = manifest
        .entry
        .type_path
        .as_deref()
        .map(crate::bundle::src_rel);
    // the record is ROOT-FILE-DIR-relative; `src_rel` is `src/`-relative,
    // so the gate needs the tree's own root directory as a second prefix
    // arm. ONLY a host (decl-surface) tree has a nested root file: its
    // root is the spelled `entry.type` surface, and its children record
    // relative to that file's directory. A lib pkg's tree root is always
    // `src/mod.rut`, so its records are already `src/`-relative and no
    // prefix applies — the kind row the walk reads decides, never the
    // surface path's shape. The derivation itself is the one home
    // (`rut_compiler::mods::child_dir`), the same rule every mounting lane
    // reads.
    let root_src_rel = match manifest.pkg_type {
        PkgType::Host => surface_rel
            .as_deref()
            .and_then(|rel| rel.strip_prefix("src/")),
        PkgType::Lib => None,
    };
    let root_dir = match root_src_rel.map(rut_compiler::mods::child_dir) {
        Some(dir) if !dir.is_empty() => format!("{dir}/"),
        _ => String::new(),
    };
    for (rel, _) in &own {
        if !rel.starts_with("src/") || !rel.ends_with(".rut") {
            continue;
        }
        let src_rel = &rel["src/".len()..];
        let declared = src_rel == "mod.rut"
            || src_rel == "mod.d.rut"
            || surface_rel.as_deref() == Some(format!("src/{src_rel}").as_str())
            || mounted
                .mods
                .values()
                .any(|m| m.file.as_str() == src_rel || format!("{root_dir}{}", m.file) == src_rel);
        if !declared {
            return Err(PackError::law(format!(
                "pack: {}: nothing declares this module — `mod …;` it from its parent or delete it",
                join(dir, rel)
            )));
        }
    }
    Ok(())
}
