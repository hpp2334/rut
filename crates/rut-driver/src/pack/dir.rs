//! The packer's FS half — the directory's reads and the two emissions
//! (moved home from rut-native's `pack.rs`, rewritten over the
//! [`Fs`](crate::Fs) and [`Depot`](crate::Depot) seams). The manifest
//! bytes read (the retired-name refusal included), the wire-row
//! staging, the host-root arm, the group-source collection, the
//! source-lane tree collection, the tree gates, and the group file
//! reads the emission dispatches on. Every key is a string; the joins
//! are [`crate::fs::join`]. Same input directory ⇒ byte-identical
//! artifact.

use std::collections::{BTreeMap, BTreeSet};

use super::pack;
use crate::bundle::{
    fp16_of, fp16_of_tree, identity, parse_bundle, parse_manifest, read_entry, rewrite_for_zip,
    write_bundle, write_srczip, Manifest, PkgType, DECL_ROOT_MODULE, MANIFEST_NAME,
};
use crate::depot::{DepBody, Depot};
use crate::fs::{join, normalize, Fs, FsError};
use crate::pack::walk::{
    dir_child_lookup, mount_dev_table, mount_key_for, read_lock, read_manifest, walk_dir, World,
    MANIFEST_RETIRED,
};
use crate::pack::{
    lower_rows_envelope, rewrite_dev_deps_for_zip, rows_agree, Archive, PackError, PackWorld,
    PkgSource, FORMAT_VERSION,
};
use crate::program::{MissWhy, MissingDep};
use crate::session::{Mounted, MountedBody};
use crate::Mode;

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

/// The root manifest, parsed + name-gated — both lanes' head.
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

/// The pack lanes' shared head: the manifest gates, then the closure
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
// the bin lane (the compiled `.rutbundle`)
// ---------------------------------------------------------------------

