//! Deps — the manifest/bundle bridge between a rut project's
//! `rut.jsonc` files and the definition index. Everything here is PURE
//! (text/bytes in, values out): the hosts move the bytes, this module
//! reads them — one engine, no JS-side rut parsing.
//!
//! - [`dep_table`] parses one manifest into a [`DepTable`]: the
//!   module's own identity (`name`) plus its dep rows (`deps`,
//!   `dev-deps`), each a `path` directory or a `url` source zip
//!   mounted from the dep store's `unpack/` tree. Registry `version`
//!   descriptors resolve to the locked exact-version URL through
//!   [`lock_pins`]'s ledger (the walk root's `rut.lock`) and
//!   [`dep_table_pinned`] stamps its rows onto the url rows. There is no `entries` row and no `host` flag: the
//!   package's root module is `src/index.rut` (the convention every
//!   lane reads), and host rows are ordinary declarations beside
//!   ordinary source.
//!
//! (The archive unpack lane is GONE from this crate: production mounts
//! the store trees pre-unpacked — `rut install` lays the `unpack/`
//! dirs and the walk mounts directories — so the editor never parses
//! bytes; the source-zip codec is rut-driver's own gated lane. The
//! test-only unpack surface that used to live here was removed with
//! the test suite that pinned it.)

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
    /// the manifest's `name` — what an import's bare specifier spells
    pub name: Option<String>,
    /// `deps` — transitively mounted
    pub deps: Vec<DepRow>,
    /// `dev-deps` — mounted only for the pkg's own build/tests
    pub dev_deps: Vec<DepRow>,
}

/// The lock ledger the editor's manifest bridge stamps: the url → pin
/// map plus the full v2 rows (registry rows carry exact versions and
/// canonical URLs).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LockLedger {
    pub by_url: std::collections::BTreeMap<String, String>,
    pub rows: Vec<rut_driver::LockRow>,
}

impl LockLedger {
    pub fn len(&self) -> usize {
        self.by_url.len()
    }

    /// The highest satisfying locked registry row for a manifest row:
    /// same package key, exact version satisfying the request, pinned
    /// URL belonging to the manifest's declared origin.
    fn find_registry(
        &self,
        spec: &str,
        registry: &str,
        request: &str,
    ) -> Option<&rut_driver::LockRow> {
        self.rows
            .iter()
            .filter(|row| {
                row.pkg == spec
                    && row.version.as_deref().is_some_and(|version| {
                        rut_driver::bundle::version_satisfies(request, version)
                            && rut_driver::bundle::url_origin(&row.url) == Some(registry)
                    })
            })
            .max_by_key(|row| {
                row.version
                    .as_deref()
                    .map(|v| {
                        let mut parts = v.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
                        (
                            parts.next().unwrap_or(0),
                            parts.next().unwrap_or(0),
                            parts.next().unwrap_or(0),
                        )
                    })
                    .unwrap_or((0, 0, 0))
            })
    }
}

/// One dep row from a parsed descriptor map. `deps` rows may be path-,
/// url-, or registry-version-sourced; `dev-deps` descriptors are
/// path-only by grammar — the other arms never fire for them. A
/// registry row resolves through the lock ledger to the exact-version
/// url + pin; without a matching lock row it surfaces the metadata
/// endpoint unpinned (the walk's honest `rut install` hint).
fn dep_row(
    name: &str,
    desc: &std::collections::BTreeMap<String, String>,
    registry: Option<&str>,
    ledger: Option<&LockLedger>,
) -> DepRow {
    let source = if let Some(request) = desc.get("version") {
        let origin = registry.unwrap_or("");
        let row = ledger.and_then(|l| l.find_registry(name, origin, request));
        match row {
            Some(row) => DepSource::Url {
                url: row.url.clone(),
                sha256: Some(row.sha256.clone()),
            },
            None => DepSource::Url {
                url: format!("{origin}/api/v1/packages/{name}/versions/{request}"),
                sha256: None,
            },
        }
    } else {
        match (desc.get("path"), desc.get("url")) {
            (_, Some(url)) => DepSource::Url {
                url: url.clone(),
                sha256: None,
            },
            (Some(dir), _) => DepSource::Path { dir: dir.clone() },
            _ => DepSource::Path { dir: String::new() },
        }
    };
    DepRow {
        name: name.to_string(),
        source,
    }
}

/// Parse one `rut.jsonc` (JSONC: comments + trailing commas legal)
/// into the editor's dep table without a lock ledger (a registry row
/// surfaces its metadata endpoint unpinned). ONE grammar, every lane —
/// the directory door, the store tree, the source zip's own manifest.
#[allow(dead_code)] // the unlocked parse lane; the server threads the ledger
pub fn dep_table(manifest_text: &str) -> Result<DepTable, String> {
    let m: Manifest = parse_manifest(manifest_text).map_err(|e| e.to_string())?;
    dep_table_of(m, None)
}

/// The url → pin map one `rut.lock` spells — the pin ledger the faces
/// read at the dep-walk root and thread through [`dep_table_pinned`].
/// The lock is the pin's ONLY source (the manifest grammar retired
/// `sha256`); the map is keyed by url because that is the identity the
/// CLI's install writes rows under (one lock pins the whole closure,
/// nested path-dep url rows included). Malformed text is the error —
/// the caller (the server walk) surfaces it as a hint, never silent
/// pins.
pub fn lock_pins(lock_text: &str) -> Result<LockLedger, String> {
    let lock = rut_driver::parse_lock(lock_text).map_err(|e| e.to_string())?;
    Ok(LockLedger {
        by_url: lock
            .deps()
            .iter()
            .map(|r| (r.url.clone(), r.sha256.clone()))
            .collect(),
        rows: lock.deps().to_vec(),
    })
}

/// [`dep_table`] with the dep-walk root's `rut.lock` applied: every url
/// row the lock pins answers `sha256: Some(pin)`; a url with no lock
/// row stays `None` — the walk refuses it with the install recipe
/// (the editor's mirror of the loader's `Unpinned` law).
pub fn dep_table_pinned(manifest_text: &str, pins: &LockLedger) -> Result<DepTable, String> {
    let m: Manifest = parse_manifest(manifest_text).map_err(|e| e.to_string())?;
    stamp_pins(dep_table_of(m, Some(pins))?, &pins.by_url)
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

fn dep_table_of(m: Manifest, ledger: Option<&LockLedger>) -> Result<DepTable, String> {
    let rows =
        |table: &std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>| {
            table
                .iter()
                .map(|(name, desc)| dep_row(name, desc, m.registry.as_deref(), ledger))
                .collect()
        };
    Ok(DepTable {
        name: m.name,
        deps: rows(&m.deps),
        dev_deps: rows(&m.dev_deps),
    })
}

// (the minted manifest-const rows are gone — the retired `consts`
// table refuses at parse; the surface `public const` is the one spelling)
