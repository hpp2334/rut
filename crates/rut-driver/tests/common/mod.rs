//! The url-dep tests' shared harness: the closed-world fixture depot
//! (the ex-`Table` — a primed [`rut_native::MemDepot`]: one pinned row
//! per fixture url, the sha AS THE LOCK SPELLS IT — a different sha
//! misses, the pin gate by construction), the load helper over the
//! editor's dep-walk doors, and the PACK helpers over the driver's
//! [`Packer`](rut_driver::Packer) — the pack shapes the lanes' tests
//! spell (`pack_bin`/`pack_zip`/`pack_opts`, plus the depot-priming
//! sugar `pack_bin_primed`/`pack_zip_primed`). The layer split under
//! test everywhere it is used: the CALL SITE primes HOW the depot
//! holds bytes (here: the committed fixture bytes), the PACKER owns
//! WHAT they are — the pin is lock law, vouched at the depot door on
//! every load.

// Each test binary compiles this module separately — a helper another
// binary uses looks dead here.
#![allow(dead_code)]

pub mod memfs;

use std::collections::BTreeMap;
use std::path::Path;

use rut_driver::{Depot, PackError};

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
            sha256: rut_driver::EntryMeta::sha256_of(bytes),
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

impl From<&BTreeMap<String, Vec<u8>>> for Table {
    fn from(map: &BTreeMap<String, Vec<u8>>) -> Self {
        Table(map.clone())
    }
}

/// The empty closed world — the dep-free lanes' depot.
pub fn empty() -> rut_native::MemDepot {
    rut_native::MemDepot::new()
}

/// The packer's head over the two seams — the test's own fs instance
/// and the handed-in depot (the STATELESS-MEDIA law: the reader and
/// the depot are separate instances; the depot may borrow nothing).
pub(crate) fn packer<'a>(
    fs: &'a rut_native::Disk,
    depot: &'a dyn Depot,
) -> rut_driver::PackerBuilder<'a> {
    rut_driver::Packer::builder(fs, depot)
}

/// The plain BIN pack — the directory packed as a `.rutbundle` over
/// `depot` (a url miss is the loud install-first refusal).
pub fn pack_bin(dir: &Path, depot: &dyn Depot) -> Result<Vec<u8>, PackError> {
    let fs = rut_native::Disk::new();
    packer(&fs, depot)
        .mode(rut_driver::PackMode::Bin)
        .build()
        .pack(&dir.to_string_lossy())
        .map(|p| p.bytes().to_vec())
}

/// The plain SOURCE-ZIP pack — the directory packed as the rewritten
/// source zip over `depot`.
pub fn pack_zip(dir: &Path, depot: &dyn Depot) -> Result<Vec<u8>, PackError> {
    let fs = rut_native::Disk::new();
    packer(&fs, depot)
        .build()
        .pack(&dir.to_string_lossy())
        .map(|p| p.bytes().to_vec())
}

/// The BIN pack with the strip knob spelled (the pair: bytes +
/// sidecar).
pub fn pack_opts(
    dir: &Path,
    depot: &dyn Depot,
    strip: bool,
) -> Result<(Vec<u8>, Option<Vec<u8>>), PackError> {
    let fs = rut_native::Disk::new();
    packer(&fs, depot)
        .mode(rut_driver::PackMode::Bin)
        .strip(strip)
        .build()
        .pack(&dir.to_string_lossy())
        .map(|p| (p.bytes().to_vec(), p.symtab().map(|s| s.to_vec())))
}

/// The BIN pack over a depot PRIMED from a bytes map — depot-priming
/// sugar (the pack lane itself takes only a depot; the bytes-injection
/// seam died with the packer's homecoming). The map's rows prime the
/// closed world, then the plain pack runs.
pub fn pack_bin_primed(dir: &Path, map: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>, PackError> {
    pack_bin(dir, &Table::from(map).depot())
}

/// The SOURCE-ZIP pack over a depot primed from a bytes map (the same
/// sugar, zip flavor).
pub fn pack_zip_primed(dir: &Path, map: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>, PackError> {
    pack_zip(dir, &Table::from(map).depot())
}

/// The staged tree a dep artifact rides: a source zip's entries via
/// the driver's pure reader (CRC, grammar, zip64 all enforced), a
/// bundle's entries via the container codec.
pub fn tree_of(url: &str, bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    match rut_native::cache_ext(url) {
        ".zip" => rut_driver::bundle::read_srczip(bytes).expect("unzip the source zip"),
        _ => rut_driver::bundle::parse_bundle(bytes).expect("parse the bundle"),
    }
}

/// The load lane: the fixture dir's whole closure packed (Source mode
/// — the no-compile staging, the root's `[dev-deps]` staged with it)
/// and parsed back as the program value; url rows served by `depot` —
/// a miss is RECORDED on the pack's answer, the program loads partial.
pub fn load(
    dir: &Path,
    depot: &dyn rut_driver::Depot,
) -> Result<rut_driver::Bundle, rut_driver::RunError> {
    load_packed(dir, depot).map(|(program, _)| program)
}

/// The same lane WITH the walk's recorded url-dep miss ledger — the
/// source lane hands the rows to its door (the editor).
pub fn load_packed(
    dir: &Path,
    depot: &dyn rut_driver::Depot,
) -> Result<(rut_driver::Bundle, Vec<rut_driver::MissingDep>), rut_driver::RunError> {
    let fs = rut_native::Disk::new();
    let key = dir.to_string_lossy().into_owned();
    let packed = rut_driver::Packer::builder(&fs, depot)
        .mode(rut_driver::PackMode::Source)
        .build()
        .pack(&key)
        .map_err(|e| rut_driver::RunError::law(e.to_string()))?;
    let missing = packed.missing().to_vec();
    let program = rut_driver::Bundle::parse_srczip(packed.bytes())?;
    Ok((program, missing))
}

/// The two-shape load: a module directory packed + parsed over
/// `depot`, a `.rutbundle` decoded (bundles are closed — the depot
/// never enters). A loose file is neither shape: the loud refusal.
pub fn load_path(
    path: &Path,
    depot: &dyn rut_driver::Depot,
) -> Result<rut_driver::Bundle, rut_driver::RunError> {
    if path.is_dir() {
        return load(path, depot);
    }
    if path.extension().is_some_and(|e| e == "rutbundle") {
        let bytes = std::fs::read(path).map_err(|e| {
            rut_driver::RunError::law(format!("cannot read {}: {e}", path.display()))
        })?;
        return rut_driver::Bundle::parse(&bytes);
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

/// The program pkg whose mount key spells `name` — a bare root or an
/// identity-keyed group (`name@fp16`); single-instance worlds only.
#[allow(dead_code)]
pub fn pkg_named<'a>(program: &'a rut_driver::Bundle, name: &str) -> &'a rut_driver::Pkg {
    program
        .pkgs()
        .iter()
        .find(|p| rut_driver::bundle::mount_name(p.name()) == name)
        .unwrap_or_else(|| {
            panic!(
                "no pkg named `{name}` (mounted: {:?})",
                program.pkgs().iter().map(|p| p.name()).collect::<Vec<_>>()
            )
        })
}
