//! The directory walk — the packer's DISCOVERY engine, moved home from
//! rut-native and rebased on the two seams. One module is one directory
//! with ONE entry file: its `use` statements are all inter-module paths
//! (`use <pkg>::{A, B};`), resolved by exact name — there is no
//! intra-module include form. A `[deps]` row may also declare a
//! **url**: a remote source zip whose PINNED entry the [`Depot`] serves
//! — the sha256 pin is LOCK law (`rut.lock` beside the root manifest;
//! the manifest row's `sha256` is retired), read fresh on every walk
//! and vouched at the depot door (a miss is RECORDED at the door and
//! the walk continues — a partial but coherent world; the source lane
//! hands the ledger to its caller — there is no fetch lane and no temp
//! tree).
//!
//! The walk yields [`Walk`](crate::run::Walk) — pure pkgs plus the root's
//! key. The mount order is the law:
//! 1. the `[deps]` walk;
//! 2. the dev pass — the ROOT's `[dev-deps]` mount exactly like
//!    `[deps]` (a dep's dev table is never walked, so a consumer's
//!    world never contains it);
//! 3. compile — the run chain's `.compile()`; the graph sees ordinary
//!    sources.
//!
//! ROOTED KEYS: the project tree reads through [`Fs`] (`read`/`list`),
//! the deps through the [`Depot`] the [`World`] carries, and every key
//! is a canonical rooted [`Key`] this module steps through
//! [`Key::resolve`] — no `Path`, no `std::fs`. The cycle guards'
//! identity is the rooted key itself; it is sound because `list`
//! reports the UNFOLLOWED entry type (a symlink to a dir is not a dir,
//! so the walk never descends links — the conscious supersession of
//! the old follow-then-canonicalize walk). The staged url trees mount
//! through [`EntryFs`], an entries-backed read-only view of the same
//! seam under a rooted synthetic key.
//!
//! Every door here is `pub(crate)` — assembled inside the Packer,
//! invisible to every caller.

use std::collections::{BTreeMap, BTreeSet};

use crate::package::files::MANIFEST_NAME;
use crate::package::manifest::{parse_manifest_named, DepDescriptor, Manifest};
use crate::package::provider_files::provider_files_from_entries;
use crate::{is_identity, parse_identity};

use crate::depot::{Depot, EntryMeta};
use crate::fs::{Fs, FsError};
use crate::key::Key;
use crate::package::module::{MidMiss, PackageData};
use crate::program::{MissWhy, MissingDep};
use crate::run::RunError;
use rut_compiler::Spec;

use super::graph::{self, VisitGuard};
use super::tree::{dir_spec, load_entry_module, read_manifest_inner, read_manifest_named, LockMap};
use super::LoadError;

// ---------------------------------------------------------------------
// the walk's world
// ---------------------------------------------------------------------

/// Where a walked pkg's files live — the pack lane's group reads
/// dispatch on it: a `Dir` pkg reads from its directory, a `Staged` pkg
/// from the entries a source-zip url dep mounted in memory. WALK-LOCAL
/// bookkeeping: it never rides the [`PackageData`] (pure data).
#[derive(Clone, Debug)]
pub(crate) enum Loc {
    Dir,
    Staged,
}

/// A mounted directory package's source facts the packer stages from:
/// the directory key and the exact manifest text the walk parsed.
#[derive(Clone, Debug)]
pub(crate) struct DirSource {
    pub dir: Key,
    pub manifest_text: String,
}

/// One NAME claim: the manifest package name, the package key that
/// mounted under it, the declaring package's name, and the directory
/// key the row resolved to.
#[derive(Clone, Debug)]
pub(crate) struct Claim {
    pub spec: Spec,
    pub claimant: String,
    pub dir: Key,
}

/// What one manifest dep row mounted/selected in the walk: a package
/// the packer stages, or a missed url row whose row spelling survives.
#[derive(Clone, Debug)]
pub(crate) enum EdgeTarget {
    Pkg(Spec),
    Missed,
}

