//! The toolchain-tree lane — the offer door over the driver's moved
//! walk. The directory walk itself lives in `rut_driver::pack` (the
//! packer's discovery engine); what stays here is the OFFER lane the
//! hosts and tests ride until the packer lands (Phase 4), and the
//! tree helpers.

use std::path::PathBuf;

use rut_driver::pack::{offer_dir, read_lock, World};
use rut_driver::{Mounted, RunError, Walk};

use crate::mem_depot::MemDepot;
use crate::source::Disk;

/// The toolchain tree's `rut/` directory — the standard packages' home
/// (`calc`, `futures`, `pouch`, …), found relative to this crate (the
/// same math the old driver-side constructors used).
pub fn tree_dir() -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../rut")
        .canonicalize()
        .expect("the toolchain tree's rut/ dir")
}

/// One toolchain-tree package as a walked pkg — `rut/<name>`. The
/// hosts' offer for the engine-adjacent surfaces (`calc`, …). A
/// package whose `[deps]` pull MORE pkgs into the walk is refused:
/// offer the whole closure instead (`dir_pkgs` over the same
/// directory), never a silently-truncated world.
pub fn tree_pkg(name: &str) -> Result<Mounted, RunError> {
    let loaded = dir_pkgs(&tree_dir().join(name))?;
    match loaded.pkgs.len() {
        1 => Ok(loaded.pkgs.into_iter().next().unwrap()),
        n => Err(RunError::law(format!(
            "rut/{name} walks to {n} pkgs (its `[deps]` pull a closure) — offer the walk's \
             whole yield (`dir_pkgs`), not a single pkg"
        ))),
    }
}

/// The OFFER lane: a package directory — and, recursively, its
/// `[deps]` — walked for someone else's program (no dev pass). The
/// root is [`Walk::root`]; mount every pkg to a run with
/// `RutRun::new().mount(..)`. Url rows ride the closed world: the
/// root's `rut.lock` is read from disk and any url row resolves
/// through the EMPTY depot — the loud install-first refusal, never a
/// network call. INTERIM: the toolchain-tree/fixture consumers ride it
/// until the packer lands (Phase 4); `tree_pkg` composes this.
pub fn dir_pkgs(dir: &std::path::Path) -> Result<Walk, RunError> {
    let fs = Disk::new();
    let key = dir.to_string_lossy().into_owned();
    let lock = read_lock(&fs, &key)?;
    let depot = MemDepot::new();
    let mut world = World::new(&depot);
    let name = offer_dir(&mut world, &fs, &key, &lock)?;
    Ok(world.into_loaded(name))
}
