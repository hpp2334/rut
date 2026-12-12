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
//! Every door here is `pub(crate)` — assembled inside the Packer,
//! invisible to every caller.

use std::collections::{BTreeMap, BTreeSet};

use crate::bundle::{
    is_identity, parse_manifest, src_rel, valid_mount_key, Manifest, PkgType, MANIFEST_NAME,
};
use crate::depot::Depot;
use crate::fs::{join, normalize, Fs, FsError};
use crate::program::{MissWhy, MissingDep};
use crate::run::RunError;
use crate::Mode;
use rut_compiler::mods::{child_dir, mount_mod_children, ChildLookup, MidMiss, ModSource};
use rut_compiler::{Mounted, MountedBody};

use super::LoadError;

// ---------------------------------------------------------------------
// the walk's world
// ---------------------------------------------------------------------

/// Where a walked pkg's files live — the pack lane's group reads
/// dispatch on it: a `Dir` pkg reads from its directory, a `Staged` pkg
/// from the entries a source-zip url dep mounted in memory. WALK-LOCAL
/// bookkeeping: it never rides the [`Mounted`] (pure data).
#[derive(Clone, Debug)]
pub(crate) enum Loc {
    Dir,
    Staged,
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
    pub(crate) pkgs: BTreeMap<String, Mounted>,
    pub(crate) locs: BTreeMap<String, Loc>,
    /// The staged source-zip trees, keyed by the mount spec they
    /// mounted under.
    staged: BTreeMap<String, Vec<(String, Vec<u8>)>>,
    /// The url-dep misses, recorded at the mount door (deduped by url
    /// — the same url crossed twice records once). A miss does not
    /// abort the walk: the world stays partial but coherent, and the
    /// source lane carries the rows.
    pub(crate) missing: Vec<MissingDep>,
    /// The origins the url HITS mounted from — spec → the seam's
    /// ANSWER ([`DepEntry::origin`]: the store key the depot read the
    /// entry from, already cut). Recorded at the mount door on the
    /// hit; the pack lane carries it to [`super::Packed::origin_of`].
    /// WALK-LOCAL bookkeeping like the locs — never rides the
    /// [`Mounted`] (pure data).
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
            locs: BTreeMap::new(),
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
            } => name == &miss.name && declaring == &miss.declaring,
            _ => false,
        });
        if dup {
            return;
        }
        self.missing.push(MissingDep::mid_edit(
            &miss.name,
            &miss.declaring,
            &miss.expected,
        ));
    }

    /// Whether `url` was already recorded as missed — the staging
    /// lanes' skip gate (a missed row stages nothing: no rewrite, no
    /// embedded group).
    pub(crate) fn missed(&self, url: &str) -> bool {
        self.missing.iter().any(|m| m.url() == url)
    }

    /// The world's DEPOT seam — the pinned url-dep reads (the packer's
    /// source lane reads the same entry the walk mounted back).
    pub(crate) fn depot(&self) -> &dyn Depot {
        self.depot
    }

    /// Mount a pkg under `spec` — the table keeps the last; the
    /// first-mount-wins law is the CALLERS' (they resolve-check first).
    /// The spec rides the pkg (the walk's registration IS the name —
    /// the same law the run chain's table holds). A key is a bare
    /// package name or a content identity (`name@fp16`).
    fn register(&mut self, spec: &str, pkg: Mounted) -> Result<(), LoadError> {
        if !valid_mount_key(spec) {
            return Err(LoadError::law(format!(
                "`{spec}` is not a package name — expected `[a-zA-Z0-9_]+` or `name@<16 hex>`"
            )));
        }
        self.pkgs.insert(spec.to_string(), pkg.named(spec));
        Ok(())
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
pub(crate) const MANIFEST_RETIRED: &str = "rut.json";

/// Read a directory's `rut.jsonc` through the seam — the one grammar,
/// every lane: the directory door, the zip boundary, the staged tree.
/// A directory still holding the RETIRED `rut.json` name gets the
/// pointed cutover refusal — no fallback lane reads it.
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
pub(crate) fn dir_child_lookup(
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
    miss: &mut dyn FnMut(MidMiss),
) -> Result<Mounted, LoadError> {
    let root_canon = normalize(root_file);
    let mut files = BTreeMap::new();
    files.insert(String::new(), root_file.to_string());
    let mut lookup = |parent: &str, name: &str| {
        dir_child_lookup(fs, dir, &mut files, &root_canon, parent, name, "mod.rut")
    };
    let mods: BTreeMap<String, ModSource> = mount_mod_children(
        &root_text,
        &root_canon,
        Mode::Impl,
        "mod.rut",
        &mut lookup,
        miss,
    )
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
/// The consts are the SURFACE's own `pub const` rows (folded inside the
/// lowering, bound bare at the pkg's root); the manifest carries no
/// consts of its own — the retired `consts` table refuses at parse.
fn load_entry_module(
    fs: &dyn Fs,
    dir: &str,
    manifest: &Manifest,
    miss: &mut dyn FnMut(MidMiss),
) -> Result<Mounted, LoadError> {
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
            let mods: BTreeMap<String, ModSource> = mount_mod_children(
                &src_text,
                &root_canon,
                Mode::Decl,
                "mod.d.rut",
                &mut lookup,
                miss,
            )
            .map_err(|e| LoadError::law(format!("{dir}: {e}")))?;
            let mut m = rut_compiler::decl::lower_decl_module(&src_text, &mods, &key)
                .map_err(LoadError::law)?;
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
                rut_compiler::decl::refuse_host_rows(&src_text, &key).map_err(LoadError::law)?;
                surface_only = Some(src_text);
            }
            // the body: `src/mod.rut` — the root module, always.
            // Without one, the surface-only dev state stands (a decl
            // unit) — but the AMBIGUITY refuses: an `entry.type`
            // spelled with no declared kind and no body names neither
            // host nor lib.
            match read_root_module(fs, dir)? {
                Some((root, root_file)) => lib_pkg(fs, dir, root, &root_file, manifest, miss),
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
    let root_module = load_entry_module(fs, dir, &manifest, &mut |m| world.record_mid_edit(m))?;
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
/// `<name>@<fp16>` (an identity dir — the identity-dir rule,
/// dir-flavored) mounts under its identity, a plain name under the
/// row's bare key.
pub(crate) fn mount_key_for(dep_dir: &str, spec: &str) -> String {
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
/// (directory or staged tree) are recorded — the pack lane's group
/// reads dispatch on them.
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
        // IDENTITY dir, the identity-dir rule, dir-flavored —
        // mounts under its identity (two versions of one name coexist
        // side by side); a plain name mounts bare. The name-vs-key
        // gate reads the identity's name half either way.
        let mount_key = mount_key_for(&dep_dir, spec);
        if world.pkgs.contains_key(&mount_key) {
            continue; // first mount wins — per-identity exact dedup
        }
        let dm = read_manifest_inner(fs, &dep_dir)?;
        if dm.name.as_deref() != Some(crate::bundle::mount_name(&mount_key)) {
            return Err(LoadError::DepName {
                spec: spec.clone(),
                location: dep_dir.clone(),
                actual: dm.name.as_deref().unwrap_or("<unnamed>").to_string(),
            });
        }
        let mut dep_pkg = load_entry_module(fs, &dep_dir, &dm, &mut |m| world.record_mid_edit(m))?;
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
/// the tree arrives as entries (the pinned source zip) and stages in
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
    let mut root_module =
        load_entry_module(&fs, &root, &manifest, &mut |m| world.record_mid_edit(m))?;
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
    parent: &str,
    fetched: &mut Fetched<'_>,
) -> Result<(), LoadError> {
    if world.pkgs.contains_key(spec) {
        return Ok(()); // first mount wins — the embedder's (or an earlier) mount
    }
    // gate 0 — the pin law: the LOCK pins the url (the manifest row
    // lost its `sha256`); no row records the miss — the install recipe
    // is the door's policy, spelled by the pack lanes
    let Some((pkg, pin)) = fetched.lock.get(url) else {
        world.record_miss(spec, url, MissWhy::NoPin);
        return Ok(());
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
    // fetches; the miss records and the walk continues (the source
    // lane carries the rows)
    let Some(entry) = world.depot.entry(pkg, pin, url) else {
        world.record_miss(spec, url, MissWhy::NoStore);
        return Ok(());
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
    r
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