/// The walk's world: the mounted table (first mount wins — enforced by
/// the callers), where each pkg's files live, and the staged trees the
/// source-zip url deps mounted in memory (the depot's entries). The
/// world carries the DEPOT seam: every url row resolves through it,
/// vouched (the pin gate lives at the depot).
pub struct World<'a> {
    depot: &'a dyn Depot,
    /// The mounted pkgs, keyed by mount key — the first-mount-wins
    /// law's table (the packer's reads dispatch on it).
    pub(crate) pkgs: BTreeMap<Spec, PackageData>,
    /// The NAME claims: a row key whose package mounted under that name
    /// (the root, plain directories, url/registry rows). An
    /// identity-named directory coexists with other contents of its name
    /// and dedups by content.
    pub(crate) claims: BTreeMap<String, Claim>,
    pub(crate) locs: BTreeMap<Spec, Loc>,
    /// Directory sources keyed by the mounted package key — the packer
    /// stages the walked world without re-reading raw manifest paths.
    pub(crate) dirs: BTreeMap<Spec, DirSource>,
    /// One manifest dep row's target, keyed by `(parent spec, row key)`.
    edges: BTreeMap<(Spec, String), EdgeTarget>,
    /// The staged source-zip trees, keyed by the mount key they
    /// mounted under.
    staged: BTreeMap<Spec, Vec<(String, Vec<u8>)>>,
    /// The url-dep misses, recorded at the mount door (deduped by url
    /// — the same url crossed twice records once). A miss does not
    /// abort the walk: the world stays partial but coherent, and the
    /// source lane carries the rows.
    pub(crate) missing: Vec<MissingDep>,
    /// The origins the url HITS mounted from — dep ROW key → the
    /// seam's ANSWER ([`DepEntry::origin`]: the store key the depot
    /// read the entry from, already cut). Recorded at the mount door on
    /// the hit; the pack lane carries it to [`super::Packed::origin_of`].
    /// WALK-LOCAL bookkeeping like the locs — never rides the
    /// [`PackageData`] (pure data).
    pub(crate) origins: BTreeMap<String, String>,
}

impl<'a> World<'a> {
    /// The world over a depot — every url row resolves through it.
    /// There is no default depot (a wrong one cannot be spelled; a
    /// forgotten one does not compile).
    pub fn new(depot: &'a dyn Depot) -> World<'a> {
        World {
            depot,
            pkgs: BTreeMap::new(),
            claims: BTreeMap::new(),
            locs: BTreeMap::new(),
            dirs: BTreeMap::new(),
            edges: BTreeMap::new(),
            staged: BTreeMap::new(),
            missing: Vec::new(),
            origins: BTreeMap::new(),
        }
    }

    /// Record one url hit's origin — the seam's answer rides the
    /// mount, spec-keyed (the consumer asks per dep row). A recorded
    /// miss records nothing: a dep that mounted nothing has no origin.
    pub(crate) fn record_origin(&mut self, spec: &str, origin: &str) {
        self.origins.insert(spec.to_string(), origin.to_string());
    }

    /// Record one url-dep miss (deduped by url — the same url crossed
    /// through two rows records once).
    pub(crate) fn record_miss(&mut self, name: &str, url: &str, why: MissWhy) {
        if self.missing.iter().any(|m| m.url() == url) {
            return;
        }
        self.missing.push(MissingDep::new(name, url, why));
    }

    /// Record one mid-edit child-mount miss (the mount door's
    /// [`MidMiss`] row; deduped by declaring file + child name — the
    /// same refused edge crossed twice records once).
    pub(crate) fn record_mid_edit(&mut self, miss: MidMiss) {
        let dup = self.missing.iter().any(|m| match m.why() {
            MissWhy::MidEdit {
                name, declaring, ..
            } => name == &miss.spec && declaring == &miss.declaring,
            _ => false,
        });
        if dup {
            return;
        }
        self.missing.push(MissingDep::mid_edit(
            &miss.spec,
            &miss.declaring,
            &miss.expected,
        ));
    }

    /// One manifest dep row's walked target.
    pub(crate) fn edge(&self, parent: &Spec, row: &str) -> Option<&EdgeTarget> {
        self.edges.get(&(parent.clone(), row.to_string()))
    }

    fn record_edge(&mut self, parent: &Spec, row: &str, target: EdgeTarget) {
        self.edges.insert((parent.clone(), row.to_string()), target);
    }

    /// The mounted package row for a spec.
    pub(crate) fn pkg(&self, spec: &Spec) -> Option<&PackageData> {
        self.pkgs.get(spec)
    }

    /// The directory source facts of a mounted directory package.
    pub(crate) fn dir_source(&self, spec: &Spec) -> Option<&DirSource> {
        self.dirs.get(spec)
    }

    /// A staged source-zip dep's entries.
    pub(crate) fn staged_tree(&self, spec: &Spec) -> Option<&[(String, Vec<u8>)]> {
        self.staged.get(spec).map(Vec::as_slice)
    }

    /// Mount a pkg under `spec` — the table keeps the last; the
    /// first-mount-wins law is the CALLERS' (they resolve-check first).
    fn register(&mut self, spec: Spec, pkg: PackageData) {
        self.pkgs.insert(spec, pkg);
    }
}

// ---------------------------------------------------------------------
// the url-dep context (see mount_url_dep)
// ---------------------------------------------------------------------

/// The url-dep context the sync core walks with: the LOCK's rows (url
/// → `(pkg, sha256)` — the store address and the pin, the mount
/// door's law) and the defense-in-depth cycle guard (url deps are
/// leaves, so no recursion can re-enter a url — the guard keeps that
/// true even if the walk ever grows one. UNREACHABLE today; it stays
/// as the invariant's tripwire).
struct Fetched<'a> {
    lock: &'a LockMap,
    visiting_urls: BTreeSet<String>,
}

