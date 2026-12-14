//! Deps — the manifest/bundle bridge between a rut project's
//! `rut.jsonc` files and the definition index. Everything here is PURE
//! (text/bytes in, values out): the hosts move the bytes, this module
//! reads them — one engine, no JS-side rut parsing.
//!
//! - [`dep_table`] parses one manifest into a [`DepTable`]: the
//!   module's own identity (`name`) plus its dep rows (`deps`,
//!   `dev-deps`), each a `path` directory or a `url` source zip
//!   mounted from the dep store's `unpack/` tree. The pin is NOT the
//!   manifest's business — [`lock_pins`] reads `rut.lock` (the walk
//!   root's ledger) and [`dep_table_pinned`] stamps its rows onto the
//!   url rows. There is no `entries` row and no `host` flag: the
//!   package's root module is `src/mod.rut` (the convention every
//!   lane reads), and host rows are ordinary declarations beside
//!   ordinary source.
//!
//! (The archive unpack lane is GONE from this crate: production mounts
//! the store trees pre-unpacked — `rut install` lays the `unpack/`
//! dirs and the walk mounts directories — so the editor never parses
//! bytes; the source-zip codec is rut-driver's own gated lane. The
//! test-only unpack surface that used to live here was removed with
//! the unit-test tree that pinned it.)

use rut_driver::bundle::manifest::parse_manifest;
use rut_driver::bundle::Manifest;

/// Where a dep row's bytes live: a directory beside the manifest, or a
/// remote source zip pinned by its sha256 (the pin lock-sourced —
/// `rut.lock` at the dep-walk root, never the manifest). The editor
/// mounts the store's `unpack/` tree for a url row — never a cache
/// file; the address is derived at the walk door.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DepSource {
    Path { dir: String },
    Url { url: String, sha256: Option<String> },
}

/// One dep row (`deps` / `dev-deps`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DepRow {
    pub name: String,
    pub source: DepSource,
}

/// One parsed manifest, editor-shaped: the module's own identity plus
/// its dep rows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DepTable {
    /// the manifest's `name` — what a `use` path spells
    pub name: Option<String>,
    /// `deps` — transitively mounted
    pub deps: Vec<DepRow>,
    /// `dev-deps` — mounted only for the pkg's own build/tests
    pub dev_deps: Vec<DepRow>,
}

/// One dep row from a parsed descriptor map. `deps` rows may be path-
/// or url-sourced; `dev-deps` descriptors are path-only by
/// grammar (a url there refused at parse) — the url arm simply never
/// fires for them. Url rows parse UNPINNED: the manifest grammar
/// retired `sha256` (pins live in `rut.lock`) — the pin arrives from
/// `rut.lock` via [`dep_table_pinned`].
fn dep_row(name: &str, desc: &std::collections::BTreeMap<String, String>) -> DepRow {
    let source = match (desc.get("path"), desc.get("url")) {
        (_, Some(url)) => DepSource::Url {
            url: url.clone(),
            sha256: None,
        },
        (Some(dir), _) => DepSource::Path { dir: dir.clone() },
        _ => DepSource::Path { dir: String::new() },
    };
    DepRow {
        name: name.to_string(),
        source,
    }
}

/// Parse one `rut.jsonc` (JSONC: comments + trailing commas legal)
/// into the editor's dep table. A malformed manifest is the error —
/// the faces surface it as a hint, never silent bytes. ONE grammar,
/// every lane — the directory door, the store tree, the source zip's
/// own manifest; the strict-keys law refuses every unknown key (the
/// old wire pair included).
pub fn dep_table(manifest_text: &str) -> Result<DepTable, String> {
    let m: Manifest = parse_manifest(manifest_text).map_err(|e| e.to_string())?;
    dep_table_of(m)
}

/// The url → pin map one `rut.lock` spells — the pin ledger the faces
/// read at the dep-walk root and thread through [`dep_table_pinned`].
/// The lock is the pin's ONLY source (the manifest grammar retired
/// `sha256`); the map is keyed by url because that is the identity the
/// CLI's install writes rows under (one lock pins the whole closure,
/// nested path-dep url rows included). Malformed text is the error —
/// the caller (the server walk) surfaces it as a hint, never silent
/// pins.
pub fn lock_pins(lock_text: &str) -> Result<std::collections::BTreeMap<String, String>, String> {
    let lock = rut_driver::parse_lock(lock_text).map_err(|e| e.to_string())?;
    Ok(lock
        .deps()
        .iter()
        .map(|r| (r.url.clone(), r.sha256.clone()))
        .collect())
}

/// [`dep_table`] with the dep-walk root's `rut.lock` applied: every url
/// row the lock pins answers `sha256: Some(pin)`; a url with no lock
/// row stays `None` — the walk refuses it with the install recipe
/// (the editor's mirror of the loader's `Unpinned` law).
pub fn dep_table_pinned(
    manifest_text: &str,
    pins: &std::collections::BTreeMap<String, String>,
) -> Result<DepTable, String> {
    stamp_pins(dep_table(manifest_text)?, pins)
}

/// the pin ledger's stamp: every url row the lock pins answers
/// `sha256: Some(pin)`; a url with no lock row stays `None`.
fn stamp_pins(
    mut t: DepTable,
    pins: &std::collections::BTreeMap<String, String>,
) -> Result<DepTable, String> {
    for row in t.deps.iter_mut().chain(t.dev_deps.iter_mut()) {
        if let DepSource::Url { url, sha256, .. } = &mut row.source {
            *sha256 = pins.get(url).cloned();
        }
    }
    Ok(t)
}

fn dep_table_of(m: Manifest) -> Result<DepTable, String> {
    let rows =
        |table: &std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>| {
            table
                .iter()
                .map(|(name, desc)| dep_row(name, desc))
                .collect()
        };
    Ok(DepTable {
        name: m.name,
        deps: rows(&m.deps),
        dev_deps: rows(&m.dev_deps),
    })
}

// (the minted manifest-const rows are gone — the retired `consts`
// table refuses at parse; the surface `pub const` is the one spelling)