/// Pack the directory at `dir` into a deterministic `.rutbundle` —
/// the compiled wire: the root compiled, the closure's groups riding
/// as `.rutc` binaries, host surfaces as source; the symbol-strip
/// sidecar under `strip`. Url rows resolve through the DEPOT — a
/// recorded miss refuses here (the compiled wire needs its whole
/// closure; the install-first text).
pub(super) fn pack_bin(
    fs: &dyn Fs,
    depot: &dyn Depot,
    dir: &str,
    strip: bool,
) -> Result<super::Packed, PackError> {
    let (manifest, _) = root_manifest_of(fs, dir)?;
    // the host-root arm: no closure (the grammar refuses a host
    // manifest's deps tables), no compile walk — the surface verifies
    // by parsing + lowering once, then rides as source. A host pkg
    // always SPELLS its kind, so the staged re-parse is ambiguity-free
    // here
    if manifest.pkg_type == PkgType::Host {
        if strip {
            return Err(PackError::law(
                "pack: a host bundle has no symbols to strip — its root is a declaration surface, \
                 not a program; there is no binary and no sidecar",
            ));
        }
        // the packed rut.jsonc is the directory's rut.jsonc PLUS the
        // wire rows STAMPED at the pack door. A host pkg always SPELLS
        // its kind, so the staged re-parse is ambiguity-free here
        let manifest_bytes = manifest_bytes_of(fs, dir)?;
        let (manifest, manifest_bytes) = stage_manifest(dir, &manifest, &manifest_bytes)?;
        // THE BIN DOOR'S POLICY, host arm: the arm's walk records
        // mid-edit misses into its own ledger — a non-empty one refuses
        // here (the same law the closure arm applies below; the early
        // return must not skip the door)
        let mut missing: Vec<MissingDep> = Vec::new();
        let bytes = pack_host_root(fs, dir, &manifest, manifest_bytes, &mut |m| {
            missing.push(MissingDep::mid_edit(&m.name, &m.declaring, &m.expected))
        })?;
        if !missing.is_empty() {
            return Err(PackError::law(missing_refusal(&missing)));
        }
        return Ok(super::Packed::compiled(
            bytes,
            None,
            Vec::new(),
            BTreeMap::new(),
        ));
    }
    let (mut world, root, lock, manifest) = walked_root(fs, depot, dir)?;
    // THE BIN DOOR'S POLICY: a compiled artifact needs its whole
    // closure — a recorded url-dep miss refuses with the install-first
    // text (the compile could not succeed anyway; the run lane's own
    // pre-gate answers the same recipe)
    if !world.missing.is_empty() {
        return Err(PackError::law(missing_refusal(&world.missing)));
    }
    // the staged trees: captured BEFORE the world drains into the walk
    // yield — the group reads answer the Unpacked sources from them
    let staged = world.staged_trees().clone();
    // the tree gates ride BOTH modes: the compiled lane gates the same
    // directory the source lane does — an undeclared `.rut` under
    // `src/` refuses here too, never a silent drop from the bundle
    let mounted = mounted_of(&world, &root)?;
    validate_tree(fs, dir, mounted, &manifest)?;
    // the packed rut.jsonc is the directory's rut.jsonc PLUS the wire
    // rows STAMPED at the pack door: a directory manifest usually
    // carries neither key (the packer is the ONE writer of the pair,
    // and the bundle reader refuses without them), so the same project
    // publishes both ways without hand-editing. Staged after the walk,
    // so the tree's own refusals (a missing surface, a broken closure)
    // fire first.
    let manifest_bytes = manifest_bytes_of(fs, dir)?;
    let (manifest, manifest_bytes) = stage_manifest(dir, &manifest, &manifest_bytes)?;
    // the closure's group set: dir deps as directories, url deps as
    // their archive's locations (enumerated closed — no recursion)
    let sources = collect_group_sources(fs, dir, &manifest, &world)?;
    // compile once per owner: every DIR dep group's unit is the same
    // bytes wherever it is packed, so each one's own `[dev-deps]` mount
    // too — its unit compiles over the same closure wherever it packs.
    // Archive-backed groups' dev tables are IGNORED, not walked (their
    // paths never crossed the pack boundary); one that still declares
    // dirs it needs is the v1 refusal.
    for (spec, source) in &sources {
        match source {
            PkgSource::Dir(gdir) => {
                let dm =
                    read_manifest(fs, gdir).map_err(|e| PackError::law(format!("pack: {e}")))?;
                // the tree gate rides every DIR group too: the compiled
                // lane reads this group's sources through the same
                // reader, so an undeclared `.rut` there refuses like the
                // source lane's collect_tree node
                let mounted = mounted_of(&world, spec)?;
                validate_tree(fs, gdir, mounted, &dm)?;
                mount_dev_table(&mut world, fs, gdir, spec, &dm, &lock)
                    .map_err(|e| PackError::law(format!("pack: {e}")))?;
            }
            PkgSource::Unpacked(_) => {
                // a source-zip dep's tree is sealed wire bytes (its
                // root AND its embedded groups — the ONE grammar at
                // the zip boundary) and its dev tables never travel:
                // one that still declares dirs it needs is the refusal.
                let dm = group_manifest(source, &world.archives, &staged, fs)?;
                if !dm.dev_deps.is_empty() {
                    return Err(PackError::law(format!(
                        "pack: packed dep `{spec}` needs its own [dev-deps] directories, which do \
                         not travel in a source zip — vendor this dep instead"
                    )));
                }
            }
            PkgSource::Archive { .. } => {
                let dm = group_manifest(source, &world.archives, &staged, fs)?;
                let rides_source = world
                    .pkg_body(spec)
                    .map(|b| matches!(b, MountedBody::Source { .. }))
                    .unwrap_or(false);
                if rides_source && !dm.dev_deps.is_empty() {
                    return Err(PackError::law(format!(
                        "pack: packed dep `{spec}` needs its own [dev-deps] directories, which do not travel in a bundle — vendor this dep (unpack the url dep into your project) instead"
                    )));
                }
            }
        }
    }
    let archives = std::mem::take(&mut world.archives);
    // the origins: the walk's recorded url hits — the seam's answers
    // riding the yield (captured before the world drains)
    let origins = std::mem::take(&mut world.origins);
    let world_pack = PackWorld {
        loaded: world.into_loaded(root),
        manifest,
        manifest_bytes,
        sources,
        archives,
        staged,
        fs,
    };
    let (bytes, symtab) = pack(&world_pack, strip)?;
    Ok(super::Packed::compiled(bytes, symtab, Vec::new(), origins))
}