// ---------------------------------------------------------------------
// the walk cores
// ---------------------------------------------------------------------

/// The internal sync core — mount the root and every `[deps]` row into
/// `world`, first mount wins, and answer the root's key. `lock` is
/// the pin map the whole closure's url rows travel with.
pub fn walk_dir(
    world: &mut World<'_>,
    fs: &dyn Fs,
    dir: &Key,
    lock: &LockMap,
) -> Result<Spec, RunError> {
    walk_dir_inner(world, fs, dir, lock).map_err(RunError::from)
}

fn walk_dir_inner(
    world: &mut World<'_>,
    fs: &dyn Fs,
    dir: &Key,
    lock: &LockMap,
) -> Result<Spec, LoadError> {
    let (manifest, manifest_text) = read_manifest_named(fs, dir)?;
    let root_name = manifest
        .name
        .clone()
        .ok_or_else(|| LoadError::law(format!("{} has no `name`", dir.resolve(MANIFEST_NAME))))?;
    let root_spec = dir_spec(fs, dir, &manifest)?;
    let root_module = load_entry_module(fs, dir, &manifest, root_spec.clone(), &mut |m| {
        world.record_mid_edit(m)
    })?;
    world.register(root_spec.clone(), root_module);
    world.claims.insert(
        root_name.clone(),
        Claim {
            spec: root_spec.clone(),
            claimant: root_name.clone(),
            dir: dir.clone(),
        },
    );
    // the root's dir rides the world, so the pack lanes can answer for
    // the root's own files
    world.locs.insert(root_spec.clone(), Loc::Dir);
    world.dirs.insert(
        root_spec.clone(),
        DirSource {
            dir: dir.clone(),
            manifest_text,
        },
    );
    let mut visiting = VisitGuard::new();
    visiting.enter(dir, &root_name).map_err(LoadError::law)?;
    resolve_table(
        world,
        fs,
        lock,
        dir,
        &root_spec,
        manifest.registry.as_deref(),
        &manifest.deps,
        &mut visiting,
    )?;
    // the dev pass — the ROOT's dev table mounts exactly like `[deps]`;
    // a dep's dev table is never walked (pass 2 is root-only)
    resolve_table(
        world,
        fs,
        lock,
        dir,
        &root_spec,
        manifest.registry.as_deref(),
        &manifest.dev_deps,
        &mut visiting,
    )?;
    Ok(root_spec)
}

/// Resolve a manifest's `[deps]` recursively — pass 1 of
/// the mount order. `parent` is the spec of the pkg whose table walks
/// (the first-mount edge every mount below records).
#[allow(clippy::too_many_arguments)] // the walk threads exactly this state
fn resolve_deps(
    world: &mut World<'_>,
    fs: &dyn Fs,
    lock: &LockMap,
    dir: &Key,
    parent: &Spec,
    manifest: &Manifest,
    visiting: &mut VisitGuard,
) -> Result<(), LoadError> {
    resolve_table(
        world,
        fs,
        lock,
        dir,
        parent,
        manifest.registry.as_deref(),
        &manifest.deps,
        visiting,
    )
}

