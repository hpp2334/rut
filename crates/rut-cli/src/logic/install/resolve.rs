//! install's per-row visitor over the ONE closure walk.
//!
//! The walk owns the enumeration (the root manifest + every path-dep
//! manifest's `[deps]`/`[dev-deps]` rows, manifest order, cycle-guarded,
//! url/registry rows on first sight — the dedup law: the url is the
//! identity, the first spec in collect order names it). This module owns
//! the per-row policy and the store: per-dep events through the caller's
//! [`Sink`] (`{spec} — downloading {url}` / `— downloaded (N bytes)`
//! for a miss, one `— cache hit (N bytes)` line when the depot answers),
//! sizes in plain bytes (`pack`'s style, no KiB machinery).
//! Fetches are SEQUENTIAL (the existing law) so the line-per-dep output
//! stays sane.
//!
//! Plain install resolves registry aliases through the public metadata
//! API, requires the canonical exact-version URL to belong to the
//! declared registry origin and satisfy the requested alias, downloads
//! that exact URL, and requires the bytes' digest to equal the metadata
//! digest before publishing. Locked install NEVER resolves aliases: it
//! maps each registry manifest row to a locked row whose package,
//! registry origin, and exact version satisfy the request, then fetches
//! the pinned URL and verifies the pinned SHA-256 (drift refuses and
//! writes nothing).

use std::collections::BTreeMap;
use std::path::Path;

use rut_driver::{Depot, EntryMeta, Version, VersionRequest};

use crate::logic::deps::{
    pins, store,
    walk::{self, UrlRows},
};
use crate::logic::{Event, Sink};

/// One resolved closure row: the manifest's package key, the exact
/// pinned URL, and the registry row's exact version (None for a direct
/// url row).
#[derive(Clone, Debug)]
pub(crate) struct ResolvedRow {
    pub(crate) spec: String,
    pub(crate) url: String,
    pub(crate) version: Option<String>,
}

/// One pass of the progress loop: the closure's resolved rows plus the
/// payloads and counters the validation and the summaries report.
pub(crate) struct Progress {
    /// the closure's resolved rows — deduped by url, the FIRST spec
    /// in collect order names it (the lock's `pkg` column, the store
    /// address's left half, the same identity law as the rows)
    pub(crate) rows: Vec<ResolvedRow>,
    /// url → the pins the bytes verify to (the depot's vouch on a hit,
    /// the computed hash on a miss) — the lock install is about to
    /// write, or the law `--locked` verifies against
    pub(crate) pins: BTreeMap<String, String>,
    pub(crate) downloaded: usize,
    pub(crate) hits: usize,
    pub(crate) bytes: usize,
    /// `--locked`'s drift rows (`+` unpinned, `~` pin mismatch) — the
    /// plain lane never drifts (it IS the repair lane)
    pub(crate) drift: Vec<String>,
}

/// The progress loop `install` runs. The project's law pins come from
/// the root `rut.lock` as url → pin; a missing lock is an empty map —
/// a present lock must parse at the current format version, or the
/// install refuses (an older version is never migrated or rewritten).
pub(crate) fn progress_loop(
    dir: &Path,
    remote: &rut_native::HttpRemote,
    locked: bool,
    law: &BTreeMap<String, pins::Pin>,
    events: &mut dyn Sink,
) -> Result<Progress, String> {
    let mut out = Progress {
        rows: Vec::new(),
        pins: BTreeMap::new(),
        downloaded: 0,
        hits: 0,
        bytes: 0,
        drift: Vec::new(),
    };
    let mut fs = rut_native::Disk::new();
    let mut depot = store::depot(&mut fs)?;
    let mut resolve = Resolve {
        remote,
        locked,
        law,
        depot: &mut depot,
        out: &mut out,
        events,
    };
    walk::walk(dir, &mut resolve)?;
    Ok(out)
}

/// The install lane's visitor over the ONE closure walk — one url or
/// registry row resolved at its first sight. It keeps no traversal of
/// its own.
struct Resolve<'a, 'b> {
    remote: &'a rut_native::HttpRemote,
    locked: bool,
    law: &'a BTreeMap<String, pins::Pin>,
    depot: &'a mut rut_driver::FileDepot<'b>,
    out: &'a mut Progress,
    events: &'a mut dyn Sink,
}

impl UrlRows for Resolve<'_, '_> {
    fn url_row(&mut self, spec: &str, url: &str) -> Result<(), String> {
        self.resolve_row(spec, url, None, None)
    }

