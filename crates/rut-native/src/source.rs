//! The real filesystem — [`Disk`], the whole [`Fs`](rut_driver::Fs)
//! seam's native medium. String keys by law; ALL key math is the
//! driver's (the keys are plain path strings), and a `Path` lives ONLY
//! inside this module's impls.

/// The real filesystem — the whole [`rut_driver::Fs`] seam's raw
/// capabilities on string keys. Rootless: keys are plain path strings
/// (absolute, or relative to the process CWD). THE STATELESS-MEDIA
/// LAW: a lane composing a reader and a depot passes TWO instances (a
/// second `Disk` IS the same medium). `list` reports the UNFOLLOWED
/// entry type (`DirEntry::file_type` — a symlink to a dir is not a
/// dir; the walk never descends links); `write` is atomic by contract
/// (tmp sibling, then ONE rename) and grows the key's parent dirs as
/// it needs them (the seam has no separate mkdir door); `remove_dir`
/// is std — EMPTY-only, recursive eviction is the depot's composition.
#[derive(Clone, Debug, Default)]
pub struct Disk;

impl Disk {
    /// The rootless medium — keys are plain path strings.
    pub fn new() -> Disk {
        Disk
    }
}

impl rut_driver::Fs for Disk {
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
            let ft = entry.file_type()?;
            let stat = if ft.is_symlink() {
                rut_driver::Stat::symlink(name)
            } else {
                rut_driver::Stat::new(name, ft.is_dir())
            };
            out.push(stat);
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