/// Walk one descriptor table — the `[deps]` walk (pass 1; pass 2 feeds
/// it the root's `[dev-deps]`, which mounts exactly the same way).
/// Each entry is a relative `path` to a package directory, loaded and
/// mounted under its key — or a `url`, whose PINNED DEPOT ENTRY mounts
/// through [`mount_url_dep`] (the rut.lock pin is law at that door;
/// the walk NEVER fetches, and a url dep is a leaf). **First mount
/// wins** — a name already in the world (the embedder's, the root's,
/// or an earlier dep's) is never overwritten; a dep whose manifest
/// `name` disagrees with its key is an error naming both. `visiting`
/// guards cycles; `parent` is the spec of the pkg whose table this is
/// — the first-mount edge every pkg mounted here records
/// ([`PackageData::declared_by`]). Every staged pkg's manifest and location
/// (directory or staged tree) are recorded — the pack lane's group
/// reads dispatch on them.
#[allow(clippy::too_many_arguments)] // the walk threads exactly this state
fn resolve_table(
    world: &mut World<'_>,
    fs: &dyn Fs,
    lock: &LockMap,
    dir: &Key,
    parent: &Spec,
    registry: Option<&str>,
    table: &BTreeMap<String, DepDescriptor>,
    visiting: &mut VisitGuard,
) -> Result<(), LoadError> {
    for (spec, desc) in table {
        if let Some(url) = desc.url() {
            if let Some(claim_spec) = world.claims.get(spec).map(|claim| claim.spec.clone()) {
                world.record_edge(parent, spec, EdgeTarget::Pkg(claim_spec));
                continue;
            }
            let mut fetched = Fetched {
                lock,
                visiting_urls: Default::default(),
            };
            let target = mount_url_dep(world, spec, url, parent, &mut fetched)?
                .map_or(EdgeTarget::Missed, EdgeTarget::Pkg);
            world.record_edge(parent, spec, target);
            continue;
        }
        if let Some(request) = desc.version() {
            if let Some(claim_spec) = world.claims.get(spec).map(|claim| claim.spec.clone()) {
                world.record_edge(parent, spec, EdgeTarget::Pkg(claim_spec));
                continue;
            }
            let Some(registry) = registry else {
                return Err(LoadError::law(format!(
                    "dep `{spec}` requests version `{request}` but the manifest has no `registry` origin"
                )));
            };
            let row = lock.find_registry(spec, registry, request).ok_or_else(|| {
                LoadError::law(format!(
                    "dep `{spec}` requests {registry} version `{request}` — rut.lock has no pinned row satisfying it: run `rut install`"
                ))
            })?;
            let url = row.url.clone();
            let mut fetched = Fetched {
                lock,
                visiting_urls: Default::default(),
            };
            let target = mount_url_dep(world, spec, &url, parent, &mut fetched)?
                .map_or(EdgeTarget::Missed, EdgeTarget::Pkg);
            world.record_edge(parent, spec, target);
            continue;
        }
        let rel = desc
            .path()
            .ok_or_else(|| LoadError::law(format!("dep `{spec}` has no `path`")))?;
        let dep_dir = dir.resolve(rel);
        // the active-stack check runs BEFORE the claim skip: a self
        // path row (`path: "."`) is a cycle first, never a name skip.
        if let Some(msg) = visiting.cycle_if_active(&dep_dir, spec) {
            return Err(LoadError::law(msg));
        }
        let dep_key = dep_dir.clone();
        // the identity-DIRECTORY rule: a dep directory named
        // `<name>@<fp16>` coexists with other contents of its name and
        // dedups by content; any other row claims its row key's name.
        let base = dep_key.as_str().rsplit('/').next().unwrap_or_default();
        let identity_dir = is_identity(base);
        if !identity_dir {
            if let Some(claim) = world.claims.get(spec) {
                if claim.dir != dep_key {
                    return Err(LoadError::law(graph::conflict_message(
                        spec,
                        &claim.claimant,
                        claim.dir.as_str(),
                        parent.pkg(),
                        dep_key.as_str(),
                    )));
                }
                let target = claim.spec.clone();
                world.record_edge(parent, spec, EdgeTarget::Pkg(target));
                continue;
            }
        }
        let (dm, manifest_text) = read_manifest_named(fs, &dep_dir)?;
        let expected_name: String = if identity_dir {
            parse_identity(base)
                .map(|(name, _)| name.to_string())
                .unwrap_or_else(|| spec.clone())
        } else {
            spec.clone()
        };
        if dm.name.is_none() {
            return Err(LoadError::DepName {
                spec: spec.clone(),
                location: dep_dir.to_string(),
                actual: "<unnamed>".to_string(),
            });
        }
        let dep_spec = dir_spec(fs, &dep_dir, &dm)?;
        if identity_dir && world.pkgs.contains_key(&dep_spec) {
            world.record_edge(parent, spec, EdgeTarget::Pkg(dep_spec));
            continue; // first mount wins — per-content exact dedup
        }
        if dm.name.as_deref() != Some(expected_name.as_str()) {
            return Err(LoadError::DepName {
                spec: spec.clone(),
                location: dep_dir.to_string(),
                actual: dm.name.as_deref().unwrap_or("<unnamed>").to_string(),
            });
        }
        let mut dep_pkg = load_entry_module(fs, &dep_dir, &dm, dep_spec.clone(), &mut |m| {
            world.record_mid_edit(m)
        })?;
        // the declaring edge: the declaring pkg's spec (diagnostic
        // data — the use diagnostic's "declared by" clause reads it)
        dep_pkg.declared_by = Some(parent.clone());
        world.register(dep_spec.clone(), dep_pkg);
        if !identity_dir {
            world.claims.insert(
                spec.clone(),
                Claim {
                    spec: dep_spec.clone(),
                    claimant: parent.pkg().to_string(),
                    dir: dep_key,
                },
            );
        }
        world.locs.insert(dep_spec.clone(), Loc::Dir);
        world.dirs.insert(
            dep_spec.clone(),
            DirSource {
                dir: dep_dir.clone(),
                manifest_text,
            },
        );
        world.record_edge(parent, spec, EdgeTarget::Pkg(dep_spec.clone()));
        visiting
            .enter(&dep_dir, dm.name.as_deref().unwrap_or(spec))
            .map_err(LoadError::law)?;
        // a dep's dev-deps are NEVER walked — pass 2 is root-only, so a
        // consumer's world never contains another pkg's dev table
        let r = resolve_deps(world, fs, lock, &dep_dir, &dep_spec, &dm, visiting);
        visiting.leave();
        r?;
    }
    Ok(())
}

