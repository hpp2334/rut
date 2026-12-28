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

/// One compiled rust host provider target: a manifest `kind: "rust"`
/// declaration with the package's exact `Spec` identity and the count of
/// compiled host-row demands the in-process Rust provider must supply.
/// Carries no artifact path or sha256.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RustProviderTarget {
    pub package_name: String,
    pub package_hash: u64,
    pub row_count: u32,
}
