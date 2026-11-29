//! The pack lanes — a module directory (+ its whole `deps` closure) →
//! one deterministic `.rutbundle`. The FS half lives here: the root
//! manifest bytes, the dev-table mounts (compile once per owner), the
//! group-source collection, and the file reader the emission reads
//! through. The DISCOVERY engine is the driver's moved walk
//! ([`rut_driver::pack::walk_dir`] over the two seams): url rows
//! resolve through a DEPOT — the `*_with` lanes prime a closed-world
//! [`MemDepot`] from their pre-fetched bytes (the bytes seam's interim
//! shape; the whole family dies in Phase 4 when the Packer lands) —
//! and the plain lanes pass the empty depot (the loud install-first
//! refusal). The COMPILE + EMIT half is the driver's pure
//! [`rut_driver::pack::pack`] over the assembled world.
//! Writing the output file stays with the caller (the CLI). Same
//! input directory ⇒ byte-identical bundle.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rut_driver::bundle::{
    parse_bundle, parse_manifest, read_srczip, rewrite_for_zip, write_bundle, Manifest, PkgType,
};
use rut_driver::pack::{
    dir_child_lookup, mount_dev_table, mount_key_for, read_lock, read_manifest, url_rows, walk_dir,
    Archive, PackError, PackOpts, PackWorld, PkgSource, World, MANIFEST_RETIRED,
};

use crate::mem_depot::MemDepot;
use crate::remote::DepRemote;
use crate::source::Disk;

// ---------------------------------------------------------------------
// the interim bytes seam: prefetch + the primed closed world (dies in
// Phase 4 with the `_with` lanes)
// ---------------------------------------------------------------------

/// One fetched closure: the rows (spec, url — collect order), the
/// bytes (url → artifact), and the pins (url → sha256 — the lock's).
struct Fetched {
    rows: Vec<(String, String)>,
    map: BTreeMap<String, Vec<u8>>,
    lock: BTreeMap<String, (String, String)>,
}

/// The plain closure: the lock read from disk, NO bytes — a url row is
/// the depot's loud install-first refusal (or the Unpinned recipe).
fn fetched_plain(dir: &Path) -> Result<Fetched, PackError> {
    let fs = Disk::new();
    let key = dir.to_string_lossy().into_owned();
    let lock = read_lock(&fs, &key).map_err(|e| PackError::law(format!("pack: {e}")))?;
    Ok(Fetched {
        rows: Vec::new(),
        map: BTreeMap::new(),
        lock,
    })
}

/// The fetched closure: the lock, the rows (the moved walk's
/// enumeration door), then one fetch per url, SEQUENTIALLY, into the
/// bytes map. The map is the join (a call site wanting concurrency
/// does it inside its `fetch`). The LOCK gates the wire: an unpinned
/// url is refused BEFORE any fetch, and the fetched bytes are hashed
/// AGAINST the pin right here — the interim shape of the mount door's
/// law (the depot lane vouches; the bytes lane verifies at its one
/// seam, the fetch) — a mismatch names the dep, the url, and BOTH
/// hashes, and the phrase is eviction law (the CLI matches on it).
async fn fetch_closure(dir: &Path, fetch: &dyn DepRemote) -> Result<Fetched, PackError> {
    let fs = Disk::new();
    let key = dir.to_string_lossy().into_owned();
    let lock = read_lock(&fs, &key).map_err(|e| PackError::law(format!("pack: {e}")))?;
    let rows = url_rows(&fs, &key).map_err(|e| PackError::law(format!("pack: {e}")))?;
    let mut map = BTreeMap::new();
    for (spec, url) in &rows {
        if map.contains_key(url) {
            continue;
        }
        let bytes = fetch
            .fetch(url)
            .await
            .map_err(|e| PackError::law(format!("pack: {e}")))?;
        let got = rut_driver::sha256_hex(&bytes);
        let pin = lock.get(url).map(|(_, sha)| sha).ok_or_else(|| {
            PackError::law(format!(
                "pack: dep `{spec}` ({url}) is not pinned — rut.lock has no row for it: run `rut install`"
            ))
        })?;
        if got != *pin {
            return Err(PackError::law(format!(
                "pack: dep `{spec}` — sha256 pin mismatch for {url}: rut.lock pins {pin}, the fetched bytes hash to {got}"
            )));
        }
        map.insert(url.clone(), bytes);
    }
    Ok(Fetched { rows, map, lock })
}

