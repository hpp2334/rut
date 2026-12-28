//! The package door — a source zip as a library member folded into a run by
//! `SessionBuilder::package`. Provider artifacts travel inside the zip
//! (`Bundle::parse` validates and records them by exact package `Spec`); no
//! static host-body half exists.

use super::RunError;
use crate::program::Bundle;

/// A source package as an embedder hands it over: the packed source zip.
/// A package is always a LIBRARY mount and never claims the entrypoint.
pub struct Package {
    /// the source zip: the bytes `rut pack <dir>` answers — the package's
    /// whole closure rides inside (a zip is closed)
    pub zip: &'static [u8],
}

impl Package {
    /// source alone: the zip
    pub const fn source(zip: &'static [u8]) -> Package {
        Package { zip }
    }

    /// the source through the one load door (a ROOTED bundle — its root is
    /// the package; a run mounts the members, never the root)
    pub fn bundle(&self) -> Result<Bundle, RunError> {
        Bundle::parse(self.zip)
    }
}