/// The staged wire rows: the packed manifest text re-parses through
/// the one grammar under a name-stability gate.
fn stage_manifest(
    dir: &str,
    manifest: &Manifest,
    manifest_bytes: &[u8],
) -> Result<(Manifest, Vec<u8>), PackError> {
    let manifest_key = join(dir, MANIFEST_NAME);
    let text = String::from_utf8(manifest_bytes.to_vec())
        .map_err(|_| PackError::law(format!("pack: {manifest_key}: not UTF-8")))?;
    let staged = ensure_wire_rows(&text, FORMAT_VERSION)?;
    let staged_manifest = parse_manifest(&staged)?;
    if staged_manifest.name != manifest.name {
        return Err(PackError::law(format!(
            "pack: {manifest_key}: staging the wire rows moved the `name` — normalize the manifest",
        )));
    }
    Ok((staged_manifest, staged.into_bytes()))
}

/// Stage the wire rows into a manifest text — right after the opening
/// brace, one line each, everything else byte-untouched. The staged
/// text must re-parse (the caller gates it).
fn ensure_wire_rows(text: &str, version: u64) -> Result<String, PackError> {
    let brace = text.find('{').ok_or_else(|| {
        PackError::law("pack: the manifest has no `{` — not a JSONC object".to_string())
    })?;
    Ok(format!(
        "{}\n  \"format\": \"rutbundle\",\n  \"format_version\": {},{}",
        &text[..=brace],
        version,
        &text[brace + 1..]
    ))
}

/// Pack a `type = "host"` directory as a **decl root** —
/// single-package, byte-deterministic: the manifest byte-for-byte, the
/// root `mod.d.rut` VERBATIM (file-form edges, the directory's own
/// bytes), and the `rut.mods` rows envelope when the tree mounts.
pub(super) fn pack_host_root(
    fs: &dyn Fs,
    dir: &str,
    manifest: &Manifest,
    manifest_bytes: Vec<u8>,
    miss: &mut dyn FnMut(crate::mods::MidMiss),
) -> Result<Vec<u8>, PackError> {
    let rel = match manifest.entry.type_path.as_deref() {
        Some(rel) => crate::bundle::src_rel(rel),
        None => {
            if !file_present(fs, &join(dir, DECL_ROOT_MODULE)) {
                return Err(PackError::law(format!(
                    "pack: {} is a host pkg with no entry — spell `\"entry\": {{ \"type\": \
                     \"<surface>.d.rut\" }}` or add a `src/mod.d.rut` beside the manifest",
                    join(dir, MANIFEST_NAME)
                )));
            }
            DECL_ROOT_MODULE.to_string()
        }
    };
    let src_key = join(dir, &rel);
    let src = String::from_utf8(fs_read(fs, &src_key)?).map_err(|_| {
        PackError::law(format!(
            "pack: {src_key}: stream did not contain valid UTF-8"
        ))
    })?;
    // the surface's mod tree mounts from the directory —
    // `NAME/mod.d.rut` beside the declaring file, recursively,
    // cycle-guarded (the load lane's Decl flavor, spelled identically);
    // a lookup miss records through `miss` (the ledger law — the bin
    // door refuses on the recorded rows)
    let root_canon = normalize(&src_key);
    let mut files = BTreeMap::new();
    files.insert(String::new(), src_key.clone());
    let mut lookup = |parent: &str, name: &str| {
        dir_child_lookup(fs, dir, &mut files, &root_canon, parent, name, "mod.d.rut")
    };
    let mods: BTreeMap<String, crate::mods::ModSource> = crate::mods::mount_mod_children(
        &src,
        &root_canon,
        Mode::Decl,
        "mod.d.rut",
        &mut lookup,
        miss,
    )
    .map_err(|e| PackError::law(format!("pack: {e}")))?;
    // the verification, half one: the surface + its tree parse and
    // lower into host rows — the exact lane a mount runs
    let tree = crate::decl::lower_decl_module(&src, &mods, &src_key)
        .map_err(|e| PackError::law(format!("pack: {e}")))?;
    // the tree gate rides BOTH modes: the host arm packs the same
    // surface tree the source lane gates — an undeclared `.rut` beside
    // the root refuses here too, never a silent drop (the arm's early
    // return must not skip the gate)
    validate_tree(fs, dir, &tree, manifest)?;
    let tree_rows = match &tree.body {
        MountedBody::Host { host_funcs, .. } => host_funcs.clone(),
        _ => Vec::new(),
    };
    // half two, the generation invariant (tree mounts — the shape law
    // keeps a childless pkg flat): the SERIALIZED rows envelope must
    // mount and lower to the tree's own rows
    let mut entries: Vec<(String, Vec<u8>)> = vec![
        (MANIFEST_NAME.into(), manifest_bytes),
        (
            crate::decl::DECL_CHILD_FILE.into(),
            src.clone().into_bytes(),
        ),
    ];
    if !mods.is_empty() {
        let envelope_rows = lower_rows_envelope(&src, &mods, &src_key)
            .map_err(|e| PackError::law(format!("pack: {e}")))?;
        if !rows_agree(&tree_rows, &envelope_rows) {
            return Err(PackError::law(format!(
                "pack: {src_key}: the rows envelope does not lower to the tree's own rows — \
                 the generation invariant refuses the pack"
            )));
        }
        entries.push((
            crate::mods::ROWS_NAME.into(),
            crate::mods::rows_json(&src, &mods).into_bytes(),
        ));
    }
    write_bundle(&entries).map_err(|e| PackError::law(format!("pack: {e}")))
}