/// The staged tree a fetched artifact rides: a source zip's entries
/// via the driver's pure reader (CRC, grammar, zip64 all enforced), a
/// bundle's entries via the container parse — laid verbatim. The
/// priming lane's one helper (interim: dies with the bytes seam).
fn staged_entries(url: &str, bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, PackError> {
    match crate::cache_ext(url) {
        ".zip" => read_srczip(bytes).map_err(|e| PackError::law(format!("pack: {url}: {e}"))),
        _ => {
            let entries = parse_bundle(bytes).map_err(|e| PackError::law(format!("{url}: {e}")))?;
            Ok(entries)
        }
    }
}

/// Prime the closed world from the fetched bytes: one pinned row per
/// fetched url, the sha AS THE LOCK SPELLS IT (the rows were verified
/// against the pins at the fetch — the primed world answers exactly
/// what the lock pins, a different sha misses: the pin gate by
/// construction).
fn primed_depot(fetched: &Fetched) -> Result<MemDepot, PackError> {
    let mut depot = MemDepot::new();
    for (spec, url) in &fetched.rows {
        let Some(bytes) = fetched.map.get(url) else {
            continue; // a deduped url with no bytes would have refused at fetch
        };
        let tree = staged_entries(url, bytes)?;
        let (pkg, pin) = fetched.lock.get(url).ok_or_else(|| {
            PackError::law(format!(
                "pack: dep `{spec}` ({url}) is not pinned — rut.lock has no row for it: run `rut install`"
            ))
        })?;
        // the closed world answers the walk's own ask: the store
        // address's left half is the lock's pkg, the vouch its pin
        // (the fetched bytes verified against it at the fetch)
        depot.prime(pkg, pin, url, bytes, &tree);
    }
    Ok(depot)
}

/// What the root becomes. `Source` (the default) is the source zip —
/// the directory grammar over the wire: `rut.jsonc` + `src/` +
/// `deps/<name>@<fp16>/` trees and IR files, everything embedded, the
/// manifest rewritten so every row points inside. `Bin` is the
/// rutbundle lane — the root compiled, the closure's groups riding as
/// `.rutc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackMode {
    Source,
    Bin,
}

/// The conventional pack output: `<dirname>.zip` for a source pack,
/// `<dirname>.rutbundle` for a bin pack — a sibling of the directory
/// (`demo/mod` → `demo/mod.zip`). A relative spell that has no
/// basename (`.`) resolves first, so the artifact names the directory
/// (`todolist.zip`), never a dot-shape.
pub fn default_out_path(dir: &Path, mode: PackMode) -> std::path::PathBuf {
    let ext = match mode {
        PackMode::Source => "zip",
        PackMode::Bin => "rutbundle",
    };
    let named = |d: &Path| -> Option<std::path::PathBuf> {
        let stem = d.file_name()?.to_string_lossy();
        Some(d.with_file_name(format!("{stem}.{ext}")))
    };
    named(dir)
        .or_else(|| std::fs::canonicalize(dir).ok().and_then(|d| named(&d)))
        .unwrap_or_else(|| dir.with_file_name(format!("out.{ext}")))
}

/// Pack a module directory into a deterministic `.rutbundle`.
pub fn pack_dir(dir: &Path) -> Result<Vec<u8>, PackError> {
    Ok(pack_dir_opts(dir, &PackOpts::default())?.0)
}