/// Mount a source-zip url dep's STAGED TREE — the depot lane's hit:
/// the tree arrives as entries (the pinned source zip) and stages in
/// memory (no unpack door, no temp tree — the depot's own law). It is
/// the ordinary dir lane from here: the name-vs-key gate, the entry
/// mount over the entries view ([`EntryFs`]), then the dep recursion
/// (the rewritten rows resolve inside; an open url row resolves from
/// the depot, loudly absent otherwise). The synthetic root key
/// (`/__url_dep__/<url-sha256>`) namespaces the tree's keys — the
/// cycle guard's identity and the diagnostic texts name the dep, never
/// a scratch path, and no key a real project tree could spell can
/// collide.
fn entries_spec(
    entries: &[(String, Vec<u8>)],
    name: &str,
    manifest_path: &str,
) -> Result<Spec, LoadError> {
    let manifest_bytes = entries
        .iter()
        .find(|(n, _)| n == MANIFEST_NAME)
        .map(|(_, b)| b.as_slice())
        .ok_or_else(|| LoadError::law(format!("no `{MANIFEST_NAME}` at the source-zip root")))?;
    let manifest = parse_manifest_named(manifest_path, &String::from_utf8_lossy(manifest_bytes))
        .map_err(LoadError::from)?;
    let src_rows: Vec<(String, Vec<u8>)> = entries
        .iter()
        .filter(|(n, _)| n.starts_with("src/"))
        .cloned()
        .collect();
    let provider_files =
        provider_files_from_entries(entries, "", name, &manifest).map_err(LoadError::law)?;
    let provider_rows: Vec<(String, Vec<u8>)> = provider_files
        .into_iter()
        .map(|p| (p.path, p.bytes))
        .collect();
    let fp =
        crate::package::identity::pkg_fp_with_providers(manifest_bytes, &src_rows, &provider_rows);
    Ok(Spec::new(name, fp))
}

