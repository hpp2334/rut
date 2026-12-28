//! The one provider policy home: exact `(package_name, spec_hash)` keys,
//! default WASI catalog grants, explicit preopens, native allowlist and the
//! global browser capability grant set.

use std::path::PathBuf;

use rut_abi::capabilities::Capability;

use crate::{PolicyError, Trap, TrapKind};

#[derive(Clone, Debug)]
struct Preopen {
    package: String,
    spec_hash: u64,
    host_path: PathBuf,
    guest_path: String,
}

#[derive(Clone, Debug)]
struct NativeAllow {
    package: String,
    spec_hash: u64,
    sha256: [u8; 32],
}

#[derive(Clone, Debug)]
pub struct ProviderPolicy {
    wasi_grants: Vec<(String, u64, Capability)>,
    preopens: Vec<Preopen>,
    native_allow: Vec<NativeAllow>,
    browser_grants: Vec<Capability>,
}

impl Default for ProviderPolicy {
    fn default() -> Self {
        ProviderPolicy::new()
    }
}

impl ProviderPolicy {
    /// Default policy (catalog v2): grants `wasi:cli`/`wasi:clocks`/
    /// `wasi:random`/`wasi:http` for `wasi` providers, denies
    /// `wasi:filesystem` until an explicit grant/preopen, denies
    /// `wasi:sockets` until an explicit `grant_wasi_capability`, denies all
    /// `native` providers until `allow_native`, and defaults the global
    /// browser grants to the catalog browser set (console + fetch;
    /// `set_browser_grants(&[])` denies all).
    pub fn new() -> ProviderPolicy {
        ProviderPolicy {
            wasi_grants: Vec::new(),
            preopens: Vec::new(),
            native_allow: Vec::new(),
            browser_grants: vec![Capability::BrowserConsole, Capability::BrowserFetch],
        }
    }

    pub fn grant_wasi_capability(
        &mut self,
        package: &str,
        spec_hash: u64,
        capability: Capability,
    ) -> Result<(), PolicyError> {
        if package.is_empty() {
            return Err(PolicyError("empty package name".into()));
        }
        if !capability.is_wasi() {
            return Err(PolicyError(format!(
                "{} is not a wasi capability",
                capability.name()
            )));
        }
        if !self
            .wasi_grants
            .iter()
            .any(|(p, h, c)| p == package && *h == spec_hash && *c == capability)
        {
            self.wasi_grants
                .push((package.to_owned(), spec_hash, capability));
        }
        Ok(())
    }

    pub fn preopen(
        &mut self,
        package: &str,
        spec_hash: u64,
        host_path: PathBuf,
        guest_path: String,
    ) -> Result<(), PolicyError> {
        if package.is_empty() {
            return Err(PolicyError("empty package name".into()));
        }
        if guest_path.is_empty() {
            return Err(PolicyError("empty guest path".into()));
        }
        self.preopens.push(Preopen {
            package: package.to_owned(),
            spec_hash,
            host_path,
            guest_path,
        });
        Ok(())
    }

    pub fn allow_native(
        &mut self,
        package: &str,
        spec_hash: u64,
        artifact_sha256: [u8; 32],
    ) -> Result<(), PolicyError> {
        if package.is_empty() {
            return Err(PolicyError("empty package name".into()));
        }
        if !self.native_allow.iter().any(|n| {
            n.package == package && n.spec_hash == spec_hash && n.sha256 == artifact_sha256
        }) {
            self.native_allow.push(NativeAllow {
                package: package.to_owned(),
                spec_hash,
                sha256: artifact_sha256,
            });
        }
        Ok(())
    }

    pub fn set_browser_grants(&mut self, grants: &[Capability]) -> Result<(), PolicyError> {
        for &c in grants {
            if !c.is_browser() {
                return Err(PolicyError(format!(
                    "{} is not a browser capability",
                    c.name()
                )));
            }
        }
        self.browser_grants = grants.to_vec();
        Ok(())
    }

    /// Whether a wasi capability is granted to `(package, spec_hash)` under
    /// this policy. Catalog-v2 defaults cover cli/clocks/random/http;
    /// filesystem needs an explicit grant or preopen; sockets need an
    /// explicit grant.
    pub fn wasi_granted(&self, package: &str, spec_hash: u64, capability: Capability) -> bool {
        if !capability.is_wasi() {
            return false;
        }
        let explicit = self
            .wasi_grants
            .iter()
            .any(|(p, h, c)| p == package && *h == spec_hash && *c == capability);
        match capability {
            Capability::WasiCli
            | Capability::WasiClocks
            | Capability::WasiRandom
            | Capability::WasiHttp => true,
            Capability::WasiFilesystem => {
                explicit
                    || self
                        .preopens
                        .iter()
                        .any(|p| p.package == package && p.spec_hash == spec_hash)
            }
            Capability::WasiSockets => explicit,
            Capability::BrowserConsole | Capability::BrowserFetch => false,
        }
    }

    pub fn browser_granted(&self, capability: Capability) -> bool {
        capability.is_browser() && self.browser_grants.contains(&capability)
    }

    pub fn browser_grants(&self) -> &[Capability] {
        &self.browser_grants
    }

    pub fn native_allowed(&self, package: &str, spec_hash: u64, sha256: [u8; 32]) -> bool {
        self.native_allow
            .iter()
            .any(|n| n.package == package && n.spec_hash == spec_hash && n.sha256 == sha256)
    }

    pub fn preopens_for(&self, package: &str, spec_hash: u64) -> Vec<(PathBuf, String)> {
        self.preopens
            .iter()
            .filter(|p| p.package == package && p.spec_hash == spec_hash)
            .map(|p| (p.host_path.clone(), p.guest_path.clone()))
            .collect()
    }

    pub(crate) fn validate_entries(&self, records: &[crate::ProviderRecord]) -> Result<(), Trap> {
        for (pkg, hash, cap) in &self.wasi_grants {
            let found = records.iter().any(|r| {
                r.package_name == *pkg
                    && r.package_hash == *hash
                    && r.kind == rut_abi::provider::ProviderKind::Wasi
            });
            if !found {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    format!(
                        "policy grant {} for unknown package {pkg} spec {hash:016x}",
                        cap.name()
                    ),
                ));
            }
        }
        for p in &self.preopens {
            let found = records.iter().any(|r| {
                r.package_name == p.package
                    && r.package_hash == p.spec_hash
                    && r.kind == rut_abi::provider::ProviderKind::Wasi
            });
            if !found {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    format!(
                        "policy preopen for unknown wasi package {} spec {:016x}",
                        p.package, p.spec_hash
                    ),
                ));
            }
        }
        for n in &self.native_allow {
            let found = records.iter().any(|r| {
                r.package_name == n.package
                    && r.package_hash == n.spec_hash
                    && r.kind == rut_abi::provider::ProviderKind::Native
                    && r.artifact_sha256 == n.sha256
            });
            if !found {
                return Err(Trap::new(
                    TrapKind::Invalid,
                    format!(
                        "native allowlist entry for unknown package {} spec {:016x} sha mismatch",
                        n.package, n.spec_hash
                    ),
                ));
            }
        }
        Ok(())
    }
}
