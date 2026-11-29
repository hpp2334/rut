//! The toolchain-tree lane — the mount-only walk over the real
//! filesystem. The Packer ([`rut_driver::Packer::pack`]) is a
//! directory's one DOOR to the wire (pack + parse); what stays here is
//! the OFFER lane the hosts and tests ride — the walked pkgs for
//! someone else's program (a mount-only yield: source and host bodies,
//! no compile, no emission — exactly the shape a hand-mounted world
//! composes against). It rides the driver's interim walk doors
//! (`read_lock` / `World::new` / `walk_dir` / `into_loaded`), which
//! stay `pub` until THIS lane's riders (the fixture/tree sites across
//! the workspace tests) switch to the Packer — the same seal that
//! closes over the editor hosts' manifest lanes (their Packer switch).

use std::path::PathBuf;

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

/// The closed-world offer lane: a package directory — and, recursively,
/// its `[deps]` — walked as pkgs for someone else's program over an
/// empty [`MemDepot`] (url rows are the loud install-first refusal —
/// these tree/fixture dirs carry `path` rows only). The yield is
/// MOUNT-ONLY (source and host bodies, no compile, no emission — the
/// driver's interim walk doors, `read_lock`/`World::new`/`walk_dir`/
/// `into_loaded`, sealed when the lane's riders switch to the Packer);
/// the root's `[dev-deps]` mounts too (pass 2 is root-only). The root
/// is [`Walk::root`]; mount every pkg to a run with `RutRun::new()
/// .mount(..)`.
pub fn dir_pkgs(dir: &std::path::Path) -> Result<Walk, RunError> {
    let fs = Disk::new();
    let key = dir.to_string_lossy().into_owned();
    let lock = rut_driver::pack::read_lock(&fs, &key)?;
    let depot = MemDepot::new();
    let mut world = rut_driver::pack::World::new(&depot);
    let name = rut_driver::pack::walk_dir(&mut world, &fs, &key, &lock)?;
    Ok(world.into_loaded(name))
}
