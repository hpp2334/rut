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
//! STRING KEYS: the project tree reads through [`Fs`] (`read`/`list`),
//! the deps through the [`Depot`] the [`World`] carries, and every key
//! is a `/`-separated string this module composes ([`join`]) — no
//! `Path`, no `std::fs`. The cycle guards' identity is the lexically
//! normalized key ([`normalize`]); it is sound because `list` reports
//! the UNFOLLOWED entry type (a symlink to a dir is not a dir, so the
//! walk never descends links — the conscious supersession of the old
//! follow-then-canonicalize walk). The staged url trees mount through
//! [`EntryFs`], an entries-backed read-only view of the same seam.
//!
//! Every door here is `pub(crate)` — assembled inside the Packer,
//! invisible to every caller.

use std::collections::{BTreeMap, BTreeSet};

use crate::bundle::{
    is_identity, parse_identity, parse_manifest_named, url_origin, version_satisfies, Manifest,
    ProviderKind, MANIFEST_NAME,
};
use crate::lock::LockRow;

use crate::depot::Depot;
use crate::fs::{join, normalize, Fs, FsError};
use crate::program::{MissWhy, MissingDep};
use crate::run::RunError;
use rut_compiler::Spec;
use rut_compiler::{MidMiss, ModuleEdges, ModuleSource, SpecLookup, StagedPkg};

use super::graph::{self, VisitGuard};
use super::LoadError;

// ---------------------------------------------------------------------
// the walk's world
// ---------------------------------------------------------------------

/// Where a walked pkg's files live — the pack lane's group reads
/// dispatch on it: a `Dir` pkg reads from its directory, a `Staged` pkg
/// from the entries a source-zip url dep mounted in memory. WALK-LOCAL
/// bookkeeping: it never rides the [`StagedPkg`] (pure data).
#[derive(Clone, Debug)]
pub(crate) enum Loc {
    Dir,
    Staged,
}

/// A mounted directory package's source facts the packer stages from:
/// the directory key and the exact manifest text the walk parsed.
#[derive(Clone, Debug)]
pub(crate) struct DirSource {
    pub dir: String,
    pub manifest_text: String,
}

