//! The offer lane — the mount-only walk over the real filesystem. The
//! Packer ([`rut_driver::Packer::pack`]) is a directory's one DOOR to
//! the wire (pack + parse); what stays here is the OFFER lane the
//! hosts and tests ride — the walked pkgs for someone else's program
//! (a mount-only yield: source pkgs, no compile, no emission — exactly
//! the shape a hand-mounted world composes against). [`pack_dir`] and
//! [`dir_pkgs`] ride that Packer — the source pack stages the closure
//! without compiling, and [`rut_driver::Bundle::parse`] answers the
//! program value.

use rut_driver::RunError;

use crate::mem_depot::MemDepot;
use crate::source::Disk;

/// A package directory's SOURCE ZIP bytes — the one packer over the
/// real filesystem and an empty [`MemDepot`] (`path` rows resolve from
/// disk; a `url` row is the loud install-first refusal — this lane
/// never fetches). The bytes a package crate embeds and `rut publish`
/// uploads.
pub fn pack_dir(dir: &std::path::Path) -> Result<Vec<u8>, RunError> {
    let fs = Disk::new();
    let key = dir.to_string_lossy().into_owned();
    let depot = MemDepot::new();
    let packed = rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&key)
        .map_err(|e| RunError::law(e.to_string()))?;
    Ok(packed.bytes().to_vec())
}

/// The closed-world offer lane: a package directory — and, recursively,
/// its `[deps]` — walked as program pkgs for someone else's program
/// over an empty [`MemDepot`] (url rows are the loud install-first
/// refusal — these tree/fixture dirs carry `path` rows only). The law's
/// own shape: the source pack stages the closure WITHOUT compiling
/// (sources, manifest rows, the rewritten dep groups), and
/// [`rut_driver::Bundle::parse`] answers the program value —
/// source bodies, mount-only semantics. `Bundle::root_spec` names the root
/// package; fold `program.pkgs()` into a `Bundle::builder()` to compose.
pub fn dir_pkgs(dir: &std::path::Path) -> Result<rut_driver::Bundle, RunError> {
    rut_driver::Bundle::parse(&pack_dir(dir)?)
}
