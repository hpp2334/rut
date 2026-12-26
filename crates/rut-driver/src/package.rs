//! The package door — the whole public surface of a package's crate
//! (a row that declares host rows, `pkgs/<name>/host`): BOTH halves
//! (the source zip and the bodies of the package's own host rows) as
//! ONE open input record, folded into a run by `SessionBuilder::package`
//! (the run module's compose law).

use super::RunError;
use crate::program::Bundle;

/// A package as its crate hands it over — BOTH halves, an open input
/// record (like [`rut_compiler::StagedPkg`], not a capsule: many
/// construction sites, no invariant).
pub struct Package {
    /// the source zip: the bytes `rut pack pkgs/<name>/rut` answers — the
    /// package's whole closure rides inside (a zip is closed)
    pub zip: &'static [u8],
    /// the bodies of the host rows the package's OWN source declares — one
    /// `HostPkg` per registration scope; empty when the embedder offers
    /// source alone
    pub hosts: Vec<rut_vm::HostPkg>,
}

impl Package {
    /// source alone: the zip, no bodies
    pub const fn source(zip: &'static [u8]) -> Package {
        Package {
            zip,
            hosts: Vec::new(),
        }
    }

    /// a package with host rows: the zip and the bodies binding them
    pub fn with_hosts(zip: &'static [u8], hosts: Vec<rut_vm::HostPkg>) -> Package {
        Package { zip, hosts }
    }

    /// the source half through the one load door (a ROOTED bundle — its root
    /// is the package; a run mounts the members, never the root)
    pub fn bundle(&self) -> Result<Bundle, RunError> {
        Bundle::parse(self.zip)
    }
}
