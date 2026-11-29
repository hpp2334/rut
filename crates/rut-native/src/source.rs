//! The one filesystem door — a STRING-keyed [`Source`]. The walk never
//! does key math: it asks the source to resolve a relative name under
//! a directory key and to read a key's bytes. [`FsSource`] bakes the
//! root in at construction ([`FsSource::at`]); a `Path` lives ONLY
//! inside this module's impls — the walk sees strings. The rootless
//! constructor ([`FsSource::new`]) is the driver [`Fs`](rut_driver::Fs)
//! seam's native medium — its impl lives beside the [`Source`] one
//! until Phase 3 folds the pair into `Disk`.

use std::path::PathBuf;

/// The one filesystem door: read a file's bytes, and say where a
/// relative name lives. One trait is the whole seam — a host (or a
/// test) answers with lookups, not a filesystem.
///
/// String keys by law; ALL key math is the impl's:
///
/// - [`Source::read`] — the bytes at `key` (a file, an archive entry
///   root, a memory cell — the impl's choice).
/// - [`Source::resolve`] — the key for `spec` (a file or directory
///   name, manifest-relative) inside the directory at `from`. An empty
///   `from` means the source's own root.
/// - [`Source::root`] — the source's root key (the walk's entry
///   directory, for sources that bake one in).
pub trait Source {
    /// The bytes at `key`.
    fn read(&self, key: &str) -> Result<Vec<u8>, String>;

    /// The key for `spec` under the directory key `from` (empty =
    /// the source's root).
    fn resolve(&self, from: &str, spec: &str) -> Result<String, String>;

    /// The root key — empty when the source has none.
    fn root(&self) -> &str {
        ""
    }
}

/// The real filesystem — the CLI's and native hosts' [`Source`]. The
/// root is baked at construction ([`FsSource::at`]); every key is a
/// path string, and the `Path` math lives here and nowhere else.
/// `Default` is the ROOTLESS source ([`FsSource::new`]) — the [`Fs`]
/// seam's medium, whose keys are plain path strings.
#[derive(Clone, Debug)]
pub struct FsSource {
    root: String,
}

impl Default for FsSource {
    fn default() -> FsSource {
        FsSource::new()
    }
}

impl FsSource {
    /// A source rooted at `dir` — the walk's entry directory. Keys
    /// are the plain path strings under it.
    pub fn at(dir: &std::path::Path) -> FsSource {
        FsSource {
            root: dir.to_string_lossy().into_owned(),
        }
    }

    /// The ROOTLESS source — the real filesystem with no root baked
    /// in: keys are plain path strings (absolute, or relative to the
    /// process CWD). This is the [`rut_driver::Fs`] seam's native
    /// medium — the depot lanes compose it (`FileDepot::at(&mut
    /// FsSource::new(), &rut_home())`); the `Disk` rename lands in
    /// Phase 3, with [`Source`]'s death.
    pub fn new() -> FsSource {
        FsSource {
            root: String::new(),
        }
    }
}

impl Source for FsSource {
    fn read(&self, key: &str) -> Result<Vec<u8>, String> {
        std::fs::read(key).map_err(|e| e.to_string())
    }

    fn resolve(&self, from: &str, spec: &str) -> Result<String, String> {
        let base = if from.is_empty() {
            self.root.clone()
        } else {
            from.to_string()
        };
        Ok(PathBuf::from(base)
            .join(spec)
            .to_string_lossy()
            .into_owned())
    }

    fn root(&self) -> &str {
        &self.root
    }
}

/// The [`rut_driver::Fs`] impl over the real filesystem — the whole
/// seam's raw capabilities on string keys. `list` reports the
/// UNFOLLOWED entry type (`DirEntry::file_type` — a symlink to a dir
/// is not a dir; the walk never descends links); `write` is atomic by
/// contract (tmp sibling, then ONE rename) and grows the key's parent
/// dirs as it needs them (the seam has no separate mkdir door);
/// `remove_dir` is std — EMPTY-only, recursive eviction is the
/// depot's composition.
impl rut_driver::Fs for FsSource {
    fn read(&self, key: &str) -> Result<Vec<u8>, rut_driver::FsError> {
        std::fs::read(key).map_err(Into::into)
    }

    fn list(&self, dir: &str) -> Result<Vec<rut_driver::Stat>, rut_driver::FsError> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue; // dot entries skipped, std-faithful
            }
            // the UNFOLLOWED type — a symlink to a dir is not a dir
            let is_dir = entry.file_type()?.is_dir();
            out.push(rut_driver::Stat::new(name, is_dir));
        }
        Ok(out)
    }

    fn write(&mut self, key: &str, bytes: &[u8]) -> Result<(), rut_driver::FsError> {
        let path = std::path::Path::new(key);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // the tmp sibling is unique per WRITER (pid + call counter) —
        // two processes writing the same key each own their tmp, so
        // one's rename can never steal the other's
        static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = path.with_extension(format!("rutwrite.{}-{}", std::process::id(), n));
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    fn rename(&mut self, from: &str, to: &str) -> Result<(), rut_driver::FsError> {
        std::fs::rename(from, to).map_err(Into::into)
    }

    fn remove_file(&mut self, key: &str) -> Result<(), rut_driver::FsError> {
        std::fs::remove_file(key).map_err(Into::into)
    }

    fn remove_dir(&mut self, key: &str) -> Result<(), rut_driver::FsError> {
        std::fs::remove_dir(key).map_err(Into::into)
    }
}
