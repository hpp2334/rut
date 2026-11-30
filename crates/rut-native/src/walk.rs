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

use rut_driver::RunError;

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

/// One toolchain-tree package as a program pkg — `rut/<name>`. The
/// hosts' offer for the engine-adjacent surfaces (`calc`, …). A
/// package whose `[deps]` pull MORE pkgs into the walk is refused:
/// offer the whole closure instead ([`dir_pkgs`] over the same
/// directory), never a silently-truncated world.
pub fn tree_pkg(name: &str) -> Result<rut_driver::Pkg, RunError> {
    let program = dir_pkgs(&tree_dir().join(name))?;
    let mut pkgs = program.pkgs().iter();
    let first = pkgs
        .next()
        .ok_or_else(|| RunError::law(format!("rut/{name} stages an empty closure")))?;
    if pkgs.next().is_some() {
        return Err(RunError::law(format!(
            "rut/{name} walks to a closure ({} pkgs) — offer the whole yield (`dir_pkgs`), \
             not a single pkg",
            program.pkgs().len()
        )));
    }
    Ok(first.clone())
}

/// The closed-world offer lane: a package directory — and, recursively,
/// its `[deps]` — walked as program pkgs for someone else's program
/// over an empty [`MemDepot`] (url rows are the loud install-first
/// refusal — these tree/fixture dirs carry `path` rows only). The law's
/// own shape: the Source-mode pack stages the closure WITHOUT
/// compiling (sources, manifest rows, the rewritten dep groups), and
/// [`rut_driver::Bundle::parse_srczip`] answers the program value —
/// source bodies, mount-only semantics. `Bundle::root` names the root
/// pkg; fold `program.pkgs()` into a `Bundle::builder()` to compose.
pub fn dir_pkgs(dir: &std::path::Path) -> Result<rut_driver::Bundle, RunError> {
    let fs = Disk::new();
    let key = dir.to_string_lossy().into_owned();
    let depot = MemDepot::new();
    let packed = rut_driver::Packer::builder(&fs, &depot)
        .mode(rut_driver::PackMode::Source)
        .build()
        .pack(&key)
        .map_err(|e| RunError::law(e.to_string()))?;
    rut_driver::Bundle::parse_srczip(packed.bytes())
}