/// [`pack_dir`] over pre-fetched url bytes — the fetched core the
/// `*_with` lane calls after awaiting the prefetch. The root's
/// `rut.lock` is read from disk (the realistic lane — a fixture that
/// fetches is a project that installed) and the url rows' pins are
/// verified at the mount door; a url row absent from the map is the
/// loud no-fetcher error.
pub fn pack_dir_fetched(dir: &Path, map: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>, PackError> {
    Ok(pack_dir_opts_fetched(dir, &PackOpts::default(), map)?.0)
}

/// [`pack_dir`] with options. Returns the bundle bytes and — under
/// `strip` — the serialized symbol table. Deterministic end to end:
/// same input dir ⇒ byte-identical bundle (mangling is sorted-union
/// based) ⇒ byte-identical symtab. Url rows refuse here: pass a
/// fetcher (`pack_dir_opts_with`) or pre-fetch a map.
pub fn pack_dir_opts(dir: &Path, opts: &PackOpts) -> Result<(Vec<u8>, Option<Vec<u8>>), PackError> {
    pack_dir_opts_fetched(dir, opts, &BTreeMap::new())
}

/// [`pack_dir_opts`] with a url-dep fetcher (the CLI's `--strip` lane).
pub async fn pack_dir_opts_with(
    dir: &Path,
    opts: &PackOpts,
    fetch: &dyn DepRemote,
) -> Result<(Vec<u8>, Option<Vec<u8>>), PackError> {
    let fetched = fetch_closure(dir, fetch).await?;
    pack_dir_opts_locked(dir, opts, &fetched)
}

// ---------------------------------------------------------------------
// the source-zip lane (`--mode source`, the default)
// ---------------------------------------------------------------------

/// Pack a module directory into a deterministic SOURCE ZIP — the
/// directory grammar over the wire: `rut.jsonc` (rewritten: every dep
/// row points inside at `deps/<name>@<fp16>`, the wire rows drop) +
/// `src/**` + every dep embedded under `deps/` — a `path` dep or a
/// `.zip` url dep as its own self-contained tree, a `.rutbundle` url
/// dep as its IR file verbatim. Url bytes come from the fetched map
/// (pack never downloads); the closure walk runs first, so a tree that
/// cannot mount refuses here too.
pub fn pack_dir_zip(dir: &Path) -> Result<Vec<u8>, PackError> {
    pack_dir_zip_fetched(dir, &BTreeMap::new())
}

/// [`pack_dir_zip`] with a url-dep fetcher — the CLI's lane.
pub async fn pack_dir_zip_with(dir: &Path, fetch: &dyn DepRemote) -> Result<Vec<u8>, PackError> {
    let fetched = fetch_closure(dir, fetch).await?;
    pack_dir_zip_locked(dir, &fetched)
}

/// [`pack_dir_zip`] over pre-fetched url bytes.
pub fn pack_dir_zip_fetched(
    dir: &Path,
    map: &BTreeMap<String, Vec<u8>>,
) -> Result<Vec<u8>, PackError> {
    let mut fetched = fetched_plain(dir)?;
    fetched.map = map.clone();
    // the rows the map's bytes mount under: the moved walk's
    // enumeration door (interim — the map's urls need their specs for
    // the primed depot)
    let fs = Disk::new();
    fetched.rows =
        url_rows(&fs, &dir.to_string_lossy()).map_err(|e| PackError::law(format!("pack: {e}")))?;
    pack_dir_zip_locked(dir, &fetched)
}

/// The zip lane's core: the closure walk (mounts + validates
/// everything the zip embeds), then the post-order collector — a
/// node's fingerprint covers its REWRITTEN manifest, which embeds its
/// deps' identities, so deps fingerprint first.
fn pack_dir_zip_locked(dir: &Path, fetched: &Fetched) -> Result<Vec<u8>, PackError> {
    let manifest_path = dir.join(rut_driver::bundle::MANIFEST_NAME);
    let manifest_bytes = match std::fs::read(&manifest_path) {
        Ok(bytes) => bytes,
        Err(_) if std::fs::read(dir.join(MANIFEST_RETIRED)).is_ok() => {
            return Err(PackError::law(format!(
                "pack: {} found — the manifest is `{}` (JSONC: comments and trailing commas legal) \
                 since wire 9; re-name the file or re-pack the directory",
                dir.join(MANIFEST_RETIRED).display(),
                rut_driver::bundle::MANIFEST_NAME,
            )));
        }
        Err(e) => return Err(PackError::io(manifest_path.display(), e)),
    };
    let manifest_text = String::from_utf8(manifest_bytes)
        .map_err(|_| PackError::law(format!("pack: {}: not UTF-8", manifest_path.display())))?;
    let manifest = parse_manifest(&manifest_text)?;
    let name = manifest.name.clone().ok_or_else(|| {
        PackError::law(format!("pack: {} has no `name`", manifest_path.display()))
    })?;
    let fs = Disk::new();
    let dir_key = dir.to_string_lossy().into_owned();
    let depot = primed_depot(fetched)?;
    let mut world = World::new(&depot);
    let root = walk_dir(&mut world, &fs, &dir_key, &fetched.lock)
        .map_err(|e| PackError::law(format!("pack: {e}")))?;
    if root != name {
        return Err(PackError::law(format!(
            "pack: {} names itself `{root}` — expected `{name}`",
            manifest_path.display()
        )));
    }
    let mut memo: BTreeMap<String, StagedNode> = BTreeMap::new();
    let staged = collect_tree(
        dir,
        &dir_key,
        &manifest_text,
        &name,
        &manifest,
        &world,
        fetched,
        &mut memo,
    )?;
    // the entry order: `rut.jsonc` first, everything else sorted —
    // the deterministic face of the archive
    let mut entries = staged.entries;
    entries.sort_by(|a, b| {
        let a_root = a.0 == rut_driver::bundle::MANIFEST_NAME;
        let b_root = b.0 == rut_driver::bundle::MANIFEST_NAME;
        b_root.cmp(&a_root).then_with(|| a.0.cmp(&b.0))
    });
    rut_driver::bundle::write_srczip(&entries).map_err(|e| PackError::law(format!("pack: {e}")))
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
    dir: &Path,
    dir_key: &str,
    manifest_text: &str,
    mount_key: &str,
    manifest: &Manifest,
    world: &World<'_>,
    fetched: &Fetched,
    memo: &mut BTreeMap<String, StagedNode>,
) -> Result<StagedNode, PackError> {
    let canon = std::fs::canonicalize(dir)
        .unwrap_or_else(|_| dir.to_path_buf())
        .to_string_lossy()
        .into_owned();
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
            collect_url_node(spec, url, &fetched.map)?
        } else if let Some(rel) = desc.get("path") {
            let dep_dir_key = resolve_rel(dir_key, rel);
            let dep_dir = PathBuf::from(&dep_dir_key);
            let dep_manifest_path = dep_dir.join(rut_driver::bundle::MANIFEST_NAME);
            let dep_text = String::from_utf8(
                std::fs::read(&dep_manifest_path)
                    .map_err(|e| PackError::io(dep_manifest_path.display(), e))?,
            )
            .map_err(|_| {
                PackError::law(format!("pack: {}: not UTF-8", dep_manifest_path.display()))
            })?;
            let dep_manifest = parse_manifest(&dep_text)?;
            let dep_mount_key = mount_key_for(&dep_dir_key, spec);
            collect_tree(
                &dep_dir,
                &dep_dir_key,
                &dep_text,
                &dep_mount_key,
                &dep_manifest,
                world,
                fetched,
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
    let src_files = collect_src_files(dir)?;
    // the validation gates: no `.rut` outside `src/`; nothing under
    // `src/` the mount never reads
    let mounted = world.pkgs.get(mount_key).ok_or_else(|| {
        PackError::law(format!(
            "pack: dep `{mount_key}` walked but never mounted — the closure and the world disagree"
        ))
    })?;
    validate_tree(dir, mounted, manifest)?;
    // the rewrite: every row points inside, the wire rows drop
    let rewritten =
        rewrite_for_zip(manifest_text, &rows).map_err(|e| PackError::law(format!("pack: {e}")))?;
    // the fingerprint: the rewritten manifest + the `src/` `.rut`
    // sources — content-derived, context-free
    let mut fp_files: Vec<(String, Vec<u8>)> = vec![(
        rut_driver::bundle::MANIFEST_NAME.to_string(),
        rewritten.clone().into_bytes(),
    )];
    for (rel, bytes) in &src_files {
        if rel.ends_with(".rut") {
            fp_files.push((rel.clone(), bytes.clone()));
        }
    }
    let ident = format!(
        "{}@{}",
        mount_key,
        rut_driver::bundle::fp16_of_tree(&fp_files)
    );
    let mut entries = vec![(
        rut_driver::bundle::MANIFEST_NAME.to_string(),
        rewritten.into_bytes(),
    )];
    entries.extend(src_files);
    entries.extend(embedded);
    let node = StagedNode { entries, ident };
    memo.insert(canon, node.clone());
    Ok(node)
}

/// A fetched url dep's staged node: a `.zip` rides VERBATIM (its
/// extracted entries — its own rewritten rows resolve inside its
/// subtree), its fingerprint over its own `rut.jsonc` + `src/`
/// sources; a `.rutbundle` rides as its IR file, named by the wire
/// fingerprint of the bundle's root.
fn collect_url_node(
    spec: &str,
    url: &str,
    map: &BTreeMap<String, Vec<u8>>,
) -> Result<StagedNode, PackError> {
    let bytes = map.get(url).ok_or_else(|| {
        PackError::law(format!(
            "pack: dep `{spec}` is declared by url ({url}) — it is not in the dep depot: \
             run `rut install` first"
        ))
    })?;
    if url
        .rsplit('.')
        .next()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
    {
        let entries =
            read_srczip(bytes).map_err(|e| PackError::law(format!("pack: {url}: {e}")))?;
        let manifest_text = entries
            .iter()
            .find(|(n, _)| n == rut_driver::bundle::MANIFEST_NAME)
            .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
            .ok_or_else(|| {
                PackError::law(format!(
                    "pack: {url}: no `{}` at the archive root",
                    rut_driver::bundle::MANIFEST_NAME
                ))
            })?;
        let dm = parse_manifest(&manifest_text)?;
        let pkg_name = dm
            .name
            .ok_or_else(|| PackError::law(format!("pack: {url}: rut.jsonc has no `name`")))?;
        let own: Vec<(String, Vec<u8>)> = entries
            .iter()
            .filter(|(n, _)| {
                n == rut_driver::bundle::MANIFEST_NAME
                    || (n.starts_with("src/") && n.ends_with(".rut"))
            })
            .cloned()
            .collect();
        let fp = rut_driver::bundle::fp16_of_tree(&own);
        Ok(StagedNode {
            entries,
            ident: rut_driver::bundle::identity(&pkg_name, &fp),
        })
    } else {
        // IR verbatim: the bundle's own wire fingerprint names the dir
        let bundle_entries = rut_driver::bundle::parse_bundle(bytes)
            .map_err(|e| PackError::law(format!("pack: {url}: {e}")))?;
        let manifest_text =
            rut_driver::bundle::read_entry(&bundle_entries, rut_driver::bundle::MANIFEST_NAME)
                .map_err(|e| PackError::law(format!("pack: {url}: {e}")))?;
        let dm = parse_manifest(&manifest_text)?;
        let pkg_name = dm
            .name
            .ok_or_else(|| PackError::law(format!("pack: {url}: rut.jsonc has no `name`")))?;
        let fp = rut_driver::bundle::fp16_of(&bundle_entries, "");
        Ok(StagedNode {
            entries: vec![(format!("{pkg_name}.rutbundle"), bytes.clone())],
            ident: rut_driver::bundle::identity(&pkg_name, &fp),
        })
    }
}

/// Every file under `dir/src/`, relative to `dir`, dot entries
/// skipped — the tree a source zip rides.
fn collect_src_files(dir: &Path) -> Result<Vec<(String, Vec<u8>)>, PackError> {
    let src = dir.join("src");
    let mut out = Vec::new();
    collect_files_under(&src, dir, &mut out)?;
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn collect_files_under(
    at: &Path,
    root: &Path,
    out: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), PackError> {
    let entries = std::fs::read_dir(at).map_err(|e| PackError::io(at.display(), e))?;
    for entry in entries {
        let entry = entry.map_err(|e| PackError::io(at.display(), e))?;
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            collect_files_under(&path, root, out)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .into_owned();
            let bytes = std::fs::read(&path).map_err(|e| PackError::io(path.display(), e))?;
            out.push((rel, bytes));
        }
    }
    Ok(())
}

/// The mount a walked pkg registered — the tree gates' ctx. A walk that
/// answers a name without mounting it is the closure/world disagreement:
/// loud, never a silent skip of a gate.
fn mounted_of<'w>(world: &'w World, key: &str) -> Result<&'w rut_driver::Mounted, PackError> {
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
    dir: &Path,
    mounted: &rut_driver::Mounted,
    manifest: &Manifest,
) -> Result<(), PackError> {
    // every file under the dir, dot entries skipped
    let mut all = Vec::new();
    collect_files_under(dir, dir, &mut all)?;
    // nested package roots (a dir with its own `rut.jsonc`) are their
    // own business — their trees drop from this pkg's gates entirely
    let nested: Vec<String> = all
        .iter()
        .filter_map(|(rel, _)| {
            rel.strip_suffix(rut_driver::bundle::MANIFEST_NAME)
                .filter(|prefix| !prefix.is_empty())
                .map(str::to_string)
        })
        .collect();
    let own: Vec<&(String, Vec<u8>)> = all
        .iter()
        .filter(|(rel, _)| {
            rel == rut_driver::bundle::MANIFEST_NAME
                || !nested.iter().any(|prefix| rel.starts_with(prefix))
        })
        .collect();
    // gate A — no `.rut` outside the `src/` shell
    for (rel, _) in &own {
        if rel.ends_with(".rut") && !rel.starts_with("src/") {
            return Err(PackError::law(format!(
                "pack: {}: rut code rides only under a `src/` shell — declare it (`mod …;`) and move \
                 it under `src/`, or delete it",
                dir.join(rel).display()
            )));
        }
    }
    // gate B — every `src/**.rut` is mounted: the root file, the
    // spelled surface, or a declared child's file. The child's answer
    // is the RECORD the mount laid down beside its declaring file
    // (`rut_driver::mods::child_dir`) — never a mod path re-derived
    // from the file's shape, which reads `m/b.rut` as `m/b` and refuses
    // a single-file parent's child mounted at `m/a/b`
    let surface_rel = manifest
        .entry
        .type_path
        .as_deref()
        .map(rut_driver::bundle::src_rel);
    // the record is ROOT-FILE-DIR-relative; `src_rel` is `src/`-relative,
    // so the gate needs the tree's own root directory as a second prefix
    // arm. ONLY a host (decl-surface) tree has a nested root file: its
    // root is the spelled `entry.type` surface, and its children record
    // relative to that file's directory. A lib pkg's tree root is always
    // `src/mod.rut` (its `entry.type` is a DOCUMENTATION surface, never
    // the tree root), so its records are already `src/`-relative and no
    // prefix applies — the kind row the walk reads decides, never the
    // surface path's shape. The derivation itself is the one home
    // (`rut_driver::mods::child_dir`), the same rule every mounting lane
    // reads.
    let root_src_rel = match manifest.pkg_type {
        PkgType::Host => surface_rel
            .as_deref()
            .and_then(|rel| rel.strip_prefix("src/")),
        PkgType::Lib => None,
    };
    let root_dir = match root_src_rel.map(rut_driver::mods::child_dir) {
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
                dir.join(rel).display()
            )));
        }
    }
    Ok(())
}

