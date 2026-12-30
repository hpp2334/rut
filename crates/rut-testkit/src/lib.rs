//! Dev-only test support: a scratch directory that dies with the test, the
//! one-packer source-zip door, and the committed fixture-package/provider
//! seam (`tests/data/provider-fixtures/<pkg>/`).

use std::path::{Path, PathBuf};

#[cfg(feature = "disk-cache")]
mod disk_cache;
#[cfg(feature = "disk-cache")]
pub use disk_cache::DiskModuleCache;

/// A test's scratch directory. It dies with the guard — on pass, on
/// panic, on early return.
pub struct Scratch {
    path: PathBuf,
}

impl Scratch {
    /// A new empty directory under the temp root:
    /// `rut-{tag}-{pid}-{n}` — `n` from a process-wide counter, so two
    /// guards in one test never share a directory.
    ///
    /// A tag is one path segment: a `/` (or `\`) is flattened to `-`
    /// before the join, so the scratch is always ONE flat directory
    /// directly under the root — the guard owns its path's shape, never
    /// the call site.
    pub fn new(tag: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tag = tag.replace(['/', '\\'], "-");
        let path = temp_root().join(format!("rut-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|e| panic!("rut-testkit: create {}: {e}", path.display()));
        Scratch { path }
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// The temp root — the one door a test reads it through. A test that
/// asserts nothing leaked lists it.
pub fn temp_root() -> PathBuf {
    std::env::temp_dir()
}

/// A repo package's source zip — the ONE packer (`rut_native::pack_dir`)
/// over `pkgs/<name>/rut`: the bytes `rut pack` answers, what `rut
/// publish` uploads, and exactly what a package crate embeds.
pub fn package_zip(name: &str) -> Vec<u8> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../pkgs")
        .join(name)
        .join("rut");
    rut_native::pack_dir(&dir)
        .unwrap_or_else(|e| panic!("rut-testkit: pack {}: {e}", dir.display()))
}

/// The fixture-provider seam root: `tests/data/provider-fixtures/<pkg>/`.
pub fn fixture_package_dir(pkg: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/provider-fixtures")
        .join(pkg)
}

/// One committed fixture package as a `Bundle` (manifest + `src/**` +
/// declared provider artifacts), through the one packer/reader.
pub fn fixture_package(pkg: &str) -> rut_driver::Bundle {
    let dir = fixture_package_dir(pkg);
    let bytes = rut_native::pack_dir(&dir)
        .unwrap_or_else(|e| panic!("rut-testkit: pack fixture {}: {e}", dir.display()));
    rut_driver::Bundle::parse(&bytes)
        .unwrap_or_else(|e| panic!("rut-testkit: parse fixture {pkg}: {e}"))
}

/// A host `ProviderPolicy` allowing every native provider target declared
/// by the named fixture package (WASI-default grants stay in `new()`). The
/// exact package `Spec` hash and artifact sha256 are derived from the
/// committed fixture package bytes.
pub fn fixture_policy(pkg: &str) -> rut_host::ProviderPolicy {
    let bundle = fixture_package(pkg);
    let mut policy = rut_host::ProviderPolicy::new();
    for entry in bundle.pkgs() {
        for decl in &entry.manifest().host.providers {
            if decl.kind != rut_driver::ProviderKind::Native {
                continue;
            }
            let Some(file) = entry.providers().iter().find(|f| f.path == decl.artifact) else {
                continue;
            };
            let sha = rut_host::sha256(&file.bytes);
            policy
                .allow_native(entry.name(), entry.spec().hash(), sha)
                .unwrap_or_else(|e| panic!("rut-testkit: fixture_policy({pkg}): {e}"));
        }
    }
    policy
}
