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
/// never fetches). The bytes `rut publish` uploads and every embedded
/// package zip is made of — a package crate's, a host's
/// ([`embed_zip`]).
pub fn pack_dir(dir: &std::path::Path) -> Result<Vec<u8>, RunError> {
    let fs = Disk::new();
    let root = crate::resolve_cwd(dir)
        .map_err(|e| RunError::law(format!("cannot resolve {}: {e}", dir.display())))?;
    let depot = MemDepot::new();
    let packed = rut_driver::Packer::builder(&fs, &depot)
        .build()
        .pack(&root)
        .map_err(|e| RunError::law(e.to_string()))?;
    Ok(packed.bytes().to_vec())
}

/// A build script's embed door — [`pack_dir`] written to
/// `$OUT_DIR/<name>.zip`, with `cargo:rerun-if-changed` armed on `dir`
/// (a directory is scanned recursively, so the embed rebuilds when the
/// source moves). The lane every embedded package zip rides: a package
/// crate's own `build.rs` (`embed_zip(Path::new("../rut"), "pkg")`) and
/// a host's build script for the pure-rut packages it offers without a
/// walk. The lib reads it back with
/// `include_bytes!(concat!(env!("OUT_DIR"), "/<name>.zip"))`. Panics like
/// every build script on a pack that fails; `name` is one path segment.
pub fn embed_zip(dir: &std::path::Path, name: &str) {
    assert!(
        !name.is_empty() && !name.contains(['/', '\\']),
        "embed_zip: `{name}` is not a path segment"
    );
    println!("cargo:rerun-if-changed={}", dir.display());
    let bytes = pack_dir(dir).unwrap_or_else(|e| panic!("pack {}: {e}", dir.display()));
    let out = std::path::PathBuf::from(
        std::env::var_os("OUT_DIR").expect("OUT_DIR — embed_zip is a build-script door"),
    )
    .join(format!("{name}.zip"));
    std::fs::write(&out, bytes).unwrap_or_else(|e| panic!("write {}: {e}", out.display()));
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