/// The pack lane's fetched core: the lock read from disk (the
/// realistic lane — the walk's mount door vouches against it), the
/// rows the map's bytes mount under, then the manifest's gates, the
/// walk, the dev tables — then the driver's pure pack over the
/// assembled world.
pub fn pack_dir_opts_fetched(
    dir: &Path,
    opts: &PackOpts,
    map: &BTreeMap<String, Vec<u8>>,
) -> Result<(Vec<u8>, Option<Vec<u8>>), PackError> {
    let mut fetched = fetched_plain(dir)?;
    fetched.map = map.clone();
    let fs = Disk::new();
    fetched.rows =
        url_rows(&fs, &dir.to_string_lossy()).map_err(|e| PackError::law(format!("pack: {e}")))?;
    pack_dir_opts_locked(dir, opts, &fetched)
}

/// The pack lanes' resolved core. The root manifest's gates, the walk
/// (url rows resolving through the PRIMED DEPOT), the dev tables —
/// then the driver's pure pack over the assembled world.
fn pack_dir_opts_locked(
    dir: &Path,
    opts: &PackOpts,
    fetched: &Fetched,
) -> Result<(Vec<u8>, Option<Vec<u8>>), PackError> {
    let manifest_path = dir.join(rut_driver::bundle::MANIFEST_NAME);
    let manifest_bytes = match std::fs::read(&manifest_path) {
        Ok(bytes) => bytes,
        Err(_) if std::fs::read(dir.join(MANIFEST_RETIRED)).is_ok() => {
            // the retired manifest name: the pointed cutover refusal —
            // no fallback lane reads it
            return Err(PackError::law(format!(
                "pack: {} found — the manifest is `{}` (JSONC: comments and trailing commas legal) \
                 since wire 9; re-name the file or re-pack the directory",
                dir.join(MANIFEST_RETIRED).display(),
                rut_driver::bundle::MANIFEST_NAME,
            )));
        }
        Err(e) => return Err(PackError::io(manifest_path.display(), e)),
    };
    let manifest =
        parse_manifest(&String::from_utf8(manifest_bytes.clone()).map_err(|_| {
            PackError::law(format!("pack: {}: not UTF-8", manifest_path.display()))
        })?)?;
    let name = manifest.name.clone().ok_or_else(|| {
        PackError::law(format!("pack: {} has no `name`", manifest_path.display()))
    })?;
    // the packed rut.jsonc is the directory's rut.jsonc PLUS the wire
    // rows STAMPED at the pack door: a directory manifest usually
    // carries neither key (the packer is the ONE writer of the pair,
    // and the bundle reader refuses without them), so the same project
    // publishes both ways without hand-editing. Everything else rides
    // byte-for-byte (the law). The staged text re-parses through the
    // one grammar (the pair is legal-optional — the reader's lane)
    // under a name-stability gate — staged after the walk for a lib
    // root, so the tree's own refusals (a missing surface, a broken
    // closure) fire first.
    let stage = |manifest: &Manifest| -> Result<(Manifest, Vec<u8>), PackError> {
        let staged = ensure_wire_rows(
            &String::from_utf8(manifest_bytes.clone()).map_err(|_| {
                PackError::law(format!("pack: {}: not UTF-8", manifest_path.display()))
            })?,
            rut_driver::pack::FORMAT_VERSION,
        )?;
        let staged_manifest = parse_manifest(&staged)?;
        if staged_manifest.name != manifest.name {
            return Err(PackError::law(format!(
                "pack: {}: staging the wire rows moved the `name` — normalize the manifest",
                manifest_path.display()
            )));
        }
        Ok((staged_manifest, staged.into_bytes()))
    };
    // the host-root arm: no closure (the grammar refuses a host
    // manifest's deps tables), no compile walk — the surface verifies
    // by parsing + lowering once, then rides as source. A host pkg
    // always SPELLS its kind, so the staged re-parse is ambiguity-free
    // here
    if manifest.pkg_type == PkgType::Host {
        if opts.strip {
            return Err(PackError::law(
                "pack: a host bundle has no symbols to strip — its root is a declaration surface, \
                 not a program; there is no binary and no sidecar",
            ));
        }
        let (manifest, manifest_bytes) = stage(&manifest)?;
        return pack_host_root(dir, &manifest, manifest_bytes).map(|bytes| (bytes, None));
    }
    // the closure's world: the [deps] walk + the dev pass, url rows
    // resolving through the primed closed world
    let fs = Disk::new();
    let dir_key = dir.to_string_lossy().into_owned();
    let depot = primed_depot(fetched)?;
    let mut world = World::new(&depot);
    let root = walk_dir(&mut world, &fs, &dir_key, &fetched.lock)
        .map_err(|e| PackError::law(format!("pack: {e}")))?;
    if root != name {
        return Err(PackError::law(format!(
            "pack: {} names itself `{root}` — expected `{name}`",
            manifest_path.display()
        )));
    }
    // the staged trees: captured BEFORE the world drains into the walk
    // yield — the emission's reader answers the Unpacked group reads
    // from them
    let staged = world.staged_trees().clone();
    // the tree gates ride BOTH modes: the compiled lane gates the same
    // directory the source lane does — an undeclared `.rut` under
    // `src/` refuses here too, never a silent drop from the bundle
    let mounted = mounted_of(&world, &root)?;
    validate_tree(dir, mounted, &manifest)?;
    let (manifest, manifest_bytes) = stage(&manifest)?;
    // the closure's group set: dir deps as directories, url deps as
    // their archive's locations (enumerated closed — no recursion)
    let sources = collect_group_sources(&dir_key, &manifest, &world)?;
    // compile once per owner: every DIR dep group's unit is the same
    // bytes wherever it is packed, so each one's own `[dev-deps]` mount
    // too — its unit compiles over the same closure wherever it packs
    // (json's rows ship with json, wherever json travels).
    // Archive-backed groups' dev tables are IGNORED, not walked (their
    // paths never crossed the pack boundary); one that still declares
    // dirs it needs is the v1 refusal.
    for (spec, source) in &sources {
        match source {
            PkgSource::Dir(gdir) => {
                let dm =
                    read_manifest(&fs, gdir).map_err(|e| PackError::law(format!("pack: {e}")))?;
                // the tree gate rides every DIR group too: the compiled
                // lane reads this group's sources through the same
                // reader, so an undeclared `.rut` there refuses like the
                // source lane's collect_tree node
                {
                    let mounted = mounted_of(&world, spec)?;
                    validate_tree(Path::new(gdir), mounted, &dm)?;
                }
                mount_dev_table(&mut world, &fs, gdir, spec, &dm, &fetched.lock)
                    .map_err(|e| PackError::law(format!("pack: {e}")))?;
            }
            PkgSource::Unpacked(_) => {
                // a source-zip dep's tree is sealed wire bytes (its
                // root AND its embedded groups — the ONE grammar at
                // the zip boundary) and its dev tables never travel:
                // one that still declares dirs it needs is the refusal.
                // Its tree rows already passed THAT pack's own door, so
                // the bin lane deliberately re-gates nothing inside the
                // sealed archive
                let dm = group_manifest(source, &world.archives, &staged)?;
                if !dm.dev_deps.is_empty() {
                    return Err(PackError::law(format!(
                        "pack: packed dep `{spec}` needs its own [dev-deps] directories, which do \
                         not travel in a source zip — vendor this dep instead"
                    )));
                }
            }
            PkgSource::Archive { .. } => {
                let dm = group_manifest(source, &world.archives, &staged)?;
                let rides_source = world
                    .pkg_body(spec)
                    .map(|b| matches!(b, rut_driver::MountedBody::Source { .. }))
                    .unwrap_or(false);
                if rides_source && !dm.dev_deps.is_empty() {
                    return Err(PackError::law(format!(
                        "pack: packed dep `{spec}` needs its own [dev-deps] directories, which do not travel in a bundle — vendor this dep (unpack the url dep into your project) instead"
                    )));
                }
            }
        }
    }
    // the file reader the emission reads through — (dir key, rel) →
    // bytes; a STAGED tree answers from its entries (the key spells
    // the tree, optionally a prefix inside it), everything else reads
    // the project fs. The KEY MATH stays this side, the driver never
    // sees a `Path`
    let read = std::rc::Rc::new(move |dir_key: &str, rel: &str| -> Result<Vec<u8>, String> {
        if let Some(entries) = staged.get(dir_key) {
            return staged_read(entries, "", rel, dir_key);
        }
        if let Some((tree, rest)) = dir_key.split_once('/') {
            if let Some(entries) = staged.get(tree) {
                return staged_read(entries, &format!("{rest}/"), rel, dir_key);
            }
        }
        let joined = Path::new(dir_key).join(rel);
        std::fs::read(&joined).map_err(|e| format!("cannot read {}: {e}", joined.display()))
    });
    let archives = std::mem::take(&mut world.archives);
    let world_pack = PackWorld {
        loaded: world.into_loaded(root),
        manifest,
        manifest_bytes,
        root_dir: dir_key,
        sources,
        archives,
        read,
    };
    rut_driver::pack::pack(&world_pack, opts)
}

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
/// bytes), and the `rut.mods` rows envelope when the tree mounts
/// (wire 13 — structure lives in the rows, never in the grammar; the
/// grammar's inline `mod` form is gone). The pack-time VERIFICATION is
/// two-fold: the surface's tree parse + lower (the exact lane a mount
/// runs — a broken `.d.rut` or a declared child with no mounted file
/// refuses), and the generation invariant — the serialized rows
/// envelope must mount and lower to the same rows the file-tree form
/// did. A host pkg has no deps, no programs, no ledger — nothing else
/// to emit.
///
/// The root surface is the spelled `entry.type` (resolved under the
/// package's `src/` shell) when the manifest carries one, else
/// `src/mod.d.rut` — the load lane's default-root discovery, mirrored
/// (the pack must verify the exact layout the reader mounts back).
/// Neither present refuses, naming both doors. The root rides at the
/// ONE canonical name (`mod.d.rut`): the archive is name-free, whatever
/// the directory grammar spelled. A FLAT host pkg keeps packing flat —
/// its bytes stay the two-entry shape (no rows envelope; the `Ok(None)`
/// lane the reader keeps).
fn pack_host_root(
    dir: &Path,
    manifest: &Manifest,
    manifest_bytes: Vec<u8>,
) -> Result<Vec<u8>, PackError> {
    let rel = match manifest.entry.type_path.as_deref() {
        Some(rel) => rut_driver::bundle::src_rel(rel),
        None => {
            if !dir.join(rut_driver::bundle::DECL_ROOT_MODULE).is_file() {
                return Err(PackError::law(format!(
                    "pack: {} is a host pkg with no entry — spell `\"entry\": {{ \"type\": \
                     \"<surface>.d.rut\" }}` or add a `src/mod.d.rut` beside the manifest",
                    dir.join(rut_driver::bundle::MANIFEST_NAME).display()
                )));
            }
            rut_driver::bundle::DECL_ROOT_MODULE.to_string()
        }
    };
    let src_path = dir.join(&rel);
    let src =
        std::fs::read_to_string(&src_path).map_err(|e| PackError::io(src_path.display(), e))?;
    // the surface's mod tree mounts from the directory —
    // `NAME/mod.d.rut` beside the declaring file, recursively,
    // cycle-guarded (the load lane's Decl flavor, spelled identically)
    let root_canon = std::fs::canonicalize(&src_path)
        .unwrap_or_else(|_| src_path.clone())
        .to_string_lossy()
        .into_owned();
    let fs = Disk::new();
    let mut files = BTreeMap::new();
    files.insert(String::new(), src_path.display().to_string());
    let mut lookup = |parent: &str, name: &str| {
        dir_child_lookup(
            &fs,
            &dir.to_string_lossy(),
            &mut files,
            &root_canon,
            parent,
            name,
            "mod.d.rut",
        )
    };
    let mods: BTreeMap<String, rut_driver::ModSource> = rut_driver::mount_mod_children(
        &src,
        &root_canon,
        rut_driver::Mode::Decl,
        "mod.d.rut",
        &mut lookup,
    )
    .map_err(|e| PackError::law(format!("pack: {e}")))?;
    // the verification, half one: the surface + its tree parse and
    // lower into host rows — the exact lane a mount runs
    let tree = rut_driver::lower_decl_module(&src, &mods, &src_path.display().to_string())
        .map_err(|e| PackError::law(format!("pack: {e}")))?;
    // the tree gate rides BOTH modes: the host arm packs the same
    // surface tree the source lane gates — an undeclared `.rut` beside
    // the root refuses here too, never a silent drop (the arm's early
    // return must not skip the gate)
    validate_tree(dir, &tree, manifest)?;
    let tree_rows = match &tree.body {
        rut_driver::MountedBody::Host { host_funcs, .. } => host_funcs.clone(),
        _ => Vec::new(),
    };
    // half two, the generation invariant (tree mounts — the shape law
    // keeps a childless pkg flat): the SERIALIZED rows envelope must
    // mount and lower to the tree's own rows
    let mut entries: Vec<(String, Vec<u8>)> = vec![
        (rut_driver::bundle::MANIFEST_NAME.into(), manifest_bytes),
        (
            rut_driver::decl::DECL_CHILD_FILE.into(),
            src.clone().into_bytes(),
        ),
    ];
    if !mods.is_empty() {
        let envelope_rows =
            rut_driver::lower_rows_envelope(&src, &mods, &src_path.display().to_string())
                .map_err(|e| PackError::law(format!("pack: {e}")))?;
        if !rut_driver::rows_agree(&tree_rows, &envelope_rows) {
            return Err(PackError::law(format!(
                "pack: {}: the rows envelope does not lower to the tree's own rows — \
                 the generation invariant refuses the pack",
                src_path.display()
            )));
        }
        entries.push((
            rut_driver::mods::ROWS_NAME.into(),
            rut_driver::mods::rows_json(&src, &mods).into_bytes(),
        ));
    }
    write_bundle(&entries).map_err(|e| PackError::law(format!("pack: {e}")))
}

