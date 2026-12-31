//! The package-tree reads and gates — the ONE home for the directory
//! tree adapter: manifest/lock/source reads, the provider-file directory
//! adapter, module entry loads, and the pack-time tree gates. The walk
//! (`pack::walk`) discovers and mounts the package graph; `pack::dir`
//! stages and emits the source zip.

use std::collections::BTreeMap;

use crate::fs::{Fs, FsError};
use crate::key::Key;
use crate::package::files::{MANIFEST_NAME, ROOT_MODULE as ROOT_FILE};
use crate::package::identity::pkg_fp_with_providers;
use crate::package::lock::LockRow;
use crate::package::manifest::{
    parse_manifest_named, url_origin, version_satisfies, Manifest, ProviderKind, Version,
    VersionRequest,
};
use crate::package::module::{stage_children, MidMiss, PackageData, SpecLookup};
use crate::package::provider_files::{
    is_provider_channel_path, undeclared_provider_file_error, validate_provider_files,
    PROVIDER_CHANNELS,
};
use crate::run::RunError;
use rut_compiler::{refusal_msg, ModuleEdges, Spec};

use super::error::{LoadError, PackError};

// ---------------------------------------------------------------------
// the seam reads
// ---------------------------------------------------------------------

/// Read one file's bytes through the seam — the pack lane's own error
/// mapping (the `pack: cannot read` shape; the Io arm's one home).
fn fs_read(fs: &dyn Fs, key: &Key) -> Result<Vec<u8>, PackError> {
    fs.read(key).map_err(|e| fs_err(key, e))
}

/// Map a seam failure to the pack error at `key` (the same shape as
/// [`fs_read`], for the reads that branch on absence first).
pub(super) fn fs_err(key: &Key, e: FsError) -> PackError {
    match e {
        FsError::Io(io) => PackError::io(key, io),
        FsError::Other(t) => PackError::law(format!("pack: cannot read {key}: {t}")),
    }
}

/// The read-failure text, byte-for-byte today's: the io error's own
/// Display (the seam wraps io via `#[from]`, whose prefix never
/// surfaces here).
fn read_err(key: &Key, e: FsError) -> String {
    match e {
        FsError::Io(io) => format!("cannot read {key}: {io}"),
        FsError::Other(t) => format!("cannot read {key}: {t}"),
    }
}