    fn registry_row(
        &mut self,
        spec: &str,
        registry: &str,
        request: &VersionRequest,
    ) -> Result<(), String> {
        if self.locked {
            let Some((url, pin)) = pins::find_registry(self.law, spec, registry, request) else {
                if let Some((url, pin)) =
                    pins::find_registry_pkg_mismatch(self.law, spec, registry, request)
                {
                    return Err(format!(
                        "--locked found drift, rut.lock untouched:\n  ~ {url} (rut.lock: row for {url} names package `{}` but the manifest declares `{spec}`)",
                        pin.pkg
                    ));
                }
                return Err(format!(
                    "--locked found drift, rut.lock untouched:\n  + dep `{spec}` requests {registry} version `{request}` — rut.lock has no satisfying pinned row"
                ));
            };
            let version = pin.version.clone();
            return self.resolve_row(spec, &url, version, None);
        }
        let meta = fetch_metadata(self.remote, spec, registry, request)?;
        self.resolve_row(spec, &meta.url, Some(meta.version), Some(&meta.sha256))
    }
}

/// Metadata for one resolved registry alias (plain install only).
struct RegistryMeta {
    version: String,
    sha256: String,
    url: String,
}

/// GET the public registry metadata for `<pkg>` + requested alias and
/// require: package matches, exact version satisfies the request, the
/// canonical exact-version URL belongs to the declared registry origin,
/// and the digest is 64 lowercase hex.
fn fetch_metadata(
    remote: &rut_native::HttpRemote,
    spec: &str,
    registry: &str,
    request: &VersionRequest,
) -> Result<RegistryMeta, String> {
    let url = format!("{registry}/api/v1/packages/{spec}/versions/{request}");
    let reply = remote
        .get_response(&url)
        .map_err(|e| format!("registry metadata {url}: {e}"))?;
    if reply.status != 200 {
        return Err(format!(
            "registry metadata {url} failed — {}",
            crate::logic::publish::render_http_error(reply.status, &reply.body)
        ));
    }
    let json: serde_json::Value = serde_json::from_slice(&reply.body)
        .map_err(|e| format!("registry metadata {url}: invalid JSON: {e}"))?;
    let field = |key: &str| -> Result<String, String> {
        json.get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
            .ok_or_else(|| format!("registry metadata {url}: missing string field `{key}`"))
    };
    let package = field("package")?;
    let version = field("version")?;
    let sha256 = field("sha256")?;
    let canonical = field("url")?;
    if package != spec {
        return Err(format!(
            "registry metadata {url}: answered package `{package}` for requested `{spec}`"
        ));
    }
    let satisfies = Version::parse(&version)
        .ok()
        .is_some_and(|parsed| rut_driver::version_satisfies(request, &parsed));
    if !satisfies {
        return Err(format!(
            "registry metadata {url}: version `{version}` does not satisfy request `{request}`"
        ));
    }
    let expected_url = format!("{registry}/api/v1/packages/{spec}/versions/{version}/pkg.zip");
    if canonical != expected_url {
        return Err(format!(
            "registry metadata {url}: url `{canonical}` is not the canonical exact-version url `{expected_url}`"
        ));
    }
    if sha256.len() != 64
        || !sha256
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(format!(
            "registry metadata {url}: sha256 `{sha256}` is not 64 lowercase hex digits"
        ));
    }
    Ok(RegistryMeta {
        version,
        sha256,
        url: expected_url,
    })
}