/// The `[deps]` graph, recursively — each package under its name, as
/// the source its files ride from: dir deps as [`PkgSource::Dir`] keys,
/// url deps as their archive's [`PkgSource::Archive`] locations or
/// their STAGED tree ([`PkgSource::Unpacked`], the key spelling the
/// tree and — for an embedded group — the prefix inside it; the
/// emission's reader resolves both), enumerated closed: no recursion
/// into archive manifests. Name-checked against each manifest (the
/// packer only ever reads manifest-named paths).
fn collect_group_sources(
    root_key: &str,
    manifest: &Manifest,
    world: &World<'_>,
) -> Result<BTreeMap<String, PkgSource>, PackError> {
    let mut out = BTreeMap::new();
    collect_group_sources_walk(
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
                let dep_dir = resolve_rel(dir_key, rel);
                let dm = read_manifest(&Disk::new(), &dep_dir)
                    .map_err(|e| PackError::law(format!("pack: {e}")))?;
                (dep_dir.clone(), dm, false)
            }
        };
        // the mount key the walk used: identity dirs mount under their
        // identities — the group sources answer under the same key.
        // Inside a staged tree the dep dirs are the zip's EMBEDDED
        // groups — wire bytes, the one grammar at the zip boundary
        let mount_key = mount_key_for(&dep_dir, spec);
        if dep_manifest.name.as_deref() != Some(rut_driver::bundle::mount_name(&mount_key)) {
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
    let text =
        staged_read(tree, "", rut_driver::bundle::MANIFEST_NAME, key).map_err(PackError::law)?;
    let text =
        String::from_utf8(text).map_err(|_| PackError::law(format!("pack: {key}: not UTF-8")))?;
    parse_manifest(&text).map_err(PackError::from)
}