fn mount_zip_tree(
    world: &mut World<'_>,
    spec: &str,
    url: &str,
    parent: &Spec,
    lock: &LockMap,
    entries: Vec<(String, Vec<u8>)>,
) -> Result<Spec, LoadError> {
    let root = Key::root()
        .resolve("__url_dep__")
        .resolve(&EntryMeta::sha256_of(url.as_bytes()));
    let fs = EntryFs::new(root.clone(), &entries);
    let manifest = read_manifest_inner(&fs, &root)?;
    let root_name = manifest
        .name
        .clone()
        .ok_or_else(|| LoadError::law(format!("{url}: rut.jsonc has no `name`")))?;
    if root_name != spec {
        return Err(LoadError::law(format!(
            "dep `{spec}` points at {url} — the zip names itself `{root_name}`"
        )));
    }
    let manifest_key = root.resolve(MANIFEST_NAME);
    let pkg_spec = entries_spec(&entries, &root_name, manifest_key.as_str())?;
    // the staged tree rides the world — the pack lanes' `Unpacked`
    // group reads dispatch on it
    world.staged.insert(pkg_spec.clone(), entries);
    let mut root_module = load_entry_module(&fs, &root, &manifest, pkg_spec.clone(), &mut |m| {
        world.record_mid_edit(m)
    })?;
    root_module.declared_by = Some(parent.clone());
    world.register(pkg_spec.clone(), root_module);
    world.claims.insert(
        spec.to_string(),
        Claim {
            spec: pkg_spec.clone(),
            claimant: parent.pkg().to_string(),
            dir: root.clone(),
        },
    );
    world.locs.insert(pkg_spec.clone(), Loc::Staged);
    let mut visiting = VisitGuard::new();
    visiting.enter(&root, &root_name).map_err(LoadError::law)?;
    resolve_deps(world, &fs, lock, &root, &pkg_spec, &manifest, &mut visiting)?;
    Ok(pkg_spec)
}

/// Mount a url dep's PINNED DEPOT ENTRY — the mount door where the pin
/// is LAW. The lock pins the url; the DEPOT vouches the entry (its
/// metadata's sha256 IS the vouch — the mount door never re-hashes; a
/// mismatch is a miss by the depot's law). Gate order:
///
/// 0. the pin: the LOCK pins the url — a missing row RECORDS
///    [`MissWhy::NoPin`] and the walk continues;
/// 1. the depot's vouching read — a miss RECORDS
///    [`MissWhy::NoStore`] and the walk continues (the no-bytes law:
///    `rut install` fills the entry, nothing here fetches — the
///    install-first law, structural; the flat `Depot::entry` seam
///    folds a vouch failure into the same miss, never a distinct
///    why);
/// 2. the source zip's staged tree rides the in-memory dir lane.
///
/// A recorded miss mounts nothing: the world stays partial but
/// coherent, and the source lane carries the rows —
/// [`Packed::missing`].
fn mount_url_dep(
    world: &mut World<'_>,
    spec: &str,
    url: &str,
    parent: &Spec,
    fetched: &mut Fetched<'_>,
) -> Result<Option<Spec>, LoadError> {
    if let Some(claim) = world.claims.get(spec) {
        return Ok(Some(claim.spec.clone())); // first mount wins — the embedder's (or an earlier) mount
    }
    // gate 0 — the pin law: the LOCK pins the url (the manifest row
    // lost its `sha256`); no row records the miss — the install recipe
    // is the door's policy, spelled by the pack lanes
    let Some((pkg, pin)) = fetched.lock.get(url) else {
        world.record_miss(spec, url, MissWhy::NoPin);
        return Ok(None);
    };
    if pkg.as_str() != spec {
        return Err(LoadError::law(format!(
            "rut.lock: row for {url} names package `{pkg}` but the manifest declares `{spec}`"
        )));
    }
    // UNREACHABLE today: a url row mounts straight from the depot and
    // is never recursively walked, so the guard never trips — kept as
    // the invariant's tripwire for a future walk.
    if !fetched.visiting_urls.insert(url.to_string()) {
        return Err(LoadError::law(format!(
            "cyclic import: `{spec}` ({url}) is already being loaded"
        )));
    }
    // gate 1 — the depot's vouching read. THE NO-BYTES LAW: the row is
    // not in the dep depot — `rut install` fills it, nothing here
    // fetches; the miss records and the walk continues (the source
    // lane carries the rows)
    let Some(entry) = world.depot.entry(spec, pin, url) else {
        world.record_miss(spec, url, MissWhy::NoStore);
        return Ok(None);
    };
    // THE ORIGINS LAW, the walk's half: the hit's origin — the seam's
    // answer (the store key the entry was read from, already cut) —
    // rides the mount. The pack lane carries it to the yield
    // ([`Packed::origin_of`]); no consumer ever re-derives the layout.
    world.record_origin(spec, entry.origin());
    let r = mount_zip_tree(
        world,
        spec,
        url,
        parent,
        fetched.lock,
        entry.tree().to_vec(),
    );
    fetched.visiting_urls.remove(url);
    r.map(Some)
}

