//! The url-dep tests' shared harness: the closed-world fixture depot
//! (the ex-`Table` — a primed [`rut_native::MemDepot`]: one pinned row
//! per fixture url, the sha AS THE LOCK SPELLS IT — a different sha
//! misses, the pin gate by construction) and the load/offer helpers
//! over the driver's moved walk doors. The layer split under test
//! everywhere it is used: the CALL SITE primes HOW the depot holds
//! bytes (here: the committed fixture bytes), the WALK owns WHAT they
//! are — the pin is lock law, vouched at the depot door on every load.

// Each test binary compiles this module separately — a helper another
// binary uses looks dead here.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::Path;

use rut_driver::Depot;

/// Write `<dir>/rut.lock` pinning every url in the table to the
/// sha256 of its fixture bytes — the realistic fixture: the walk
/// vouches through the depot against the lock now, and a project that
/// fetches is a project that installed.
pub fn write_lock(dir: &Path, table: &BTreeMap<String, Vec<u8>>) {
    let rows = table
        .iter()
        .map(|(url, bytes)| rut_driver::LockRow {
            pkg: spec_of(url),
            url: url.clone(),
            sha256: rut_driver::sha256_hex(bytes),
        })
        .collect();
    std::fs::write(
        dir.join("rut.lock"),
        rut_driver::render_lock(&rut_driver::LockFile::from_rows(rows)),
    )
    .unwrap();
}

/// The fixture row's spec: the url's basename sans its artifact
/// extension — the manifest dep key the url-dep fixtures spell (the
/// lock's `pkg` column names the same row).
fn spec_of(url: &str) -> String {
    let base = url.rsplit('/').next().unwrap_or(url);
    match base.rsplit_once('.') {
        Some((stem, _)) => stem.to_string(),
        None => base.to_string(),
    }
}

/// The fixture world: url → bytes, primed into a closed-world depot on
/// demand.
pub struct Table(BTreeMap<String, Vec<u8>>);

impl Table {
    pub fn new() -> Self {
        Table(BTreeMap::new())
    }

    pub fn insert(&mut self, url: &str, bytes: Vec<u8>) {
        self.0.insert(url.to_string(), bytes);
    }

    /// The closed world over the fixture bytes: one pinned row per
    /// url — the NAME the lock's own derivation spells (the basename
    /// sans its artifact extension: the `pkg` column [`write_lock`]
    /// writes, the manifest dep key the fixtures use), the sha the
    /// put derives (the bytes' hash — the same value the lock pins),
    /// the tree the artifact's staged entries. A different sha misses.
    pub fn depot(&self) -> rut_native::MemDepot {
        let mut depot = rut_native::MemDepot::new();
        for (url, bytes) in &self.0 {
            let name = spec_of(url);
            let tree = tree_of(url, bytes);
            depot
                .put(&name, url, bytes, &tree)
                .expect("prime the depot");
        }
        depot
    }
}

impl From<BTreeMap<String, Vec<u8>>> for Table {
    fn from(map: BTreeMap<String, Vec<u8>>) -> Self {
        Table(map)
    }
}