/// Read one file's text through the [`Fs`] seam. A missing file is
/// `cannot read <key>: <io>`, a non-UTF-8 body is
/// `cannot read <key>: stream did not contain valid UTF-8` — the text
/// the old string-keyed source produced.
fn read_source_text(fs: &dyn Fs, key: &Key) -> Result<String, LoadError> {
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
    dir: &Key,
) -> Result<Vec<(String, Vec<u8>)>, LoadError> {
    let src = dir.resolve("src");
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
    at: &Key,
    root: &Key,
    entries: Vec<crate::Stat>,
    out: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), LoadError> {
    for stat in entries {
        let child = at.resolve(stat.name());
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
            let prefix = if root.as_str().ends_with('/') {
                root.to_string()
            } else {
                format!("{root}/")
            };
            let rel = child
                .as_str()
                .strip_prefix(&prefix)
                .unwrap_or(child.as_str())
                .to_string();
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
    dir: &Key,
    rel: &str,
    package: &str,
    what: &str,
) -> Result<(), LoadError> {
    let mut parent = dir.clone();
    for comp in rel.split('/') {
        let key = parent.resolve(comp);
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
    dir: &Key,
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
        let key = dir.resolve(&decl.artifact);
        let parent = key.parent();
        let name = key.as_str().rsplit('/').next().unwrap_or("");
        let stat = fs
            .list(&parent)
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
    // scan the channel directory roots for undeclared files (the channel
    // list has one home in package::provider_files; host/rust is scanned
    // too because a rust row carries no artifact lane)
    let mut found: Vec<String> = Vec::new();
    for &channel in PROVIDER_CHANNELS {
        refuse_provider_symlink_components(fs, dir, channel, package, "provider channel")?;
        let root = dir.resolve(channel);
        collect_provider_channel_files(fs, &root, channel, &mut found)?;
    }
    for rel in found {
        if is_provider_channel_path(&rel) && !declared.contains(&rel.as_str()) {
            return Err(LoadError::law(undeclared_provider_file_error(
                package, &rel,
            )));
        }
    }
    validate_provider_files(package, &manifest.host.providers, &files).map_err(LoadError::law)?;
    Ok(files)
}

fn collect_provider_channel_files(
    fs: &dyn Fs,
    at: &Key,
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
        let child = at.resolve(stat.name());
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
pub(crate) fn dir_spec(fs: &dyn Fs, dir: &Key, dm: &Manifest) -> Result<Spec, LoadError> {
    let manifest_key = dir.resolve(MANIFEST_NAME);
    let manifest_bytes = fs
        .read(&manifest_key)
        .map_err(|e| LoadError::law(read_err(&manifest_key, e)))?;
    let name = dm
        .name
        .as_deref()
        .ok_or_else(|| LoadError::law(format!("{manifest_key} has no `name`")))?;
    let src_files = collect_src_files(fs, dir)?;
    let provider_files = provider_files_of(fs, dir, dm)?;
    let provider_rows: Vec<(String, Vec<u8>)> = provider_files;
    let fp = pkg_fp_with_providers(&manifest_bytes, &src_files, &provider_rows);
    Ok(Spec::new(name, fp))
}

/// Read a directory's `rut.jsonc` through the seam — the one grammar,
/// every lane: the directory door, the zip boundary, the staged tree.
pub(super) fn read_manifest_inner(fs: &dyn Fs, dir: &Key) -> Result<Manifest, LoadError> {
    read_manifest_named(fs, dir).map(|(manifest, _)| manifest)
}

/// Read and parse a directory's `rut.jsonc`, carrying the exact text
/// the packer stages alongside its structured manifest.
pub(super) fn read_manifest_named(fs: &dyn Fs, dir: &Key) -> Result<(Manifest, String), LoadError> {
    let key = dir.resolve(MANIFEST_NAME);
    let text = read_source_text(fs, &key)?;
    let manifest = parse_manifest_named(key.as_str(), &text).map_err(LoadError::from)?;
    Ok((manifest, text))
}

// ---------------------------------------------------------------------
// the lock read
// ---------------------------------------------------------------------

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
        request: &VersionRequest,
    ) -> Option<&LockRow> {
        self.rows
            .iter()
            .filter(|row| {
                row.pkg == spec
                    && row
                        .version
                        .as_deref()
                        .and_then(|version| Version::parse(version).ok())
                        .is_some_and(|version| {
                            version_satisfies(request, &version)
                                && url_origin(&row.url) == Some(registry)
                        })
            })
            .max_by_key(|row| {
                row.version
                    .as_deref()
                    .and_then(|version| Version::parse(version).ok())
            })
    }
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
pub(crate) fn read_lock(fs: &dyn Fs, dir: &Key) -> Result<LockMap, RunError> {
    read_lock_inner(fs, dir).map_err(RunError::from)
}

fn read_lock_inner(fs: &dyn Fs, dir: &Key) -> Result<LockMap, LoadError> {
    let key = dir.resolve(LOCK_NAME);
    let bytes = match fs.read(&key) {
        Ok(bytes) => bytes,
        Err(FsError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(LockMap::default()); // no lock file ⇒ no pins
        }
        Err(e) => return Err(LoadError::law(read_err(&key, e))),
    };
    let text = String::from_utf8(bytes).map_err(|_| LoadError::law(format!("{key}: not UTF-8")))?;
    let lock =
        crate::parse_lock_named(key.as_str(), &text).map_err(|e| LoadError::law(e.to_string()))?;
    let rows: Vec<LockRow> = lock.deps().to_vec();
    let by_url = lock
        .deps()
        .iter()
        .map(|row| (row.url.clone(), (row.pkg.clone(), row.sha256.clone())))
        .collect();
    Ok(LockMap { by_url, rows })
}

// ---------------------------------------------------------------------
// entry modules (dir flavor)
// ---------------------------------------------------------------------

/// The root-file probe: `rel` (a manifest-relative path) —
/// `Ok(Some((text, key)))` when the package carries it (it is the
/// root module / root surface), `Ok(None)` when absent. A file that
/// exists but cannot be read is the loud read error, never a silent
/// fallback. The key rides back: the caller seeds the mod mount's
/// child base with it (children probe beside the root file).
fn read_root_file(fs: &dyn Fs, dir: &Key, rel: &str) -> Result<Option<(String, Key)>, LoadError> {
    let key = dir.resolve(rel);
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
            let parent = key.parent();
            let name = key.as_str().rsplit('/').next().unwrap_or("");
            let present = fs
                .list(&parent)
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
fn read_root_module(fs: &dyn Fs, dir: &Key) -> Result<Option<(String, Key)>, LoadError> {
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
    src_prefix: &Key,
    from_module_path: &str,
    spec: &str,
) -> Result<SpecLookup, String> {
    let rows = ModuleEdges::probe_rows(from_module_path, spec).map_err(|why| {
        let stem = ModuleEdges::resolve(from_module_path, spec).unwrap_or_default();
        refusal_msg(spec, &stem, why)
    })?;
    // the physical key: `src_prefix` is the ROOT FILE's physical
    // directory (the package dir joins the `src/` shell — the root
    // module path the walk lane handed in is dir-joined), the shell
    // joins the probe module path
    let physical = |module_path: &str| -> Key { src_prefix.resolve(module_path) };
    match rows.as_slice() {
        // the root row — the barrel the walk opened with, always present
        [only] if only == "index.rut" => {
            let key = physical(only);
            match read_source_text(fs, &key) {
                Ok(text) => Ok(SpecLookup::Found {
                    canon: key.to_string(),
                    text,
                    file: only.clone(),
                }),
                Err(e) => Err(e.to_string()),
            }
        }
        [file_rec, barrel_rec] => {
            let file_key = physical(file_rec);
            let has_file = file_present(fs, &file_key);
            let barrel_key = physical(barrel_rec);
            let barrel_dir = barrel_key.parent();
            let has_barrel = file_present(fs, &barrel_key);
            if has_file && has_barrel {
                return Ok(SpecLookup::Ambiguous);
            }
            if has_file {
                match read_source_text(fs, &file_key) {
                    Ok(text) => Ok(SpecLookup::Found {
                        canon: file_key.to_string(),
                        text,
                        file: file_rec.clone(),
                    }),
                    Err(e) => Err(e.to_string()),
                }
            } else if has_barrel {
                match read_source_text(fs, &barrel_key) {
                    Ok(text) => Ok(SpecLookup::Found {
                        canon: barrel_key.to_string(),
                        text,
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

/// The file probe over the seam: the key exists AND is a file (the
/// UNFOLLOWED listing; a directory holding the name is not the file).
fn file_present(fs: &dyn Fs, key: &Key) -> bool {
    let parent = key.parent();
    let name = key.as_str().rsplit('/').next().unwrap_or("");
    fs.list(&parent)
        .map(|stats| stats.iter().any(|st| st.name() == name && !st.is_dir()))
        .unwrap_or(false)
}

/// The directory probe over the seam.
fn dir_present(fs: &dyn Fs, key: &Key) -> bool {
    let parent = key.parent();
    let name = key.as_str().rsplit('/').next().unwrap_or("");
    fs.list(&parent)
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
    dir: &Key,
    root_text: String,
    root_file: &Key,
    manifest: &Manifest,
    spec: Spec,
    miss: &mut dyn FnMut(MidMiss),
) -> Result<PackageData, LoadError> {
    let root_canon = root_file.to_string();
    let src_prefix = root_file.parent();
    let mut lookup = |from_module_path: &str, spec: &str| {
        dir_spec_lookup(fs, &src_prefix, from_module_path, spec)
    };
    // a private-import file cycle is a source diagnostic: the pack
    // source check renders it at the closing import's span before the
    // tree gates; a failing read still fails the walk loudly.
    match stage_children(&root_text, &root_canon, &mut lookup, miss) {
        Ok(staged) => Ok(PackageData::from_staged(
            spec,
            manifest.clone(),
            staged,
            None,
            false,
        )),
        Err(e) if e.starts_with("cyclic import: ") => {
            // a private-import file cycle is reported at the import span
            // by the source check before the tree gates; the tree carries
            // its root alone for that gate pass
            let _ = e;
            Ok(PackageData::from_sources(
                spec,
                manifest.clone(),
                root_text,
                BTreeMap::new(),
                None,
                false,
            ))
        }
        Err(e) => Err(LoadError::law(format!("{dir}: {e}"))),
    }
}

/// Build a directory's entry [`PackageData`] from its manifest: `src/index.rut`
/// IS the body (the root module); the root's `mod` declarations mount
/// the child tree — `NAME/index.rut` beside the declaring file (else the
/// single-file `NAME.rut`), recursively, cycle-guarded — the tree
/// living under the package's `src/` shell. No `src/index.rut` is the
/// loud no-root error naming that file.
pub(super) fn load_entry_module(
    fs: &dyn Fs,
    dir: &Key,
    manifest: &Manifest,
    spec: Spec,
    miss: &mut dyn FnMut(MidMiss),
) -> Result<PackageData, LoadError> {
    match read_root_module(fs, dir)? {
        Some((root, root_file)) => lib_pkg(fs, dir, root, &root_file, manifest, spec, miss),
        None => Err(LoadError::law(format!(
            "module in {dir} has no entry — the root module is `src/index.rut`"
        ))),
    }
}

// ---------------------------------------------------------------------
// the tree gates
// ---------------------------------------------------------------------

fn collect_files_under(
    fs: &dyn Fs,
    at: &Key,
    root: &Key,
    out: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), PackError> {
    let entries = fs.list(at).map_err(|e| fs_err(at, e))?;
    for stat in entries {
        let child = at.resolve(stat.name());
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
            let prefix = if root.as_str().ends_with('/') {
                root.to_string()
            } else {
                format!("{root}/")
            };
            let rel = child
                .as_str()
                .strip_prefix(&prefix)
                .unwrap_or(child.as_str())
                .to_string();
            let bytes = fs_read(fs, &child)?;
            out.push((rel, bytes));
        }
    }
    Ok(())
}

/// The pack-time tree laws (one gate): no `.rut` file outside the `src/`
/// shell (a nested package root — a dir with its own `rut.jsonc` — is
/// not this pkg's code and skips), and nothing under `src/` the mount
/// never reads — an undeclared `.rut` is either dead (delete it) or a
/// mistake (declare it), never a silent ride-along.
pub(super) fn validate_tree(
    fs: &dyn Fs,
    dir: &Key,
    mounted: &PackageData,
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
                "pack: {}: rut code rides only under a `src/` shell — move it under `src/` or delete it",
                dir.resolve(rel)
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
            .modules
            .iter()
            .any(|m| m.module_path.as_str() == src_rel);
        if !declared {
            return Err(PackError::law(format!(
                "pack: {}: nothing imports this module — import it (`import {{ .. }} from \"...\"`) or delete it",
                dir.resolve(rel)
            )));
        }
    }
    Ok(())
}
