//! The minimal package key: a package's validated bare name and the
//! fingerprint of the files it rides. Parsing/validation of names and
//! identity strings lives in the package model (`rut-driver`'s
//! `package::identity`); the compiler only compares and renders keys.

/// A package key — the session's address of one loaded package: its
/// validated name and its content fingerprint.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Spec {
    /// the bare package name — the spelling a `use` head can write
    pkg: Box<str>,
    /// the package's fingerprint: the first 8 bytes of the sha256 over
    /// the riding set, as a number
    hash: u64,
}

impl Spec {
    /// Build a package key from an already-validated package name and its
    /// fingerprint. The package model owns validation before this call.
    pub fn new(pkg: &str, hash: u64) -> Spec {
        Spec {
            pkg: pkg.into(),
            hash,
        }
    }

    /// The bare half.
    pub fn pkg(&self) -> &str {
        &self.pkg
    }

    /// The package fingerprint (the numeric half of the key).
    pub fn hash(&self) -> u64 {
        self.hash
    }
}

impl std::fmt::Display for Spec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}@{:016x}", self.pkg, self.hash)
    }
}
