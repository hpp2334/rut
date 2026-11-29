//! The directory walk — the packer's DISCOVERY engine, moved home from
//! rut-native and rebased on the two seams. One module is one directory
//! with ONE entry file: its `use` statements are all inter-module paths
//! (`use <pkg>::{A, B};`), resolved by exact name — there is no
//! intra-module include form. A `.rutbundle` is the same contract
//! zipped; a `[deps]` row may also declare a **url**: a remote
//! `.rutbundle` or source zip whose PINNED entry the [`Depot`] serves
//! — the sha256 pin is LOCK law (`rut.lock` beside the root manifest;
//! the manifest row's `sha256` is retired), read fresh on every walk
//! and vouched at the depot door (a miss is the loud `rut install`
//! refusal — there is no fetch lane and no temp tree here).
//!
//! The walk yields [`Walk`](crate::run::Walk) — pure pkgs plus the root's
//! name. The mount order is the law:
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
//! The doors below stay `pub` through one phase only: rut-native's
//! pack lanes still drive them (the packer lands in Phase 4 and every
//! door here seals `pub(crate)` with it).

use std::collections::{BTreeMap, BTreeSet};

use rut_core::id::ScopeId;

use crate::bundle::{
    fp16_of, is_identity, parse_identity, parse_manifest, read_entry, src_rel, valid_mount_key,
    Manifest, PkgType, DEPS_DIR, MANIFEST_NAME,
};
use crate::depot::{DepBody, Depot};
use crate::fs::{join, normalize, Fs, FsError};
use crate::mods::{child_dir, mount_mod_children, ChildLookup, ModSource};
use crate::run::{RunError, Walk};
use crate::session::{Mounted, MountedBody};
use crate::Mode;

use super::staging::{
    bundle_entry_pkg, identity_rebind_map, rebind_identity_owners, resolve_ledger_row, rows_mods,
};
use super::Archive;
use super::LoadError;

// ---------------------------------------------------------------------
// the walk's world
// ---------------------------------------------------------------------

/// Where a walked pkg's files live — the pack lanes' group reads
/// dispatch on it: a `Dir` pkg reads from its directory, a `Staged` pkg
/// from the entries a source-zip url dep mounted in memory (the pack
/// lanes read them through the world's staged map), an `Archive` pkg
/// from its archive's entries at its prefix. WALK-LOCAL bookkeeping:
/// it never rides the [`Mounted`] (pure data).
#[derive(Clone, Debug)]
pub(crate) enum Loc {
    Dir,
    Staged,
    Archive { slot: usize, prefix: String },
}

/// The walk's world: the mounted table (first mount wins — enforced by
/// the callers), where each pkg's files live, the pack-time scope
/// ledger (per-archive namespacing shifts rows above everything
/// recorded so far), the archives the url deps opened (slot-ordered),
/// and the staged trees the source-zip url deps mounted in memory (the
/// depot's [`DepBody::Source`] bodies — the pack lanes read them
/// through [`World::staged_trees`]). The world carries the DEPOT seam:
/// every url row resolves through it, vouched (the pin gate lives at
/// the depot).
pub struct World<'a> {
    depot: &'a dyn Depot,
    /// The mounted pkgs, keyed by mount key — the pack lanes' reads and
    /// the first-mount-wins law's table.
    pub pkgs: BTreeMap<String, Mounted>,
    pub(crate) locs: BTreeMap<String, Loc>,
    ledger: BTreeMap<ScopeId, String>,
    /// The archives the url deps opened (slot-ordered) — the pack
    /// lanes' rode-along reads dispatch on the slots.
    pub archives: Vec<Archive>,
    /// The staged source-zip trees, keyed by the mount spec they
    /// mounted under — the pack lanes' `Unpacked` group reads.
    staged: BTreeMap<String, Vec<(String, Vec<u8>)>>,
}

