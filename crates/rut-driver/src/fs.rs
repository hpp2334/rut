//! WALL 1 · the filesystem seam — the RAW capabilities, STRING keys,
//! std-faithful names. rut-driver holds no filesystem of its own: the
//! walk and the packer read the PROJECT tree through this seam's read
//! half, the dep depot rides both halves, and every key is a
//! `/`-separated string the DRIVER composes. No key math lives on the
//! seam — [`join`]/[`normalize`] (this module's private string math)
//! are the only key algebra in the crate, and no `std::path` ever
//! enters.

/// One directory listing entry: the name plus whether the entry itself
/// is a directory (impls report the UNFOLLOWED type — a symlink to a
/// dir is not a dir; the walk never descends links).
pub struct Stat {
    name: String,
    is_dir: bool,
    is_symlink: bool,
}

impl Stat {
    /// The impl-side constructor — every [`Fs`] impl (native or a
    /// test fake) builds its `list` yield through this door; the
    /// fields stay private (a call site can never poke a record it
    /// did not build). A plain entry is never a symlink.
    pub fn new(name: impl Into<String>, is_dir: bool) -> Stat {
        Stat {
            name: name.into(),
            is_dir,
            is_symlink: false,
        }
    }

    /// The impl-side constructor for a symbolic link — the UNFOLLOWED
    /// type (`is_dir` is false for every link, even one to a dir).
    pub fn symlink(name: impl Into<String>) -> Stat {
        Stat {
            name: name.into(),
            is_dir: false,
            is_symlink: true,
        }
    }

    /// the entry's own name (one segment, dot entries already skipped)
    pub fn name(&self) -> &str {
        &self.name
    }

    /// whether the entry itself is a directory (the UNFOLLOWED type)
    pub fn is_dir(&self) -> bool {
        self.is_dir
    }

    /// whether the entry itself is a symbolic link (the UNFOLLOWED
    /// type) — the pack refuses a directory link by name
    pub fn is_symlink(&self) -> bool {
        self.is_symlink
    }
}

/// The filesystem seam — the RAW capabilities, STRING keys, std-faithful
/// names. THE RECEIVER LAW: reads take `&self`, mutators take `&mut
/// self` — and that split IS the capability split, at the type level:
/// a `&dyn Fs` can only read/list (exactly what the walk and packer
/// hold), a `&mut dyn Fs` adds the write half (only the dep depot ever
/// holds one). NO interior mutability anywhere — the stateful fake
/// (`MemFs`) is a plain map. `write` is atomic (tmp+rename) by
/// contract; `remove_dir` is EMPTY-only, std semantics — recursive
/// eviction is the DEPOT's composition, not a seam door. Read-only
/// hosts refuse the write half in their impls. NO key math lives
/// here: keys are `/`-separated
/// strings the DRIVER composes (this module's `pub(crate)`
/// `join`/`normalize` — joins are concatenation, the cycle guard's
/// identity is the lexically normalized key).
pub trait Fs {
    /// The bytes at `key`.
    fn read(&self, key: &str) -> Result<Vec<u8>, FsError>;

    /// The entries of the directory at `key`, dot entries skipped.
    fn list(&self, dir: &str) -> Result<Vec<Stat>, FsError>;

    /// Write `bytes` at `key` — atomic (tmp+rename) by contract. The
    /// impl grows the key's parent dirs as the write needs them (the
    /// seam has no separate mkdir door — the write half creates what
    /// it writes through).
    fn write(&mut self, key: &str, bytes: &[u8]) -> Result<(), FsError>;

    /// Move the entry at `from` onto `to` (a file or a whole
    /// directory — std `rename` semantics).
    fn rename(&mut self, from: &str, to: &str) -> Result<(), FsError>;

    /// Remove the file at `key`.
    fn remove_file(&mut self, key: &str) -> Result<(), FsError>;

    /// Remove the EMPTY directory at `key` (std `remove_dir` semantics).
    fn remove_dir(&mut self, key: &str) -> Result<(), FsError>;
}

/// The seam's error — THE ERROR LAW's seam arm: no String-typed
/// Results anywhere in the public surface. `Disk` wraps io via
/// `#[from]`; the read-only refusal and the fakes ride the text arm.
#[derive(Debug, thiserror::Error)]
pub enum FsError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}

/// `<dir>/<rel>` — the key join: concatenation, `/`-separated. The
/// DRIVER's key algebra (`pub(crate)`: the seam's keys are strings,
/// and this is the one place they are composed).
pub(crate) fn join(dir: &str, rel: &str) -> String {
    if rel.starts_with('/') {
        return rel.to_string();
    }
    if dir.ends_with('/') {
        return format!("{dir}{rel}");
    }
    format!("{dir}/{rel}")
}

/// The lexically normalized key — `.`/`..` segments collapsed (the
/// cycle guard's identity: joins are concatenation, so the guard
/// compares this shape, never a host-resolved alias).
// dead until the walk moves in (Phase 3) — the contract pins the key
// math here from birth
#[allow(dead_code)] // the walk's cycle-guard identity — consumed in Phase 3
pub(crate) fn normalize(key: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    for seg in key.split('/') {
        match seg {
            "." => {}
            ".." => {
                out.pop();
            }
            s => out.push(s),
        }
    }
    out.join("/")
}
