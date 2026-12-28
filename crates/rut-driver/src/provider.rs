//! Driver-side provider records: the manifest-declared artifact files that
//! ride a package's source tree. `StagedPkg` stays source+manifest-only —
//! provider bytes are driver data keyed by exact package `Spec`.

use rut_abi::provider::ProviderKind;

/// One package-relative provider artifact file (path + bytes) supplied for
/// a hand-built package or read from a source tree/zip. Paths are validated
/// against the package manifest's `host.providers` rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderFileRecord {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// One compiled provider target, exposed for host policy authoring
/// (`ProviderPolicy::allow_native` / grants). Carries the exact package
/// identity hash and artifact sha256.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderTarget {
    pub package_name: String,
    pub package_hash: u64,
    pub kind: ProviderKind,
    pub target: String,
    pub artifact_path: String,
    pub artifact_sha256: [u8; 32],
}