/// A staged tree's embedded group manifest at `rel` (a dep dir inside
/// the tree), parsed on the ONE grammar.
fn staged_manifest(tree: &[(String, Vec<u8>)], rel: &str) -> Result<Manifest, PackError> {
    let text = staged_read(
        tree,
        &format!("{rel}/"),
        rut_driver::bundle::MANIFEST_NAME,
        rel,
    )
    .map_err(PackError::law)?;
    let text =
        String::from_utf8(text).map_err(|_| PackError::law(format!("pack: {rel}: not UTF-8")))?;
    parse_manifest(&text).map_err(PackError::from)
}

/// `dir/rel` — the pack lanes' own key join (host-side Path math,
/// byte-identical to the old string-keyed source's resolve).
fn resolve_rel(dir: &str, rel: &str) -> String {
    Path::new(dir).join(rel).to_string_lossy().into_owned()
}

/// One archive group's parsed manifest — the emission's decisions read
/// it (its deps keys, its surface). The ONE grammar: the stamped wire
/// pair is legal-optional, everything else parses like any manifest.
pub(crate) fn group_manifest(
    source: &PkgSource,
    archives: &[Archive],
    staged: &BTreeMap<String, Vec<(String, Vec<u8>)>>,
) -> Result<Manifest, PackError> {
    let bytes = group_file(source, rut_driver::bundle::MANIFEST_NAME, archives, staged)?;
    parse_manifest(&String::from_utf8(bytes).map_err(|_| {
        PackError::law(format!(
            "pack: {}: not UTF-8",
            rut_driver::bundle::MANIFEST_NAME
        ))
    })?)
    .map_err(rut_driver::pack::PackError::from)
}