// ---------------------------------------------------------------------
// the staged-tree view: url deps' entries as the filesystem seam
// ---------------------------------------------------------------------

/// A source-zip dep's staged entries, read-only through the [`Fs`]
/// seam — the in-memory view the url lane's dir lane mounts over. The
/// archive entry names stay a separate relative namespace; the view
/// namespaces them under a rooted synthetic key (`/__url_dep__/<hash>`
/// — never a key a real project tree spells), so the walk's rooted key
/// math (steps, cycle-guard identity, display records) rides
/// unchanged. The write half is refused: a staged tree is depot bytes,
/// never writable.
pub(crate) struct EntryFs {
    root: Key,
    entries: BTreeMap<String, Vec<u8>>,
}

impl EntryFs {
    /// The view over `entries` under the synthetic rooted `root`.
    fn new(root: Key, entries: &[(String, Vec<u8>)]) -> EntryFs {
        EntryFs {
            root,
            entries: entries.iter().cloned().collect(),
        }
    }

    /// The entry-relative key behind a composed key, `None` when the
    /// key leaves this tree.
    fn rel_of<'k>(&self, key: &'k Key) -> Option<&'k str> {
        if key == &self.root {
            return Some("");
        }
        let prefix = format!("{}/", self.root.as_str());
        key.as_str().strip_prefix(&prefix)
    }
}

impl Fs for EntryFs {
    fn read(&self, key: &Key) -> Result<Vec<u8>, FsError> {
        let Some(rel) = self.rel_of(key) else {
            return Err(FsError::Other(format!("{key}: not in this staged tree")));
        };
        self.entries
            .get(rel)
            .cloned()
            .ok_or_else(|| FsError::Other(format!("cannot read {key}: not found")))
    }

    fn list(&self, dir: &Key) -> Result<Vec<crate::Stat>, FsError> {
        let Some(rel) = self.rel_of(dir) else {
            return Err(FsError::Other(format!("{dir}: not in this staged tree")));
        };
        let prefix = if rel.is_empty() {
            String::new()
        } else {
            format!("{rel}/")
        };
        // the implicit dirs: a name is a dir when any entry lives
        // strictly below it; a name is a file when an entry IS it
        let mut names: BTreeMap<String, bool> = BTreeMap::new();
        for k in self.entries.keys() {
            let Some(rest) = k.strip_prefix(&prefix) else {
                continue;
            };
            if rest.is_empty() {
                continue;
            }
            let seg = rest.split('/').next().unwrap_or(rest);
            let deeper = rest.len() > seg.len();
            let is_dir = names.entry(seg.to_string()).or_insert(false);
            if deeper {
                *is_dir = true;
            }
        }
        Ok(names
            .into_iter()
            .map(|(name, is_dir)| crate::Stat::new(name, is_dir))
            .collect())
    }

    fn write(&mut self, key: &Key, _bytes: &[u8]) -> Result<(), FsError> {
        Err(FsError::Other(format!(
            "{key}: a staged dep tree is read-only"
        )))
    }

    fn rename(&mut self, from: &Key, _to: &Key) -> Result<(), FsError> {
        Err(FsError::Other(format!(
            "{from}: a staged dep tree is read-only"
        )))
    }

    fn remove_file(&mut self, key: &Key) -> Result<(), FsError> {
        Err(FsError::Other(format!(
            "{key}: a staged dep tree is read-only"
        )))
    }

    fn remove_dir(&mut self, key: &Key) -> Result<(), FsError> {
        Err(FsError::Other(format!(
            "{key}: a staged dep tree is read-only"
        )))
    }
}