// ---------------------------------------------------------------------
// the source lane (the rewritten source zip)
// ---------------------------------------------------------------------

/// Pack the directory at `dir` into a deterministic SOURCE ZIP — the
/// directory grammar over the wire: `rut.jsonc` (rewritten: every dep
/// row points inside at `deps/<name>@<fp16>`, the wire rows drop) +
/// `src/**` + every dep embedded under `deps/` — a `path` dep or a
/// `.zip` url dep as its own self-contained tree, a `.rutbundle` url
/// dep as its IR file verbatim. Url bytes ride the DEPOT (pack never
/// downloads); the closure walk runs first, so a tree that cannot
/// mount refuses here too.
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
    Ok(super::Packed::compiled(
        bytes,
        None,
        std::mem::take(&mut world.missing),
        std::mem::take(&mut world.origins),
    ))
}

/// The bin door's install-first refusal over the recorded ledger —
/// one line per miss, joined. A url row speaks the install-first text;
/// a [`MissWhy::MidEdit`] row (a declared-but-unresolvable child mod,
/// recorded at the mount door) speaks the child refusal — the strict
/// pack-time Err's content, reshaped as a ledger refusal.
fn missing_refusal(missing: &[MissingDep]) -> String {
    let rows: Vec<String> = missing
        .iter()
        .map(|m| match m.why() {
            MissWhy::NoPin => format!(
                "dep `{}` ({}) is not pinned — rut.lock has no row for it: run `rut install`",
                m.name(),
                m.url()
            ),
            MissWhy::NoStore => format!(
                "dep `{}` is declared by url (`{}`) — it is not in the dep depot: \
                 run `rut install` first",
                m.name(),
                m.url()
            ),
            MissWhy::NoVerify => format!(
                "dep `{}` — the store entry at ({}) does not verify against the rut.lock pin: \
                 run `rut install` first",
                m.name(),
                m.url()
            ),
            MissWhy::MidEdit {
                name,
                declaring,
                expected,
            } => format!("`mod {name};` in {declaring} — {expected}"),
        })
        .collect();
    format!("pack: {}", rows.join("; "))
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
/// VERBATIM (its own rewritten
/// rows resolve inside its subtree), its fingerprint over its own
/// `rut.jsonc` + `src/` sources; a `.rutbundle` rides as its IR file,
/// named by the wire fingerprint of the bundle's root.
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
    match entry.body() {
        DepBody::Source(entries) => {
            let manifest_text = entries
                .iter()
                .find(|(n, _)| n == MANIFEST_NAME)
                .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
                .ok_or_else(|| {
                    PackError::law(format!(
                        "pack: {url}: no `{MANIFEST_NAME}` at the archive root"
                    ))
                })?;
            let dm = parse_manifest(&manifest_text)?;
            let pkg_name = dm
                .name
                .ok_or_else(|| PackError::law(format!("pack: {url}: rut.jsonc has no `name`")))?;
            let own: Vec<(String, Vec<u8>)> = entries
                .iter()
                .filter(|(n, _)| {
                    n == MANIFEST_NAME || (n.starts_with("src/") && n.ends_with(".rut"))
                })
                .cloned()
                .collect();
            let fp = fp16_of_tree(&own);
            Ok(StagedNode {
                entries: entries.to_vec(),
                ident: identity(&pkg_name, &fp),
            })
        }
        DepBody::Compiled(bytes) => {
            // IR verbatim: the bundle's own wire fingerprint names the dir
            let bundle_entries =
                parse_bundle(bytes).map_err(|e| PackError::law(format!("pack: {url}: {e}")))?;
            let manifest_text = read_entry(&bundle_entries, MANIFEST_NAME)
                .map_err(|e| PackError::law(format!("pack: {url}: {e}")))?;
            let dm = parse_manifest(&manifest_text)?;
            let pkg_name = dm
                .name
                .ok_or_else(|| PackError::law(format!("pack: {url}: rut.jsonc has no `name`")))?;
            let fp = fp16_of(&bundle_entries, "");
            Ok(StagedNode {
                entries: vec![(format!("{pkg_name}.rutbundle"), bytes.clone())],
                ident: identity(&pkg_name, &fp),
            })
        }
    }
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
// the tree gates (both modes)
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

/// The pack-time tree laws (both modes' worth of hygiene, one gate):
/// no `.rut` file outside the `src/` shell (a nested package root — a
/// dir with its own `rut.jsonc` — is not this pkg's code and skips),
/// and nothing under `src/` the mount never reads — an undeclared
/// `.rut` is either dead (delete it) or a mistake (declare it), never
/// a silent ride-along.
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
    // (`crate::mods::child_dir`) — never a mod path re-derived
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
    // (`crate::mods::child_dir`), the same rule every mounting lane
    // reads.
    let root_src_rel = match manifest.pkg_type {
        PkgType::Host => surface_rel
            .as_deref()
            .and_then(|rel| rel.strip_prefix("src/")),
        PkgType::Lib => None,
    };
    let root_dir = match root_src_rel.map(crate::mods::child_dir) {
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

// ---------------------------------------------------------------------
// the group-source collection
// ---------------------------------------------------------------------

/// The `[deps]` graph, recursively — each package under its name, as
/// the source its files ride from: dir deps as [`PkgSource::Dir`] keys,
/// url deps as their archive's [`PkgSource::Archive`] locations or
/// their STAGED tree ([`PkgSource::Unpacked`], the key spelling the
/// tree and — for an embedded group — the prefix inside it), enumerated
/// closed: no recursion into archive manifests. Name-checked against
/// each manifest (the packer only ever reads manifest-named paths).
fn collect_group_sources(
    fs: &dyn Fs,
    root_key: &str,
    manifest: &Manifest,
    world: &World<'_>,
) -> Result<BTreeMap<String, PkgSource>, PackError> {
    let mut out = BTreeMap::new();
    collect_group_sources_walk(
        fs,
        root_key,
        manifest,
        world,
        &mut out,
        &mut BTreeSet::new(),
        false,
        None,
    )?;
    Ok(out)
}

/// `tree_key` + the entries list when the walk is INSIDE a staged
/// tree — the zip's EMBEDDED groups read from the same entries.
type StagedCtx<'a> = Option<(&'a str, &'a [(String, Vec<u8>)])>;

#[allow(clippy::too_many_arguments)] // the staged walk threads exactly this state
fn collect_group_sources_walk(
    fs: &dyn Fs,
    dir_key: &str,
    manifest: &Manifest,
    world: &World<'_>,
    out: &mut BTreeMap<String, PkgSource>,
    seen: &mut BTreeSet<String>,
    from_zip: bool,
    entries: StagedCtx<'_>,
) -> Result<(), PackError> {
    for (spec, desc) in &manifest.deps {
        if !seen.insert(spec.clone()) {
            continue;
        }
        if desc.contains_key("url") {
            // a SOURCE-ZIP url dep mounted as a staged tree (the depot
            // lane): its group reads like any dir dep's, and its own
            // rewritten rows — pointing inside its `deps/` — recurse
            // the same way (the closure is the zip's own subtree)
            if let Some(tree) = world.unpacked_of(spec) {
                out.insert(spec.clone(), PkgSource::Unpacked(spec.clone()));
                // the staged tree rode the depot — its manifest (and
                // its embedded groups') parse on the ONE grammar at the
                // zip boundary
                let dm = tree_manifest(spec, tree)?;
                collect_group_sources_walk(
                    fs,
                    spec,
                    &dm,
                    world,
                    out,
                    seen,
                    true,
                    Some((spec.as_str(), tree)),
                )?;
                continue;
            }
            // the archive root's location, then every group the same
            // archive contributed (first-mount-wins decided which)
            let Some((slot, _prefix)) = world.archive_of(spec) else {
                return Err(PackError::law(format!(
                    "pack: dep `{spec}` is declared by url but was not mounted from an archive"
                )));
            };
            out.insert(
                spec.clone(),
                PkgSource::Archive {
                    slot,
                    prefix: String::new(),
                },
            );
            for (group, (gslot, gprefix)) in world.archive_locs() {
                if gslot == slot {
                    out.insert(
                        group.clone(),
                        PkgSource::Archive {
                            slot,
                            prefix: gprefix,
                        },
                    );
                }
            }
            continue; // closed — the archive brought its whole closure
        }
        let rel = desc
            .get("path")
            .ok_or_else(|| PackError::law(format!("pack: dep `{spec}` has no `path`")))?;
        // the dep dir: a real key beside the declaring dir, or — inside
        // a staged tree — the stage key spelling the tree plus the
        // entry-relative prefix (dir_key ALREADY spells the tree and
        // the chain of embedded dirs above this row, so the key just
        // grows)
        let (dep_dir, dep_manifest, embedded) = match entries {
            Some((tree_key, tree)) => {
                // the entry-relative prefix of THIS row: the chain of
                // embedded dirs above it (empty at the tree's own top)
                let chain = if dir_key.len() > tree_key.len() {
                    &dir_key[tree_key.len() + 1..]
                } else {
                    ""
                };
                let stage_key = format!("{dir_key}/{rel}");
                let inner = if chain.is_empty() {
                    rel.clone()
                } else {
                    format!("{chain}/{rel}")
                };
                let dm = staged_manifest(tree, &inner)?;
                (stage_key.clone(), dm, true)
            }
            None => {
                let dep_dir = join(dir_key, rel);
                let dm = read_manifest(fs, &dep_dir)
                    .map_err(|e| PackError::law(format!("pack: {e}")))?;
                (dep_dir.clone(), dm, false)
            }
        };
        // the mount key the walk used: identity dirs mount under their
        // identities — the group sources answer under the same key.
        // Inside a staged tree the dep dirs are the zip's EMBEDDED
        // groups — wire bytes, the one grammar at the zip boundary
        let mount_key = mount_key_for(&dep_dir, spec);
        if dep_manifest.name.as_deref() != Some(crate::bundle::mount_name(&mount_key)) {
            return Err(PackError::law(format!(
                "pack: dep `{spec}` points at `{dep_dir}` — the manifest there names it `{}`",
                dep_manifest.name.as_deref().unwrap_or("<unnamed>")
            )));
        }
        out.insert(
            mount_key,
            if embedded || from_zip {
                PkgSource::Unpacked(dep_dir.clone())
            } else {
                PkgSource::Dir(dep_dir.clone())
            },
        );
        collect_group_sources_walk(
            fs,
            &dep_dir,
            &dep_manifest,
            world,
            out,
            seen,
            from_zip || embedded,
            if embedded {
                match entries {
                    Some((tree_key, tree)) => Some((tree_key, tree)),
                    None => unreachable!("an embedded group outside a staged tree"),
                }
            } else {
                None
            },
        )?;
    }
    Ok(())
}

/// A staged tree's root manifest, parsed on the ONE grammar.
fn tree_manifest(key: &str, tree: &[(String, Vec<u8>)]) -> Result<Manifest, PackError> {
    let text = staged_read(tree, "", MANIFEST_NAME, key).map_err(PackError::law)?;
    let text =
        String::from_utf8(text).map_err(|_| PackError::law(format!("pack: {key}: not UTF-8")))?;
    parse_manifest(&text).map_err(PackError::from)
}

/// A staged tree's embedded group manifest at `rel` (a dep dir inside
/// the tree), parsed on the ONE grammar.
fn staged_manifest(tree: &[(String, Vec<u8>)], rel: &str) -> Result<Manifest, PackError> {
    let text = staged_read(tree, &format!("{rel}/"), MANIFEST_NAME, rel).map_err(PackError::law)?;
    let text =
        String::from_utf8(text).map_err(|_| PackError::law(format!("pack: {rel}: not UTF-8")))?;
    parse_manifest(&text).map_err(PackError::from)
}

// ---------------------------------------------------------------------
// the group file reads (the emission's dispatch — one home here)
// ---------------------------------------------------------------------

/// One staged entry read: `(prefix, rel)` → the tree's entry bytes.
fn staged_read(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    rel: &str,
    key: &str,
) -> Result<Vec<u8>, String> {
    let full = format!("{prefix}{rel}");
    entries
        .iter()
        .find(|(n, _)| n == &full)
        .map(|(_, b)| b.clone())
        .ok_or_else(|| format!("cannot read {key}/{rel}: not in the staged tree"))
}

/// One group's parsed manifest — the emission's decisions read
/// it (its deps keys, its surface). The ONE grammar: the stamped wire
/// pair is legal-optional, everything else parses like any manifest.
pub(super) fn group_manifest(
    source: &PkgSource,
    archives: &[Archive],
    staged: &BTreeMap<String, Vec<(String, Vec<u8>)>>,
    fs: &dyn Fs,
) -> Result<Manifest, PackError> {
    let bytes = group_file(source, MANIFEST_NAME, archives, staged, fs)?;
    parse_manifest(
        &String::from_utf8(bytes)
            .map_err(|_| PackError::law(format!("pack: {MANIFEST_NAME}: not UTF-8")))?,
    )
    .map_err(PackError::from)
}

/// One group's file — `rel` is relative to the group's source: a dir
/// key read through the seam, a STAGED tree key (optionally a prefix
/// inside the tree), or, for an archive group, archive-relative to its
/// prefix.
pub(super) fn group_file(
    source: &PkgSource,
    rel: &str,
    archives: &[Archive],
    staged: &BTreeMap<String, Vec<(String, Vec<u8>)>>,
    fs: &dyn Fs,
) -> Result<Vec<u8>, PackError> {
    match source {
        PkgSource::Dir(dir) => fs_read(fs, &join(dir, rel)),
        PkgSource::Unpacked(key) => group_read(key, rel, staged, fs).map_err(PackError::law),
        PkgSource::Archive { slot, prefix } => {
            let rel = rel.strip_prefix("./").unwrap_or(rel);
            let key = crate::bundle::bundle_key(&format!("{prefix}{rel}"))
                .map_err(|e| PackError::law(format!("pack: {e}")))?;
            let archive = archives.get(*slot).ok_or_else(|| {
                PackError::law(format!(
                    "pack: archive slot {slot} is not in this pack's archive list"
                ))
            })?;
            crate::bundle::read_entry(&archive.entries, &key)
                .map(|b| b.into_bytes())
                .map_err(|e| PackError::law(format!("pack: {}: {e}", archive.origin)))
        }
    }
}

/// The Dir/Unpacked read dispatch — `(group key, rel)` → bytes. A
/// STAGED tree answers from its entries (the key spells the tree,
/// optionally a prefix inside it); everything else reads the project
/// seam. The KEY MATH stays this side, the driver never sees a
/// `Path`. (The old reader closure's law, spelled once.)
pub(crate) fn group_read(
    key: &str,
    rel: &str,
    staged: &BTreeMap<String, Vec<(String, Vec<u8>)>>,
    fs: &dyn Fs,
) -> Result<Vec<u8>, String> {
    if let Some(entries) = staged.get(key) {
        return staged_read(entries, "", rel, key);
    }
    if let Some((tree, rest)) = key.split_once('/') {
        if let Some(entries) = staged.get(tree) {
            return staged_read(entries, &format!("{rest}/"), rel, key);
        }
    }
    let joined = join(key, rel);
    fs.read(&joined)
        .map_err(|e| format!("cannot read {joined}: {e}"))
}

/// The file-present probe over the seam (the host-root's default-root
/// check): the key exists AND is a file (the UNFOLLOWED listing; a
/// directory holding the name is not the file).
fn file_present(fs: &dyn Fs, key: &str) -> bool {
    let (parent, name) = match key.rsplit_once('/') {
        Some((d, n)) => (d, n),
        None => ("", key),
    };
    fs.list(parent)
        .map(|stats| stats.iter().any(|st| st.name() == name && !st.is_dir()))
        .unwrap_or(false)
}