/// One group's file — `rel` is relative to the group's source: a dir
/// key, a STAGED tree key (optionally a prefix inside the tree), or,
/// for an archive group, archive-relative to its prefix.
pub(crate) fn group_file(
    source: &PkgSource,
    rel: &str,
    archives: &[Archive],
    staged: &BTreeMap<String, Vec<(String, Vec<u8>)>>,
) -> Result<Vec<u8>, PackError> {
    match source {
        PkgSource::Dir(dir) => {
            let path = Path::new(dir).join(rel);
            std::fs::read(&path).map_err(|e| PackError::io(path.display(), e))
        }
        PkgSource::Unpacked(key) => {
            if let Some(entries) = staged.get(key) {
                return staged_read(entries, "", rel, key).map_err(PackError::law);
            }
            if let Some((tree, rest)) = key.split_once('/') {
                if let Some(entries) = staged.get(tree) {
                    return staged_read(entries, &format!("{rest}/"), rel, key)
                        .map_err(PackError::law);
                }
            }
            Err(PackError::law(format!(
                "pack: {key}/{rel}: not a staged tree"
            )))
        }
        PkgSource::Archive { slot, prefix } => {
            let rel = rel.strip_prefix("./").unwrap_or(rel);
            let key = rut_driver::bundle::bundle_key(&format!("{prefix}{rel}"))
                .map_err(|e| PackError::law(format!("pack: {e}")))?;
            let archive = archives.get(*slot).ok_or_else(|| {
                PackError::law(format!(
                    "pack: archive slot {slot} is not in this pack's archive list"
                ))
            })?;
            rut_driver::bundle::read_entry(&archive.entries, &key)
                .map(|b| b.into_bytes())
                .map_err(|e| PackError::law(format!("pack: {}: {e}", archive.origin)))
        }
    }
}