/// The fixture world's INTERIM fetch face — the async pack lanes still
/// take a bytes fetcher until Phase 4 deletes the bytes seam (their
/// depot priming primes from these same bytes). Dies with the lanes.
impl rut_native::DepRemote for Table {
    fn fetch(
        &self,
        url: &str,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Vec<u8>, rut_native::RemoteError>> + '_>,
    > {
        let r = match self.0.get(url) {
            Some(bytes) => Ok(bytes.clone()),
            None => Err(rut_native::RemoteError::new(format!(
                "no fixture bytes for {url}"
            ))),
        };
        Box::pin(std::future::ready(r))
    }
}

/// The staged tree a dep artifact rides: a source zip's entries via
/// the driver's pure reader (CRC, grammar, zip64 all enforced), a
/// bundle's entries via the container parse — laid verbatim.
pub fn tree_of(url: &str, bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    match rut_native::cache_ext(url) {
        ".zip" => rut_driver::bundle::read_srczip(bytes).expect("unzip the source zip"),
        _ => rut_driver::bundle::Bundle::parse(bytes)
            .expect("parse the bundle")
            .entries()
            .to_vec(),
    }
}

/// The empty closed world — the dep-free lanes' depot.
pub fn empty() -> rut_native::MemDepot {
    rut_native::MemDepot::new()
}

/// The load lane over the moved walk: the fixture dir's whole closure
/// as walked pkgs (root's `[dev-deps]` pass included), url rows
/// served by `depot` — a miss is the walk's loud install-first
/// refusal.
pub fn load(
    dir: &Path,
    depot: &dyn rut_driver::Depot,
) -> Result<rut_driver::Walk, rut_driver::RunError> {
    let fs = rut_native::Disk::new();
    let key = dir.to_string_lossy().into_owned();
    let lock = rut_driver::pack::read_lock(&fs, &key)?;
    let mut world = rut_driver::pack::World::new(depot);
    let root = rut_driver::pack::walk_dir(&mut world, &fs, &key, &lock)?;
    Ok(world.into_loaded(root))
}

/// The offer lane (no dev pass): the fixture dir offered for someone
/// else's program.
pub fn offer(
    dir: &Path,
    depot: &dyn rut_driver::Depot,
) -> Result<rut_driver::Walk, rut_driver::RunError> {
    let fs = rut_native::Disk::new();
    let key = dir.to_string_lossy().into_owned();
    let lock = rut_driver::pack::read_lock(&fs, &key)?;
    let mut world = rut_driver::pack::World::new(depot);
    let root = rut_driver::pack::offer_dir(&mut world, &fs, &key, &lock)?;
    Ok(world.into_loaded(root))
}

/// The two-shape load: a module directory walked over `depot`, a
/// `.rutbundle` decoded and walked (bundles are closed — the depot
/// never enters). A loose file is neither shape: the loud refusal.
pub fn load_path(
    path: &Path,
    depot: &dyn rut_driver::Depot,
) -> Result<rut_driver::Walk, rut_driver::RunError> {
    if path.is_dir() {
        return load(path, depot);
    }
    if path.extension().is_some_and(|e| e == "rutbundle") {
        let bytes = std::fs::read(path).map_err(|e| {
            rut_driver::RunError::law(format!("cannot read {}: {e}", path.display()))
        })?;
        return rut_driver::Bundle::parse(&bytes).and_then(|b| b.walk());
    }
    Err(rut_driver::RunError::law(format!(
        "{} is neither a module directory (no `rut.jsonc`) nor a `.rutbundle`",
        path.display()
    )))
}

/// The archive group a named pkg rode under — `deps/<name>@<fp16>`:
/// tests derive the identity dir from the packed entry names (the fp16
/// is the content's, never a constant here).
#[allow(dead_code)]
pub fn dep_dir(names: &[String], pkg: &str) -> String {
    let comp = names
        .iter()
        .filter_map(|n| {
            let comp = n.strip_prefix("deps/")?.split('/').next()?;
            rut_driver::bundle::parse_identity(comp)
                .filter(|(n, _)| *n == pkg)
                .map(|_| comp.to_string())
        })
        .next()
        .unwrap_or_else(|| panic!("no deps/ group for `{pkg}` in the archive"));
    format!("deps/{comp}")
}

/// The walked pkg whose mount key spells `name` — a bare root or an
/// identity-keyed group (`name@fp16`); single-instance worlds only.
#[allow(dead_code)]
pub fn pkg_named<'a>(loaded: &'a rut_driver::Walk, name: &str) -> &'a rut_driver::Mounted {
    loaded
        .pkgs
        .iter()
        .find(|p| rut_driver::bundle::mount_name(&p.spec) == name)
        .unwrap_or_else(|| {
            panic!(
                "no pkg named `{name}` (mounted: {:?})",
                loaded
                    .pkgs
                    .iter()
                    .map(|p| p.spec.clone())
                    .collect::<Vec<_>>()
            )
        })
}