impl<'a> World<'a> {
    /// The world over a depot — every url row resolves through it.
    /// There is no default depot (a wrong one cannot be spelled; a
    /// forgotten one does not compile).
    pub fn new(depot: &'a dyn Depot) -> World<'a> {
        World {
            depot,
            pkgs: BTreeMap::new(),
            locs: BTreeMap::new(),
            ledger: BTreeMap::new(),
            archives: Vec::new(),
            staged: BTreeMap::new(),
        }
    }

    /// A mounted pkg's body — the pack lane's group-kind decisions read
    /// it.
    pub fn pkg_body(&self, spec: &str) -> Option<&MountedBody> {
        self.pkgs.get(spec).map(|p| &p.body)
    }

    /// The archive location a spec mounted from: `(slot, prefix)`.
    pub fn archive_of(&self, spec: &str) -> Option<(usize, String)> {
        match self.locs.get(spec) {
            Some(Loc::Archive { slot, prefix }) => Some((*slot, prefix.clone())),
            _ => None,
        }
    }

    /// The staged entries a source-zip url dep mounted from — the pack
    /// lanes read its tree like any dir dep's, in memory.
    pub fn unpacked_of(&self, spec: &str) -> Option<&[(String, Vec<u8>)]> {
        self.staged.get(spec).map(Vec::as_slice)
    }

    /// Every staged tree, keyed by mount spec — the pack lanes capture
    /// it (the world dies into [`World::into_loaded`], the staged reads
    /// outlive it through the emission's reader).
    pub fn staged_trees(&self) -> &BTreeMap<String, Vec<(String, Vec<u8>)>> {
        &self.staged
    }

    /// Every archive-mounted spec: `(slot, prefix)`, spec order.
    pub fn archive_locs(&self) -> BTreeMap<String, (usize, String)> {
        self.locs
            .iter()
            .filter_map(|(spec, loc)| match loc {
                Loc::Archive { slot, prefix } => Some((spec.clone(), (*slot, prefix.clone()))),
                Loc::Dir | Loc::Staged => None,
            })
            .collect()
    }

    /// Mount a pkg under `spec` — the table keeps the last; the
    /// first-mount-wins law is the CALLERS' (they resolve-check first).
    /// The spec rides the pkg (the walk's registration IS the name —
    /// the same law the run chain's table holds). A key is a bare
    /// package name or a content identity (`name@fp16` — the key a
    /// bundle group mounts under).
    fn register(&mut self, spec: &str, pkg: Mounted) -> Result<(), LoadError> {
        if !valid_mount_key(spec) {
            return Err(LoadError::law(format!(
                "`{spec}` is not a package name — expected `[a-zA-Z0-9_]+` or `name@<16 hex>`"
            )));
        }
        self.pkgs.insert(spec.to_string(), pkg.named(spec));
        Ok(())
    }

    /// The first free scope number above every recorded ledger row —
    /// a freshly mounted archive's namespace base (`None` when the
    /// numbering space is exhausted). Boot owns 0 and passes through
    /// every map.
    fn ledger_next_base(&self) -> Option<ScopeId> {
        let max = self
            .ledger
            .keys()
            .copied()
            .max()
            .unwrap_or(rut_core::id::BOOT_SCOPE);
        let next = max.checked_add(1)?;
        if next as u32 > rut_core::id::MAX_SCOPE {
            None
        } else {
            Some(next)
        }
    }

    /// Namespace one archive's scope ledger into the walk's numbering
    /// and answer the map that rebases the archive's programs with it —
    /// the CDN law: per-package bundles are packed INDEPENDENTLY, so
    /// their pack-time numberings argue; each archive's rows shift
    /// above everything already recorded (boot passes through) and its
    /// binaries rebase BEFORE mounting, so every id resolves through
    /// its OWN archive's rows. Fails only when the numbering space
    /// itself is exhausted (4096 scopes; boot owns 0).
    fn namescope_ledger(
        &self,
        scopes: &[(ScopeId, String)],
    ) -> Result<impl Fn(ScopeId) -> ScopeId, LoadError> {
        let base = self.ledger_next_base().ok_or_else(|| {
            LoadError::law("the bundle scope numbering space is exhausted".to_string())
        })?;
        for &(s, _) in scopes {
            if s != rut_core::id::BOOT_SCOPE && base as u32 + s as u32 > rut_core::id::MAX_SCOPE {
                return Err(LoadError::law(format!(
                    "the bundle's scope ledger reaches scope {s}, which does not fit above this program's {base} — the numbering space is exhausted"
                )));
            }
        }
        Ok(move |s: ScopeId| {
            if s == rut_core::id::BOOT_SCOPE {
                s
            } else {
                base + s
            }
        })
    }

    /// Record one row of a mounted archive's pack-time scope ledger.
    fn record_scope(&mut self, scope: ScopeId, spec: &str) {
        self.ledger.insert(scope, spec.to_string());
    }

    /// The yield: drain the pkgs (the world dies, the pkgs travel) —
    /// [`Walk`].
    pub fn into_loaded(self, root: String) -> Walk {
        Walk {
            pkgs: self.pkgs.into_values().collect(),
            root,
        }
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

/// The manifest's file name — ONE name, no fallback lane: a directory
/// is one module and its manifest is `rut.jsonc` (JSONC: comments and
/// trailing commas legal). A directory still holding the retired name
/// below gets the pointed refusal in [`read_manifest`].
pub const MANIFEST_RETIRED: &str = "rut.json";

/// Read a directory's `rut.jsonc` through the seam — the one grammar,
/// every lane: the directory door, the zip boundary, the staged tree.
/// A directory still holding the RETIRED `rut.json` name gets the
/// pointed cutover refusal — no fallback lane reads it.
pub fn read_manifest(fs: &dyn Fs, dir: &str) -> Result<Manifest, RunError> {
    read_manifest_inner(fs, dir).map_err(RunError::from)
}

fn read_manifest_inner(fs: &dyn Fs, dir: &str) -> Result<Manifest, LoadError> {
    let key = join(dir, MANIFEST_NAME);
    let text = match read_source_text(fs, &key) {
        Ok(text) => text,
        Err(missing) => {
            let retired = join(dir, MANIFEST_RETIRED);
            if fs.read(&retired).is_ok() {
                return Err(LoadError::law(format!(
                    "{retired} found — the manifest is `{MANIFEST_NAME}` (JSONC: comments and \
                     trailing commas legal) since wire 9; re-name the file or re-pack the directory"
                )));
            }
            return Err(missing);
        }
    };
    parse_manifest(&text).map_err(LoadError::from)
}

/// The lock file's one name — beside the walk root's `rut.jsonc`.
const LOCK_NAME: &str = "rut.lock";

/// The walk root's `rut.lock` as the pin map the walk travels with —
/// url → `(pkg, sha256)`: the pkg is the store address's left half
/// (the lock's own column — install publishes under it), the sha256
/// the full pin the depot vouches. MISSING file ⇒ an empty map — a
/// project with no url deps needs no lock. Present but malformed ⇒
/// the loud walk error naming the file and the parse error (`line N:`
/// syntax, path-targeted value laws — the manifest's shapes, through
/// the same JSONC front stage). One lock per root: it pins the whole
/// closure's url rows (root + every path-dep manifest's
/// `[deps]`/`[dev-deps]`; url deps are leaves, so nothing beyond them
/// is ever read), and the url is the identity — the map's key.
pub fn read_lock(fs: &dyn Fs, dir: &str) -> Result<BTreeMap<String, (String, String)>, RunError> {
    read_lock_inner(fs, dir).map_err(RunError::from)
}

fn read_lock_inner(
    fs: &dyn Fs,
    dir: &str,
) -> Result<BTreeMap<String, (String, String)>, LoadError> {
    let key = join(dir, LOCK_NAME);
    let bytes = match fs.read(&key) {
        Ok(bytes) => bytes,
        Err(_) => return Ok(BTreeMap::new()), // no lock file ⇒ no pins
    };
    let text = String::from_utf8(bytes).map_err(|_| LoadError::law(format!("{key}: not UTF-8")))?;
    let lock = crate::parse_lock(&text).map_err(|e| LoadError::law(format!("{key}: {e}")))?;
    Ok(lock
        .deps()
        .iter()
        .map(|row| (row.url.clone(), (row.pkg.clone(), row.sha256.clone())))
        .collect())
}

// ---------------------------------------------------------------------
// the url rows (the closure's url-dep enumeration — the prefetch's
// input, interim: native's async pack lanes read it until Phase 4
// deletes them with the bytes seam)
// ---------------------------------------------------------------------

/// One url dep row collected by the closure walk: the spec it was
/// declared under and the url (the identity — the fetch key and the
/// lock's).
struct UrlDep {
    spec: String,
    url: String,
}

/// Walk the root manifest (`[deps]` + `[dev-deps]`) and every directory
/// dep's manifest, collecting the url rows. Url deps are LEAVES — the
/// walk never follows them; directory recursion is cycle-guarded by
/// normalized keys.
fn collect_url_deps(fs: &dyn Fs, dir: &str) -> Result<Vec<UrlDep>, LoadError> {
    let mut out = Vec::new();
    let mut visiting = Vec::new();
    collect_url_deps_walk(fs, dir, &mut visiting, &mut out)?;
    Ok(out)
}

fn collect_url_deps_walk(
    fs: &dyn Fs,
    dir: &str,
    visiting: &mut Vec<String>,
    out: &mut Vec<UrlDep>,
) -> Result<(), LoadError> {
    let key = normalize(dir);
    if visiting.contains(&key) {
        return Err(LoadError::law(format!(
            "cyclic use: `{dir}` is already being scanned for url deps"
        )));
    }
    visiting.push(key);
    let manifest = read_manifest_inner(fs, dir)?;
    for table in [&manifest.deps, &manifest.dev_deps] {
        for (spec, desc) in table {
            if let Some(url) = desc.get("url") {
                out.push(UrlDep {
                    spec: spec.clone(),
                    url: url.clone(),
                });
            } else if let Some(rel) = desc.get("path") {
                let dep_dir = join(dir, rel);
                collect_url_deps_walk(fs, &dep_dir, visiting, out)?;
            }
        }
    }
    visiting.pop();
    Ok(())
}

/// The closure's url dep rows — `(spec, url)` — the collector the
/// bytes lanes' prefetch reads before it can fetch anything: root
/// manifest + every path-dep manifest's `[deps]`/`[dev-deps]` url
/// rows, url deps are leaves. Deduped by url (the identity): the FIRST
/// spec in collect order wins (the lock's `pkg` column — display
/// only). Deterministic: the manifest tables are ordered maps, the
/// recursion is depth-first.
///
/// INTERIM door: native's async pack lanes read it until Phase 4
/// deletes them (install's resolve lane owns its own enumeration).
pub fn url_rows(fs: &dyn Fs, dir: &str) -> Result<Vec<(String, String)>, RunError> {
    let rows = collect_url_deps(fs, dir).map_err(RunError::from)?;
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for row in rows {
        if seen.insert(row.url.clone()) {
            out.push((row.spec, row.url));
        }
    }
    Ok(out)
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
    lock: &'a BTreeMap<String, (String, String)>,
    visiting_urls: BTreeSet<String>,
}

// ---------------------------------------------------------------------
// entry modules (dir flavor)
// ---------------------------------------------------------------------

/// The lib body's root file — `src/mod.rut`, inside the package's
/// `src/` shell beside the manifest. Children mount beside the root
/// file, so the whole module tree lives under `src/`.
use crate::bundle::DECL_ROOT_MODULE as DECL_ROOT_FILE;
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

/// The `src/mod.rut` probe: the lib body's root module.
fn read_root_module(fs: &dyn Fs, dir: &str) -> Result<Option<(String, String)>, LoadError> {
    read_root_file(fs, dir, ROOT_FILE)
}

/// The `src/mod.d.rut` probe: the host arm's default root,
/// [`read_root_module`] d-flavored.
fn read_decl_root_module(fs: &dyn Fs, dir: &str) -> Result<Option<(String, String)>, LoadError> {
    read_root_file(fs, dir, DECL_ROOT_FILE)
}

/// The dir lane's child lookup for the mod mount — the same case law
/// the archive rows lane answers, over the seam: the directory form
/// `NAME/<child file>` first, else the single-file form `NAME.rut`
/// beside the declaring file; BOTH present is the loud ambiguity
/// (which mounts is undecidable). A `NAME/` directory without its
/// module file, or nothing there at all, are the loud misses. The
/// found answer carries the file's normalized-key identity (the cycle
/// guard's key) and its root-relative display record (the diagnostics
/// spell the real path). The child file's spelling is the caller's
/// flavor: `mod.rut` for a lib body tree, `mod.d.rut` for a host
/// surface tree.
///
/// `files` remembers the PHYSICAL key of every found child, keyed by
/// mod path: a file-form parent (`a.rut`) lives in its own directory —
/// its children mount beside it, never under a dir named after the mod
/// path (the parent's file dir IS the probe base, both forms). Seeded
/// with the root's physical key at mod path `""`, so the root's
/// children probe beside the root file — inside the package's `src/`
/// shell.
///
/// The found child's RECORD — what [`crate::mods`] answers for its mod
/// path — is the found key relative to the root file's directory:
/// `imp.rut`, `m/a/b.rut`, `imp/mod.rut`, the exact file the user
/// opens. `root_canon` answers the record when the probe key's shape
/// left the root's directory.
#[allow(clippy::too_many_arguments)] // the walk threads exactly this state
pub fn dir_child_lookup(
    fs: &dyn Fs,
    dir: &str,
    files: &mut BTreeMap<String, String>,
    root_canon: &str,
    parent: &str,
    name: &str,
    child_file: &str,
) -> Result<ChildLookup, String> {
    // the probe base IS the parent FILE's directory — the one home of
    // the rule (`crate::mods::child_dir`) read over the parent's
    // root-relative record; a parent outside that directory falls back
    // to its own physical parent
    let root_dir = files.get("").and_then(|f| dir_of(f));
    let base = match files.get(parent) {
        Some(f) => {
            let rel = root_dir.as_ref().and_then(|d| {
                let prefix = if d.is_empty() {
                    String::new()
                } else {
                    format!("{d}/")
                };
                f.strip_prefix(&prefix).map(str::to_string)
            });
            match (&root_dir, rel) {
                (Some(root), Some(rel)) => {
                    let child = child_dir(&rel);
                    if child.is_empty() {
                        root.clone()
                    } else {
                        join(root, child)
                    }
                }
                _ => dir_of(f).unwrap_or_else(|| dir.to_string()),
            }
        }
        None if parent.is_empty() => dir.to_string(),
        None => join(dir, parent),
    };
    let mod_key = join(&join(&base, name), child_file);
    let file_key = join(&base, &format!("{name}.rut"));
    // the UNFOLLOWED gate: the child is a DIRECTORY only when the
    // listing says so — a symlink to a dir is a file entry, and the
    // walk never descends links (the reads may follow a file, but a
    // linked dir is not this tree's child)
    let name_is_dir = dir_present(fs, &join(&base, name));
    let has_dir = name_is_dir && file_present(fs, &mod_key);
    let has_file = file_present(fs, &file_key);
    if has_dir && has_file {
        return Ok(ChildLookup::Ambiguous);
    }
    let probe = if has_dir {
        (mod_key, child_file.to_string())
    } else if has_file {
        (file_key, format!("{name}.rut"))
    } else if name_is_dir {
        return Ok(ChildLookup::NoModRut);
    } else {
        return Ok(ChildLookup::Missing);
    };
    match read_source_text(fs, &probe.0) {
        Ok(text) => {
            let canon = normalize(&probe.0);
            let child_path = if parent.is_empty() {
                name.to_string()
            } else {
                format!("{parent}/{name}")
            };
            // the display record: the found key relative to the root
            // file's directory (the normalized form answers when the
            // probe key's shape left the root's directory)
            let file = root_dir
                .as_ref()
                .and_then(|d| {
                    let prefix = if d.is_empty() {
                        String::new()
                    } else {
                        format!("{d}/")
                    };
                    probe.0.strip_prefix(&prefix).map(str::to_string)
                })
                .or_else(|| {
                    let root_dir = dir_of(root_canon).unwrap_or_else(|| root_canon.to_string());
                    let prefix = if root_dir.is_empty() {
                        String::new()
                    } else {
                        format!("{root_dir}/")
                    };
                    normalize(&probe.0)
                        .strip_prefix(&prefix)
                        .map(str::to_string)
                })
                .unwrap_or_else(|| probe.1.clone());
            files.insert(child_path, probe.0.clone());
            Ok(ChildLookup::Found { text, canon, file })
        }
        // a file that exists but cannot be read is the loud read
        // error, never a silent fallback
        Err(e) => Err(e.to_string()),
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

/// Assemble a lib pkg from its assembled root text: the root's `mod`
/// declarations mount the child tree from the directory —
/// `NAME/mod.rut` beside the declaring file, else the single-file
/// `NAME.rut`, recursively, cycle-guarded by normalized-key identity.
/// The root's own key (`root_file` — `src/mod.rut`) opens the guard's
/// chain and seeds the child base, so the tree mounts inside `src/`.
fn lib_pkg(
    fs: &dyn Fs,
    dir: &str,
    root_text: String,
    root_file: &str,
    manifest: &Manifest,
) -> Result<Mounted, LoadError> {
    let root_canon = normalize(root_file);
    let mut files = BTreeMap::new();
    files.insert(String::new(), root_file.to_string());
    let mut lookup = |parent: &str, name: &str| {
        dir_child_lookup(fs, dir, &mut files, &root_canon, parent, name, "mod.rut")
    };
    let mods: BTreeMap<String, ModSource> =
        mount_mod_children(&root_text, &root_canon, Mode::Impl, "mod.rut", &mut lookup)
            .map_err(|e| LoadError::law(format!("{dir}: {e}")))?;
    Ok(Mounted {
        body: MountedBody::Source {
            text: root_text,
            is_decl: false,
        },
        entry: manifest.entry.clone(),
        mods,
        manifest: manifest.clone(),
        ..Default::default()
    })
}

/// Build a directory's entry [`Mounted`] from its manifest:
///
/// - a `type = "host"` pkg — a pure declaration surface. The `.d.rut`
///   parses in declaration mode and lowers into the module's host fns;
///   its `mod` declarations mount the child tree (`NAME/mod.d.rut`
///   beside the declaring file, recursively, cycle-guarded) and every
///   row carries the path it lives under. No body exists — the
///   embedding Rust binds it at run time. The root surface is the
///   spelled `entry.type` (resolved under `src/`) when the manifest
///   carries one, else `src/mod.d.rut` — the default root, lib parity
///   with a body's `src/mod.rut`; neither present is the loud no-entry
///   error naming both spellings.
/// - a `type = "lib"` pkg (the default) — a source module: `src/mod.rut`
///   IS the body (the root module); the surface derives from its
///   exports. No `src/mod.rut` with a spelled surface (also under
///   `src/`) and the kind declared is the surface-only dev state (a
///   decl unit); the ambiguity (surface spelled, kind missing, no body)
///   refuses, naming both fixes. `host fn` text is refused in either
///   file — the lib-surface law.
///
/// The root's `mod` declarations mount the child tree —
/// `NAME/mod.rut` beside the declaring file (else the single-file
/// `NAME.rut`), recursively, cycle-guarded — the tree living under the
/// package's `src/` shell. The repealed `entry.lib`/`entry.libs` keys
/// refuse at parse (the manifest walk) — no lane grandfathered.
///
/// The consts are the SURFACE's own `pub let` rows (folded inside the
/// lowering, bound bare at the pkg's root); the manifest carries no
/// consts of its own — the retired `consts` table refuses at parse.
fn load_entry_module(fs: &dyn Fs, dir: &str, manifest: &Manifest) -> Result<Mounted, LoadError> {
    match manifest.pkg_type {
        PkgType::Host => {
            // the root surface: a spelled `entry.type` WINS, resolved
            // under `src/` (existing flat pkgs keep their
            // `calc.d.rut`-style roots — moved under the shell);
            // absent, `src/mod.d.rut` is the default root — neither
            // present is the loud no-entry error naming both doors
            // (the lib arm's ambiguity refusal, d-flavored)
            let rel = match manifest.entry.type_path.as_ref() {
                Some(rel) => src_rel(rel),
                None => match read_decl_root_module(fs, dir)? {
                    Some(_) => DECL_ROOT_FILE.to_string(),
                    None => {
                        return Err(LoadError::law(format!(
                            "module in {dir} is a host pkg with no entry — spell \
                             `\"entry\": {{ \"type\": \"<surface>.d.rut\" }}` or add a \
                             `src/mod.d.rut` beside the manifest"
                        )));
                    }
                },
            };
            let key = join(dir, &rel);
            let src_text = read_source_text(fs, &key)?;
            // the surface's mod tree mounts beside it — `NAME/mod.d.rut`
            // next to the declaring file, recursively, cycle-guarded;
            // the root key's identity opens the guard's chain and
            // seeds the child base
            let root_canon = normalize(&key);
            let mut files = BTreeMap::new();
            files.insert(String::new(), key.clone());
            let mut lookup = |parent: &str, name: &str| {
                dir_child_lookup(fs, dir, &mut files, &root_canon, parent, name, "mod.d.rut")
            };
            let mods: BTreeMap<String, ModSource> =
                mount_mod_children(&src_text, &root_canon, Mode::Decl, "mod.d.rut", &mut lookup)
                    .map_err(|e| LoadError::law(format!("{dir}: {e}")))?;
            let mut m =
                crate::decl::lower_decl_module(&src_text, &mods, &key).map_err(LoadError::law)?;
            m.entry = manifest.entry.clone();
            m.manifest = manifest.clone();
            Ok(m)
        }
        PkgType::Lib => {
            // the surface read + the lib-surface law (kept from today);
            // a spelled surface resolves under the `src/` shell
            let mut surface_only: Option<String> = None;
            if let Some(rel) = &manifest.entry.type_path {
                let key = join(dir, &src_rel(rel));
                let src_text = read_source_text(fs, &key)?;
                crate::decl::refuse_host_rows(&src_text, &key).map_err(LoadError::law)?;
                surface_only = Some(src_text);
            }
            // the body: `src/mod.rut` — the root module, always.
            // Without one, the surface-only dev state stands (a decl
            // unit) — but the AMBIGUITY refuses: an `entry.type`
            // spelled with no declared kind and no body names neither
            // host nor lib.
            match read_root_module(fs, dir)? {
                Some((root, root_file)) => lib_pkg(fs, dir, root, &root_file, manifest),
                None => match surface_only {
                    Some(surface) if manifest.type_declared => Ok(Mounted {
                        body: MountedBody::Source {
                            text: surface,
                            is_decl: true,
                        },
                        entry: manifest.entry.clone(),
                        manifest: manifest.clone(),
                        ..Default::default()
                    }),
                    Some(_) => Err(LoadError::law(format!(
                        "module in {dir} spells `entry.type` but no kind — `\"type\": \"host\"` \
                         for a host pkg, or `\"type\": \"lib\"` for the surface-only dev state"
                    ))),
                    None => Err(LoadError::law(format!(
                        "module in {dir} has no entry — the root module is `src/mod.rut`"
                    ))),
                },
            }
        }
    }
}

// ---------------------------------------------------------------------
// the walk cores
// ---------------------------------------------------------------------

/// The internal sync core — mount the root and every `[deps]` row into
/// `world`, first mount wins, and answer the root's name. `lock` is
/// the pin map the whole closure's url rows travel with.
pub fn walk_dir(
    world: &mut World<'_>,
    fs: &dyn Fs,
    dir: &str,
    lock: &BTreeMap<String, (String, String)>,
) -> Result<String, RunError> {
    walk_dir_inner(world, fs, dir, lock).map_err(RunError::from)
}

fn walk_dir_inner(
    world: &mut World<'_>,
    fs: &dyn Fs,
    dir: &str,
    lock: &BTreeMap<String, (String, String)>,
) -> Result<String, LoadError> {
    let manifest = read_manifest_inner(fs, dir)?;
    let root = manifest.name.clone().ok_or_else(|| {
        LoadError::law(format!("{}{MANIFEST_NAME} has no `name`", dir_key_dir(dir),))
    })?;
    let root_module = load_entry_module(fs, dir, &manifest)?;
    world.register(&root, root_module)?;
    // the root's dir rides the world, so the pack lanes can answer for
    // the root's own files
    world.locs.insert(root.clone(), Loc::Dir);
    let mut visiting = vec![normalize(dir)];
    resolve_table(world, fs, lock, dir, &root, &manifest.deps, &mut visiting)?;
    // the dev pass — the ROOT's dev table mounts exactly like `[deps]`;
    // a dep's dev table is never walked (pass 2 is root-only)
    resolve_table(
        world,
        fs,
        lock,
        dir,
        &root,
        &manifest.dev_deps,
        &mut visiting,
    )?;
    Ok(root)
}

/// The dep dir's IR file, if it carries one instead of a package
/// tree: exactly one `.rutbundle` entry and no manifest. `None` when
/// the dir is an ordinary package (or empty — the manifest read
/// diagnoses that).
fn ir_bundle_file(fs: &dyn Fs, dep_dir: &str) -> Result<Option<String>, LoadError> {
    let entries = match fs.list(dep_dir) {
        Ok(e) => e,
        Err(_) => return Ok(None),
    };
    let mut bundles = Vec::new();
    for stat in entries {
        let name = stat.name().to_string();
        if name == MANIFEST_NAME {
            return Ok(None); // an ordinary package tree
        }
        // the UNFOLLOWED type: a symlink to a bundle file is not the
        // file (the walk never descends links)
        if name.ends_with(".rutbundle") && !stat.is_dir() {
            bundles.push(join(dep_dir, &name));
        }
    }
    match bundles.len() {
        0 => Ok(None),
        1 => Ok(Some(bundles.remove(0))),
        _ => Err(LoadError::law(format!(
            "{dep_dir}: more than one `.rutbundle` — a dep dir carries exactly one IR file"
        ))),
    }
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

/// The mount key a dep directory mounts under — the shared derivation
/// the walk and the pack lanes agree on: a directory named
/// `<name>@<fp16>` (an identity dir — the wire group loop's law,
/// dir-flavored) mounts under its identity, a plain name under the
/// row's bare key.
pub fn mount_key_for(dep_dir: &str, spec: &str) -> String {
    let base = dep_dir.rsplit('/').next().unwrap_or_default().to_string();
    if is_identity(&base) {
        base
    } else {
        spec.to_string()
    }
}

/// Resolve a manifest's `[deps]` recursively — pass 1 of
/// the mount order. `parent` is the spec of the pkg whose table walks
/// (the first-mount edge every mount below records).
#[allow(clippy::too_many_arguments)] // the walk threads exactly this state
fn resolve_deps(
    world: &mut World<'_>,
    fs: &dyn Fs,
    lock: &BTreeMap<String, (String, String)>,
    dir: &str,
    parent: &str,
    manifest: &Manifest,
    visiting: &mut Vec<String>,
) -> Result<(), LoadError> {
    resolve_table(world, fs, lock, dir, parent, &manifest.deps, visiting)
}

/// The dev-table mount — the pack lane's compile-once-per-owner pass:
/// a DIR dep group's own `[dev-deps]` mount into the pack's world, so
/// its unit compiles over the same closure wherever it is packed.
/// NEVER part of a consumer's world.
/// `parent` is the group's own spec (the first-mount edge).
pub fn mount_dev_table(
    world: &mut World<'_>,
    fs: &dyn Fs,
    dir: &str,
    parent: &str,
    manifest: &Manifest,
    lock: &BTreeMap<String, (String, String)>,
) -> Result<(), RunError> {
    let mut visiting = Vec::new();
    resolve_table(
        world,
        fs,
        lock,
        dir,
        parent,
        &manifest.dev_deps,
        &mut visiting,
    )
    .map_err(RunError::from)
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
/// ([`Mounted::mounted_by`]). Every mounted pkg's manifest and location
/// (directory, staged tree, or archive) are recorded — the pack lanes'
/// group reads dispatch on them.
#[allow(clippy::too_many_arguments)] // the walk threads exactly this state
fn resolve_table(
    world: &mut World<'_>,
    fs: &dyn Fs,
    lock: &BTreeMap<String, (String, String)>,
    dir: &str,
    parent: &str,
    table: &BTreeMap<String, BTreeMap<String, String>>,
    visiting: &mut Vec<String>,
) -> Result<(), LoadError> {
    for (spec, desc) in table {
        if world.pkgs.contains_key(spec) {
            continue; // already mounted — the embedder's (or an earlier) mount wins
        }
        if let Some(url) = desc.get("url") {
            let mut fetched = Fetched {
                lock,
                visiting_urls: Default::default(),
            };
            mount_url_dep(world, spec, url, parent, &mut fetched)?;
            continue;
        }
        let rel = desc
            .get("path")
            .ok_or_else(|| LoadError::law(format!("dep `{spec}` has no `path`")))?;
        let dep_dir = join(dir, rel);
        let dep_key = normalize(&dep_dir);
        if visiting.contains(&dep_key) {
            return Err(LoadError::law(format!(
                "cyclic use: `{spec}` ({dep_dir}) is already being loaded"
            )));
        }
        // the mount key: a dep directory named `<name>@<fp16>` — an
        // IDENTITY dir, the wire group loop's law, dir-flavored —
        // mounts under its identity (two versions of one name coexist
        // side by side); a plain name mounts bare. The name-vs-key
        // gate reads the identity's name half either way.
        let mount_key = mount_key_for(&dep_dir, spec);
        if world.pkgs.contains_key(&mount_key) {
            continue; // first mount wins — per-identity exact dedup
        }
        // an embedded IR dep: a dep directory carrying a `.rutbundle`
        // file instead of a package tree — the dirname's identity is
        // the bundle's own root fingerprint (the packer wrote it; a
        // doctored dirname refuses), and the bytes mount through the
        // wire lane verbatim (its format_version gates apply: a
        // too-old bundle refuses loudly on a newer toolchain, by
        // design)
        if let Some(ir) = ir_bundle_file(fs, &dep_dir)? {
            let bytes = fs.read(&ir).map_err(|e| LoadError::law(read_err(&ir, e)))?;
            let parsed = crate::bundle::parse_bundle(&bytes)
                .map_err(|e| LoadError::law(format!("{}: {e}", ir)))?;
            let got_fp = fp16_of(&parsed, "");
            let (iname, ifp) = parse_identity(&mount_key)
                .ok_or_else(|| LoadError::law(format!("{}: not an identity dir", ir)))?;
            if got_fp != ifp {
                return Err(LoadError::law(format!(
                    "`{iname}@{ifp}/` spells fingerprint `{ifp}`, but its bundle hashes to \
                     `{got_fp}` — the dirname and the content disagree"
                )));
            }
            return mount_bundle_bytes(world, &mount_key, &ir, parent, &bytes);
        }
        let dm = read_manifest_inner(fs, &dep_dir)?;
        if dm.name.as_deref() != Some(crate::bundle::mount_name(&mount_key)) {
            return Err(LoadError::DepName {
                spec: spec.clone(),
                location: dep_dir.clone(),
                actual: dm.name.as_deref().unwrap_or("<unnamed>").to_string(),
            });
        }
        let mut dep_pkg = load_entry_module(fs, &dep_dir, &dm)?;
        // the first-mount edge: the declaring pkg's spec (diagnostic
        // data — the uses diagnostic's "pulled by" clause reads it)
        dep_pkg.mounted_by = Some(parent.to_string());
        world.register(&mount_key, dep_pkg)?;
        world.locs.insert(mount_key.clone(), Loc::Dir);
        visiting.push(dep_key);
        // a dep's dev-deps are NEVER walked — pass 2 is root-only, so a
        // consumer's world never contains another pkg's dev table
        resolve_deps(world, fs, lock, &dep_dir, &mount_key, &dm, visiting)?;
        visiting.pop();
    }
    Ok(())
}

/// Mount a source-zip url dep's STAGED TREE — the depot lane's hit:
/// the tree arrives as entries ([`DepBody::Source`]) and stages in
/// memory (no unpack door, no temp tree — the depot's own law). It is
/// the ordinary dir lane from here: the name-vs-key gate, the entry
/// mount over the entries view ([`EntryFs`]), then the dep recursion
/// (the rewritten rows resolve inside; an open url row resolves from
/// the depot, loudly absent otherwise). The synthetic root key
/// (`url-dep:<url>`) namespaces the tree's keys — the cycle guard's
/// identity and the diagnostic texts name the dep, never a scratch
/// path, and no key a real project tree could spell can collide.
fn mount_zip_tree(
    world: &mut World<'_>,
    spec: &str,
    url: &str,
    parent: &str,
    lock: &BTreeMap<String, (String, String)>,
    entries: Vec<(String, Vec<u8>)>,
) -> Result<(), LoadError> {
    let fs = EntryFs::new(&format!("url-dep:{url}"), &entries);
    let root = fs.root().to_string();
    let manifest = read_manifest_inner(&fs, &root)?;
    let root_name = manifest
        .name
        .clone()
        .ok_or_else(|| LoadError::law(format!("{url}: rut.jsonc has no `name`")))?;
    if root_name != crate::bundle::mount_name(spec) {
        return Err(LoadError::law(format!(
            "dep `{spec}` points at {url} — the zip names itself `{root_name}`"
        )));
    }
    // the staged tree rides the world — the pack lanes' `Unpacked`
    // group reads dispatch on it
    world.staged.insert(spec.to_string(), entries);
    let mut root_module = load_entry_module(&fs, &root, &manifest)?;
    root_module.mounted_by = Some(parent.to_string());
    world.register(spec, root_module)?;
    world.locs.insert(spec.to_string(), Loc::Staged);
    let mut visiting = vec![normalize(&root)];
    resolve_deps(world, &fs, lock, &root, spec, &manifest, &mut visiting)?;
    Ok(())
}

/// Mount a url dep's PINNED DEPOT ENTRY — the mount door where the pin
/// is LAW. The lock pins the url; the DEPOT vouches the entry (its
/// metadata's sha256 IS the vouch — the mount door never re-hashes; a
/// mismatch is a miss by the depot's law). Gate order:
///
/// 0. the pin: the LOCK pins the url (a missing row is the loud
///    `Unpinned` install recipe);
/// 1. the depot's vouching read — a miss is the loud install-first
///    refusal (the depot names the fix; there is no fetch arm and no
///    temp tree to fall back to);
/// 2. the body's kind dispatches: a source zip's staged tree rides the
///    in-memory dir lane, a compiled bundle the wire lane below;
/// 3. name-vs-key, the ledger namespacing, the group loop, the closure
///    check — the wire lane's laws (unchanged).
fn mount_url_dep(
    world: &mut World<'_>,
    spec: &str,
    url: &str,
    parent: &str,
    fetched: &mut Fetched<'_>,
) -> Result<(), LoadError> {
    if world.pkgs.contains_key(spec) {
        return Ok(()); // first mount wins — the embedder's (or an earlier) mount
    }
    // gate 0 — the pin law: the LOCK pins the url (the manifest row
    // lost its `sha256`); no row is the loud install recipe. The ask
    // rides the LOCK's OWN row: the pkg is the store address's left
    // half (install published under it — the manifest key may spell
    // differently, the mount door re-keys off the manifest row below)
    let Some((pkg, pin)) = fetched.lock.get(url) else {
        return Err(LoadError::Unpinned {
            spec: spec.to_string(),
            url: url.to_string(),
        });
    };
    // UNREACHABLE today: a url row mounts straight from the depot and
    // is never recursively walked, so the guard never trips — kept as
    // the invariant's tripwire for a future walk.
    if !fetched.visiting_urls.insert(url.to_string()) {
        return Err(LoadError::law(format!(
            "cyclic use: `{spec}` ({url}) is already being loaded"
        )));
    }
    // gate 1 — the depot's vouching read. THE NO-BYTES LAW: the row is
    // not in the dep depot — `rut install` fills it, nothing here
    // fetches (the install-first law, structural).
    let entry = world.depot.entry(pkg, pin, url).ok_or_else(|| {
        LoadError::law(format!(
            "dep `{spec}` is declared by url (`{url}`) — it is not in the dep depot: \
             run `rut install` first"
        ))
    })?;
    let r = match entry.body() {
        DepBody::Source(entries) => {
            mount_zip_tree(world, spec, url, parent, fetched.lock, entries.clone())
        }
        DepBody::Compiled(bytes) => mount_bundle_bytes(world, spec, url, parent, bytes),
    };
    fetched.visiting_urls.remove(url);
    r
}

/// Mount a pinned `.rutbundle` — the COMPILED transport's lane, gates
/// 2-7 of the url-dep mount door (the pin, gate 0, ran at the caller;
/// the depot's vouch, gate 1, answered the entry; an embedded IR FILE
/// rides this same lane from the dir-lane path resolution, its
/// "origin" the file key the diagnostics spell).
/// Gate order mirrors the driver's bundle walk:
fn mount_bundle_bytes(
    world: &mut World<'_>,
    spec: &str,
    url: &str,
    parent: &str,
    bytes: &[u8],
) -> Result<(), LoadError> {
    if world.pkgs.contains_key(spec) {
        return Ok(()); // first mount wins — the embedder's (or an earlier) mount
    }
    // gate 2 — the container
    let bundle = match crate::bundle::Bundle::parse(bytes) {
        Ok(b) => b,
        Err(e) => {
            return Err(LoadError::Bundle {
                origin: url.to_string(),
                message: e.to_string(),
            })
        }
    };
    // gate 3 — the layout: manifest, exact version, every group decoded
    let layout = match crate::bundle::Layout::parse(&bundle) {
        Ok(l) => l,
        Err(e) => {
            return Err(LoadError::Bundle {
                origin: url.to_string(),
                message: e,
            })
        }
    };
    let (manifest, root, scopes, groups) = match layout {
        crate::bundle::Layout::Compiled {
            manifest,
            root,
            scopes,
            groups,
        } => (manifest, root, scopes, groups),
        crate::bundle::Layout::Decl { manifest, .. } => {
            // the decl root: a host pkg — the surface mounts as the
            // pkg's host rows (the group lane); single-package, no
            // ledger, no groups. The LEAF law: no fetch walk, the
            // closure check below is trivially true.
            let entries = bundle.entries().to_vec();
            let root_spec = manifest
                .name
                .clone()
                .ok_or_else(|| LoadError::law(format!("{url}: rut.jsonc has no `name`")))?;
            // gate 4 — name-vs-key: the bundle's `name` must equal the
            // `[deps]` key (an identity spelling on the key side
            // strips to its name half; keys stay bare by grammar)
            let want = crate::bundle::mount_name(spec);
            if root_spec != want {
                return Err(LoadError::law(format!(
                    "dep `{spec}` points at {url} — the bundle names itself `{root_spec}`"
                )));
            }
            let mut pkg = bundle_entry_pkg_shim(&entries, "", &manifest, url)?;
            // the first-mount edge: the declaring pkg's spec pulled this archive
            pkg.mounted_by = Some(parent.to_string());
            world.register(&root_spec, pkg)?;
            let slot = world.archives.len();
            world.locs.insert(
                root_spec,
                Loc::Archive {
                    slot,
                    prefix: String::new(),
                },
            );
            world.archives.push(Archive {
                origin: url.to_string(),
                entries,
            });
            return Ok(());
        }
    };
    // gate 4 — name-vs-key (the identity strip covers a spelled
    // identity; the grammar's keys are bare)
    let root_spec = manifest
        .name
        .clone()
        .ok_or_else(|| LoadError::law(format!("{url}: rut.jsonc has no `name`")))?;
    let want = crate::bundle::mount_name(spec);
    if root_spec != want {
        return Err(LoadError::law(format!(
            "dep `{spec}` points at {url} — the bundle names itself `{root_spec}`"
        )));
    }
    let entries = bundle.entries().to_vec();
    // the archive root's own content identity — the self-row's binding
    // and the root's no-rode-file-set mount law read it
    let root_fp = fp16_of(&entries, "");
    // the identity rebind map: the group identities this archive
    // carries, by bare name — the owner-name law's inputs
    let group_idents: Vec<String> = groups
        .iter()
        .filter_map(|(p, _)| {
            p.strip_prefix(DEPS_DIR)
                .and_then(|rest| rest.strip_prefix('/'))
                .map(str::to_string)
        })
        .collect();
    let (rebind, ambiguous) = identity_rebind_map(&group_idents);
    // gate 5 — the ledger namespacing: this archive's rows shift into a
    // fresh range of the COMBINED world (boot passes through) and its
    // compiled programs rebase with the same map before mounting — two
    // archives never argue about a number, each binary's ids resolve
    // through its OWN archive's rows. Each row's spelling resolves to
    // its mount key (the group identity, the bare root, or the bare
    // name).
    let remap = world.namescope_ledger(&scopes)?;
    let scopes: Vec<(ScopeId, String)> = scopes
        .into_iter()
        .map(|(s, spec)| {
            let key = resolve_ledger_row(&entries, &root_spec, &root_fp, &spec);
            (remap(s), key)
        })
        .collect();
    for (scope, row_spec) in &scopes {
        world.record_scope(*scope, row_spec);
    }
    let mut root = rut_core::link::rebase(root, &remap);
    // the identity rebind, root flavor (the root's own module name
    // stays bare: that IS its mount key)
    rebind_identity_owners(&mut root, &rebind, false, &ambiguous, url).map_err(LoadError::law)?;
    // gate 6's group reads + the generic-source marker share one entry
    // list — cloned before the root mounts
    // gate 7 — the root: a compiled module (the packer refuses any
    // other); the anti-doctoring law (v22): a generic-owning unit must
    // carry its template bodies inside the binary
    if super::has_generic_bodies(&root) && !super::generic_surface_served(&root) {
        return Err(LoadError::law(format!(
            "{url}: `{root_spec}` owns an open generic surface but its binary serves none of it — no template bodies, no closed-union ledger rows — corrupt or doctored, re-pack the directory"
        )));
    }
    let mods = rows_mods(&entries, "").map_err(|e| LoadError::law(format!("{url}: {e}")))?;
    world.register(
        &root_spec,
        Mounted {
            body: MountedBody::Compiled(root),
            entry: manifest.entry.clone(),
            mods,
            // the archive's rows ride ITS ROOT — the run chain's
            // close-of-world replays the archive from them (grouping
            // the members, shifting the numbering); group members stay
            // row-free, so the graph's compiled-mount arm sees exactly
            // the pack-time shape
            bundle_scopes: scopes.clone(),
            manifest: manifest.clone(),
            // the first-mount edge: the declaring pkg's spec pulled
            // this archive
            mounted_by: Some(parent.to_string()),
            ..Default::default()
        },
    )?;
    // gate 8 — the group loop, no gate inline. A group mounts under its
    // CONTENT IDENTITY (the reader validated the dirname's shape, its
    // manifest name, and its fingerprint-over-content) — two identities
    // of one name mount side by side, the same identity mounts once.
    let slot = world.archives.len();
    let mut prefixes: BTreeMap<String, String> = BTreeMap::new();
    prefixes.insert(root_spec.clone(), String::new());
    for (prefix, kind) in &groups {
        let dep_toml = read_entry(&entries, &format!("{prefix}/{MANIFEST_NAME}")).map_err(|e| {
            LoadError::Bundle {
                origin: url.to_string(),
                message: e,
            }
        })?;
        // the group manifest parses on the ONE grammar (a repacked
        // archive's group manifests carry at most the wire pair —
        // legal-optional)
        let dm = parse_manifest(&dep_toml)
            .map_err(|e| LoadError::law(format!("{url}: {prefix}/{MANIFEST_NAME}: {e}")))?;
        let name = dm.name.clone().ok_or_else(|| {
            LoadError::law(format!("{url}: {prefix}/{MANIFEST_NAME} has no `name`"))
        })?;
        let key = prefix
            .strip_prefix(DEPS_DIR)
            .and_then(|rest| rest.strip_prefix('/'))
            .and_then(parse_identity)
            .map(|(n, f)| crate::bundle::identity(n, f))
            .unwrap_or_else(|| name.clone());
        if world.pkgs.contains_key(&key) {
            continue; // first mount wins — per-identity exact dedup
        }
        let pkg = match kind {
            crate::bundle::GroupKind::Compiled(program) => {
                // rebase first, THEN check own-vs-ledger — both sides
                // shift by the same map, so the law (the row must be
                // the scope the binary itself carries) is unchanged, and
                // the stored binary is the namespaced one
                let mut program = rut_core::link::rebase(program.clone(), &remap);
                // the module rides under its MOUNT KEY and its owner
                // rows rebind to the identities (see the loader's
                // container walk)
                rebind_identity_owners(&mut program, &rebind, true, &ambiguous, url)
                    .map_err(LoadError::law)?;
                // the ledger must name the group's identity, and the
                // row must be the scope the binary itself carries
                // (refuse, never guess — a mismatch is a corrupt or
                // doctored bundle)
                let Some(own) = rut_core::link::own_scope(&program) else {
                    return Err(LoadError::law(format!(
                        "{url}: {prefix}/{}: the program carries no scope blocks",
                        name
                    )));
                };
                match scopes.iter().find(|(_, s)| s == &key) {
                    Some(&(row, _)) if row == own => {}
                    Some(&(row, _)) => {
                        return Err(LoadError::law(format!(
                            "{url}: `{key}`'s ledger row says scope {row}, but its binary carries {own}"
                        )));
                    }
                    None => {
                        return Err(LoadError::law(format!(
                            "{url}: the scope ledger does not name `{key}` — the bundle is incomplete"
                        )));
                    }
                }
                if super::has_generic_bodies(&program) && !super::generic_surface_served(&program) {
                    return Err(LoadError::law(format!(
                        "{url}: `{key}` owns an open generic surface but its binary serves none of it — no template bodies, no closed-union ledger rows — corrupt or doctored, re-pack the directory"
                    )));
                }
                Mounted {
                    body: MountedBody::Compiled(program),
                    entry: dm.entry.clone(),
                    mods: rows_mods(&entries, &format!("{prefix}/"))
                        .map_err(|e| LoadError::law(format!("{url}: {e}")))?,
                    manifest: dm.clone(),
                    // the first-mount edge: the archive root pulled its groups
                    mounted_by: Some(root_spec.clone()),
                    ..Default::default()
                }
            }
            crate::bundle::GroupKind::Source => {
                let mut pkg = bundle_entry_pkg_shim(&entries, &format!("{prefix}/"), &dm, url)?;
                // the first-mount edge: the archive root pulled its groups
                pkg.mounted_by = Some(root_spec.clone());
                pkg
            }
        };
        world.register(&key, pkg)?;
        prefixes.insert(key.clone(), format!("{prefix}/"));
    }
    // where this archive's mounted pkgs' files live (the packer's
    // rode-along copies — the world holds the location)
    for (spec, prefix) in &prefixes {
        world.locs.entry(spec.clone()).or_insert(Loc::Archive {
            slot,
            prefix: prefix.clone(),
        });
    }
    // the archive's rows ride ITS ROOT — the close-of-world replays the
    // archive from them (grouping the members, shifting the numbering);
    // group members stay row-free, so the graph's compiled-mount arm
    // sees exactly the pack-time shape
    world.archives.push(Archive {
        origin: url.to_string(),
        entries,
    });
    // gate 9 — the closure check, against the COMBINED world: a
    // bundle's dep rides in-archive; if it is neither here nor mounted
    // earlier, the bundle is incomplete (a url row inside it is inert
    // metadata — the walk never fetches at bundle load). Deps keys stay
    // BARE; groups mount under their identities, so the check matches
    // by name half.
    for dep in manifest.deps.keys() {
        let ridden = world
            .pkgs
            .keys()
            .any(|k| crate::bundle::mount_name(k) == dep.as_str());
        if !ridden {
            return Err(LoadError::law(format!(
                "{url}: the bundle is missing its `{dep}` dependency group"
            )));
        }
    }
    Ok(())
}

/// Build a package's entry [`Mounted`] from bundle entries under
/// `prefix` — the in-archive counterpart of [`load_entry_module`]; the
/// driver's pure container lane owns the law (and the manifest's
/// namespace/consts rows ride there). This shim just keeps the error
/// currency local.
fn bundle_entry_pkg_shim(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    manifest: &Manifest,
    origin: &str,
) -> Result<Mounted, LoadError> {
    bundle_entry_pkg(entries, prefix, manifest)
        .map_err(|e| LoadError::law(format!("{origin}: {e}")))
}

// ---------------------------------------------------------------------
// the offer lane (no dev pass)
// ---------------------------------------------------------------------

/// Offer one package directory — and, recursively, its `[deps]` — as
/// walked pkgs: the programmatic counterpart of a manifest's dep walk
/// (native hosts, tests, plugin loaders). The root is [`Walk::root`].
///
/// This is an OFFER to someone else's program, not "building the pkg
/// itself": no dev-deps are mounted (pass 2 is root-only).
pub fn offer_dir(
    world: &mut World<'_>,
    fs: &dyn Fs,
    dir: &str,
    lock: &BTreeMap<String, (String, String)>,
) -> Result<String, RunError> {
    offer_dir_inner(world, fs, dir, lock).map_err(RunError::from)
}

fn offer_dir_inner(
    world: &mut World<'_>,
    fs: &dyn Fs,
    dir: &str,
    lock: &BTreeMap<String, (String, String)>,
) -> Result<String, LoadError> {
    let manifest = read_manifest_inner(fs, dir)?;
    let name = manifest.name.clone().ok_or_else(|| {
        LoadError::law(format!("{}{MANIFEST_NAME} has no `name`", dir_key_dir(dir)))
    })?;
    if world.pkgs.contains_key(&name) {
        return Ok(name); // the embedder's mount outranks the directory
    }
    let pkg = load_entry_module(fs, dir, &manifest)?;
    world.register(&name, pkg)?;
    world.locs.insert(name.clone(), Loc::Dir);
    let mut visiting = vec![normalize(dir)];
    resolve_deps(world, fs, lock, dir, &name, &manifest, &mut visiting)?;
    Ok(name)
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