/// One NAME claim: the manifest package name, the package key that
/// mounted under it, the declaring package's name, and the directory
/// key the row resolved to.
#[derive(Clone, Debug)]
pub(crate) struct Claim {
    pub spec: Spec,
    pub claimant: String,
    pub dir: String,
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
    pub(crate) pkgs: BTreeMap<Spec, StagedPkg>,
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
    /// [`StagedPkg`] (pure data).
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
    pub(crate) fn pkg(&self, spec: &Spec) -> Option<&StagedPkg> {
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
    fn register(&mut self, spec: Spec, pkg: StagedPkg) {
        self.pkgs.insert(spec, pkg);
    }
}

// ---------------------------------------------------------------------
// reads over the seam
// ---------------------------------------------------------------------

/// The read-failure text, byte-for-byte today's: the io error's own
/// Display (the seam wraps io via `#[from]`, whose prefix never
/// surfaces here).
fn read_err(key: &str, e: FsError) -> String {
    match e {
        FsError::Io(io) => format!("cannot read {key}: {io}"),
        FsError::Other(t) => format!("cannot read {key}: {t}"),
    }
}

/// Read one file's text through the [`Fs`] seam. A missing file is
/// `cannot read <key>: <io>`, a non-UTF-8 body is
/// `cannot read <key>: stream did not contain valid UTF-8` — the text
/// the old string-keyed source produced.
fn read_source_text(fs: &dyn Fs, key: &str) -> Result<String, LoadError> {
    let bytes = fs.read(key).map_err(|e| LoadError::law(read_err(key, e)))?;
    String::from_utf8(bytes).map_err(|_| {
        LoadError::law(format!(
            "cannot read {key}: stream did not contain valid UTF-8"
        ))
    })
}

/// Every file under `dir/src/`, relative to `dir`, dot entries
/// skipped — the tree a source zip rides and the directory lane's
/// fingerprint input.
pub(crate) fn collect_src_files(
    fs: &dyn Fs,
    dir: &str,
) -> Result<Vec<(String, Vec<u8>)>, LoadError> {
    let src = join(dir, "src");
    let mut out = Vec::new();
    // a package with no `src/` shell has no source files; the entry
    // module's own read reports the missing root
    let entries = match fs.list(&src) {
        Ok(entries) => entries,
        Err(FsError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(e) => return Err(LoadError::law(read_err(&src, e))),
    };
    collect_src_files_under(fs, &src, dir, entries, &mut out)?;
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn collect_src_files_under(
    fs: &dyn Fs,
    at: &str,
    root: &str,
    entries: Vec<crate::Stat>,
    out: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), LoadError> {
    for stat in entries {
        let child = join(at, stat.name());
        // a link to a DIRECTORY never enters the source tree: the
        // unfollowed read fails with the opaque `Is a directory`, so
        // refuse it by name. A link to a FILE is read like the file it
        // names (the mount's cycle guard relies on the aliasing).
        if stat.is_symlink() {
            if let Err(FsError::Io(e)) = fs.read(&child) {
                if e.kind() == std::io::ErrorKind::IsADirectory {
                    return Err(LoadError::law(format!(
                        "{child}: a symbolic link to a directory never enters the source tree \
                         — replace it with a real directory or delete it"
                    )));
                }
            }
        }
        if stat.is_dir() {
            let children = fs
                .list(&child)
                .map_err(|e| LoadError::law(read_err(&child, e)))?;
            collect_src_files_under(fs, &child, root, children, out)?;
        } else {
            let prefix = if root.is_empty() || root.ends_with('/') {
                root.to_string()
            } else {
                format!("{root}/")
            };
            let rel = child.strip_prefix(&prefix).unwrap_or(&child).to_string();
            let bytes = fs
                .read(&child)
                .map_err(|e| LoadError::law(read_err(&child, e)))?;
            out.push((rel, bytes));
        }
    }
    Ok(())
}

/// Refuse a symbolic link in any component of a provider path beneath
/// the package root — a symlinked channel directory or ancestor would
/// let a provider artifact escape the owning package tree.
fn refuse_provider_symlink_components(
    fs: &dyn Fs,
    dir: &str,
    rel: &str,
    package: &str,
    what: &str,
) -> Result<(), LoadError> {
    let mut parent = dir.to_string();
    for comp in rel.split('/') {
        let key = join(&parent, comp);
        let entries = match fs.list(&parent) {
            Ok(entries) => entries,
            Err(FsError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(FsError::Other(t)) if t.contains("not found") => return Ok(()),
            Err(e) => return Err(LoadError::law(read_err(&parent, e))),
        };
        match entries.into_iter().find(|st| st.name() == comp) {
            Some(st) if st.is_symlink() => {
                return Err(LoadError::law(format!(
                    "package `{package}`: {what} '{rel}' crosses symbolic link component '{key}' — provider files must be regular files inside the package tree"
                )));
            }
            Some(_) => {}
            None => return Ok(()),
        }
        parent = key;
    }
    Ok(())
}

/// Collect and validate one directory package's declared provider files
/// (channel paths already validated by the manifest grammar): each declared
/// artifact must be a regular file; undeclared files under provider channel
/// directories are refused (inert root files stay legal).
pub(crate) fn provider_files_of(
    fs: &dyn Fs,
    dir: &str,
    manifest: &Manifest,
) -> Result<Vec<(String, Vec<u8>)>, LoadError> {
    let package = manifest.name.as_deref().unwrap_or("<unnamed>");
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let declared: Vec<&str> = manifest
        .host
        .providers
        .iter()
        .filter(|d| d.kind != ProviderKind::Rust)
        .map(|d| d.artifact.as_str())
        .collect();
    for decl in &manifest.host.providers {
        // a rust row is an in-process declaration, not an artifact: it
        // carries no path, file, or channel placement to collect
        if decl.kind == ProviderKind::Rust {
            continue;
        }
        if let Some((ancestors, _)) = decl.artifact.rsplit_once('/') {
            refuse_provider_symlink_components(fs, dir, ancestors, package, "provider artifact")?;
        }
        let key = join(dir, &decl.artifact);
        let (parent, name) = match key.rsplit_once('/') {
            Some((d, n)) => (d, n),
            None => ("", key.as_str()),
        };
        let stat = fs
            .list(parent)
            .ok()
            .and_then(|stats| stats.into_iter().find(|st| st.name() == name));
        match stat {
            Some(st) if st.is_dir() => {
                return Err(LoadError::law(format!(
                    "package `{package}`: provider artifact '{}' is a directory, expected a regular file",
                    decl.artifact
                )));
            }
            Some(st) if st.is_symlink() => {
                return Err(LoadError::law(format!(
                    "package `{package}`: provider artifact '{}' is a symbolic link — provider files must be regular files inside the package tree",
                    decl.artifact
                )));
            }
            Some(_) => {}
            None => {
                return Err(LoadError::law(format!(
                    "package `{package}`: manifest declares provider artifact '{}' but {} does not exist",
                    decl.artifact, key
                )));
            }
        }
        let bytes = fs
            .read(&key)
            .map_err(|e| LoadError::law(read_err(&key, e)))?;
        files.push((decl.artifact.clone(), bytes));
    }
    // scan the channel directory roots for undeclared files (host/rust is
    // reserved for a kind with no artifact lane, so any file there is an
    // extra rust artifact and refused as undeclared)
    let mut found: Vec<String> = Vec::new();
    for channel in [
        "host/wasi/wasm32-wasip3",
        // retired preview1 channel: still scanned so any stray file there is
        // refused as undeclared instead of riding the zip inert.
        "host/wasi/wasm32-wasip1",
        "host/web-wasm",
        "host/native",
        "host/rust",
    ] {
        refuse_provider_symlink_components(fs, dir, channel, package, "provider channel")?;
        let root = join(dir, channel);
        collect_provider_channel_files(fs, &root, channel, &mut found)?;
    }
    for rel in found {
        if !declared.contains(&rel.as_str()) {
            return Err(LoadError::law(format!(
                "package `{package}`: undeclared provider file '{rel}' under a provider channel directory (declare it in manifest host.providers or delete it)"
            )));
        }
    }
    crate::bundle::manifest::validate_provider_files(package, &manifest.host.providers, &files)
        .map_err(LoadError::law)?;
    Ok(files)
}

fn collect_provider_channel_files(
    fs: &dyn Fs,
    at: &str,
    rel: &str,
    out: &mut Vec<String>,
) -> Result<(), LoadError> {
    let entries = match fs.list(at) {
        Ok(entries) => entries,
        Err(FsError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(FsError::Other(t)) if t.contains("not found") => return Ok(()),
        Err(e) => return Err(LoadError::law(read_err(at, e))),
    };
    for stat in entries {
        let child = join(at, stat.name());
        let child_rel = format!("{rel}/{}", stat.name());
        if stat.is_dir() {
            collect_provider_channel_files(fs, &child, &child_rel, out)?;
        } else {
            out.push(child_rel);
        }
    }
    Ok(())
}

/// A directory package's mount key: its manifest bytes plus every file
/// under `src/` through [`pkg_fp`] — the one fingerprint every lane
/// hashes.
pub(crate) fn dir_spec(fs: &dyn Fs, dir: &str, dm: &Manifest) -> Result<Spec, LoadError> {
    let manifest_key = join(dir, MANIFEST_NAME);
    let manifest_bytes = fs
        .read(&manifest_key)
        .map_err(|e| LoadError::law(read_err(&manifest_key, e)))?;
    let name = dm.name.as_deref().ok_or_else(|| {
        LoadError::law(format!("{}{MANIFEST_NAME} has no `name`", dir_key_dir(dir)))
    })?;
    let src_files = collect_src_files(fs, dir)?;
    let provider_files = provider_files_of(fs, dir, dm)?;
    let provider_rows: Vec<(String, Vec<u8>)> = provider_files;
    let fp = crate::bundle::pkg_fp_with_providers(&manifest_bytes, &src_files, &provider_rows);
    Spec::of(name, fp).map_err(|e| LoadError::law(e.to_string()))
}

/// Read a directory's `rut.jsonc` through the seam — the one grammar,
/// every lane: the directory door, the zip boundary, the staged tree.
fn read_manifest_inner(fs: &dyn Fs, dir: &str) -> Result<Manifest, LoadError> {
    read_manifest_named(fs, dir).map(|(manifest, _)| manifest)
}

/// Read and parse a directory's `rut.jsonc`, carrying the exact text
/// the packer stages alongside its structured manifest.
fn read_manifest_named(fs: &dyn Fs, dir: &str) -> Result<(Manifest, String), LoadError> {
    let key = join(dir, MANIFEST_NAME);
    let text = read_source_text(fs, &key)?;
    let manifest = parse_manifest_named(&key, &text).map_err(LoadError::from)?;
    Ok((manifest, text))
}

/// The lock file's one name — beside the walk root's `rut.jsonc`.
const LOCK_NAME: &str = "rut.lock";

/// The walk root's parsed `rut.lock`: the url pin map plus the full
/// rows (registry constraint matching needs exact versions and origins).
#[derive(Clone, Debug, Default)]
pub(crate) struct LockMap {
    by_url: BTreeMap<String, (String, String)>,
    rows: Vec<LockRow>,
}

impl LockMap {
    /// The pinned `(pkg, sha256)` for one url — the pin law's door.
    pub(crate) fn get(&self, url: &str) -> Option<&(String, String)> {
        self.by_url.get(url)
    }

    /// The lock row satisfying a registry manifest row: same package
    /// key, a registry row carrying an exact version that satisfies the
    /// requested alias, and a pinned URL belonging to the declared
    /// registry origin. Highest satisfying exact version wins.
    pub(crate) fn find_registry(
        &self,
        spec: &str,
        registry: &str,
        request: &str,
    ) -> Option<&LockRow> {
        self.rows
            .iter()
            .filter(|row| {
                row.pkg == spec
                    && row.version.as_deref().is_some_and(|version| {
                        version_satisfies(request, version)
                            && url_origin(&row.url) == Some(registry)
                    })
            })
            .max_by_key(|row| row.version.as_deref().map(version_key).unwrap_or((0, 0, 0)))
    }
}

fn version_key(version: &str) -> (u64, u64, u64) {
    let mut parts = version.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

/// The walk root's `rut.lock` as the pin map the walk travels with —
/// url → `(pkg, sha256)`: the pkg is the store address's left half
/// (the lock's own column — install publishes under it), the sha256
/// the full pin the depot vouches. MISSING file ⇒ an empty map — a
/// project with no url deps needs no lock. Present but malformed ⇒
/// the loud walk error naming the file and the parse error (`line N:`
/// syntax, path-targeted value laws — the manifest's shapes, through
/// the same JSONC front stage). One lock per root: it pins the whole
/// closure's url and registry rows (root + every path-dep manifest's
/// `[deps]`/`[dev-deps]`; dep rows are leaves, so nothing beyond them
/// is ever read), and the url is the identity — the map's key.
pub fn read_lock(fs: &dyn Fs, dir: &str) -> Result<LockMap, RunError> {
    read_lock_inner(fs, dir).map_err(RunError::from)
}

fn read_lock_inner(fs: &dyn Fs, dir: &str) -> Result<LockMap, LoadError> {
    let key = join(dir, LOCK_NAME);
    let bytes = match fs.read(&key) {
        Ok(bytes) => bytes,
        Err(FsError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(LockMap::default()); // no lock file ⇒ no pins
        }
        Err(e) => return Err(LoadError::law(read_err(&key, e))),
    };
    let text = String::from_utf8(bytes).map_err(|_| LoadError::law(format!("{key}: not UTF-8")))?;
    let lock = crate::parse_lock_named(&key, &text).map_err(|e| LoadError::law(e.to_string()))?;
    let rows: Vec<LockRow> = lock.deps().to_vec();
    let by_url = lock
        .deps()
        .iter()
        .map(|row| (row.url.clone(), (row.pkg.clone(), row.sha256.clone())))
        .collect();
    Ok(LockMap { by_url, rows })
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
// entry modules (dir flavor)
// ---------------------------------------------------------------------

/// The lib body's root file — `src/index.rut`, inside the package's
/// `src/` shell beside the manifest. Children mount beside the root
/// file, so the whole module tree lives under `src/`.
use crate::bundle::ROOT_MODULE as ROOT_FILE;

/// The root-file probe: `rel` (a manifest-relative path) —
/// `Ok(Some((text, key)))` when the package carries it (it is the
/// root module / root surface), `Ok(None)` when absent. A file that
/// exists but cannot be read is the loud read error, never a silent
/// fallback. The key rides back: the caller seeds the mod mount's
/// child base with it (children probe beside the root file).
fn read_root_file(
    fs: &dyn Fs,
    dir: &str,
    rel: &str,
) -> Result<Option<(String, String)>, LoadError> {
    let key = join(dir, rel);
    match fs.read(&key) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => Ok(Some((text, key))),
            Err(_) => Err(LoadError::law(format!(
                "cannot read {key}: stream did not contain valid UTF-8"
            ))),
        },
        Err(e) => {
            // present-but-unreadable is the loud read error; absent is
            // the None the entry arms probe for. The UNFOLLOWED probe:
            // a directory holding the name is not the file either.
            let (parent, name) = match key.rsplit_once('/') {
                Some((d, n)) => (d, n),
                None => ("", key.as_str()),
            };
            let present = fs
                .list(parent)
                .map(|stats| stats.iter().any(|st| st.name() == name && !st.is_dir()))
                .unwrap_or(false);
            if present {
                Err(LoadError::law(read_err(&key, e)))
            } else {
                Ok(None)
            }
        }
    }
}

/// The `src/index.rut` probe: the package's root module.
fn read_root_module(fs: &dyn Fs, dir: &str) -> Result<Option<(String, String)>, LoadError> {
    read_root_file(fs, dir, ROOT_FILE)
}

/// The dir lane's SPECIFIER lookup for the import walk — the same case
/// law the archive rows lane answers, over the seam: the stem resolves
/// from the importing file's module path (`ModuleEdges::resolve`), the
/// module paths probe FILE first (`{stem}.rut`), the directory's barrel
/// second (`{stem}/index.rut`); BOTH present is the loud ambiguity
/// (which mounts is undecidable). A `stem/` directory without its
/// barrel, or nothing there at all, are the loud misses. The found
/// answer carries the file's normalized-key identity (the visited
/// set's key) and its module path — the file the user opens, relative
/// to the package's `src/` shell.
///
/// `src_prefix` is the ROOT FILE's physical directory (the package's
/// `src/` shell): a probe module path joins onto it. `files` remembers
/// the PHYSICAL key of the root (module path `index.rut` →
/// `src/index.rut`) so a package staged from a non-`src/` root still
/// probes inside its own shell.
pub(crate) fn dir_spec_lookup(
    fs: &dyn Fs,
    src_prefix: &str,
    from_module_path: &str,
    spec: &str,
) -> Result<SpecLookup, String> {
    let rows = ModuleEdges::probe_rows(from_module_path, spec).map_err(|why| {
        let stem = ModuleEdges::resolve(from_module_path, spec).unwrap_or_default();
        rut_compiler::refusal_msg(spec, &stem, why)
    })?;
    // the physical key: `src_prefix` is the ROOT FILE's physical
    // directory (the package dir joins the `src/` shell — the root
    // module path the walk lane handed in is dir-joined), the shell
    // joins the probe module path
    let physical = |module_path: &str| -> String {
        if src_prefix.is_empty() {
            module_path.to_string()
        } else {
            join(src_prefix, module_path)
        }
    };
    match rows.as_slice() {
        // the root row — the barrel the walk opened with, always present
        [only] if only == "index.rut" => {
            let key = physical(only);
            match read_source_text(fs, &key) {
                Ok(text) => Ok(SpecLookup::Found {
                    text,
                    canon: normalize(&key),
                    file: only.clone(),
                }),
                Err(e) => Err(e.to_string()),
            }
        }
        [file_rec, barrel_rec] => {
            let has_file = file_present(fs, &physical(file_rec));
            let barrel_key = physical(barrel_rec);
            let barrel_dir = match barrel_key.rsplit_once('/') {
                Some((d, _)) => d.to_string(),
                None => String::new(),
            };
            let has_barrel = file_present(fs, &barrel_key);
            if has_file && has_barrel {
                return Ok(SpecLookup::Ambiguous);
            }
            if has_file {
                match read_source_text(fs, &physical(file_rec)) {
                    Ok(text) => Ok(SpecLookup::Found {
                        text,
                        canon: normalize(&physical(file_rec)),
                        file: file_rec.clone(),
                    }),
                    Err(e) => Err(e.to_string()),
                }
            } else if has_barrel {
                match read_source_text(fs, &barrel_key) {
                    Ok(text) => Ok(SpecLookup::Found {
                        text,
                        canon: normalize(&barrel_key),
                        file: barrel_rec.clone(),
                    }),
                    Err(e) => Err(e.to_string()),
                }
            } else if dir_present(fs, &barrel_dir) {
                // the directory is there, its barrel is not — the
                // directory form's own loud miss
                Ok(SpecLookup::NoIndexRut)
            } else {
                Ok(SpecLookup::Missing)
            }
        }
        _ => Ok(SpecLookup::Missing),
    }
}

/// `dirname` over a key — everything before the last `/`, empty when
/// there is none (the empty-root corner: a one-segment key's dir).
fn dir_of(key: &str) -> Option<String> {
    match key.rsplit_once('/') {
        Some((d, _)) => Some(d.to_string()),
        None => Some(String::new()),
    }
}

/// The file probe over the seam: the key exists AND is a file (the
/// UNFOLLOWED listing; a directory holding the name is not the file).
fn file_present(fs: &dyn Fs, key: &str) -> bool {
    let (parent, name) = match key.rsplit_once('/') {
        Some((d, n)) => (d, n),
        None => ("", key),
    };
    fs.list(parent)
        .map(|stats| stats.iter().any(|st| st.name() == name && !st.is_dir()))
        .unwrap_or(false)
}

/// The directory probe over the seam.
fn dir_present(fs: &dyn Fs, key: &str) -> bool {
    let (parent, name) = match key.rsplit_once('/') {
        Some((d, n)) => (d, n),
        None => ("", key),
    };
    fs.list(parent)
        .map(|stats| stats.iter().any(|st| st.name() == name && st.is_dir()))
        .unwrap_or(false)
}

/// Assemble a pkg from its assembled root text: the root's own-package
/// import edges stage the file set from the directory — `{stem}.rut`
/// beside the importing file (else its `index.rut` barrel), each file
/// visited once (a diamond); a file import cycle is the loader's G7
/// error. The root's own key (`root_file` — `src/index.rut`) seeds the
/// probe base, so the tree stages inside `src/`.
fn lib_pkg(
    fs: &dyn Fs,
    dir: &str,
    root_text: String,
    root_file: &str,
    manifest: &Manifest,
    spec: Spec,
    miss: &mut dyn FnMut(MidMiss),
) -> Result<StagedPkg, LoadError> {
    let root_canon = normalize(root_file);
    let src_prefix = dir_of(root_file).expect("a key always has a dir");
    let mut lookup = |from_module_path: &str, spec: &str| {
        dir_spec_lookup(fs, &src_prefix, from_module_path, spec)
    };
    // a private-import file cycle is a source diagnostic: the pack
    // source check renders it at the closing import's span before the
    // tree gates; a failing read still fails the walk loudly.
    let staged: BTreeMap<String, ModuleSource> =
        match ModuleEdges::stage_children(&root_text, &root_canon, &mut lookup, miss) {
            Ok(staged) => staged,
            Err(e) if e.starts_with("cyclic import: ") => BTreeMap::new(),
            Err(e) => return Err(LoadError::law(format!("{dir}: {e}"))),
        };
    let mut files = Vec::with_capacity(1 + staged.len());
    files.push(ModuleSource::root(root_text));
    files.extend(staged.into_values());
    Ok(StagedPkg {
        spec,
        files,
        manifest: manifest.clone(),
        declared_by: None,
        engine_builtin: false,
    })
}

/// Build a directory's entry [`StagedPkg`] from its manifest: `src/index.rut`
/// IS the body (the root module); the root's `mod` declarations mount
/// the child tree — `NAME/index.rut` beside the declaring file (else the
/// single-file `NAME.rut`), recursively, cycle-guarded — the tree
/// living under the package's `src/` shell. No `src/index.rut` is the
/// loud no-root error naming that file.
fn load_entry_module(
    fs: &dyn Fs,
    dir: &str,
    manifest: &Manifest,
    spec: Spec,
    miss: &mut dyn FnMut(MidMiss),
) -> Result<StagedPkg, LoadError> {
    match read_root_module(fs, dir)? {
        Some((root, root_file)) => lib_pkg(fs, dir, root, &root_file, manifest, spec, miss),
        None => Err(LoadError::law(format!(
            "module in {dir} has no entry — the root module is `src/index.rut`"
        ))),
    }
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
    dir: &str,
    lock: &LockMap,
) -> Result<Spec, RunError> {
    walk_dir_inner(world, fs, dir, lock).map_err(RunError::from)
}

fn walk_dir_inner(
    world: &mut World<'_>,
    fs: &dyn Fs,
    dir: &str,
    lock: &LockMap,
) -> Result<Spec, LoadError> {
    let (manifest, manifest_text) = read_manifest_named(fs, dir)?;
    let root_name = manifest.name.clone().ok_or_else(|| {
        LoadError::law(format!("{}{MANIFEST_NAME} has no `name`", dir_key_dir(dir),))
    })?;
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
            dir: normalize(dir),
        },
    );
    // the root's dir rides the world, so the pack lanes can answer for
    // the root's own files
    world.locs.insert(root_spec.clone(), Loc::Dir);
    world.dirs.insert(
        root_spec.clone(),
        DirSource {
            dir: dir.to_string(),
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

/// The dir prefix in manifest error texts: today's messages spell
/// `<dir>/rut.jsonc`; a key already ends without the separator.
fn dir_key_dir(dir: &str) -> String {
    if dir.is_empty() {
        String::new()
    } else if dir.ends_with('/') {
        dir.to_string()
    } else {
        format!("{dir}/")
    }
}

/// Resolve a manifest's `[deps]` recursively — pass 1 of
/// the mount order. `parent` is the spec of the pkg whose table walks
/// (the first-mount edge every mount below records).
#[allow(clippy::too_many_arguments)] // the walk threads exactly this state
fn resolve_deps(
    world: &mut World<'_>,
    fs: &dyn Fs,
    lock: &LockMap,
    dir: &str,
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
/// ([`StagedPkg::declared_by`]). Every staged pkg's manifest and location
/// (directory or staged tree) are recorded — the pack lane's group
/// reads dispatch on them.
#[allow(clippy::too_many_arguments)] // the walk threads exactly this state
fn resolve_table(
    world: &mut World<'_>,
    fs: &dyn Fs,
    lock: &LockMap,
    dir: &str,
    parent: &Spec,
    registry: Option<&str>,
    table: &BTreeMap<String, BTreeMap<String, String>>,
    visiting: &mut VisitGuard,
) -> Result<(), LoadError> {
    for (spec, desc) in table {
        if let Some(url) = desc.get("url") {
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
        if let Some(request) = desc.get("version") {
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
            .get("path")
            .ok_or_else(|| LoadError::law(format!("dep `{spec}` has no `path`")))?;
        let dep_dir = join(dir, rel);
        // the active-stack check runs BEFORE the claim skip: a self
        // path row (`path: "."`) is a cycle first, never a name skip.
        if let Some(msg) = visiting.cycle_if_active(&dep_dir, spec) {
            return Err(LoadError::law(msg));
        }
        let dep_key = normalize(&dep_dir);
        // the identity-DIRECTORY rule: a dep directory named
        // `<name>@<fp16>` coexists with other contents of its name and
        // dedups by content; any other row claims its row key's name.
        let base = dep_key.rsplit('/').next().unwrap_or_default();
        let identity_dir = is_identity(base);
        if !identity_dir {
            if let Some(claim) = world.claims.get(spec) {
                if claim.dir != dep_key {
                    return Err(LoadError::law(graph::conflict_message(
                        spec,
                        &claim.claimant,
                        &claim.dir,
                        parent.pkg(),
                        &dep_key,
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
                location: dep_dir.clone(),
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
                location: dep_dir.clone(),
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
/// (`url-dep:<url>`) namespaces the tree's keys — the cycle guard's
/// identity and the diagnostic texts name the dep, never a scratch
/// path, and no key a real project tree could spell can collide.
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
        crate::bundle::manifest::provider_files_from_entries(entries, "", name, &manifest)
            .map_err(LoadError::law)?;
    let provider_rows: Vec<(String, Vec<u8>)> = provider_files
        .into_iter()
        .map(|p| (p.path, p.bytes))
        .collect();
    let fp = crate::bundle::pkg_fp_with_providers(manifest_bytes, &src_rows, &provider_rows);
    Spec::of(name, fp).map_err(|e| LoadError::law(e.to_string()))
}

fn mount_zip_tree(
    world: &mut World<'_>,
    spec: &str,
    url: &str,
    parent: &Spec,
    lock: &LockMap,
    entries: Vec<(String, Vec<u8>)>,
) -> Result<Spec, LoadError> {
    let fs = EntryFs::new(&format!("url-dep:{url}"), &entries);
    let root = fs.root().to_string();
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
    let manifest_key = join(&root, MANIFEST_NAME);
    let pkg_spec = entries_spec(&entries, &root_name, &manifest_key)?;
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
            dir: url.to_string(),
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
/// keys are the tree's archive-relative names, namespaced under a
/// synthetic root (`url-dep:<url>` — never a key a real project tree
/// spells), so the walk's key math (joins, the normalized cycle-guard
/// identity, the display records) rides unchanged. The write half is
/// refused: a staged tree is depot bytes, never writable.
pub(crate) struct EntryFs {
    root: String,
    entries: BTreeMap<String, Vec<u8>>,
}

impl EntryFs {
    /// The view over `entries` under the synthetic `root`.
    fn new(root: &str, entries: &[(String, Vec<u8>)]) -> EntryFs {
        EntryFs {
            root: root.to_string(),
            entries: entries.iter().cloned().collect(),
        }
    }

    /// The synthetic root key — the staged tree's dir key.
    fn root(&self) -> &str {
        &self.root
    }

    /// The entry-relative key behind a composed key, `None` when the
    /// key leaves this tree.
    fn rel_of<'k>(&self, key: &'k str) -> Option<&'k str> {
        if key == self.root {
            return Some("");
        }
        key.strip_prefix(&format!("{}/", self.root))
    }
}

impl Fs for EntryFs {
    fn read(&self, key: &str) -> Result<Vec<u8>, FsError> {
        let Some(rel) = self.rel_of(key) else {
            return Err(FsError::Other(format!("{key}: not in this staged tree")));
        };
        self.entries
            .get(rel)
            .cloned()
            .ok_or_else(|| FsError::Other(format!("cannot read {key}: not found")))
    }

    fn list(&self, dir: &str) -> Result<Vec<crate::Stat>, FsError> {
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

    fn write(&mut self, key: &str, _bytes: &[u8]) -> Result<(), FsError> {
        Err(FsError::Other(format!(
            "{key}: a staged dep tree is read-only"
        )))
    }

    fn rename(&mut self, from: &str, _to: &str) -> Result<(), FsError> {
        Err(FsError::Other(format!(
            "{from}: a staged dep tree is read-only"
        )))
    }

    fn remove_file(&mut self, key: &str) -> Result<(), FsError> {
        Err(FsError::Other(format!(
            "{key}: a staged dep tree is read-only"
        )))
    }

    fn remove_dir(&mut self, key: &str) -> Result<(), FsError> {
        Err(FsError::Other(format!(
            "{key}: a staged dep tree is read-only"
        )))
    }
}