impl Resolve<'_, '_> {
    /// Resolve ONE url row: the depot hit (the pin vouches) or the
    /// wire, the metadata digest agreement (plain registry rows), then
    /// — `locked` — the drift law, then the publish.
    fn resolve_row(
        &mut self,
        spec: &str,
        url: &str,
        version: Option<String>,
        expected_sha: Option<&str>,
    ) -> Result<(), String> {
        // the url is the row identity: a duplicate resolved URL for the
        // SAME dep key merges into the first row (registry aliases) —
        // never a second lock row. Two different dep keys naming one
        // url refuse (one url has one package name). A registry
        // duplicate still enforces metadata-digest agreement against
        // the first row's pin.
        if let Some(existing) = self.out.rows.iter().position(|row| row.url == url) {
            let existing_spec = self.out.rows[existing].spec.clone();
            if existing_spec != spec {
                return Err(format!(
                    "url `{url}` is named by two dep keys `{existing_spec}` and `{spec}` — one url has one package name"
                ));
            }
            if let Some(expected) = expected_sha {
                let pin = self
                    .out
                    .pins
                    .get(url)
                    .map(String::as_str)
                    .unwrap_or_default();
                if pin != expected {
                    return Err(format!(
                        "`{spec}` ({url}) metadata sha256 {expected} disagrees with the downloaded bytes hash {pin} — nothing published"
                    ));
                }
            }
            if let Some(version) = version {
                if self.out.rows[existing].version.is_none() {
                    self.out.rows[existing].version = Some(version);
                }
            }
            return Ok(());
        }
        // the lock identity law: in --locked a missing pin is `+`
        // drift and a pin whose `pkg` disagrees with the manifest key
        // is `~` drift naming both names — both refuse before any
        // depot/network access
        if self.locked {
            match self.law.get(url) {
                None => {
                    self.out
                        .drift
                        .push(format!("  + {url} (dep `{spec}` has no rut.lock row)"));
                    self.out.rows.push(ResolvedRow {
                        spec: spec.to_string(),
                        url: url.to_string(),
                        version,
                    });
                    return Ok(());
                }
                Some(pin) if pin.pkg != spec => {
                    self.out.drift.push(format!(
                        "  ~ {url} (rut.lock: row for {url} names package `{}` but the manifest declares `{spec}`)",
                        pin.pkg
                    ));
                    self.out.pins.insert(url.to_string(), pin.sha256.clone());
                    self.out.rows.push(ResolvedRow {
                        spec: spec.to_string(),
                        url: url.to_string(),
                        version,
                    });
                    return Ok(());
                }
                Some(_) => {}
            }
        }
        let law_pin = self.law.get(url).map(|pin| pin.sha256.as_str());
        // the depot hit: the entry present, the meta vouching the pin
        let hit_pin = expected_sha.or(law_pin);
        if let Some(pin) = hit_pin {
            if let Some(entry) = self.depot.entry(spec, pin, url) {
                // the hit reports the ARTIFACT's bytes — the unit the
                // download line speaks (the wire moved these bytes; the
                // staged tree is its unpacked derivative, never the count)
                let count = entry.artifact_bytes();
                self.events.event(Event::DepHit {
                    spec: spec.to_string(),
                    bytes: count,
                });
                self.out.hits += 1;
                self.out.bytes += count;
                self.out.pins.insert(url.to_string(), pin.to_string());
                self.out.rows.push(ResolvedRow {
                    spec: spec.to_string(),
                    url: url.to_string(),
                    version,
                });
                return Ok(());
            }
        }
        // the miss: the GET through the bare door, the hash, the law
        self.events.event(Event::DepDownloading {
            spec: spec.to_string(),
            url: url.to_string(),
        });
        let bytes = self.remote.get_bytes(url).map_err(|e| e.to_string())?;
        self.events.event(Event::DepDownloaded {
            spec: spec.to_string(),
            bytes: bytes.len(),
        });
        self.out.downloaded += 1;
        self.out.bytes += bytes.len();
        let hashed = EntryMeta::of(spec, url, &bytes).sha256().to_string();
        if let Some(expected) = expected_sha {
            if hashed != expected {
                return Err(format!(
                    "`{spec}` ({url}) metadata sha256 {expected} disagrees with the downloaded bytes hash {hashed} — nothing published"
                ));
            }
        }
        let mut publish = true;
        if self.locked {
            match law_pin {
                None => self
                    .out
                    .drift
                    .push(format!("  + {url} (dep `{spec}` has no rut.lock row)")),
                Some(pin) if pin != hashed => {
                    self.out.drift.push(format!(
                        "  ~ {url} (dep `{spec}` pins {pin}, the fetched bytes hash to {hashed})"
                    ));
                    publish = false; // drift publishes nothing
                }
                Some(_) => {}
            }
        }
        if publish {
            store::publish(self.depot, spec, url, &bytes)?;
        }
        self.out.pins.insert(url.to_string(), hashed);
        self.out.rows.push(ResolvedRow {
            spec: spec.to_string(),
            url: url.to_string(),
            version,
        });
        Ok(())
    }
}

/// One closure row as the `--locked` pre-check sees it.
pub(crate) enum ClosureRow {
    Url {
        spec: String,
        url: String,
    },
    Registry {
        spec: String,
        registry: String,
        request: VersionRequest,
    },
}

/// The `--locked` pre-check's rows: a collecting visitor over the ONE
/// closure walk (the same rows the resolve pass sees).
pub(crate) fn collect_rows(dir: &Path) -> Result<Vec<ClosureRow>, String> {
    struct Collect(Vec<ClosureRow>);
    impl UrlRows for Collect {
        fn url_row(&mut self, spec: &str, url: &str) -> Result<(), String> {
            self.0.push(ClosureRow::Url {
                spec: spec.to_string(),
                url: url.to_string(),
            });
            Ok(())
        }
        fn registry_row(
            &mut self,
            spec: &str,
            registry: &str,
            request: &VersionRequest,
        ) -> Result<(), String> {
            self.0.push(ClosureRow::Registry {
                spec: spec.to_string(),
                registry: registry.to_string(),
                request: *request,
            });
            Ok(())
        }
    }
    let mut collect = Collect(Vec::new());
    walk::walk(dir, &mut collect)?;
    Ok(collect.0)
}
