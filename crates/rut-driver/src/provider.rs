//! Driver-side provider targets: the compiled provider records exposed for
//! host policy authoring and rust-provider registration. `StagedPkg` stays
//! source+manifest-only — provider bytes are driver data keyed by exact
//! package `Spec` (`ProviderFileRecord` lives in `package::provider_files`).

use rut_abi::provider::ProviderKind;

/// One compiled provider target, exposed for host policy authoring
/// (`ProviderPolicy` grants and preopens). Carries the exact package
/// identity hash and artifact sha256; the artifact kinds are `wasi` and
/// `web-wasm` only.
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
